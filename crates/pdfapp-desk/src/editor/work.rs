//! What the editor asks to be done in the background, and what it does with the answers. The desk
//! carries them: nothing here waits.

use std::collections::HashMap;
use std::sync::Arc;

use pdfapp_core::{Bitmap, Layer, PageBoxes, PageLayers, PageText, Query};
use pdfapp_page::{PageKey, Point, Rect};

use super::images::{self, Clip, Image, NotLoaded, Source};
use super::pieces::{Key, SMALL, Sheet};
use super::{Editor, Tool};
use crate::service::Service;

pub(crate) enum Work {
    Piece(Key, Query),
    Layers(u32, Query),
    Text(u32, Query),
    /// The fields and annotations of the whole document.
    Above,
    /// Wait a moment: the zoom may change again. Then [`Editor::settled`].
    Settle(u64),
    Load {
        load: Load,
        /// What the pictures already here take, in bytes.
        taken: usize,
        then: Arrival,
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrival {
    pub then: Use,
    /// What was selected when it was asked for: see `Editor::selections`.
    pub selection: u64,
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

/// What is asked of the engine about each page, one page at a time, and what it has answered. A
/// request can be given up, as when the page is scrolled away. One that is lost, because the worker
/// died while it was answering, is made again, and not for ever.
pub(super) struct Asked<T>(HashMap<u32, Answer<T>>);

enum Answer<T> {
    Waiting {
        query: Query,
        lost: u32,
    },
    Known(T),
    /// How many times it was lost.
    Lost(u32),
}

/// A page that makes the worker die every time is shown without what is not known of it.
const TRIES: u32 = 4;

impl<T> Default for Asked<T> {
    fn default() -> Asked<T> {
        Asked(HashMap::new())
    }
}

impl<T> Asked<T> {
    pub fn get(&self, page: u32) -> Option<&T> {
        match self.0.get(&page) {
            Some(Answer::Known(known)) => Some(known),
            _ => None,
        }
    }

    /// The first of these that is to be asked for now.
    fn ask(&mut self, pages: impl IntoIterator<Item = u32>) -> Option<(u32, Query)> {
        let is_busy = |answer: &Answer<T>| matches!(answer, Answer::Waiting { query, .. } if !query.is_cancelled());
        if self.0.values().any(is_busy) {
            return None;
        }
        let page = pages.into_iter().find(|page| match self.0.get(page) {
            None => true,
            Some(Answer::Lost(times)) => *times < TRIES,
            Some(Answer::Known(_) | Answer::Waiting { .. }) => false,
        })?;
        let lost = match self.0.get(&page) {
            Some(Answer::Lost(times)) => *times,
            _ => 0,
        };
        let query = Query::new();
        let waiting = Answer::Waiting {
            query: query.clone(),
            lost,
        };
        self.0.insert(page, waiting);
        Some((page, query))
    }

    /// `None` for one that was given up: it can be asked for again.
    fn answer(&mut self, page: u32, answer: Option<Result<T, ()>>) {
        let lost = match self.0.remove(&page) {
            Some(Answer::Waiting { lost, .. }) => lost,
            _ => 0,
        };
        match answer {
            Some(Ok(known)) => self.0.insert(page, Answer::Known(known)),
            Some(Err(())) => self.0.insert(page, Answer::Lost(lost + 1)),
            None => (lost > 0)
                .then(|| self.0.insert(page, Answer::Lost(lost)))
                .flatten(),
        };
    }

    pub fn give_up(&mut self, is_gone: impl Fn(u32) -> bool) {
        for (&page, answer) in &self.0 {
            if let Answer::Waiting { query, .. } = answer
                && is_gone(page)
            {
                query.cancel();
            }
        }
    }

    fn forget(&mut self, page: u32) {
        self.0.remove(&page);
    }

    fn forget_beyond(&mut self, most: usize, is_kept: impl Fn(u32) -> bool) {
        if self.0.len() > most {
            self.0
                .retain(|&page, answer| is_kept(page) || matches!(answer, Answer::Waiting { .. }));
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
        if !self.is_planned {
            self.is_planned = true;
            let wanted = self.wanted();
            self.pieces.want(wanted);
            let visible = self.view.visible();
            self.known.layers.give_up(|page| !visible.contains(&page));
            self.known.texts.give_up(|page| !visible.contains(&page));
        }
        // What a page has over it, as soon as there is something to see of the page.
        if let Some(work) = self.ask_layers(|editor, page| editor.pieces.has_some(page)) {
            return Some(work);
        }
        if self.tool == Tool::Highlight
            && let Some((page, query)) = self.known.texts.ask(self.view.visible())
        {
            let visible = self.view.visible();
            self.known
                .texts
                .forget_beyond(MOST_TEXTS, |page| visible.contains(&page));
            return Some(Work::Text(page, query));
        }
        if let Some((key, query)) = self.pieces.next() {
            return Some(Work::Piece(key, query));
        }
        if let Some(work) = self.ask_layers(|_, _| true) {
            return Some(work);
        }
        // It reads the whole document: what is seen goes first.
        if self.known.above.ask(0..1).is_some() {
            return Some(Work::Above);
        }
        None
    }

    fn ask_layers(&mut self, is_time: impl Fn(&Editor, u32) -> bool) -> Option<Work> {
        let pages: Vec<u32> = self
            .view
            .visible()
            .filter(|&page| is_time(self, page))
            .collect();
        let (page, query) = self.known.layers.ask(pages)?;
        Some(Work::Layers(page, query))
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
        let known = self.known.layers.get(page).copied();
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

    pub(crate) fn layers_found(&mut self, page: u32, layers: Option<Result<PageLayers, ()>>) {
        self.known.layers.answer(page, layers);
        let found = self.known.layers.get(page);
        if found.is_some_and(|layers| layers.multiply || layers.above) {
            self.plan_again();
        }
    }

    pub(crate) fn text_found(&mut self, page: u32, text: Option<Result<PageText, ()>>) {
        let text = text.map(|text| text.map(Arc::new));
        self.known.texts.answer(page, text);
        // A highlight already started may follow the words now.
        if let Some(pointer) = self.pointer {
            self.moved(pointer);
        }
    }

    pub(crate) fn above_found(&mut self, boxes: Option<Result<Vec<PageBoxes>, ()>>) {
        let by_page = |boxes: Vec<PageBoxes>| {
            let boxes = boxes.into_iter().map(|page| (page.page, page.boxes));
            boxes.collect::<HashMap<u32, Vec<Rect>>>()
        };
        self.known
            .above
            .answer(0, boxes.map(|boxes| boxes.map(by_page)));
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
        self.known.layers.forget(page.0);
        self.plan_again();
        self.changed();
    }

    /// What the pictures kept take, in bytes.
    pub fn memory(&self) -> usize {
        let images = self.images.iter();
        self.pieces.bytes() + images.map(|one| one.shown.bitmap.rgba.len()).sum::<usize>()
    }
}
