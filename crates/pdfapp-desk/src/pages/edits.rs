//! An open document as a list of changes.

use std::collections::{BTreeMap, BTreeSet};

/// One page of the document being put together. It never changes and is never used again, not
/// even when the page is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId(pub u32);

/// A page of the document being put together. A page used twice is there twice, each with its
/// own `id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridPage {
    pub id: PageId,
    /// Which of the files, from 0.
    pub source: u32,
    /// Which page of that file, from 0.
    pub page: u32,
    /// Clockwise degrees added to the page's own rotation: 0, 90, 180 or 270.
    pub rotation: u16,
}

/// One thing done to the pages. A new kind of change is a new case, with what it does in
/// `apply`: undo, redo and everything else work without knowing which kinds there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageChange {
    /// New pages, before the one that is now at a position.
    Insert(Vec<GridPage>, usize),
    Remove(BTreeSet<PageId>),
    /// Some pages, together and in their order, before the one that is now at a position.
    Move(BTreeSet<PageId>, usize),
    /// Clockwise degrees, also negative.
    Rotate(BTreeSet<PageId>, i32),
    /// Everything as it was at the beginning.
    Reset,
}

impl PageChange {
    /// The pages it is about.
    pub fn pages(&self) -> BTreeSet<PageId> {
        match self {
            PageChange::Insert(new, _) => new.iter().map(|page| page.id).collect(),
            PageChange::Remove(ids) | PageChange::Move(ids, _) | PageChange::Rotate(ids, _) => {
                ids.clone()
            }
            PageChange::Reset => BTreeSet::new(),
        }
    }

    fn apply(&self, pages: &[GridPage], original: &[GridPage]) -> Vec<GridPage> {
        match self {
            PageChange::Insert(new, position) => {
                let (before, after) = pages.split_at((*position).min(pages.len()));
                [before, new, after].concat()
            }
            PageChange::Remove(ids) => pages
                .iter()
                .filter(|page| !ids.contains(&page.id))
                .copied()
                .collect(),
            PageChange::Move(ids, position) => {
                move_together(pages, *position, |page| ids.contains(&page.id))
            }
            PageChange::Rotate(ids, angle) => pages
                .iter()
                .map(|page| {
                    let mut page = *page;
                    if ids.contains(&page.id) {
                        page.rotation = (i32::from(page.rotation) + angle).rem_euclid(360) as u16;
                    }
                    page
                })
                .collect(),
            PageChange::Reset => original.to_vec(),
        }
    }
}

/// Puts some things, together and in their order, before the one that is now at `position`.
pub(crate) fn move_together<T: Copy>(
    all: &[T],
    position: usize,
    is_moved: impl Fn(&T) -> bool,
) -> Vec<T> {
    let (before, after) = all.split_at(position.min(all.len()));
    let stays = |one: &&T| !is_moved(one);
    let mut next = Vec::with_capacity(all.len());
    next.extend(before.iter().filter(stays));
    next.extend(all.iter().filter(|one| is_moved(one)));
    next.extend(after.iter().filter(stays));
    next
}

/// An open document and the list of what was done to it. The pages are always the original ones
/// with the changes applied, so undoing is going back along the list.
#[derive(Clone, Debug)]
pub struct PageEdits {
    original: Vec<GridPage>,
    pages: Vec<GridPage>,
    /// Also those undone, until something else is done.
    changes: Vec<PageChange>,
    /// How many of the changes are in `pages`.
    done: usize,
    /// The pages after some of the changes, every [`STRIDE`]: undoing with thousands of changes
    /// on thousands of pages must not start from the beginning.
    checkpoints: BTreeMap<usize, Vec<GridPage>>,
    next_id: u32,
}

const STRIDE: usize = 50;

impl PageEdits {
    /// Every page of some files, one file after the other.
    pub fn new(page_counts: &[u32]) -> PageEdits {
        let mut edits = PageEdits {
            original: Vec::new(),
            pages: Vec::new(),
            changes: Vec::new(),
            done: 0,
            checkpoints: BTreeMap::new(),
            next_id: 0,
        };
        for (source, &count) in page_counts.iter().enumerate() {
            let pages = edits.new_pages(source as u32, count);
            edits.original.extend(pages);
        }
        edits.pages.clone_from(&edits.original);
        edits
    }

    pub fn original(&self) -> &[GridPage] {
        &self.original
    }

    pub fn pages(&self) -> &[GridPage] {
        &self.pages
    }

    pub fn is_changed(&self) -> bool {
        self.pages != self.original
    }

