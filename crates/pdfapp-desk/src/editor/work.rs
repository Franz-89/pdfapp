//! What the editor asks to be done in the background, and what it does with the answers. The desk
//! carries them: nothing here waits.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{
    Bitmap, ErrorCode, InputFile, Layer, PageBoxes, PageChanges, PageLayers, PageText, Query,
};
use pdfapp_page::{Change, PageKey, PieceId, Pieces, Point, Rect};

use super::figures::Wish;
use super::images::{self, Clip, Image, NotLoaded, Source};
use super::refusing::Small;
use super::sets::{Edits, SetId};
use super::tiles::{Key, SMALL, Sheet, Tiles};
use super::{Early, Editor, Tool};
use crate::service::Service;

pub(crate) enum Work {
    /// With these changes of what is already on the page.
    Tile(Key, PageChanges, Query),
    Layers(u32, Query),
    Text(u32, Query),
    /// The lines of text and the images that are already on a page.
    Pieces(u32, Query),
    /// What draws a piece of the original page alone.
    Figure(PieceId, Wish, Query),
    /// What will not come out as one expects of a page with these changes.
    Foresee(u32, SetId, Arc<Vec<Change>>, Query),
    /// Wait so long, and then [`Editor::small_can_be_drawn`] about this revision.
    SmallLater(u64, Duration),
    /// A small picture of a page with its changes, with the longest side of so many pixels.
    Small(u32, u32, PageChanges, Edits),
    /// Wait so long for the next key. Then [`Editor::hand_rested`].
    Rested(u64, Duration),
    /// The fields and annotations of the whole document.
    Above,
    /// Wait a moment: the zoom may change again. Then [`Editor::settled`].
    Settle(u64),
    /// Wait so long, and look whether something is taking long, with [`Editor::looked_at_time`].
    Look(Duration),
    /// Wait so long, and then [`Editor::tidy_up`].
    Tidy(Duration),
    /// Wait so long, and then [`Editor::let_go`] of this early highlight.
    LetGo(u64, Duration),
    /// Wait so long before asking again for what was lost. Then [`Editor::rested`].
    Rest(u64, Duration),
    Load {
        load: Load,
        /// What the pictures already here take, in bytes.
        taken: usize,
        then: Arrival,
    },
    /// The picture of a piece for the clipboard, with so many pixels in a point. The pictures already here take
    /// so many bytes.
    Copy(PieceId, f64, usize, Query),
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
    /// An image of the document goes away for it.
    InPlaceOf {
        piece: PieceId,
    },
}

/// How much a person has done, to know whether they have done anything since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moment {
    /// See `Editor::selections`.
    pub selections: u64,
    /// See `Editor::touches`.
    pub touches: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrival {
    pub then: Use,
    /// Those asked for before it have lower numbers, and are put on the pages before it.
    pub number: u64,
    /// What the person had done when they asked for it.
    pub since: Moment,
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

/// Why there is no answer from the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    /// The worker has died, or could not start. It may be the fault of what was asked, and it may
    /// not: something else was being done for another page, or the system has ended it.
    Worker,
    /// The engine says that it cannot.
    Page,
    /// The engine says that what was asked for can never be done, such as a change of the page.
    Refused,
    /// It took too long, which is a minute.
    Time,
}

impl Lost {
    pub fn of(code: ErrorCode) -> Lost {
        match code {
            ErrorCode::WorkerCrashed | ErrorCode::WorkerUnavailable | ErrorCode::Internal => {
                Lost::Worker
            }
            ErrorCode::TimedOut => Lost::Time,
            ErrorCode::InvalidOption
            | ErrorCode::MissingCharacters
            | ErrorCode::CannotWriteInLine
            | ErrorCode::ChangeNotPossible
            | ErrorCode::ObjectPageOutOfRange
            | ErrorCode::PageNotEditable => Lost::Refused,
            _ => Lost::Page,
        }
    }
}

/// How many times something was lost. It is asked for again a few times, and each time after a pause:
/// what ends a worker, such as a system short of memory, may end the next one too if it starts at
/// once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Failures {
    weight: u32,
    /// It takes longer than the others may wait: see [`SOON`]. It goes on, or is asked for, only
    /// while nothing else waits.
    pub is_late: bool,
    /// The pause that has to end first.
    pause: Option<u64>,
}

