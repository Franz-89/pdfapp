//! The document put together with "organize".

use std::collections::{BTreeSet, HashMap};

use pdfapp_core::PageRef;

use super::edits::{GridPage, PageChange, PageEdits, PageId};
use crate::FileId;

/// The document being put together: the files the pages come from and what was done to them.
///
/// It has its own undo, so that leaving the pages and coming back finds everything as it was.
#[derive(Debug)]
pub struct PageEditor {
    /// Also those whose pages were all removed: undoing may bring them back.
    sources: Vec<FileId>,
    edits: PageEdits,
    /// The key of the text that names each change in `edits`.
    names: Vec<&'static str>,
    touched: BTreeSet<PageId>,
    is_mixed: bool,
    is_changed: bool,
    revision: u64,
}

impl PageEditor {
    /// All the pages of some files, each with how many it has.
    pub fn new(files: &[(FileId, u32)]) -> PageEditor {
        let counts: Vec<u32> = files.iter().map(|&(_, count)| count).collect();
        let mut editor = PageEditor {
            sources: files.iter().map(|&(file, _)| file).collect(),
            edits: PageEdits::new(&counts),
            names: Vec::new(),
            touched: BTreeSet::new(),
            is_mixed: false,
            is_changed: false,
            revision: 0,
        };
        editor.is_mixed = has_many_sources(editor.pages());
        editor
    }

    pub fn pages(&self) -> &[GridPage] {
        self.edits.pages()
    }

    /// The files the pages come from: [`GridPage::source`] is a place in this list.
    pub fn sources(&self) -> &[FileId] {
        &self.sources
    }

    /// Whether to say from which file each page comes.
    pub fn is_mixed(&self) -> bool {
        self.is_mixed
    }

    pub fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// The pages that the last change moved or made, to select them.
    pub fn touched(&self) -> &BTreeSet<PageId> {
        &self.touched
    }

    /// Grows at every change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Where a page is now.
    pub fn position(&self, id: PageId) -> Option<usize> {
        self.pages().iter().position(|page| page.id == id)
    }

    pub fn rotate(&mut self, ids: &BTreeSet<PageId>, angle: i32) {
        let name = if angle < 0 {
            "app.pages.rotate-left"
        } else {
            "app.pages.rotate-right"
        };
        self.perform(PageChange::Rotate(ids.clone(), angle), name, ids.clone());
    }

    pub fn remove(&mut self, ids: &BTreeSet<PageId>) {
        let change = PageChange::Remove(ids.clone());
        self.perform(change, "app.pages.delete", BTreeSet::new());
    }

    /// Moves some pages, together and in their order, before the one that is now at `position`.
    pub fn move_to(&mut self, ids: &BTreeSet<PageId>, position: usize) {
        let change = PageChange::Move(ids.clone(), position);
        self.perform(change, "app.pages.move", ids.clone());
    }

    /// Moves some pages, together, some places after where they are, or before when it is
    /// negative: one place, or as many as there are in a row.
    pub fn shift(&mut self, ids: &BTreeSet<PageId>, by: isize) {
        let is_moved = self.pages().iter().map(|page| ids.contains(&page.id));
        if let Some(position) = shifted(is_moved, by) {
            self.move_to(ids, position);
        }
    }

    /// Copies some pages, at a position or after the last of them.
    pub fn duplicate(&mut self, ids: &BTreeSet<PageId>, position: Option<usize>) {
        let Some(last) = self.pages().iter().rposition(|page| ids.contains(&page.id)) else {
            return;
        };
        let copies = self.edits.copies(ids);
        self.insert_pages(copies, position.unwrap_or(last + 1), "app.pages.duplicate");
    }

    /// Adds all the pages of some files, at a position or at the end.
    pub fn insert(&mut self, files: &[(FileId, u32)], position: Option<usize>) {
        let mut new = Vec::new();
        for &(file, count) in files {
            let source = self.sources.len() as u32;
            self.sources.push(file);
            new.extend(self.edits.new_pages(source, count));
        }
        let position = position.unwrap_or(self.pages().len());
        self.insert_pages(new, position, "app.pages.insert");
    }

    fn insert_pages(&mut self, new: Vec<GridPage>, position: usize, name: &'static str) {
        let ids = new.iter().map(|page| page.id).collect();
        self.perform(PageChange::Insert(new, position), name, ids);
    }

    /// Back to the pages of the beginning. It can be undone like the rest.
    pub fn reset(&mut self) {
        self.perform(PageChange::Reset, "app.pages.reset", BTreeSet::new());
    }