    /// How many changes are in the pages.
    pub fn done(&self) -> usize {
        self.done
    }

    /// The change that undo would take back.
    pub fn last_done(&self) -> Option<&PageChange> {
        self.changes[..self.done].last()
    }

    /// The change that redo would do again.
    pub fn next_undone(&self) -> Option<&PageChange> {
        self.changes.get(self.done)
    }

    /// Does something. Returns false, and remembers nothing, when it makes no difference.
    pub fn perform(&mut self, change: PageChange) -> bool {
        let next = change.apply(&self.pages, &self.original);
        if next == self.pages {
            return false;
        }
        self.changes.truncate(self.done);
        self.checkpoints.split_off(&(self.done + 1));
        self.changes.push(change);
        self.done += 1;
        self.pages = next;
        if self.done.is_multiple_of(STRIDE) {
            self.checkpoints.insert(self.done, self.pages.clone());
        }
        true
    }

    pub fn undo(&mut self) {
        if self.done == 0 {
            return;
        }
        self.done -= 1;
        let start = self.done / STRIDE * STRIDE;
        let mut pages = self
            .checkpoints
            .get(&start)
            .unwrap_or(&self.original)
            .clone();
        for change in &self.changes[start..self.done] {
            pages = change.apply(&pages, &self.original);
        }
        self.pages = pages;
    }

    pub fn redo(&mut self) {
        if let Some(change) = self.changes.get(self.done) {
            self.pages = change.apply(&self.pages, &self.original);
            self.done += 1;
        }
    }

    /// New pages, not yet in the document, taken from a file.
    pub fn new_pages(&mut self, source: u32, count: u32) -> Vec<GridPage> {
        (0..count)
            .map(|page| GridPage {
                id: self.take_id(),
                source,
                page,
                rotation: 0,
            })
            .collect()
    }

    /// Copies of some pages, in their order, not yet in the document.
    pub fn copies(&mut self, ids: &BTreeSet<PageId>) -> Vec<GridPage> {
        let mut copies = self.pages.clone();
        copies.retain(|page| ids.contains(&page.id));
        for copy in &mut copies {
            copy.id = self.take_id();
        }
        copies
    }