impl Failures {
    /// So many times for a worker that died, and fewer for the rest.
    const MOST: u32 = 4;

    pub fn add(&mut self, lost: Lost, pause: u64) {
        self.weight += match lost {
            Lost::Worker => 1,
            Lost::Page | Lost::Refused => Self::MOST / 2,
            Lost::Time => Self::MOST,
        };
        self.pause = Some(pause);
    }

    pub fn rested(&mut self, pause: u64) {
        self.pause = self.pause.filter(|&waited| waited != pause);
    }

    pub fn is_resting(&self) -> bool {
        self.pause.is_some()
    }

    /// It is given up.
    pub fn are_too_many(&self) -> bool {
        self.weight >= Self::MOST
    }
}

/// A page that is worked on for longer than this gives its place when another one waits. Most take
/// some hundredths of a second, and the heaviest a few seconds.
const SOON: Duration = Duration::from_secs(5);

/// How often to look whether something is taking long.
const LOOK: Duration = Duration::from_millis(500);

pub(super) fn is_long(query: &Query) -> bool {
    query.working_for().is_some_and(|time| time >= SOON)
}

/// How long the pauses are.
const PAUSE: Duration = Duration::from_millis(150);

/// What is asked of the engine about each page, one page at a time, and what it has answered. A
/// request can be given up, as when the page is scrolled away. One that is lost, because the worker
/// died while it was answering, is made again after a pause, and not for ever: a page that makes the
/// worker die every time is shown without what is not known of it. The others do not wait for it.
pub(super) struct Asked<T>(HashMap<u32, Answer<T>>);

