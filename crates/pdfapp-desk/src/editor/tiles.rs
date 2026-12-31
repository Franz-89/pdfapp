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
    picture: Option<Arc<Picture>>,
    used: Cell<u64>,
}

impl Ready {
    fn cost(&self) -> usize {
        let pixels = self.picture.as_ref();
        pixels.map_or(0, |picture| picture.bitmap.rgba.len()) + ENTRY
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
        let mut room = self.limit;
        let mut first: Option<(Turn, Key)> = None;
        for key in &self.wanted {
            let page = key.sheet.page;
            if room == 0 {
                break;
            }
            if !self.is_time_for(page) {
                continue;
            }
            let ready = self.find(key).map(Ready::cost);
            let cost = ready.unwrap_or_else(|| key.expected_cost());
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
        let ready = Ready {
            picture: bitmap.map(|bitmap| self.picture_of(&key, bitmap)),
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
            let picture = ready.picture.as_ref()?;
            (picture.bitmap == bitmap).then(|| picture.clone())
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
        others.retain(|(key, _)| !wanted.contains(key));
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
        let mut all = self.all();
        all.sort_by_key(|(key, used)| match places.get(key) {
            Some(place) => (1, u64::MAX - place),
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

    pub fn has(&self, sheet: &Sheet, set: SetId, cell: (u32, u32)) -> bool {
        let drawn = self.ready.get(&(sheet.page, Layer::Page, set));
        let cells = drawn.and_then(|sheets| sheets.get(sheet));
        cells.is_some_and(|cells| cells.contains_key(&cell))
    }

    /// Whether a part of the page, in pixels of `sheet`, can be seen with a set of changes: each square as
    /// sharp as it is with the set `before`, or as it can be.
    pub fn can_show(
        &self,
        sheet: Sheet,
        set: SetId,
        alike: &[Alike],
        part: Rect,
        before: SetId,
    ) -> bool {
        let layer = Layer::Page;
        let is_there = |set, cell| {
            let key = Key {
                sheet,
                layer,
                set,
                cell,
            };
            self.find(&key).is_some()
        };
        sheet.cells(part).all(|cell| {
            let mut same = alike
                .iter()
                .filter(|one| !sheet.touches(cell, &one.different));
            is_there(set, cell)
                || same.any(|one| is_there(one.set, cell))
                || (!is_there(before, cell)
                    && self.stretched((sheet, layer, set), alike, cell).is_some())
        })
    }

    /// The tiles of another size that cover a square, from the nearest in size: with this set of changes, or
    /// with another where the page is the same there.
    fn stretched(
        &self,
        (sheet, layer, set): (Sheet, Layer, SetId),
        alike: &[Alike],
        cell: (u32, u32),
    ) -> Option<Stretched<'_>> {
        let same = alike
            .iter()
            .filter(|one| !sheet.touches(cell, &one.different));
        let sets = std::iter::once(set).chain(same.map(|one| one.set));
        sets.filter_map(|set| self.ready.get(&(sheet.page, layer, set)))
            .find_map(|sheets| stretched(sheets, sheet, sheet.cell(cell)))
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
        let mut shown = Vec::new();
        let used = self.tick();
        let (wide, high) = (place.size().width, place.size().height);
        let in_window = |cell: Rect, size: (u32, u32)| {
            let x = |at: f64| place.left + at / f64::from(size.0) * wide;
            let y = |at: f64| place.top + at / f64::from(size.1) * high;
            Rect::new(x(cell.left), y(cell.top), x(cell.right), y(cell.bottom))
        };
        let of_set = |set| self.ready.get(&(sheet.page, layer, set))?.get(&sheet);
        for cell in sheet.cells(part) {
            let square = sheet.cell(cell);
            let same = alike
                .iter()
                .filter(|one| !sheet.touches(cell, &one.different));
            let mut sets = std::iter::once(set).chain(same.map(|one| one.set));
            let exact = sets.find_map(|set| of_set(set)?.get(&cell));
            if let Some(ready) = exact {
                ready.used.set(used);
                if let Some(picture) = &ready.picture {
                    shown.push(Tile {
                        picture: picture.clone(),
                        from: whole(picture),
                        to: in_window(square, sheet.size),
                    });
                }
                continue;
            }
            let Some(found) = self.stretched((sheet, layer, set), alike, cell) else {
                continue;
            };
            for (own, ready) in found.tiles {
                ready.used.set(used);
                let Some(picture) = &ready.picture else {
                    continue;
                };
                let wanted = found.square;
                let common = Rect::new(
                    own.left.max(wanted.left),
                    own.top.max(wanted.top),
                    own.right.min(wanted.right),
                    own.bottom.min(wanted.bottom),
                );
                if common.left >= common.right || common.top >= common.bottom {
                    continue;
                }
                shown.push(Tile {
                    picture: picture.clone(),
                    from: part_of(picture, own, common),
                    to: in_window(common, found.size),
                });
            }
        }
        shown
    }
}

/// Tiles of another size over a square.
struct Stretched<'a> {
    /// Of the whole page there, in pixels.
    size: (u32, u32),
    /// The square, in those pixels.
    square: Rect,
    /// Each with its place, in those pixels.
    tiles: Vec<(Rect, &'a Ready)>,
}

fn stretched(sheets: &HashMap<Sheet, Cells>, sheet: Sheet, square: Rect) -> Option<Stretched<'_>> {
    // The nearest in size first, and of two the sharper.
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
        let tiles = other.cells(wanted);
        let tiles = tiles.map(|cell| Some((other.cell(cell), cells.get(&cell)?)));
        Some(Stretched {
            size: other.size,
            square: wanted,
            tiles: tiles.collect::<Option<_>>()?,
        })
    })
}

fn whole(picture: &Picture) -> Rect {
    let Bitmap { width, height, .. } = &picture.bitmap;
    Rect::new(0.0, 0.0, f64::from(*width), f64::from(*height))
}

/// A part of what a picture shows, in its pixels: a plain one has only one.
fn part_of(picture: &Picture, shows: Rect, part: Rect) -> Rect {
    let whole = whole(picture);
    if (whole.right, whole.bottom) == (1.0, 1.0) {
        return whole;
    }
    Rect::new(
        part.left - shows.left,
        part.top - shows.top,
        part.right - shows.left,
        part.bottom - shows.top,
    )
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
        assert_eq!(seen(&tiles, now).len(), 3, "not the one that is different");
        let whole = Rect::new(0.0, 0.0, 1024.0, 1024.0);
        assert!(!tiles.can_show(sheet, now, &alike, whole, before));
        let part = Rect::new(600.0, 0.0, 1024.0, 1024.0);
        assert!(tiles.can_show(sheet, now, &alike, part, before));

        let mut missing = all_of(sheet)[0];
        missing.set = now;
        tiles.want(vec![missing]);
        assert_eq!(draw_all(&mut tiles), [missing]);
        assert!(tiles.can_show(sheet, now, &alike, whole, before));
        let shown = seen(&tiles, now);
        assert_eq!(shown.len(), 4);

        // The others come too, and those that are as they were are not painted again.
        let mut rest = all_of(sheet);
        rest.iter_mut().for_each(|key| key.set = now);
        tiles.want(rest);
        assert_eq!(draw_all(&mut tiles).len(), 3);
        assert_eq!(seen(&tiles, now), shown);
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
