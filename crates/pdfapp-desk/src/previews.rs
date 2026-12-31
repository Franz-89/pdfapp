//! The pictures of the pages: which to draw next, and which to keep.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pdfapp_core::{Bitmap, PageSize};

use crate::FileId;

/// A page that is, or is about to be, on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PreviewRequest {
    pub file: FileId,
    /// From 0.
    pub page: u32,
    /// The longest side. See [`preview_pixels`].
    pub pixels: u32,
}

/// The sizes in which pages are drawn: rounding up means that resizing the window does not draw
/// them again at every step.
const SIZES: [u32; 6] = [256, 384, 512, 768, 1024, 1536];

/// The size to ask for, for a page whose longest side is as many pixels of the screen.
pub fn preview_pixels(longest_side: f64) -> u32 {
    let enough = SIZES.iter().find(|&&size| f64::from(size) >= longest_side);
    *enough.unwrap_or(&SIZES[SIZES.len() - 1])
}

/// How many are drawn at once: one thread less than there are, so that there is always one for
/// what the person does.
const AT_ONCE: usize = 3;

const LIMIT: usize = 128 << 20;

/// A page of a file as it was at one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub request: PreviewRequest,
    pub version: u32,
}

/// It keeps no queue of what was asked before: at every movement it is told again what is
/// wanted, so scrolling through thousands of pages does not draw those that went by.
pub(crate) struct Previews {
    /// The most urgent first.
    wanted: Vec<PreviewRequest>,
    /// With a way to give up those not started yet.
    drawing: HashMap<Key, Arc<AtomicBool>>,
    /// Pages that cannot be drawn: they stay blank, and are not tried for ever.
    failed: HashSet<Key>,
    ready: HashMap<Key, Ready>,
    bytes: usize,
    limit: usize,
    /// Grows at every use.
    clock: Cell<u64>,
    /// Since the last time somebody asked.
    drawn: Vec<PreviewRequest>,
    not_drawn: Vec<PreviewRequest>,
}

struct Ready {
    bitmap: Arc<Bitmap>,
    used: Cell<u64>,
}

/// What a file that can be drawn is now.
pub(crate) struct Drawable {
    pub version: u32,
    pub size: PageSize,
}

impl Default for Previews {
    fn default() -> Self {
        Self::with_limit(LIMIT)
    }
}

impl Previews {
    fn with_limit(limit: usize) -> Previews {
        Previews {
            wanted: Vec::new(),
            drawing: HashMap::new(),
            failed: HashSet::new(),
            ready: HashMap::new(),
            bytes: 0,
            limit,
            clock: Cell::new(0),
            drawn: Vec::new(),
            not_drawn: Vec::new(),
        }
    }

    /// Says what is needed now, the most urgent first. What is no longer in the list is given
    /// up.
    pub fn want(&mut self, wanted: &[PreviewRequest]) {
        self.wanted = wanted.to_vec();
        let wanted: HashSet<&PreviewRequest> = wanted.iter().collect();
        for (key, is_given_up) in &self.drawing {
            is_given_up.store(!wanted.contains(&key.request), Ordering::Relaxed);
        }
    }

    /// The next page to draw, if there is room for one more: the flag says whether it is still
    /// worth starting. `now` tells how a page is, or `None` when it cannot be drawn yet.
    pub fn next(
        &mut self,
        now: impl Fn(&PreviewRequest) -> Option<Drawable>,
    ) -> Option<(Key, Arc<AtomicBool>)> {
        if self.drawing.len() >= AT_ONCE {
            return None;
        }
        // When all that is wanted does not fit, the first are drawn and the others stay blank:
        // otherwise they would push each other out for ever.
        let mut room = self.limit;
        let next = self.wanted.iter().find_map(|request| {
            let Drawable { version, size } = now(request)?;
            let key = Key {
                request: *request,
                version,
            };
            if room == 0 || self.failed.contains(&key) {
                return None;
            }
            let ready = self.ready.get(&key).map(Ready::cost);
            let cost = ready.unwrap_or_else(|| expected_cost(request.pixels, size));
            let fits = cost <= room || room == self.limit;
            room = if fits { room.saturating_sub(cost) } else { 0 };
            (fits && ready.is_none() && !self.drawing.contains_key(&key)).then_some(key)
        })?;
        let is_given_up = Arc::new(AtomicBool::new(false));
        self.drawing.insert(next, is_given_up.clone());
        Some((next, is_given_up))
    }

    /// What is wanted of a version of a file that is no longer there will not come, in any size. Tells
    /// whether that is news.
    pub fn give_up(&mut self, file: FileId, version: u32) -> bool {
        let count = self.not_drawn.len();
        for &request in self.wanted.iter().filter(|request| request.file == file) {
            if self.get(request, version).is_none() && self.failed.insert(Key { request, version })
            {
                self.not_drawn.push(request);
            }
        }
        self.not_drawn.len() > count
    }

    /// What could not be drawn is tried again: it may have been the file and not the page.
    pub fn try_again(&mut self, file: FileId) {
        self.failed.retain(|key| key.request.file != file);
    }