enum Answer<T> {
    Waiting { query: Query, lost: Failures },
    Known(T),
    Lost(Failures),
}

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
        let is_time = |page: &u32| match self.0.get(page) {
            None => true,
            Some(Answer::Lost(lost)) => !lost.is_resting() && !lost.are_too_many(),
            Some(Answer::Known(_) | Answer::Waiting { .. }) => false,
        };
        let is_late =
            |page: &u32| matches!(self.0.get(page), Some(Answer::Lost(lost)) if lost.is_late);
        let (late, others): (Vec<u32>, Vec<u32>) =
            pages.into_iter().filter(is_time).partition(is_late);
        let next = others.first().copied();
        for answer in self.0.values() {
            match answer {
                Answer::Waiting { query, .. } if query.is_cancelled() => {}
                // It gives its place.
                Answer::Waiting { query, lost } if lost.is_late && next.is_some() => {
                    query.cancel();
                }
                Answer::Waiting { .. } => return None,
                Answer::Known(_) | Answer::Lost(_) => {}
            }
        }
        let page = next.or(late.first().copied())?;
        let lost = match self.0.get(&page) {
            Some(Answer::Lost(lost)) => *lost,
            _ => Failures::default(),
        };
        let query = Query::new();
        let waiting = Answer::Waiting {
            query: query.clone(),
            lost,
        };
        self.0.insert(page, waiting);
        Some((page, query))
    }

    /// Marks what is taking long, by itself or behind a drawing of its page.
    fn look_at_time(&mut self, is_held_back: impl Fn(u32) -> bool) {
        for (&page, answer) in &mut self.0 {
            if let Answer::Waiting { query, lost } = answer {
                lost.is_late |= is_long(query) || is_held_back(page);
            }
        }
    }

    fn is_busy(&self) -> bool {
        let mut answers = self.0.values();
        answers.any(|answer| matches!(answer, Answer::Waiting { .. }))
    }

    /// `None` for one that was given up: it can be asked for again. One that was lost waits for the
    /// end of this pause.
    fn answer(&mut self, page: u32, answer: Option<Result<T, Lost>>, pause: u64) {
        let mut lost = match self.0.remove(&page) {
            Some(Answer::Waiting { lost, .. }) => lost,
            _ => Failures::default(),
        };
        match answer {
            Some(Ok(known)) => self.0.insert(page, Answer::Known(known)),
            Some(Err(reason)) => {
                lost.add(reason, pause);
                self.0.insert(page, Answer::Lost(lost))
            }
            None if lost.weight > 0 || lost.is_late => self.0.insert(page, Answer::Lost(lost)),
            None => None,
        };
    }

    fn rested(&mut self, pause: u64) {
        for answer in self.0.values_mut() {
            if let Answer::Lost(lost) = answer {
                lost.rested(pause);
            }
        }
    }

    /// It is known, or it will never be.
    pub fn is_over(&self, page: u32) -> bool {
        match self.0.get(&page) {
            Some(Answer::Known(_)) => true,
            Some(Answer::Lost(lost)) => lost.are_too_many(),
            Some(Answer::Waiting { .. }) | None => false,
        }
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

    fn try_again(&mut self) {
        self.0
            .retain(|_, answer| !matches!(answer, Answer::Lost(_)));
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

/// What the pictures of the pages may take when the person has not moved for a while, in bytes. What
/// is in the window and just out of it stays anyway.
const AT_REST: usize = 100 << 20;
/// How long that is.
const REST: Duration = Duration::from_secs(5);

/// The text of a page can be a megabyte.
const MOST_TEXTS: usize = 24;

impl Editor {
    /// The next thing to do, if there is one. To ask again after every change and every answer.
    pub(crate) fn next_work(&mut self) -> Option<Work> {
        if self.waiting_for_letters.is_some() && !self.awaits_letters() {
            self.stop_waiting_for_letters();
        }
        self.write_what_was_left();
        let work = self.next_thing();
        if matches!(
            work,
            Some(Work::Tile(..) | Work::Layers(..) | Work::Text(..) | Work::Pieces(..))
        ) {
            self.look_at_time_later();
        }
        work
    }

    fn look_at_time_later(&mut self) {
        if !std::mem::replace(&mut self.is_looking_at_time, true) {
            self.orders.push_back(Work::Look(LOOK));
        }
    }

    /// Something was asked of the engine a moment ago.
    pub(crate) fn looked_at_time(&mut self) {
        self.is_looking_at_time = false;
        self.tiles.look_at_time();
        let is_held_back = |page| self.tiles.holds_back(page);
        self.known.layers.look_at_time(is_held_back);
        self.known.texts.look_at_time(is_held_back);
        self.known.pieces.look_at_time(is_held_back);
        let known = &self.known;
        let is_asking = known.layers.is_busy() || known.texts.is_busy() || known.pieces.is_busy();
        if self.tiles.is_busy() || is_asking {
            self.look_at_time_later();
        }
    }

    fn next_thing(&mut self) -> Option<Work> {
        if let Some(work) = self.orders.pop_front() {
            return Some(work);
        }
        if !self.has_screen || self.is_outdated || self.is_held {
            return None;
        }
        if !self.is_planned {
            self.is_planned = true;
            self.follow_changes();
            let wanted = self.wanted();
            self.tiles.want(wanted);
            let visible = self.view.visible();
            self.tiles.look_at(visible.clone());
            self.known.layers.give_up(|page| !visible.contains(&page));
            self.known.texts.give_up(|page| !visible.contains(&page));
            let edited: Vec<PageKey> = self.state.edited_pages().collect();
            let is_needed = |page| visible.contains(&page) || edited.contains(&PageKey(page));
            self.known.pieces.give_up(|page| !is_needed(page));
        }
        // What a page has over it, as soon as there is something to see of the page.
        if let Some(work) =
            self.ask_layers(|tiles, page| tiles.has_some(page) && !tiles.is_stuck(page))
        {
            return Some(work);
        }
        // From when the tool is chosen, and not when a page is touched. Those of a page that is stuck
        // would keep the others waiting.
        let is_marking = self.tool == Tool::Highlight;
        let in_sight = self.view.visible().filter(|_| is_marking);
        let early = self.waiting_for_words.iter().map(Early::page);
        let pages = early.chain(in_sight);
        let pages = pages.filter(|&page| !self.tiles.is_stuck(page));
        if let Some((page, query)) = self.known.texts.ask(pages) {
            let visible = self.view.visible();
            self.known
                .texts
                .forget_beyond(MOST_TEXTS, |page| visible.contains(&page));
            return Some(Work::Text(page, query));
        }
        if let Some(work) = self.ask_pieces() {
            return Some(work);
        }
        if let Some((key, query)) = self.tiles.next() {
            let changes = self.sets.changes(key.sheet.page, key.set);
            let changes = self.with_files(changes.iter().cloned());
            return Some(Work::Tile(key, changes, query));
        }
        if let Some(work) = self.ask_layers(|tiles, page| tiles.is_free(page)) {
            return Some(work);
        }
        // It reads the whole document: what is seen goes first.
        if self.known.above.ask(0..1).is_some() {
            return Some(Work::Above);
        }
        if let Some(work) = self.ask_what_is_foreseen() {
            return Some(work);
        }
        self.ask_small()
    }

    fn ask_layers(&mut self, is_time: impl Fn(&Tiles, u32) -> bool) -> Option<Work> {
        let pages: Vec<u32> = self
            .view
            .visible()
            .filter(|&page| is_time(&self.tiles, page))
            .collect();
        let (page, query) = self.known.layers.ask(pages)?;
        Some(Work::Layers(page, query))
    }

    /// What can be taken of the pages in sight, and what was changed of a document that is another one now.
    fn ask_pieces(&mut self) -> Option<Work> {
        let is_choosing = self.tool == Tool::Select;
        let in_sight = self.view.visible().filter(|_| is_choosing);
        let in_sight = in_sight.filter(|&page| self.tiles.has_some(page));
        let edited = self.state.edited_pages().map(|page| page.0);
        let pages = in_sight.chain(edited);
        let pages: Vec<u32> = pages.filter(|&page| !self.tiles.is_stuck(page)).collect();
        let (page, query) = self.known.pieces.ask(pages)?;
        let visible = self.view.visible();
        let selected = self.state.piece().map(|piece| piece.page.0);
        let edited: Vec<u32> = self.state.edited_pages().map(|page| page.0).collect();
        self.known.pieces.forget_beyond(MOST_TEXTS, |page| {
            visible.contains(&page) || selected == Some(page) || edited.contains(&page)
        });
        Some(Work::Pieces(page, query))
    }

    /// Each page near the window is to be drawn with what is changed of it now.
    fn follow_changes(&mut self) {
        let visible = self.view.visible();
        let near = visible.start.saturating_sub(1)..visible.end + 1;
        // What is foreseen is told of the others too.
        let edited = self.state.edited_pages().map(|page| page.0);
        let edited: Vec<u32> = edited.filter(|page| !near.contains(page)).collect();
        for page in near.chain(edited) {
            // Of a document that was opened again it is not known yet whether they still fit.
            let is_checked = self.known.pieces.get(page).is_some();
            let (edits, ahead) = if is_checked {
                let page = PageKey(page);
                (self.edits_to_see(page), self.edits_ahead(page))
            } else {
                Default::default()
            };
            self.sets.look_ahead(page, ahead.as_ref());
            if self.sets.wish(page, &edits) {
                // It may be the change before that could not be drawn.
                self.tiles.try_again(page);
            }
            if self.sets.wished(page) == SetId::ORIGINAL {
                self.foreseen.forget(page);
            }
        }
        self.show_what_has_come();
        let seen = self.view.visible().map(|page| {
            let sheet = self.sheet(PageKey(page));
            (sheet, self.sets.shown(page))
        });
        let seen = seen.collect();
        self.tiles.are_seen(seen);
    }

    /// The pages of which all that is different in the window has been drawn are seen as they are now.
    fn show_what_has_come(&mut self) {
        for page in self.sets.late() {
            let (wished, shown) = (self.sets.wished(page), self.sets.shown(page));
            let is_seen = self.view.visible().contains(&page);
            let sheet = self.sheet(PageKey(page));
            let part = self.part_in_sight(PageKey(page), 0.0);
            let alike = self.sets.alike(page, wished);
            let layers: Vec<Layer> = self.layers(page).collect();
            // One out of sight waits too: who comes back to it finds it as it was, and not with a part that is
            // not there.
            let is_there = |&layer: &Layer| {
                let tiles = &self.tiles;
                tiles.can_show((sheet, layer, wished), &alike, part, shown)
            };
            let has_come = !self.tiles.has_some(page) || is_seen && layers.iter().all(is_there);
            if has_come {
                if is_seen {
                    for layer in layers {
                        self.tiles.lend((sheet, layer, wished), &alike, part);
                    }
                }
                self.sets.show_wished(page);
                self.told_undrawn.remove(&page);
                self.changed();
            } else if self.tiles.has_failed(page)
                && !self.is_holding_on(PageKey(page))
                && self.told_undrawn.insert(page, wished) != Some(wished)
            {
                self.tell(self.text("app.editor.change-not-drawn", &[]));
                self.changed();
            }
        }
        self.put_down_what_is_seen();
    }

    // ------------------------------------------------------------------- the small pictures

    /// The pages of which the app shows a small picture, and how large they are drawn.
    pub(crate) fn want_small(&mut self, pages: Vec<u32>, pixels: u32) {
        (self.small_wanted, self.small_pixels) = (pages, pixels);
    }

    /// Nothing comes of it when there was another change since.
    pub(crate) fn small_can_be_drawn(&mut self, revision: u64) {
        self.small_due = revision;
    }

    /// One at a time, when there is nothing else to do and the last change was a while ago.
    fn ask_small(&mut self) -> Option<Work> {
        if self.is_drawing_small || self.small_due != self.state.revision {
            return None;
        }
        let is_old = |page: &u32| {
            let edits = self.good_edits(PageKey(*page));
            let there = self.small.get(page);
            !edits.is_empty()
                && self.known.pieces.get(*page).is_some()
                && there.is_none_or(|small| small.edits != edits)
        };
        let page = self.small_wanted.iter().copied().find(is_old)?;
        self.is_drawing_small = true;
        let edits = self.good_edits(PageKey(page));
        let changes = self.with_files(edits.values().map(|edited| edited.change.clone()));
        Some(Work::Small(page, self.small_pixels, changes, edits))
    }

    pub(crate) fn small_drawn(
        &mut self,
        page: u32,
        edits: Edits,
        drawn: Option<Result<Bitmap, Lost>>,
    ) {
        self.is_drawing_small = false;
        let Some(drawn) = drawn else { return };
        let before = self.small.remove(&page).and_then(|small| small.bitmap);
        let bitmap = drawn.ok().map(Arc::new);
        if bitmap.is_some() {
            self.small_news.push(page);
        }
        let bitmap = bitmap.or(before);
        self.small.insert(page, Small { edits, bitmap });
        self.forget_old_small();
    }

    /// A page without changes has the picture of the document again, at once.
    pub(super) fn forget_old_small(&mut self) {
        let pages: Vec<u32> = self.small.keys().copied().collect();
        for page in pages {
            if self.good_edits(PageKey(page)).is_empty() {
                self.small.remove(&page);
                self.small_news.push(page);
            }
        }
    }

    /// The small picture of a page with its changes, or with those it had until a moment ago.
    pub(crate) fn small_picture(&self, page: u32) -> Option<&Arc<Bitmap>> {
        self.small.get(&page)?.bitmap.as_ref()
    }

    pub(crate) fn take_small_news(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.small_news)
    }

    /// The changes as the engine takes them, with the files of the new images.
    fn with_files(&self, changes: impl Iterator<Item = Change>) -> PageChanges {
        let mut list: Vec<Change> = changes.collect();
        let mut images = Vec::new();
        list.iter_mut()
            .for_each(|change| self.number_image(change, &mut images));
        let images = images.iter().map(|image| InputFile::new(&image.path));
        PageChanges {
            list,
            images: images.collect(),
        }
    }

    pub(super) fn plan_again(&mut self) {
        self.is_planned = false;
    }

    /// The tiles to have, the most urgent first: a small picture of the pages in sight, then the
    /// sharp tiles of them from the middle of the window, then what is just out of it.
    fn wanted(&self) -> Vec<Key> {
        let visible = self.view.visible();
        let late = self.sets.late();
        let mut wanted: Vec<Key> = Vec::new();
        let mut add = |keys: Vec<Key>| {
            for key in keys {
                if !wanted.contains(&key) {
                    wanted.push(key);
                }
            }
        };
        // A page that is seen already, only not with the last change, has no need of a small picture first.
        let (changing, others): (Vec<u32>, Vec<u32>) = visible
            .clone()
            .partition(|page| late.contains(page) && !self.is_settling);
        // One without what the hand holds will be another one soon: only if there is time.
        let is_brief = |page| self.is_holding_on(PageKey(page)) && !self.is_settling;
        for page in others.into_iter().filter(|&page| !is_brief(page)) {
            add(self.small(PageKey(page)));
        }
        if self.is_settling {
            return wanted;
        }
        let screen = self.view.screen();
        add(self.sharp(visible.clone(), 0.0));
        for page in changing.into_iter().filter(|&page| !is_brief(page)) {
            add(self.small(PageKey(page)));
        }
        let before = visible.start.checked_sub(1);
        let after = Some(visible.end).filter(|page| (*page as usize) < self.view.page_count());
        for page in [after, before].into_iter().flatten() {
            add(self.small(PageKey(page)));
        }
        let near =
            visible.start.saturating_sub(1)..(visible.end + 1).min(self.view.page_count() as u32);
        add(self.sharp(near, screen.height.max(screen.width) / 3.0));
        for page in visible.filter(|&page| is_brief(page)) {
            add(self.small(PageKey(page)));
        }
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
            let set = self.sets.wished(page.0);
            keys.extend(sheet.cells(whole).map(|cell| Key {
                sheet,
                layer,
                set,
                cell,
            }));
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
            // First what is different from what is seen now: only then the page can change.
            let (shown, wished) = (self.sets.shown(page.0), self.sets.wished(page.0));
            let different = self.sets.different(page.0, shown, wished);
            let is_held = self.is_holding_on(page);
            let alike = self.sets.alike(page.0, wished);
            if let Some(ahead) = self.sets.ahead(page.0) {
                let without = self.sets.different(page.0, wished, ahead);
                let cells = sheet.cells(part);
                for cell in cells.filter(|cell| sheet.touches(*cell, &without)) {
                    for layer in self.layers(page.0) {
                        let key = Key {
                            sheet,
                            layer,
                            set: ahead,
                            cell,
                        };
                        found.push((1, 0.0, key));
                    }
                }
            }
            for (rank, layer) in (2..).zip(self.layers(page.0)) {
                let set = self.sets.wished(page.0);
                for cell in sheet.cells(part) {
                    // A page without what is in hand lasts for as long as the hand moves: only what is
                    // different is worth a drawing.
                    let drawn = (sheet, layer, wished);
                    if is_held && self.tiles.has_sharp(drawn, &alike, cell) {
                        continue;
                    }
                    let is_other = sheet.touches(cell, &different);
                    let rank = if is_other { 0 } else { rank };
                    let center = sheet.cell(cell).center() * (1.0 / screen.pixels);
                    let at = Point::new(place.left, place.top) + center;
                    let key = Key {
                        sheet,
                        layer,
                        set,
                        cell,
                    };
                    found.push((rank, (at - middle).length(), key));
                }
            }
        }
        found.sort_by(|one, other| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)));
        found.into_iter().map(|(_, _, key)| key).collect()
    }

    // ------------------------------------------------------------------------------ the answers

    /// The number of the pause to wait for, when an answer was lost.
    fn pause_after<T>(&mut self, answer: &Option<Result<T, Lost>>) -> u64 {
        if let Some(Err(_)) = answer {
            self.pauses += 1;
            self.orders.push_back(Work::Rest(self.pauses, PAUSE));
        }
        self.pauses
    }

    /// The pause is over: what was lost can be asked for again.
    pub(crate) fn rested(&mut self, pause: u64) {
        self.tiles.rested(pause);
        self.known.layers.rested(pause);
        self.known.texts.rested(pause);
        self.known.pieces.rested(pause);
        self.known.above.rested(pause);
    }

    /// All that was lost.
    pub(super) fn ask_again(&mut self) {
        self.tiles.try_all_again();
        self.known.layers.try_again();
        self.known.texts.try_again();
        self.known.pieces.try_again();
        self.known.above.try_again();
        self.figures.try_again();
        self.plan_again();
    }

    pub(crate) fn tile_done(&mut self, key: Key, answer: Option<Result<Option<Bitmap>, Lost>>) {
        let page = PageKey(key.sheet.page);
        match answer {
            // It is not the page that is wrong.
            Some(Err(Lost::Refused)) if self.is_refused(page, key.set) => {
                self.tiles.done(key, None, 0);
                return;
            }
            Some(Ok(_)) => self.is_sound(page, key.set),
            _ => {}
        }
        let pause = self.pause_after(&answer);
        if self.tiles.done(key, answer, pause) {
            self.show_what_has_come();
            self.changed();
        }
        self.tidy_up_later();
    }

    pub(crate) fn layers_found(&mut self, page: u32, layers: Option<Result<PageLayers, Lost>>) {
        let pause = self.pause_after(&layers);
        self.known.layers.answer(page, layers, pause);
        let found = self.known.layers.get(page);
        if found.is_some_and(|layers| layers.multiply || layers.above) {
            self.plan_again();
        }
    }

    pub(crate) fn text_found(&mut self, page: u32, text: Option<Result<PageText, Lost>>) {
        let pause = self.pause_after(&text);
        let text = text.map(|text| text.map(Arc::new));
        self.known.texts.answer(page, text, pause);
        if self.known.texts.is_over(page) {
            self.follow_words(PageKey(page));
        }
        // A highlight already started may follow the words now.
        if let Some(pointer) = self.pointer {
            self.moved(pointer);
        }
    }

    pub(crate) fn pieces_found(&mut self, page: u32, pieces: Option<Result<Pieces, Lost>>) {
        let pause = self.pause_after(&pieces);
        // The engine reads what anybody may have written.
        let pieces = pieces.map(|answer| {
            let sound = |pieces: &Pieces| {
                let is_of_page = |piece: &pdfapp_page::Piece| piece.id.page.0 == page;
                pieces.validate().is_ok() && pieces.pieces.iter().all(is_of_page)
            };
            let pieces = answer.and_then(|found| {
                if sound(&found) {
                    Ok(found)
                } else {
                    Err(Lost::Page)
                }
            });
            pieces.map(Arc::new)
        });
        self.known.pieces.answer(page, pieces, pause);
        self.forget_unfit_edits();
        self.plan_again();
        let early = self
            .waiting_for_pieces
            .take_if(|click| click.page.0 == page);
        if let Some(click) = early
            && self.moment() == click.since
            && !self.state.has_selection()
        {
            self.take_piece(click);
        }
    }

    pub(crate) fn above_found(&mut self, boxes: Option<Result<Vec<PageBoxes>, Lost>>) {
        let by_page = |boxes: Vec<PageBoxes>| {
            let boxes = boxes.into_iter().map(|page| (page.page, page.boxes));
            boxes.collect::<HashMap<u32, Vec<Rect>>>()
        };
        let pause = self.pause_after(&boxes);
        let boxes = boxes.map(|boxes| boxes.map(by_page));
        self.known.above.answer(0, boxes, pause);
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
        self.tiles.try_again(page.0);
        self.known.layers.forget(page.0);
        self.told_undrawn.remove(&page.0);
        self.plan_again();
        self.changed();
    }

    /// Nobody sees the pages any more. They are drawn again when somebody does.
    pub(crate) fn let_go_of_pictures(&mut self) {
        if self.tiles.bytes() > 0 {
            self.tiles.let_go();
            self.changed();
        }
        self.plan_again();
    }

    fn tidy_up_later(&mut self) {
        if self.tiles.bytes() > AT_REST && self.tidies.is_none() {
            self.tidies = Some(self.moves);
            self.orders.push_back(Work::Tidy(REST));
        }
    }

    /// The pages passed over a while ago are not worth their memory when the person has stopped
    /// somewhere. While they move, going back is as quick as it can be.
    pub(crate) fn tidy_up(&mut self) {
        if self.tidies.take() == Some(self.moves) {
            self.tiles.shrink_to(AT_REST);
        } else {
            self.tidy_up_later();
        }
    }

    /// What the pictures kept take, in bytes.
    pub fn memory(&self) -> usize {
        let images = self.images.iter();
        self.tiles.bytes() + images.map(|one| one.shown.bitmap.rgba.len()).sum::<usize>()
    }
}