    fn take_id(&mut self) -> PageId {
        self.next_id += 1;
        PageId(self.next_id - 1)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// `a1` is the first page of the first file; `a1>` is turned to the right.
    fn shown(edits: &PageEdits) -> String {
        let one = |page: &GridPage| {
            let turn = ["", ">", "v", "<"][usize::from(page.rotation / 90)];
            let file = char::from(b'a' + page.source as u8);
            format!("{file}{}{turn}", page.page + 1)
        };
        edits.pages().iter().map(one).collect::<Vec<_>>().join(" ")
    }

    fn ids(edits: &PageEdits, positions: &[usize]) -> BTreeSet<PageId> {
        positions.iter().map(|&at| edits.pages()[at].id).collect()
    }

    #[test]
    fn the_files_follow_one_another() {
        let edits = PageEdits::new(&[2, 0, 1]);
        assert_eq!(shown(&edits), "a1 a2 c1");
        assert!(!edits.is_changed());
        assert!(edits.last_done().is_none() && edits.next_undone().is_none());
        assert!(PageEdits::new(&[]).pages().is_empty());
    }

    #[test]
    fn every_kind_of_change() {
        let mut edits = PageEdits::new(&[5]);
        edits.perform(PageChange::Move(ids(&edits, &[3, 0]), 3));
        assert_eq!(shown(&edits), "a2 a3 a1 a4 a5");
        edits.perform(PageChange::Rotate(ids(&edits, &[0, 1]), -90));
        edits.perform(PageChange::Rotate(ids(&edits, &[1]), 180));
        assert_eq!(shown(&edits), "a2< a3> a1 a4 a5");
        let copies = edits.copies(&ids(&edits, &[0, 4]));
        edits.perform(PageChange::Insert(copies, 5));
        assert_eq!(shown(&edits), "a2< a3> a1 a4 a5 a2< a5");
        // A copy is another page: removing it leaves the first one.
        edits.perform(PageChange::Remove(ids(&edits, &[5])));
        assert_eq!(shown(&edits), "a2< a3> a1 a4 a5 a5");
        let new = edits.new_pages(1, 2);
        edits.perform(PageChange::Insert(new, 1));
        assert_eq!(shown(&edits), "a2< b1 b2 a3> a1 a4 a5 a5");
        let different: BTreeSet<_> = edits.pages().iter().map(|page| page.id).collect();
        assert_eq!(different.len(), 8);
        edits.perform(PageChange::Reset);
        assert_eq!(shown(&edits), "a1 a2 a3 a4 a5");
        assert!(!edits.is_changed());

        // All the way back and forth, the reset included.
        let mut backwards = Vec::new();
        while edits.last_done().is_some() {
            edits.undo();
            backwards.push(shown(&edits));
        }
        assert_eq!(backwards[0], "a2< b1 b2 a3> a1 a4 a5 a5");
        assert_eq!(backwards.last().unwrap(), "a1 a2 a3 a4 a5");
        while edits.next_undone().is_some() {
            edits.redo();
        }
        assert_eq!(shown(&edits), "a1 a2 a3 a4 a5");
        assert_eq!(edits.done(), 7);
    }

    #[test]
    fn what_makes_no_difference_is_not_remembered() {
        let mut edits = PageEdits::new(&[3]);
        let (first, second) = (ids(&edits, &[0]), ids(&edits, &[1]));
        for change in [
            PageChange::Move(second.clone(), 1),
            PageChange::Move(second, 2),
            PageChange::Move(BTreeSet::new(), 0),
            PageChange::Rotate(first, 360),
            PageChange::Remove(BTreeSet::new()),
            PageChange::Remove([PageId(99)].into()),
            PageChange::Insert(Vec::new(), 0),
            PageChange::Reset,
        ] {
            assert!(!edits.perform(change.clone()), "{change:?}");
        }
        assert!(edits.last_done().is_none());
    }

    #[test]
    fn doing_something_else_forgets_what_was_undone() {
        let mut edits = PageEdits::new(&[3]);
        edits.perform(PageChange::Remove(ids(&edits, &[0])));
        edits.undo();
        assert!(edits.next_undone().is_some());
        edits.perform(PageChange::Rotate(ids(&edits, &[0]), 90));
        assert!(edits.next_undone().is_none());
        assert_eq!(shown(&edits), "a1> a2 a3");
    }

    #[test]
    fn a_position_out_of_place_is_the_end() {
        let mut edits = PageEdits::new(&[3]);
        edits.perform(PageChange::Move(ids(&edits, &[0]), 99));
        assert_eq!(shown(&edits), "a2 a3 a1");
        let new = edits.new_pages(1, 1);
        edits.perform(PageChange::Insert(new, 99));
        assert_eq!(shown(&edits), "a2 a3 a1 b1");
    }

    /// The same numbers every time.
    struct Seeded(u64);

    impl Seeded {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 ^ (self.0 >> 29)) % limit.max(1) as u64) as usize
        }
    }

    /// Random changes, compared at every step with a list of what the pages were.
    #[test]
    fn undo_is_exact_with_many_changes() {
        let mut random = Seeded(7);
        let mut edits = PageEdits::new(&[40, 10]);
        let mut history = vec![edits.pages().to_vec()];
        for _ in 0..2000 {
            if random.below(10) < 3 && history.len() > 1 {
                edits.undo();
                history.pop();
            } else {
                let count = edits.pages().len();
                let some: BTreeSet<PageId> = (0..3.min(count))
                    .map(|_| edits.pages()[random.below(count)].id)
                    .collect();
                let place = random.below(count + 1);
                let change = match random.below(5) {
                    0 => PageChange::Insert(edits.copies(&some), place),
                    1 => PageChange::Remove(some),
                    2 => PageChange::Rotate(some, 90),
                    _ => PageChange::Move(some, place),
                };
                if edits.perform(change) {
                    history.push(edits.pages().to_vec());
                }
            }
            assert_eq!(Some(edits.pages()), history.last().map(Vec::as_slice));
        }
        assert!(history.len() > 300);
        let (last, steps) = (edits.pages().to_vec(), edits.done());
        while edits.last_done().is_some() {
            edits.undo();
        }
        assert_eq!(edits.pages(), edits.original());
        for _ in 0..steps {
            edits.redo();
        }
        assert_eq!(edits.pages(), last);
    }

    #[test]
    fn thousands_of_pages_are_quick() {
        let mut edits = PageEdits::new(&[5000]);
        let start = Instant::now();
        for step in 0..300 {
            edits.perform(PageChange::Move(ids(&edits, &[step, step + 700]), 4000));
        }
        for _ in 0..300 {
            edits.undo();
        }
        assert_eq!(edits.pages(), edits.original());
        // Far more than it takes, so that a busy computer does not fail.
        assert!(start.elapsed() / 600 < Duration::from_millis(100));
    }
}