    fn perform(&mut self, change: PageChange, name: &'static str, touched: BTreeSet<PageId>) {
        let done = self.edits.done();
        if self.edits.perform(change) {
            self.names.truncate(done);
            self.names.push(name);
            self.changed(touched);
        }
    }

    pub fn undo(&mut self) {
        if let Some(change) = self.edits.last_done() {
            let pages = change.pages();
            self.edits.undo();
            self.tell(pages);
        }
    }

    pub fn redo(&mut self) {
        if let Some(change) = self.edits.next_undone() {
            let pages = change.pages();
            self.edits.redo();
            self.tell(pages);
        }
    }

    /// The key of the text for what undo would take back.
    pub fn undo_name(&self) -> Option<&'static str> {
        self.names[..self.edits.done()].last().copied()
    }

    pub fn redo_name(&self) -> Option<&'static str> {
        self.names.get(self.edits.done()).copied()
    }

    /// After going back or forth: selects what has come back, or is where it was.
    fn tell(&mut self, mut pages: BTreeSet<PageId>) {
        let present: BTreeSet<PageId> = self.pages().iter().map(|page| page.id).collect();
        pages.retain(|id| present.contains(id));
        self.changed(pages);
    }

    fn changed(&mut self, touched: BTreeSet<PageId>) {
        self.touched = touched;
        self.is_mixed = has_many_sources(self.pages());
        self.is_changed = self.edits.is_changed();
        self.revision += 1;
    }

    /// The files that are really used, and the pages as the engine wants them.
    pub fn request(&self) -> (Vec<FileId>, Vec<PageRef>) {
        let used: BTreeSet<u32> = self.pages().iter().map(|page| page.source).collect();
        let places: HashMap<u32, u32> = used.iter().copied().zip(0..).collect();
        let pages = self
            .pages()
            .iter()
            .map(|page| PageRef {
                source: places[&page.source],
                page: page.page,
                rotate: page.rotation,
            })
            .collect();
        let files = used.iter().map(|&at| self.sources[at as usize]).collect();
        (files, pages)
    }

    /// Whether saving would give something different from the file there is already.
    pub fn is_worth_saving(&self) -> bool {
        self.is_changed || has_many_sources(self.edits.original())
    }
}

fn has_many_sources(pages: &[GridPage]) -> bool {
    pages.iter().any(|page| page.source != pages[0].source)
}

/// Where to move what is marked so that it goes some places later, or earlier.
pub(crate) fn shifted(
    is_moved: impl DoubleEndedIterator<Item = bool> + ExactSizeIterator + Clone,
    by: isize,
) -> Option<usize> {
    let count = is_moved.len();
    let first = is_moved.clone().position(|moved| moved)?;
    let last = is_moved.clone().rposition(|moved| moved)?;
    Some(if by > 0 {
        (last + 1).saturating_add_signed(by).min(count)
    } else {
        first.saturating_add_signed(by)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(editor: &PageEditor) -> String {
        let one = |page: &GridPage| format!("{}{}", page.source, page.page);
        editor.pages().iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn each_change_is_undone_with_its_name() {
        let mut editor = PageEditor::new(&[(FileId(1), 3)]);
        let first: BTreeSet<_> = [PageId(0)].into();
        assert!(!editor.is_worth_saving());
        editor.shift(&first, 2);
        assert_eq!(order(&editor), "01 02 00");
        editor.shift(&first, -1);
        assert_eq!(order(&editor), "01 00 02");
        editor.shift(&first, -5);
        editor.shift(&first, -1);
        assert_eq!(order(&editor), "00 01 02", "it is already the first");
        editor.duplicate(&first, None);
        assert_eq!(order(&editor), "00 00 01 02");
        editor.insert(&[(FileId(2), 1)], Some(0));
        assert_eq!(order(&editor), "10 00 00 01 02");
        assert!(editor.is_mixed() && editor.is_worth_saving());
        assert_eq!(editor.request().0, [FileId(1), FileId(2)]);

        assert_eq!(editor.undo_name(), Some("app.pages.insert"));
        editor.undo();
        assert_eq!(editor.request().0, [FileId(1)]);
        assert_eq!(editor.undo_name(), Some("app.pages.duplicate"));
        assert_eq!(editor.redo_name(), Some("app.pages.insert"));
        editor.redo();
        assert_eq!(editor.touched().len(), 1, "what comes back is selected");
        assert_eq!(editor.redo_name(), None);
    }
}
