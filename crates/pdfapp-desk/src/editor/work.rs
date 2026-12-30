//! What the editor asks to be done in the background, and what it does with the answers. The desk
//! carries them: nothing here waits.

use std::sync::Arc;

use pdfapp_core::{Bitmap, Layer, PageBoxes, PageLayers, PageText, Query};
use pdfapp_page::{PageKey, Point, Rect};

use super::images::{self, Clip, Image, NotLoaded, Source};
use super::pieces::{Key, SMALL, Sheet};
use super::{Editor, Tool};
use crate::service::Service;

pub(crate) enum Work {
    Piece(Key, Query),
    Layers(u32),
    Text(u32),
    /// The fields and annotations of the whole document.
    Above,
    /// Wait a moment: the zoom may change again. Then [`Editor::settled`].
    Settle(u64),
    Load {
        load: Load,
        /// What the pictures already here take, in bytes.
        taken: usize,
        then: Use,
    },
    /// Keep this signature for the next times, or delete the one kept.
    Remember(Option<Clip>),
}

pub(crate) enum Load {
    Images(Vec<Source>),
    Clip(Vec<u8>),
}

pub(crate) enum Loaded {
    Images(Vec<Result<Arc<Image>, NotLoaded>>),
    Clip(Option<Clip>),
}

/// What to do with something when it is loaded.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Use {
    OnPage {
        page: PageKey,
        at: Point,
    },
    /// Where it was on its page.
    InPlace {
        page: PageKey,
    },
    AsSignature {
        remember: bool,
    },
}

impl Load {
    /// Blocks.
    pub fn run(self, service: &dyn Service, mut taken: usize) -> Loaded {
        match self {
            Load::Images(sources) => {
                let load = |source| {
                    let image = images::load(service, source, images::size_to_show(taken));
                    if let Ok(image) = &image {
                        taken += image.shown.bitmap.rgba.len();
                    }
                    image
                };
                Loaded::Images(sources.into_iter().map(load).collect())
            }
            Load::Clip(bytes) => Loaded::Clip(Clip::from_bytes(service, &bytes)),
        }
    }
}

/// The text of a page can be a megabyte.
const MOST_TEXTS: usize = 24;

impl Editor {
    /// The next thing to do, if there is one. To ask again after every change and every answer.
    pub(crate) fn next_work(&mut self) -> Option<Work> {
        if let Some(work) = self.orders.pop_front() {
            return Some(work);
        }
        if !self.has_screen || self.is_outdated {
            return None;
        }
        if let Some(page) = self
            .view
            .visible()
            .find(|page| !self.known.layers.contains_key(page))
        {
            self.known.layers.insert(page, None);
            return Some(Work::Layers(page));
        }
        if self.tool == Tool::Highlight {
            let mut visible = self.view.visible();
            if let Some(page) = visible.find(|page| !self.known.texts.contains_key(page)) {
                if self.known.texts.len() >= MOST_TEXTS {
                    let visible = self.view.visible();
                    let is_kept =
                        |page: &u32, text: &Option<_>| visible.contains(page) || text.is_none();
                    self.known.texts.retain(|page, text| is_kept(page, text));
                }
                self.known.texts.insert(page, None);
                return Some(Work::Text(page));
            }
        }
        if !self.is_planned {
            self.is_planned = true;
            let wanted = self.wanted();
            self.pieces.want(wanted);
        }
        if let Some((key, query)) = self.pieces.next() {
            return Some(Work::Piece(key, query));
        }
        // It reads the whole document: what is seen goes first.
        if !self.known.has_asked_above {
            self.known.has_asked_above = true;
            return Some(Work::Above);
        }
        None
    }

    pub(super) fn plan_again(&mut self) {
        self.is_planned = false;
    }

    /// The pieces to have, the most urgent first: a small picture of the pages in sight, then the
    /// sharp pieces of them from the middle of the window, then what is just out of it.
    fn wanted(&self) -> Vec<Key> {
        let visible = self.view.visible();
        let mut wanted: Vec<Key> = Vec::new();
        let mut add = |keys: Vec<Key>| {
            for key in keys {
                if !wanted.contains(&key) {
                    wanted.push(key);
                }
            }
        };
        for page in visible.clone() {
            add(self.small(PageKey(page)));
        }
        if self.is_settling {
            return wanted;
        }
        let screen = self.view.screen();
        add(self.sharp(visible.clone(), 0.0));
        let before = visible.start.checked_sub(1);
        let after = Some(visible.end).filter(|page| (*page as usize) < self.view.page_count());
        for page in [after, before].into_iter().flatten() {
            add(self.small(PageKey(page)));
        }
        let near =
            visible.start.saturating_sub(1)..(visible.end + 1).min(self.view.page_count() as u32);
        add(self.sharp(near, screen.height.max(screen.width) / 3.0));
        wanted
    }