    /// The answer for a page: `None` when it was given up before starting.
    pub fn done(&mut self, key: Key, answer: Option<Result<Bitmap, ()>>, is_current: bool) {
        self.drawing.remove(&key);
        match answer {
            Some(Ok(bitmap)) if is_current => {
                let ready = Ready {
                    bitmap: Arc::new(bitmap),
                    used: Cell::new(self.tick()),
                };
                self.bytes += ready.cost();
                if let Some(old) = self.ready.insert(key, ready) {
                    self.bytes -= old.cost();
                }
                self.drawn.push(key.request);
                self.make_room();
            }
            Some(Err(())) if is_current => {
                self.failed.insert(key);
                self.not_drawn.push(key.request);
            }
            _ => {}
        }
    }

    fn tick(&self) -> u64 {
        self.clock.set(self.clock.get() + 1);
        self.clock.get()
    }

    /// The page in this size, or in another while this one is not ready.
    pub fn get(&self, request: PreviewRequest, version: u32) -> Option<Arc<Bitmap>> {
        let larger = SIZES.iter().rev().copied();
        std::iter::once(request.pixels)
            .chain(larger)
            .find_map(|pixels| {
                let request = PreviewRequest { pixels, ..request };
                self.ready.get(&Key { request, version })
            })
            .map(|ready| {
                ready.used.set(self.tick());
                ready.bitmap.clone()
            })
    }

    /// Those that have become ready since the last time.
    pub fn take_drawn(&mut self) -> Vec<PreviewRequest> {
        std::mem::take(&mut self.drawn)
    }

    /// The pictures of these pages are others now, though not of those kept here: whoever shows them is to
    /// ask for them again.
    pub fn are_different(&mut self, file: FileId, pages: &[u32]) {
        let wanted = self.wanted.iter().copied();
        let shown = wanted.filter(|one| one.file == file && pages.contains(&one.page));
        self.drawn.extend(shown);
    }

    /// The pages of a file that are wanted, and in which size.
    pub fn wanted_of(&self, file: FileId) -> (Vec<u32>, u32) {
        let wanted: Vec<_> = self.wanted.iter().filter(|one| one.file == file).collect();
        let pixels = wanted.iter().map(|one| one.pixels).max().unwrap_or(0);
        (wanted.iter().map(|one| one.page).collect(), pixels)
    }

    pub fn take_failed(&mut self) -> Vec<PreviewRequest> {
        std::mem::take(&mut self.not_drawn)
    }

    pub fn has_failed(&self, request: PreviewRequest, version: u32) -> bool {
        self.failed.contains(&Key { request, version })
    }

    /// Whether the page could not be drawn in some size.
    pub fn has_failed_at(&self, file: FileId, page: u32, version: u32) -> bool {
        let mut requests = SIZES
            .iter()
            .map(|&pixels| PreviewRequest { file, page, pixels });
        requests.any(|request| self.has_failed(request, version))
    }

    pub fn has_news(&self) -> bool {
        !self.drawn.is_empty() || !self.not_drawn.is_empty()
    }

    /// Lets go of the least used, those wanted now last of all, and of these the least urgent
    /// first.
    fn make_room(&mut self) {
        if self.bytes <= self.limit {
            return;
        }
        let places: HashMap<PreviewRequest, usize> = self.wanted.iter().copied().zip(0..).collect();
        let mut keys: Vec<Key> = self.ready.keys().copied().collect();
        keys.sort_by_key(|key| match places.get(&key.request) {
            Some(place) => (1, u64::MAX - *place as u64),
            None => (0, self.ready[key].used.get()),
        });
        // Always one, however large.
        keys.pop();
        for key in keys {
            if self.bytes <= self.limit {
                break;
            }
            self.forget(|other| *other != key);
        }
    }

    /// Lets go of the pictures of files, or versions of files, that are no longer there.
    pub fn forget(&mut self, is_kept: impl Fn(&Key) -> bool) {
        self.failed.retain(&is_kept);
        self.ready.retain(|key, ready| {
            let kept = is_kept(key);
            if !kept {
                self.bytes -= ready.cost();
            }
            kept
        });
    }
}

impl Ready {
    fn cost(&self) -> usize {
        self.bitmap.rgba.len()
    }
}

