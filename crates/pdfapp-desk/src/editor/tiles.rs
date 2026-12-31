//! The pictures of the pages: which tiles to ask for next, which to keep, and what to show while
//! the sharp ones are on their way.
//!
//! A page at a size in pixels is a grid of squares, for each of its layers. The worker keeps little,
//! so what was drawn is kept here, up to a limit.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pdfapp_core::{Area, Bitmap, Layer, Query};
use pdfapp_page::Rect;

use super::sets::{Alike, SetId};
use super::work::{Failures, Lost, is_long};

/// The side of a tile, in pixels.
pub(crate) const SIDE: u32 = 512;

/// A page smaller than this is asked for only as it is. A larger one also in a small size, which is
/// there at once and is shown larger until the rest comes.
pub(crate) const SMALL: u32 = 768;

/// How many are asked for at once: as many as the workers that look at pages.
const AT_ONCE: usize = 2;

/// A 5K window at any position takes some 90 MB for each layer that is not plain.
const LIMIT: usize = 256 << 20;

/// What a tile weighs besides its pixels.
const ENTRY: usize = 512;

/// Pixels that never change. An app can keep its own form of them, such as a texture, by `id`.
#[derive(Debug)]
pub struct Picture {
    /// No other picture of this program has it.
    pub id: u64,
    pub bitmap: Bitmap,
}

impl Picture {
    pub(crate) fn new(bitmap: Bitmap) -> Arc<Picture> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Arc::new(Picture { id, bitmap })
    }
}

/// A part of a picture to stretch over a rectangle of the window.
#[derive(Clone, Debug)]
pub struct Tile {
    pub picture: Arc<Picture>,
    /// In pixels of the picture.
    pub from: Rect,
    /// In the window.
    pub to: Rect,
}

impl PartialEq for Tile {
    fn eq(&self, other: &Tile) -> bool {
        (self.picture.id, self.from, self.to) == (other.picture.id, other.from, other.to)
    }
}

/// A page at a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Sheet {
    pub page: u32,
    /// Of the whole page, in pixels.
    pub size: (u32, u32),
    /// Pixels in a point, as bits: it has to be a key.
    scale: u64,
}

impl Sheet {
    pub fn new(page: u32, size: (u32, u32), scale: f64) -> Sheet {
        Sheet {
            page,
            size,
            scale: scale.to_bits(),
        }
    }

    /// The tiles that touch a rectangle of the page, in its pixels.
    pub fn cells(&self, part: Rect) -> impl Iterator<Item = (u32, u32)> + use<> {
        let side = f64::from(SIDE);
        let count = |length: u32| length.div_ceil(SIDE);
        let range = |from: f64, to: f64, length: u32| {
            let first = (from / side).floor().max(0.0) as u32;
            let last = (to / side).ceil().max(0.0) as u32;
            first..last.min(count(length))
        };
        let columns = range(part.left, part.right, self.size.0);
        range(part.top, part.bottom, self.size.1)
            .flat_map(move |row| columns.clone().map(move |column| (column, row)))
    }

    /// Whether a tile has something of these parts of the page, which are in points.
    pub fn touches(&self, cell: (u32, u32), parts: &[Rect]) -> bool {
        let (square, scale) = (self.cell(cell), f64::from_bits(self.scale));
        parts.iter().any(|part| {
            part.left * scale < square.right
                && square.left < part.right * scale
                && part.top * scale < square.bottom
                && square.top < part.bottom * scale
        })
    }