    /// The layers of a page that have something, as far as it is known.
    fn layers(&self, page: u32) -> impl Iterator<Item = Layer> + use<> {
        let known = self.known.layers.get(&page).copied().flatten();
        let has = |is_there: fn(&PageLayers) -> bool| known.as_ref().is_some_and(is_there);
        let multiply = has(|layers| layers.multiply).then_some(Layer::Multiply);
        let above = has(|layers| layers.above).then_some(Layer::Above);
        [Some(Layer::Page), multiply, above].into_iter().flatten()
    }

    fn small(&self, page: PageKey) -> Vec<Key> {
        let (wide, high) = self.view.pixels_of(page);
        if wide.max(high) <= SMALL {
            return Vec::new();
        }
        let size = self.page_size(page);
        let scale = f64::from(SMALL) / size.width.max(size.height);
        let side = |length: f64| (length * scale).round().max(1.0) as u32;
        let sheet = Sheet::new(page.0, (side(size.width), side(size.height)), scale);
        let whole = Rect::new(0.0, 0.0, f64::from(sheet.size.0), f64::from(sheet.size.1));
        let mut keys = Vec::new();
        for layer in self.layers(page.0) {
            keys.extend(sheet.cells(whole).map(|cell| Key { sheet, layer, cell }));
        }
        keys
    }

    fn sharp(&self, pages: std::ops::Range<u32>, margin: f64) -> Vec<Key> {
        let screen = self.view.screen();
        let middle = Point::new(screen.width / 2.0, screen.height / 2.0);
        let mut found: Vec<(u8, f64, Key)> = Vec::new();
        for page in pages {
            let page = PageKey(page);
            let sheet = self.sheet(page);
            let place = self.view.place(page);
            let part = self.part_in_sight(page, margin);
            for (rank, layer) in (0..).zip(self.layers(page.0)) {
                for cell in sheet.cells(part) {
                    let center = sheet.cell(cell).center() * (1.0 / screen.pixels);
                    let at = Point::new(place.left, place.top) + center;
                    found.push((rank, (at - middle).length(), Key { sheet, layer, cell }));
                }
            }
        }
        found.sort_by(|one, other| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)));
        found.into_iter().map(|(_, _, key)| key).collect()
    }

    // ------------------------------------------------------------------------------ the answers

    pub(crate) fn piece_done(&mut self, key: Key, answer: Option<Result<Option<Bitmap>, ()>>) {
        if self.pieces.done(key, answer) {
            self.changed();
        }
    }

    /// Without an answer the page is shown as if it had no annotations: they come with the saved
    /// file.
    pub(crate) fn layers_found(&mut self, page: u32, layers: Option<PageLayers>) {
        let layers = layers.unwrap_or(PageLayers {
            multiply: false,
            above: false,
            exact: false,
        });
        self.known.layers.insert(page, Some(layers));
        if layers.multiply || layers.above {
            self.plan_again();
        }
    }

    pub(crate) fn text_found(&mut self, page: u32, text: Option<PageText>) {
        let text = text.unwrap_or(PageText {
            lines: Vec::new(),
            complete: false,
        });
        self.known.texts.insert(page, Some(Arc::new(text)));
        // A highlight already started may follow the words now.
        if let Some(pointer) = self.pointer {
            self.moved(pointer);
        }
    }

    pub(crate) fn above_found(&mut self, boxes: Vec<PageBoxes>) {
        let boxes = boxes.into_iter().map(|page| (page.page, page.boxes));
        self.known.above = boxes.collect();
        self.looks.forget_covered();
        self.tell_covered();
        self.changed();
    }

    pub(crate) fn settled(&mut self, number: u64) {
        if self.is_settling && number == self.settles {
            self.is_settling = false;
            self.plan_again();
        }
    }

    /// Tries again to draw a page that could not be drawn.
    pub fn try_page_again(&mut self, page: PageKey) {
        self.pieces.try_again(page.0);
        self.known.layers.remove(&page.0);
        self.plan_again();
        self.changed();
    }

    /// What the pictures kept take, in bytes.
    pub fn memory(&self) -> usize {
        let images = self.images.iter();
        self.pieces.bytes() + images.map(|one| one.shown.bitmap.rgba.len()).sum::<usize>()
    }
}