/// Never less than what it will be.
fn expected_cost(pixels: u32, size: PageSize) -> usize {
    let (short, long) = (size.width.min(size.height), size.width.max(size.height));
    let ratio = if long > 0.0 { short / long } else { 1.0 };
    let other = (f64::from(pixels) * f64::from(ratio)).ceil() as usize + 1;
    (pixels as usize + 1) * other * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: PageSize = PageSize {
        width: 100.0,
        height: 100.0,
    };
    /// Of a square drawn with 10 pixels.
    const COST: usize = 400;

    fn page(page: u32) -> PreviewRequest {
        PreviewRequest {
            file: FileId(1),
            page,
            pixels: 10,
        }
    }

    fn there(_: &PreviewRequest) -> Option<Drawable> {
        Some(Drawable {
            version: 0,
            size: SQUARE,
        })
    }

    fn bitmap() -> Bitmap {
        Bitmap {
            width: 10,
            height: 10,
            rgba: vec![0; COST],
        }
    }

    /// Draws until there is nothing more to do, and says which pages.
    fn draw_all(previews: &mut Previews) -> Vec<u32> {
        let mut drawn = Vec::new();
        while let Some((key, _)) = previews.next(there) {
            assert!(drawn.len() < 100, "it never ends");
            drawn.push(key.request.page);
            previews.done(key, Some(Ok(bitmap())), true);
        }
        drawn
    }

    #[test]
    fn a_size_is_enough_and_not_much_more() {
        assert_eq!(preview_pixels(10.0), 256);
        assert_eq!(preview_pixels(256.0), 256);
        assert_eq!(preview_pixels(257.0), 384);
        assert_eq!(preview_pixels(9999.0), 1536);
    }

    #[test]
    fn a_few_at_a_time_in_the_order_wanted() {
        let mut previews = Previews::default();
        previews.want(&[4, 2, 9, 1, 0].map(page));
        let started: Vec<_> = std::iter::from_fn(|| previews.next(there)).collect();
        let pages: Vec<u32> = started.iter().map(|(key, _)| key.request.page).collect();
        assert_eq!(pages, [4, 2, 9]);

        // Scrolled away: only 2 is still wanted.
        previews.want(&[page(2), page(7)]);
        let given_up = |at: usize| started[at].1.load(Ordering::Relaxed);
        assert!(given_up(0) && !given_up(1) && given_up(2));
        previews.done(started[0].0, None, true);
        assert_eq!(previews.next(there).unwrap().0.request.page, 7);
        previews.done(started[1].0, Some(Ok(bitmap())), true);
        assert_eq!(previews.take_drawn(), [page(2)]);
        assert!(
            previews.next(there).is_none(),
            "everything wanted is on its way"
        );
        // One already started is kept, if it comes.
        previews.done(started[2].0, Some(Ok(bitmap())), true);
        assert!(previews.get(page(9), 0).is_some());
    }

    #[test]
    fn what_is_there_or_cannot_be_drawn_is_not_tried_again() {
        let mut previews = Previews::default();
        let wanted: Vec<PreviewRequest> = (0..5).map(page).collect();
        previews.want(&wanted);
        let (broken, _) = previews.next(there).unwrap();
        previews.done(broken, Some(Err(())), true);
        assert!(previews.has_failed(page(0), 0) && !previews.has_failed(page(1), 0));
        assert_eq!(previews.take_failed(), [page(0)]);
        assert_eq!(draw_all(&mut previews), [1, 2, 3, 4]);
        previews.want(&wanted);
        assert!(draw_all(&mut previews).is_empty());
        let larger = PreviewRequest {
            pixels: 1024,
            ..page(2)
        };
        assert!(
            previews.get(larger, 0).is_none(),
            "10 is not one of the sizes"
        );
    }

    #[test]
    fn another_size_does_while_the_right_one_is_not_ready() {
        let mut previews = Previews::default();
        let at = |pixels| PreviewRequest { pixels, ..page(0) };
        previews.want(&[at(256)]);
        assert_eq!(draw_all(&mut previews).len(), 1);
        assert!(previews.get(at(1024), 0).is_some());
        assert!(
            previews.get(at(1024), 1).is_none(),
            "of another version never"
        );
    }

    #[test]
    fn memory_has_a_limit_and_the_least_used_go_first() {
        let mut previews = Previews::with_limit(4 * COST + 200);
        for number in 0..4 {
            previews.want(&[page(number)]);
            draw_all(&mut previews);
        }
        assert!(previews.get(page(0), 0).is_some());
        previews.want(&[page(8)]);
        draw_all(&mut previews);
        let there: Vec<u32> = (0..9)
            .filter(|&n| previews.get(page(n), 0).is_some())
            .collect();
        assert_eq!(there, [0, 2, 3, 8]);
        assert_eq!(previews.bytes, 4 * COST);
    }

    #[test]
    fn more_than_what_fits_does_not_go_round_for_ever() {
        let mut previews = Previews::with_limit(3 * COST + 200);
        previews.want(&(0..50).map(page).collect::<Vec<_>>());
        assert_eq!(draw_all(&mut previews), [0, 1, 2]);
        // Even one alone that is larger than everything.
        let mut previews = Previews::with_limit(10);
        previews.want(&[page(0), page(1)]);
        assert_eq!(draw_all(&mut previews), [0]);
        assert!(previews.get(page(0), 0).is_some());
    }

    #[test]
    fn an_older_version_is_never_kept() {
        let mut previews = Previews::default();
        previews.want(&[page(0)]);
        let (key, _) = previews.next(there).unwrap();
        previews.done(key, Some(Ok(bitmap())), false);
        assert!(previews.get(page(0), 0).is_none() && !previews.has_news());
        draw_all(&mut previews);
        previews.forget(|key| key.version > 0);
        assert_eq!(previews.bytes, 0);
    }
}