    /// Where a tile is on the page, in its pixels.
    pub fn cell(&self, (column, row): (u32, u32)) -> Rect {
        let (left, top) = (column * SIDE, row * SIDE);
        Rect::new(
            left.into(),
            top.into(),
            (left + SIDE).min(self.size.0).into(),
            (top + SIDE).min(self.size.1).into(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub sheet: Sheet,
    pub layer: Layer,
    /// The changes with which the page is drawn. What is over the page has none.
    pub set: SetId,
    pub cell: (u32, u32),
}

impl Key {
    pub fn area(&self) -> Area {
        let place = self.sheet.cell(self.cell);
        Area {
            page: self.sheet.page,
            scale: f64::from_bits(self.sheet.scale),
            x: place.left as u32,
            y: place.top as u32,
            width: place.size().width as u32,
            height: place.size().height as u32,
            layer: self.layer,
        }
    }

    fn expected_cost(&self) -> usize {
        let size = self.sheet.cell(self.cell).size();
        (size.width * size.height) as usize * 4 + ENTRY
    }
}

/// A page with some changes, in one of its layers.
type Drawn = (u32, Layer, SetId);

/// Those of a page in a size, by column and row.
type Cells = HashMap<(u32, u32), Ready>;

struct Ready {
    /// Nothing when there is nothing to see in it.
    parts: Vec<Part>,
    /// Taken from another set of changes, where it is the same, or from another size. It is seen until its
    /// own comes, whatever happens meanwhile to those it was taken from.
    is_lent: bool,
    /// Not out of another size.
    is_sharp: bool,
    used: Cell<u64>,
}

/// A part of a picture, and what it shows, in pixels of the sheet.
#[derive(Clone)]
struct Part {
    picture: Arc<Picture>,
    from: Rect,
    shows: Rect,
}

impl Part {
    /// Only what is in a part of the page. `None` when it shows nothing of it.
    fn cut_to(&self, wanted: Rect) -> Option<Part> {
        let shows = Rect::new(
            self.shows.left.max(wanted.left),
            self.shows.top.max(wanted.top),
            self.shows.right.min(wanted.right),
            self.shows.bottom.min(wanted.bottom),
        );
        if shows.left >= shows.right || shows.top >= shows.bottom {
            return None;
        }
        let whole = whole(&self.picture);
        // A plain one has only one pixel.
        let is_plain = (whole.right, whole.bottom) == (1.0, 1.0);
        let from = if is_plain || shows == self.shows {
            self.from
        } else {
            let (size, there) = (self.from.size(), self.shows.size());
            let x = |at: f64| self.from.left + (at - self.shows.left) / there.width * size.width;
            let y = |at: f64| self.from.top + (at - self.shows.top) / there.height * size.height;
            Rect::new(x(shows.left), y(shows.top), x(shows.right), y(shows.bottom))
        };
        let picture = self.picture.clone();
        Some(Part {
            picture,
            from,
            shows,
        })
    }

    /// The same in the pixels of another size.
    fn scaled(self, x: f64, y: f64) -> Part {
        let Rect {
            left,
            top,
            right,
            bottom,
        } = self.shows;
        Part {
            shows: Rect::new(left * x, top * y, right * x, bottom * y),
            ..self
        }
    }
}

impl Ready {
    fn cost(&self) -> usize {
        let own = self.parts.iter().filter(|_| !self.is_lent);
        let pixels = own.map(|part| part.picture.bitmap.rgba.len());
        pixels.sum::<usize>() + ENTRY
    }
}

/// Whose place it is, the first before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    InSight,
    /// It takes long, and there is something in sight that does not.
    InSightLate,
    /// Just out of the window.
    Near,
    NearLate,
}

pub(crate) struct Tiles {
    /// The most urgent first.
    wanted: Vec<Key>,
    /// The pages in the window.
    in_sight: Range<u32>,
    /// With which changes the pages in the window are seen, and in which size.
    seen: Vec<(Sheet, SetId)>,
    drawing: HashMap<Key, Query>,
    /// For each size drawn.
    ready: HashMap<Drawn, HashMap<Sheet, Cells>>,
    bytes: usize,
    limit: usize,
    /// Grows at every use.
    clock: Cell<u64>,
    /// By page: how many times it could not be drawn, one after the other.
    failures: HashMap<u32, Failures>,
}

impl Default for Tiles {
    fn default() -> Tiles {
        Tiles::with_limit(LIMIT)
    }
}

impl Tiles {
    pub fn with_limit(limit: usize) -> Tiles {
        Tiles {
            wanted: Vec::new(),
            in_sight: 0..u32::MAX,
            seen: Vec::new(),
            drawing: HashMap::new(),
            ready: HashMap::new(),
            bytes: 0,
            limit,
            clock: Cell::new(0),
            failures: HashMap::new(),
        }
    }

    /// Says which pages are in the window: they come before what is only near it.
    pub fn look_at(&mut self, pages: Range<u32>) {
        self.in_sight = pages;
    }

    /// Says what is seen now: it goes last of all when memory is short.
    pub fn are_seen(&mut self, seen: Vec<(Sheet, SetId)>) {
        self.seen = seen;
    }

    fn is_seen(&self, key: &Key) -> bool {
        self.seen.contains(&(key.sheet, key.set))
    }

    /// What is seen and no longer wanted takes this much, and is kept until the page is seen otherwise.
    /// Nothing when it would leave too little room for what is wanted.
    fn kept(&self) -> usize {
        if self.seen.is_empty() {
            return 0;
        }
        let wanted: HashSet<&Key> = self.wanted.iter().collect();
        let mut taken = 0;
        for (sheet, set) in &self.seen {
            for layer in [Layer::Page, Layer::Above] {
                let sheets = self.ready.get(&(sheet.page, layer, *set));
                for (cell, ready) in sheets
                    .and_then(|sheets| sheets.get(sheet))
                    .into_iter()
                    .flatten()
                {
                    let key = Key {
                        sheet: *sheet,
                        layer,
                        set: *set,
                        cell: *cell,
                    };
                    if !wanted.contains(&key) {
                        taken += ready.cost();
                    }
                }
            }
        }
        if taken <= self.limit / 2 { taken } else { 0 }
    }

    /// Says what is needed now, the most urgent first. What is on its way and no longer in the list
    /// is given up.
    pub fn want(&mut self, wanted: Vec<Key>) {
        if !self.drawing.is_empty() {
            let still: HashSet<&Key> = wanted.iter().collect();
            for (key, query) in &self.drawing {
                if !still.contains(key) {
                    query.cancel();
                }
            }
        }
        self.wanted = wanted;
    }

    /// The next one to ask for, if there is room for one more.
    pub fn next(&mut self) -> Option<(Key, Query)> {
        let next = self.first()?;
        if self.drawing.len() >= AT_ONCE {
            self.make_place(self.turn(next.sheet.page));
            return None;
        }
        let query = Query::new();
        self.drawing.insert(next, query.clone());
        Some((next, query))
    }

    /// One of a page that takes long gives its place to what comes before it, and begins again when
    /// its turn comes. Until then it goes on: nothing is thrown away for nothing.
    fn make_place(&self, turn: Turn) {
        if self.drawing.values().any(Query::is_cancelled) {
            // There will be one.
            return;
        }
        let others = self.drawing.iter().filter(|(key, _)| {
            let page = key.sheet.page;
            self.is_late(page) && self.turn(page) > turn
        });
        // The one that loses less.
        let last = others.max_by_key(|(key, query)| {
            let worked = query.working_for().unwrap_or_default();
            (self.turn(key.sheet.page), Reverse(worked))
        });
        if let Some((_, query)) = last {
            query.cancel();
        }
    }

    /// The most urgent that can be asked for now: of the pages whose turn comes first, the first.
    ///
    /// One at a time for each page: the engine gives a page to one worker, so a second tile would
    /// only wait there, in the place of another page.
    fn first(&self) -> Option<Key> {
        // When all that is wanted does not fit, the first are drawn and the others wait: otherwise
        // they would push each other out for ever.
        let mut room = self.limit - self.kept();
        let mut first: Option<(Turn, Key)> = None;
        for key in &self.wanted {
            let page = key.sheet.page;
            if room == 0 {
                break;
            }
            if !self.is_time_for(page) {
                continue;
            }
            let ready = self.find(key).filter(|ready| !ready.is_lent);
            let ready = ready.map(Ready::cost);
            let cost = ready.unwrap_or_else(|| key.expected_cost());
            // Always one, however large.
            let fits = cost <= room || room == self.limit;
            room = if fits { room.saturating_sub(cost) } else { 0 };
            let turn = self.turn(page);
            if fits
                && ready.is_none()
                && !self.is_drawing(page)
                && first.is_none_or(|(before, _)| turn < before)
            {
                first = Some((turn, *key));
            }
        }
        first.map(|(_, key)| key)
    }

    fn turn(&self, page: u32) -> Turn {
        match (self.in_sight.contains(&page), self.is_late(page)) {
            (true, false) => Turn::InSight,
            (true, true) => Turn::InSightLate,
            (false, false) => Turn::Near,
            (false, true) => Turn::NearLate,
        }
    }

    /// Marks the pages whose drawing is taking long. To call now and then while something is being
    /// drawn.
    pub fn look_at_time(&mut self) {
        let long = self.drawing.iter().filter(|(_, query)| is_long(query));
        let pages: Vec<u32> = long.map(|(key, _)| key.sheet.page).collect();
        for page in pages {
            self.failures.entry(page).or_default().is_late = true;
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.drawing.is_empty()
    }

    /// What is asked about this page waits behind a drawing that takes long.
    pub fn holds_back(&self, page: u32) -> bool {
        self.is_drawing(page) && self.is_late(page)
    }

    fn is_drawing(&self, page: u32) -> bool {
        self.drawing.keys().any(|key| key.sheet.page == page)
    }

    /// Not for a page given up, nor for one of which something has just failed.
    fn is_time_for(&self, page: u32) -> bool {
        let failures = self.failures.get(&page);
        failures.is_none_or(|failures| !failures.are_too_many() && !failures.is_resting())
    }

    fn is_late(&self, page: u32) -> bool {
        self.failures
            .get(&page)
            .is_some_and(|failures| failures.is_late)
    }

    /// A question about this page would wait for a worker that may not answer soon.
    pub fn is_stuck(&self, page: u32) -> bool {
        self.holds_back(page) || (self.is_drawing(page) && !self.has_some(page))
    }

    /// Nobody is drawing this page, and nothing is wrong with it so far.
    pub fn is_free(&self, page: u32) -> bool {
        !self.is_drawing(page) && !self.failures.contains_key(&page)
    }

    /// The pause with this number is over.
    pub fn rested(&mut self, pause: u64) {
        for failures in self.failures.values_mut() {
            failures.rested(pause);
        }
    }

    fn find(&self, key: &Key) -> Option<&Ready> {
        self.ready
            .get(&(key.sheet.page, key.layer, key.set))?
            .get(&key.sheet)?
            .get(&key.cell)
    }

    /// The answer for a tile: `None` when it was given up. One that failed waits for the end of
    /// this pause. It says whether there is something new to show.
    pub fn done(
        &mut self,
        key: Key,
        answer: Option<Result<Option<Bitmap>, Lost>>,
        pause: u64,
    ) -> bool {
        let query = self.drawing.remove(&key);
        let page = key.sheet.page;
        let bitmap = match answer {
            None => return false,
            Some(Err(lost)) => {
                self.failures.entry(page).or_default().add(lost, pause);
                return self.has_failed(page);
            }
            Some(Ok(bitmap)) => bitmap,
        };
        // One that takes long stays so until something of it does not: the computer may have been
        // busy with something else.
        let is_late = query.is_some_and(|query| is_long(&query));
        self.failures.remove(&page);
        if is_late {
            self.failures.entry(page).or_default().is_late = true;
        }
        let part = bitmap.map(|bitmap| {
            let picture = self.picture_of(&key, bitmap);
            Part {
                from: whole(&picture),
                shows: key.sheet.cell(key.cell),
                picture,
            }
        });
        let ready = Ready {
            parts: part.into_iter().collect(),
            is_lent: false,
            is_sharp: true,
            used: Cell::new(self.tick()),
        };
        self.bytes += ready.cost();
        let sheets = self.ready.entry((page, key.layer, key.set)).or_default();
        if let Some(old) = sheets.entry(key.sheet).or_default().insert(key.cell, ready) {
            self.bytes -= old.cost();
        }
        self.make_room();
        true
    }

    /// Most of a page is the same whatever is changed of it. A tile that comes out as it was with other
    /// changes is the same picture, and an app has nothing to paint again.
    fn picture_of(&self, key: &Key, bitmap: Bitmap) -> Arc<Picture> {
        let others = self
            .ready
            .iter()
            .filter(|((page, layer, _), _)| (*page, *layer) == (key.sheet.page, key.layer));
        let mut others = others.filter_map(|(_, sheets)| sheets.get(&key.sheet)?.get(&key.cell));
        let same = others.find_map(|ready| {
            let [part] = &ready.parts[..] else {
                return None;
            };
            let is_whole = part.from == whole(&part.picture);
            (is_whole && part.picture.bitmap == bitmap).then(|| part.picture.clone())
        });
        same.unwrap_or_else(|| Picture::new(bitmap))
    }

    fn tick(&self) -> u64 {
        self.clock.set(self.clock.get() + 1);
        self.clock.get()
    }

    /// The page cannot be drawn: there is only a plain sheet to show.
    pub fn has_failed(&self, page: u32) -> bool {
        let failures = self.failures.get(&page);
        failures.is_some_and(Failures::are_too_many)
    }

    pub fn try_again(&mut self, page: u32) {
        self.failures.remove(&page);
    }

    pub fn try_all_again(&mut self) {
        self.failures.clear();
    }

    /// Another version of the document. The answers still to come are about the one before, and are
    /// nobody's: nothing waits for them.
    pub fn clear(&mut self) {
        self.want(Vec::new());
        self.drawing.clear();
        self.ready.clear();
        self.failures.clear();
        self.bytes = 0;
    }

    /// Lets go of all of them: nobody sees them any more.
    pub fn let_go(&mut self) {
        self.want(Vec::new());
        self.ready.clear();
        self.bytes = 0;
    }

    /// Lets go of what is not wanted, the least used first, until the rest takes no more than this.
    pub fn shrink_to(&mut self, limit: usize) {
        let wanted: HashSet<Key> = self.wanted.iter().copied().collect();
        let mut others = self.all();
        others.retain(|(key, _)| !wanted.contains(key) && !self.is_seen(key));
        others.sort_by_key(|(_, used)| *used);
        for (key, _) in others {
            if self.bytes <= limit {
                break;
            }
            self.forget(key);
        }
    }

    /// Each with when it was used last.
    fn all(&self) -> Vec<(Key, u64)> {
        let mut all = Vec::new();
        for (&(_, layer, set), sheets) in &self.ready {
            for (&sheet, cells) in sheets {
                for (&cell, ready) in cells {
                    let key = Key {
                        sheet,
                        layer,
                        set,
                        cell,
                    };
                    all.push((key, ready.used.get()));
                }
            }
        }
        all
    }

    /// Lets go of the least used, those wanted now last of all, and of these the least urgent
    /// first.
    fn make_room(&mut self) {
        if self.bytes <= self.limit {
            return;
        }
        let places: HashMap<Key, u64> = self.wanted.iter().copied().zip(0..).collect();
        let keeps = self.kept() > 0;
        let mut all = self.all();
        all.sort_by_key(|(key, used)| match places.get(key) {
            Some(place) => (1, u64::MAX - place),
            None if keeps && self.is_seen(key) => (2, *used),
            None => (0, *used),
        });
        // Always one, however large.
        all.pop();
        for (key, _) in all {
            if self.bytes <= self.limit {
                break;
            }
            self.forget(key);
        }
    }

    fn forget(&mut self, key: Key) {
        let layer = (key.sheet.page, key.layer, key.set);
        let Some(sheets) = self.ready.get_mut(&layer) else {
            return;
        };
        if let Some(cells) = sheets.get_mut(&key.sheet) {
            if let Some(old) = cells.remove(&key.cell) {
                self.bytes -= old.cost();
            }
            if cells.is_empty() {
                sheets.remove(&key.sheet);
            }
        }
        if sheets.is_empty() {
            self.ready.remove(&layer);
        }
    }

    /// Something of the content of a page is there, in some size and with some changes.
    pub fn has_some(&self, page: u32) -> bool {
        let mut drawn = self.ready.keys();
        drawn.any(|&(other, layer, _)| (other, layer) == (page, Layer::Page))
    }

    /// Whether a part of the page, in pixels of `sheet`, can be seen with a set of changes: each square as
    /// sharp as it is with the set `before`, or as it can be.
    pub fn can_show(
        &self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        part: Rect,
        before: SetId,
    ) -> bool {
        sheet.cells(part).all(|cell| {
            self.has_sharp((sheet, layer, set), alike, cell)
                || (!self.has_sharp((sheet, layer, before), &[], cell)
                    && self.parts((sheet, layer, set), alike, cell).is_some())
        })
    }

    /// Whether a square is there in this size, its own or that of another set where they are the same.
    pub fn has_sharp(
        &self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        cell: (u32, u32),
    ) -> bool {
        sets_for(sheet, set, alike, cell).any(|set| {
            let key = Key {
                sheet,
                layer,
                set,
                cell,
            };
            self.find(&key).is_some_and(|ready| ready.is_sharp)
        })
    }

    /// Whether every square of a part of the page is there, its own or lent.
    pub fn has_all(&self, (sheet, layer, set): (Sheet, Layer, SetId), part: Rect) -> bool {
        sheet.cells(part).all(|cell| {
            let key = Key {
                sheet,
                layer,
                set,
                cell,
            };
            self.find(&key).is_some()
        })
    }

    /// From now on this part of the page is seen with this set of changes. What it does not have yet is lent
    /// to it now by the sets where it is the same: later they may be gone, or too many to look at.
    pub fn lend(
        &mut self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        part: Rect,
    ) {
        for cell in sheet.cells(part) {
            let key = Key {
                sheet,
                layer,
                set,
                cell,
            };
            let is_sharp = self.has_sharp((sheet, layer, set), alike, cell);
            let there = self.find(&key);
            if there.is_some_and(|ready| ready.is_sharp || !is_sharp) {
                continue;
            }
            let Some(parts) = self.parts((sheet, layer, set), alike, cell) else {
                continue;
            };
            let ready = Ready {
                parts,
                is_lent: true,
                is_sharp,
                used: Cell::new(self.tick()),
            };
            self.bytes += ready.cost();
            let sheets = self.ready.entry((sheet.page, layer, set)).or_default();
            let old = sheets.entry(sheet).or_default().insert(cell, ready);
            self.bytes -= old.map_or(0, |old| old.cost());
        }
    }

    /// What there is to show in a square with a set of changes: its own, that of another set where they are
    /// the same, or parts of another size.
    fn parts(
        &self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        cell: (u32, u32),
    ) -> Option<Vec<Part>> {
        let used = self.tick();
        let of_set = |set| self.ready.get(&(sheet.page, layer, set));
        let sets = || sets_for(sheet, set, alike, cell);
        let there = || sets().filter_map(|set| of_set(set)?.get(&sheet)?.get(&cell));
        let sharp = there().find(|ready| ready.is_sharp);
        let exact = sharp.or_else(|| there().next());
        if let Some(ready) = exact {
            ready.used.set(used);
            return Some(ready.parts.clone());
        }
        let square = sheet.cell(cell);
        let mut sheets = sets().filter_map(of_set);
        sheets.find_map(|sheets| stretched(sheets, sheet, square, used))
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// What there is to show of a layer in a part of the page, which is in pixels of `sheet`:
    /// `place` is where the whole page is in the window. Each square has its own picture or, while
    /// it is not there, that of another set of changes where they are the same, or a part of the same
    /// page in another size. No two of them are one over the other, so that what is transparent is
    /// drawn once.
    pub fn show(
        &self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        part: Rect,
        place: Rect,
    ) -> Vec<Tile> {
        let (wide, high) = (place.size().width, place.size().height);
        let in_window = |shows: Rect| {
            let x = |at: f64| place.left + at / f64::from(sheet.size.0) * wide;
            let y = |at: f64| place.top + at / f64::from(sheet.size.1) * high;
            Rect::new(x(shows.left), y(shows.top), x(shows.right), y(shows.bottom))
        };
        // A part that has just come into the window may not have been drawn with these changes yet. As it was
        // is better than nothing.
        let as_it_was = |one: &Alike| Alike {
            set: one.set,
            different: Vec::new(),
        };
        let old: Vec<Alike> = alike.iter().map(as_it_was).collect();
        let drawn = (sheet, layer, set);
        let cells = sheet.cells(part);
        let parts = cells.filter_map(|cell| {
            let now = self.parts(drawn, alike, cell);
            now.or_else(|| self.parts(drawn, &old, cell))
        });
        let tiles = parts.flatten().map(|part| Tile {
            to: in_window(part.shows),
            picture: part.picture,
            from: part.from,
        });
        tiles.collect()
    }
}

/// The sets of changes from which a square can be taken, its own first.
fn sets_for(
    sheet: Sheet,
    set: SetId,
    alike: &[Alike],
    cell: (u32, u32),
) -> impl Iterator<Item = SetId> + '_ {
    let same = alike
        .iter()
        .filter(move |one| !sheet.touches(cell, &one.different));
    std::iter::once(set).chain(same.map(|one| one.set))
}

/// A square out of the tiles of another size, from the nearest in size, and of two the sharper.
fn stretched(
    sheets: &HashMap<Sheet, Cells>,
    sheet: Sheet,
    square: Rect,
    used: u64,
) -> Option<Vec<Part>> {
    let mut others: Vec<(&Sheet, &Cells)> = sheets
        .iter()
        .filter(|(other, _)| **other != sheet)
        .collect();
    let ratio = |other: &Sheet| f64::from(other.size.0) / f64::from(sheet.size.0);
    others.sort_by(|(one, _), (two, _)| {
        let far = |sheet: &Sheet| (ratio(sheet).ln().abs(), -ratio(sheet));
        let ((one, sharp), (two, other)) = (far(one), far(two));
        one.total_cmp(&two).then(sharp.total_cmp(&other))
    });
    others.into_iter().find_map(|(other, cells)| {
        let (x, y) = (
            f64::from(other.size.0) / f64::from(sheet.size.0),
            f64::from(other.size.1) / f64::from(sheet.size.1),
        );
        let wanted = Rect::new(
            square.left * x,
            square.top * y,
            square.right * x,
            square.bottom * y,
        );
        let there: Option<Vec<&Ready>> = other.cells(wanted).map(|cell| cells.get(&cell)).collect();
        let there = there?;
        there.iter().for_each(|ready| ready.used.set(used));
        let parts = there.iter().flat_map(|ready| &ready.parts);
        let parts = parts.filter_map(|part| part.cut_to(wanted));
        Some(parts.map(|part| part.scaled(1.0 / x, 1.0 / y)).collect())
    })
}

fn whole(picture: &Picture) -> Rect {
    let Bitmap { width, height, .. } = &picture.bitmap;
    Rect::new(0.0, 0.0, f64::from(*width), f64::from(*height))
}

/// A picture as small as it can be: nothing when there is nothing to see in this layer, one pixel
/// when it is plain, as most of a page is.
pub(crate) fn simplified(bitmap: Bitmap, layer: Layer) -> Option<Bitmap> {
    let pixels = bitmap.rgba.as_chunks::<4>().0;
    let first = pixels.first().copied()?;
    if pixels.iter().any(|pixel| *pixel != first) {
        return Some(bitmap);
    }
    let is_nothing = match layer {
        Layer::Page => false,
        Layer::Multiply => first == [255; 4],
        Layer::Above => first[3] == 0,
    };
    (!is_nothing).then(|| Bitmap {
        width: 1,
        height: 1,
        rgba: first.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use pdfapp_page::{Change, PieceId, To, Was};

    use super::super::sets::{Edited, Edits, Sets};
    use super::*;

    const FULL: usize = (SIDE * SIDE * 4) as usize + ENTRY;

    /// Only a piece that was there is gone.
    fn one_gone(place: Rect) -> Edits {
        let id = PieceId::default();
        let edited = Edited {
            change: Change {
                piece: id,
                was: Was::Line(String::new()),
                to: To::Gone,
            },
            was: place,
            now: None,
            width: None,
        };
        Edits::new([(id, Arc::new(edited))].into())
    }

    fn sheet(page: u32, side: u32) -> Sheet {
        Sheet::new(page, (side, side), f64::from(side) / 100.0)
    }

    fn all_of(sheet: Sheet) -> Vec<Key> {
        let whole = Rect::new(0.0, 0.0, sheet.size.0.into(), sheet.size.1.into());
        let key = |cell| Key {
            sheet,
            layer: Layer::Page,
            set: SetId::ORIGINAL,
            cell,
        };
        sheet.cells(whole).map(key).collect()
    }

    fn show(tiles: &Tiles, sheet: Sheet, layer: Layer) -> Vec<Tile> {
        tiles.show((sheet, layer, SetId::ORIGINAL), &[], WHOLE, PLACE)
    }

    fn picture(key: &Key) -> Bitmap {
        let area = key.area();
        Bitmap {
            width: area.width,
            height: area.height,
            rgba: vec![7; (area.width * area.height * 4) as usize],
        }
    }

    /// Draws until there is nothing more to ask for.
    fn draw_all(tiles: &mut Tiles) -> Vec<Key> {
        let mut drawn = Vec::new();
        while let Some((key, _)) = tiles.next() {
            assert!(drawn.len() < 1000, "it never ends");
            drawn.push(key);
            tiles.done(key, Some(Ok(Some(picture(&key)))), 0);
        }
        drawn
    }

    fn covered(tiles: &[Tile]) -> f64 {
        let area = |tile: &Tile| tile.to.size().width * tile.to.size().height;
        tiles.iter().map(area).sum()
    }

    const PLACE: Rect = Rect::new(10.0, 20.0, 1010.0, 1020.0);
    const WHOLE: Rect = Rect::new(0.0, 0.0, 1e9, 1e9);

    #[test]
    fn the_squares_of_a_page() {
        let one = sheet(0, 1200);
        assert_eq!(all_of(one).len(), 9);
        let last = Key {
            set: SetId::ORIGINAL,
            sheet: one,
            layer: Layer::Above,
            cell: (2, 1),
        };
        let area = last.area();
        assert_eq!((area.x, area.y), (1024, 512));
        assert_eq!((area.width, area.height), (176, 512));
        let some: Vec<_> = one.cells(Rect::new(-50.0, 511.0, 512.0, 513.0)).collect();
        assert_eq!(some, [(0, 0), (0, 1)]);
        assert_eq!(one.cells(Rect::new(1e6, 0.0, 2e6, 9.0)).count(), 0);
    }

    #[test]
    fn a_few_at_a_time_and_those_no_longer_wanted_are_given_up() {
        let mut tiles = Tiles::default();
        let keys = [0, 1, 2].map(|page| all_of(sheet(page, 1200)));
        tiles.want(keys.concat());
        let started: Vec<(Key, Query)> = std::iter::from_fn(|| tiles.next()).collect();
        // Of two pages: a page has one worker, and a second tile would only wait for it.
        let first: Vec<Key> = started.iter().map(|(key, _)| *key).collect();
        assert_eq!(first, [keys[0][0], keys[1][0]]);
        assert_eq!(first.len(), AT_ONCE);
        tiles.want(vec![keys[1][0], keys[1][5], keys[2][5]]);
        assert!(started[0].1.is_cancelled() && !started[1].1.is_cancelled());
        assert!(!tiles.done(started[0].0, None, 0), "nothing new");
        assert_eq!(tiles.next().unwrap().0, keys[2][5]);
    }

    #[test]
    fn until_the_sharp_ones_come_another_size_is_stretched() {
        let mut tiles = Tiles::default();
        let (small, large) = (sheet(0, 600), sheet(0, 2400));
        assert!(show(&tiles, large, Layer::Page).is_empty());
        tiles.want(all_of(small));
        draw_all(&mut tiles);
        let shown = show(&tiles, large, Layer::Page);
        // All the page, and nothing twice.
        assert!((covered(&shown) - 1e6).abs() < 1.0, "{}", covered(&shown));

        // One of the sharp ones: only its square is of it.
        let first = all_of(large)[0];
        tiles.want(vec![first]);
        draw_all(&mut tiles);
        let shown = show(&tiles, large, Layer::Page);
        assert!((covered(&shown) - 1e6).abs() < 1.0);
        let sharp = shown
            .iter()
            .filter(|tile| tile.from.size().width == 512.0 && tile.to.size().width < 300.0);
        assert_eq!(sharp.count(), 1);
        let top_left = &shown[0].to;
        assert_eq!((top_left.left, top_left.top), (10.0, 20.0));
        // Of another page or layer there is nothing.
        assert!(show(&tiles, sheet(1, 600), Layer::Page).is_empty());
        assert!(show(&tiles, large, Layer::Above).is_empty());
    }

    #[test]
    fn a_square_is_taken_from_another_set_only_where_they_are_the_same() {
        let mut sets = Sets::default();
        sets.wish(0, &one_gone(Rect::new(0.0, 0.0, 10.0, 10.0)));
        let (before, now) = (SetId::ORIGINAL, sets.wished(0));
        let alike = sets.alike(0, now);
        let sheet = sheet(0, 1024);
        let mut tiles = Tiles::default();
        tiles.want(all_of(sheet));
        draw_all(&mut tiles);
        let seen = |tiles: &Tiles, set| tiles.show((sheet, Layer::Page, set), &alike, WHOLE, PLACE);
        // The one that is different is shown as it was, and does not count.
        assert_eq!(seen(&tiles, now).len(), 4);
        assert!(!tiles.has_sharp((sheet, Layer::Page, now), &alike, (0, 0)));
        let whole = Rect::new(0.0, 0.0, 1024.0, 1024.0);
        assert!(!tiles.can_show((sheet, Layer::Page, now), &alike, whole, before));
        let part = Rect::new(600.0, 0.0, 1024.0, 1024.0);
        assert!(tiles.can_show((sheet, Layer::Page, now), &alike, part, before));

        let mut missing = all_of(sheet)[0];
        missing.set = now;
        tiles.want(vec![missing]);
        assert_eq!(draw_all(&mut tiles), [missing]);
        assert!(tiles.can_show((sheet, Layer::Page, now), &alike, whole, before));
        let shown = seen(&tiles, now);
        assert_eq!(shown.len(), 4);

        // The others come too, and those that are as they were are not painted again.
        let mut rest = all_of(sheet);
        rest.iter_mut().for_each(|key| key.set = now);
        tiles.want(rest);
        assert_eq!(draw_all(&mut tiles).len(), 3);
        assert_eq!(seen(&tiles, now), shown);
    }

    /// What was decided with a square is painted with it, whatever happens to where it came from.
    #[test]
    fn a_square_that_is_lent_stays_when_its_set_goes() {
        let mut sets = Sets::default();
        sets.wish(0, &one_gone(Rect::new(0.0, 0.0, 10.0, 10.0)));
        let now = sets.wished(0);
        let alike = sets.alike(0, now);
        let sheet = sheet(0, 1024);
        let of = |set| (sheet, Layer::Page, set);
        let mut tiles = Tiles::default();
        tiles.want(all_of(sheet));
        draw_all(&mut tiles);
        tiles.lend(of(now), &alike, WHOLE);
        for key in all_of(sheet) {
            tiles.forget(key);
        }
        let whole = Rect::new(0.0, 0.0, 1024.0, 1024.0);
        assert_eq!(tiles.show(of(now), &[], whole, PLACE).len(), 3);
        assert!(!tiles.has_all(of(now), whole));
        // They are still to be drawn, and are then its own.
        let mut wanted = all_of(sheet);
        wanted.iter_mut().for_each(|key| key.set = now);
        tiles.want(wanted);
        assert_eq!(draw_all(&mut tiles).len(), 4);
        assert!(tiles.has_all(of(now), whole));

        // Also those lent by another size, and then seen in a third.
        let mut tiles = Tiles::default();
        let small = Sheet::new(0, (512, 512), 5.12);
        tiles.want(all_of(small));
        draw_all(&mut tiles);
        tiles.lend(of(now), &alike, WHOLE);
        tiles.forget(all_of(small)[0]);
        let shown = tiles.show(of(now), &[], whole, PLACE);
        assert_eq!(shown.len(), 3);
        assert!(shown.iter().all(|tile| tile.from.size().width == 256.0));
        // They do not count as if they were sharp.
        let cells = [(0, 0), (1, 1)];
        assert!(
            cells
                .iter()
                .all(|cell| !tiles.has_sharp(of(now), &[], *cell))
        );
        let larger = Sheet::new(0, (2048, 2048), 20.48);
        let corner = Rect::new(1536.0, 1536.0, 2048.0, 2048.0);
        let shown = tiles.show((larger, Layer::Page, now), &[], corner, PLACE);
        assert_eq!(shown[0].from, Rect::new(384.0, 384.0, 512.0, 512.0));
    }

    #[test]
    fn a_sharp_page_does_not_become_blurred_to_change() {
        let mut sets = Sets::default();
        sets.wish(0, &one_gone(Rect::new(0.0, 0.0, 10.0, 10.0)));
        let now = sets.wished(0);
        let alike = sets.alike(0, now);
        let (sharp, small) = (sheet(0, 1024), Sheet::new(0, (512, 512), 5.12));
        let mut tiles = Tiles::default();
        let mut wanted = all_of(small);
        wanted.iter_mut().for_each(|key| key.set = now);
        tiles.want([all_of(sharp), wanted].concat());
        draw_all(&mut tiles);
        let whole = Rect::new(0.0, 0.0, 1024.0, 1024.0);
        let can = |before| tiles.can_show((sharp, Layer::Page, now), &alike, whole, before);
        assert!(!can(SetId::ORIGINAL));
        // When it was blurred before too, it is as good.
        assert!(can(now));
    }

    #[test]
    fn what_is_seen_goes_last_when_memory_is_short() {
        let mut tiles = Tiles::with_limit(5 * FULL);
        let seen = sheet(0, 512);
        tiles.want(all_of(seen));
        draw_all(&mut tiles);
        tiles.are_seen(vec![(seen, SetId::ORIGINAL)]);
        for page in 1..4 {
            // As many as there is room for, and then it ends.
            tiles.want(all_of(sheet(page, 1536)));
            assert_eq!(draw_all(&mut tiles).len(), 4);
        }
        assert_eq!(show(&tiles, seen, Layer::Page).len(), 1);

        // It never takes more than half of the room.
        let large = sheet(5, 1024);
        tiles.want(all_of(large));
        draw_all(&mut tiles);
        tiles.are_seen(vec![(large, SetId::ORIGINAL)]);
        tiles.want(all_of(sheet(6, 1536)));
        assert_eq!(draw_all(&mut tiles).len(), 3);
    }

    #[test]
    fn memory_has_a_limit_and_what_is_wanted_goes_last() {
        let mut tiles = Tiles::with_limit(5 * FULL);
        for page in 0..4 {
            tiles.want(all_of(sheet(page, 1024)));
            draw_all(&mut tiles);
            assert!(tiles.bytes() <= 5 * FULL);
        }
        let seen = |tiles: &Tiles, page| {
            let shown = show(tiles, sheet(page, 1024), Layer::Page);
            shown.len()
        };
        assert_eq!([0, 1, 2, 3].map(|page| seen(&tiles, page)), [0, 0, 1, 4]);
        // More than there is room for does not go round for ever.
        tiles.want(all_of(sheet(9, 4096)));
        assert_eq!(draw_all(&mut tiles).len(), 5);
        // Even one that is larger than everything.
        let mut tiles = Tiles::with_limit(10);
        tiles.want(all_of(sheet(0, 1024)));
        assert_eq!(draw_all(&mut tiles).len(), 1);
        assert_eq!(seen(&tiles, 0), 1);
    }

    #[test]
    fn what_is_wanted_stays_when_the_rest_goes() {
        let mut tiles = Tiles::default();
        for page in 0..4 {
            tiles.want(all_of(sheet(page, 1024)));
            draw_all(&mut tiles);
        }
        let has = |tiles: &Tiles| [0, 1, 2, 3].map(|page| tiles.has_some(page));
        // The one used longest ago first.
        tiles.shrink_to(12 * FULL);
        assert_eq!(has(&tiles), [false, true, true, true]);
        tiles.shrink_to(0);
        assert_eq!(has(&tiles), [false, false, false, true]);
        assert!(tiles.next().is_none(), "nothing to draw again");
        tiles.let_go();
        assert_eq!((has(&tiles), tiles.bytes()), ([false; 4], 0));
    }

    #[test]
    fn a_page_that_fails_is_not_tried_for_ever() {
        let mut tiles = Tiles::default();
        tiles.want(all_of(sheet(3, 1024)));
        // It may be a worker that died for another reason.
        let (key, _) = tiles.next().unwrap();
        assert!(!tiles.done(key, Some(Err(Lost::Worker)), 0));
        for pause in 1..4 {
            assert!(tiles.next().is_none(), "a pause");
            // That of another does not end it.
            tiles.rested(100);
            assert!(tiles.next().is_none());
            tiles.rested(pause - 1);
            // The page beside does not wait.
            tiles.want([all_of(sheet(3, 1024)), all_of(sheet(4, 1024))].concat());
            let (key, _) = tiles.next().unwrap();
            let (other, _) = tiles.next().unwrap();
            assert_eq!((key.sheet.page, other.sheet.page), (3, 4));
            tiles.done(other, None, 0);
            assert_eq!(tiles.done(key, Some(Err(Lost::Worker)), pause), pause == 3);
            tiles.want(all_of(sheet(3, 1024)));
        }
        tiles.rested(3);
        assert!(tiles.has_failed(3) && tiles.next().is_none());
        tiles.try_again(3);
        assert_eq!(draw_all(&mut tiles).len(), 4);
    }

    fn is_late(tiles: &mut Tiles, page: u32) {
        tiles.failures.entry(page).or_default().is_late = true;
    }

    fn page_of(next: Option<&(Key, Query)>) -> Option<u32> {
        next.map(|(key, _)| key.sheet.page)
    }

    #[test]
    fn a_page_that_takes_long_gives_its_place_only_to_what_comes_before() {
        let mut tiles = Tiles::default();
        let of = |page| all_of(sheet(page, 1024));
        tiles.look_at(0..3);
        tiles.want([of(0), of(1), of(3)].concat());
        let (slow, beside) = (tiles.next().unwrap(), tiles.next().unwrap());
        assert_eq!([slow.0, beside.0].map(|key| key.sheet.page), [0, 1]);
        is_late(&mut tiles, 0);
        // Nothing in sight waits: both go on, and what is near waits.
        assert!(tiles.next().is_none() && !slow.1.is_cancelled());
        is_late(&mut tiles, 1);
        assert!(tiles.next().is_none());
        assert!(
            !slow.1.is_cancelled() && !beside.1.is_cancelled(),
            "two slow ones"
        );
        // Another page comes in sight: one of the two is enough.
        tiles.want([of(0), of(1), of(2), of(3)].concat());
        assert!(tiles.next().is_none() && tiles.next().is_none());
        let given_up = [&slow, &beside]
            .into_iter()
            .filter(|one| one.1.is_cancelled());
        let given_up: Vec<Key> = given_up.map(|one| one.0).collect();
        assert_eq!(given_up.len(), 1);
        tiles.done(given_up[0], None, 0);
        // All of what is in sight, then what was given up, then what is near.
        let mut order = Vec::new();
        while order.len() < 9 {
            let (key, _) = tiles.next().unwrap();
            order.push(key.sheet.page);
            tiles.done(key, Some(Ok(Some(picture(&key)))), 0);
        }
        assert_eq!(order[..4], [2; 4]);
        assert_eq!(order[4..8], [given_up[0].sheet.page; 4]);
        assert_eq!(order[8], 3);
    }

    #[test]
    fn a_page_is_slow_until_something_of_it_is_not() {
        let mut tiles = Tiles::default();
        tiles.want(all_of(sheet(0, 1024)));
        let (key, query) = tiles.next().unwrap();
        // Waiting for a worker, or for the document to be open, is not the page.
        tiles.look_at_time();
        assert!(!tiles.is_late(0) && !tiles.holds_back(0));
        query.begin();
        tiles.look_at_time();
        assert!(!tiles.is_late(0), "it has just begun");
        is_late(&mut tiles, 0);
        assert!(tiles.holds_back(0));
        assert!(tiles.done(key, Some(Ok(Some(picture(&key)))), 0));
        assert!(!tiles.is_late(0));
        // The engine has a limit of its own, and at its end the page is given up.
        let (key, _) = tiles.next().unwrap();
        assert!(tiles.done(key, Some(Err(Lost::Time)), 1) && tiles.has_failed(0));
        assert_eq!(page_of(tiles.next().as_ref()), None);
    }

    /// The answers about the document of before never come here.
    #[test]
    fn another_document_does_not_wait_for_the_answers_about_the_one_before() {
        let mut tiles = Tiles::default();
        tiles.want(all_of(sheet(0, 1200)));
        let started: Vec<(Key, Query)> = std::iter::from_fn(|| tiles.next()).collect();
        tiles.clear();
        assert!(started.iter().all(|(_, query)| query.is_cancelled()));
        tiles.want(all_of(sheet(0, 1024)));
        assert_eq!(draw_all(&mut tiles).len(), 4);
    }

    #[test]
    fn a_plain_tile_takes_no_room() {
        let plain = |pixel: [u8; 4]| Bitmap {
            width: 2,
            height: 2,
            rgba: pixel.repeat(4),
        };
        let white = simplified(plain([255; 4]), Layer::Page).unwrap();
        assert_eq!((white.width, white.height), (1, 1));
        assert!(simplified(plain([255; 4]), Layer::Multiply).is_none());
        assert!(simplified(plain([9, 9, 9, 0]), Layer::Above).is_none());
        assert!(simplified(plain([9, 9, 9, 255]), Layer::Above).is_some());
        let mut other = plain([1; 4]);
        other.rgba[7] = 2;
        assert_eq!(simplified(other.clone(), Layer::Above), Some(other));
    }
}
