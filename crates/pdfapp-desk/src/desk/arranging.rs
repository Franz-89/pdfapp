//! The single pages, for the tools that work on them: those of a document being put together,
//! and those chosen in one.

use std::collections::BTreeSet;

use pdfapp_core::{OptionKind, ToolSpec};

use super::{Desk, Stage};
use crate::changes::Changes;
use crate::item::FileId;
use crate::options::OptionsForm;
use crate::pages::{Ongoing, PageChooser, PageEditor, PageId, PageSelection};
use crate::words::counted;

/// The pages being put together. They stay when going back to the tools or to the results, to
/// go on from there.
pub(super) struct Arranged {
    pub editor: PageEditor,
    /// The files on the desk it was made from.
    pub files: Vec<FileId>,
    /// Tells it from another made later.
    pub number: u32,
    /// The change of the editor, and the options, that the option with the pages comes from.
    told: Option<(u64, u32)>,
    /// The pages selected in the grid.
    selected: BTreeSet<PageId>,
}

/// What to do with some pages. For the names see [`Desk::undo_name`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageCommand {
    RotateLeft,
    RotateRight,
    Duplicate,
    Delete,
    Earlier,
    Later,
    /// Adding other files among the pages: the interface asks which, and calls [`Desk::add`].
    Insert,
    /// Undo everything.
    Reset,
    /// Make a file of some pages, when splitting.
    Divide,
}

/// Which pages are in the grid. The ids of the pages start again in every document put together,
/// also when it is made again because a file has changed: what an interface remembers of the
/// pages, such as how far they were scrolled, is only good for the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageSet {
    /// A document being put together.
    Arranged(u32),
    /// The pages of a file, to choose some.
    Chosen(FileId),
}

/// The tool works on a list of pages.
pub(super) fn takes_pages(tool: &ToolSpec) -> bool {
    list_of(tool).is_some()
}

/// The option with the list.
fn list_of(tool: &ToolSpec) -> Option<&'static str> {
    let mut options = tool.options.iter();
    let list = options.find(|option| option.kind == OptionKind::PageList)?;
    Some(list.key)
}

impl Desk {
    /// The document being put together, while a tool that does it is chosen and every file can
    /// be read. To change it see [`edit_pages`](Self::edit_pages) and
    /// [`do_with_pages`](Self::do_with_pages).
    pub fn page_editor(&self) -> Option<&PageEditor> {
        let arranged = self.arranged.as_ref().filter(|_| self.shows_arranged);
        arranged.map(|arranged| &arranged.editor)
    }

    /// The pages of the only document there is, while a tool that takes a range of pages is
    /// chosen.
    pub fn page_chooser(&self) -> Option<&PageChooser> {
        self.chooser.as_ref().map(|(_, chooser)| chooser)
    }

    /// Follows the files and the options.
    pub(super) fn update_pages(&mut self) {
        self.check_question();
        // During the job the pages stay as they are, to be looked at.
        if self.stage == Stage::Running || self.is_reopening() {
            return;
        }
        let (Stage::Options, Some(tool)) = (self.stage, self.tool) else {
            self.shows_arranged = false;
            self.check_insertion();
            // Coming back from the results finds what was chosen, with its undo.
            self.rest_chooser();
            return;
        };
        let readable: Vec<(FileId, u32)> = self
            .those(&self.files)
            .filter_map(|(id, item)| Some((id, item.page_count()?)))
            .collect();
        let is_settled =
            !readable.is_empty() && !self.is_checking() && self.locked_files().is_empty();
        let list = list_of(tool);
        if let (Some(key), true) = (list, is_settled) {
            self.update_arranged(key, &readable);
        }
        self.shows_arranged = list.is_some() && is_settled;
        self.check_insertion();
        if let (Some(key), false, Some(form)) = (list, is_settled, &mut self.form) {
            // The list of before is of pages that are no longer on screen.
            form.set(key, Vec::new());
            if let Some(arranged) = &mut self.arranged {
                arranged.told = None;
            }
        }

        let chosen = match (self.files.as_slice(), &self.form) {
            (&[file], Some(form)) if list.is_none() && is_settled => {
                let item = &self.items[&file];
                item.document()
                    .map(|document| (file, document.page_count(), form))
            }
            _ => None,
        };
        let Some((file, count, form)) = chosen else {
            self.rest_chooser();
            return;
        };
        let resting = self.resting_chooser.take();
        let is_the_same = |(number, chooser): &(u32, PageChooser)| {
            *number == self.form_number && chooser.file() == file && chooser.page_count() == count
        };
        let known = self.chooser.take().or(resting).filter(is_the_same);
        self.chooser = match known {
            Some((number, mut chooser)) => {
                chooser.refresh(form);
                Some((number, chooser))
            }
            None => PageChooser::new(file, count, form).map(|one| (self.form_number, one)),
        };
    }

    fn rest_chooser(&mut self) {
        if let Some(chooser) = self.chooser.take() {
            self.resting_chooser = Some(chooser);
        }
    }

    fn update_arranged(&mut self, key: &str, readable: &[(FileId, u32)]) {
        let files: Vec<FileId> = readable.iter().map(|&(id, _)| id).collect();
        if self.arranged.as_ref().is_none_or(|one| one.files != files) {
            self.drop_arranged();
            self.next_arranged += 1;
            self.arranged = Some(Arranged {
                editor: PageEditor::new(readable),
                files,
                number: self.next_arranged,
                told: None,
                selected: BTreeSet::new(),
            });
            self.changes |= Changes::PAGES;
        }
        if let (Some(arranged), Some(form)) = (&mut self.arranged, &mut self.form) {
            let now = Some((arranged.editor.revision(), self.form_number));
            if arranged.told != now {
                arranged.told = now;
                form.set(key, arranged.editor.request().1);
            }
        }
    }

    /// Lets go of the document being put together, and of the files that were only part of it.
    pub(super) fn drop_arranged(&mut self) {
        self.shows_arranged = false;
        if let Some(old) = self.arranged.take() {
            let mut only_there = old.editor.sources().to_vec();
            only_there.retain(|id| !self.files.contains(id));
            self.forget(&only_there);
        }
    }

    pub(super) fn drop_arranged_without(&mut self, gone: &[FileId]) {
        let arranged = self.arranged.as_ref();
        if arranged.is_some_and(|one| one.files.iter().any(|id| gone.contains(id))) {
            self.drop_arranged();
        }
    }

    /// Changes the document being put together, such as with
    /// `desk.edit_pages(|editor| editor.move_to(&ids, 3))`. It does nothing when it is not on
    /// screen, or during a job.
    pub fn edit_pages(&mut self, edit: impl FnOnce(&mut PageEditor)) {
        if self.stage != Stage::Options || !self.shows_arranged {
            return;
        }
        let Some(arranged) = &mut self.arranged else {
            return;
        };
        let before = arranged.editor.revision();
        edit(&mut arranged.editor);
        if arranged.editor.revision() != before {
            arranged.select_touched();
            self.start_failure = None;
            self.changed(Changes::PAGES | Changes::OPTIONS);
        }
    }

    /// Changes the pages chosen, and the option with them, such as with
    /// `desk.choose_pages(|pages| pages.choose(&some))`. It can be undone, like a cut and what is
    /// typed.
    pub fn choose_pages(&mut self, edit: impl FnOnce(&mut PageSelection)) {
        self.change_choice(|chooser, form| chooser.change(form, "app.pages.choose", None, edit));
    }

    /// The same while a rectangle that selects goes on: until [`end_sweep`](Self::end_sweep) all
    /// of it is one change.
    pub fn sweep_pages(&mut self, edit: impl FnOnce(&mut PageSelection)) {
        let ongoing = Some(Ongoing::Sweep);
        self.change_choice(|chooser, form| chooser.change(form, "app.pages.choose", ongoing, edit));
    }

    /// The person has let go of the rectangle.
    pub fn end_sweep(&mut self) {
        if let Some((_, chooser)) = &mut self.chooser {
            chooser.end_sweep();
        }
    }

    /// The person has given up the rectangle: what is chosen is what was before, also how it was
    /// written.
    pub fn give_up_sweep(&mut self) {
        self.change_choice(PageChooser::give_up_sweep);
    }

    /// Changes what is chosen, when it can be. `change` says whether it is different.
    pub(super) fn change_choice(
        &mut self,
        change: impl FnOnce(&mut PageChooser, &mut OptionsForm) -> bool,
    ) {
        if self.stage != Stage::Options {
            return;
        }
        if let (Some((_, chooser)), Some(form)) = (&mut self.chooser, &mut self.form)
            && change(chooser, form)
        {
            self.start_failure = None;
            self.changed(Changes::OPTIONS);
        }
    }

    /// Cuts the document before a page, from 0, or joins it again there. Gives what to say to who
    /// listens: how the page is now, which also tells why nothing changed, such as when it is not
    /// in the result.
    pub fn toggle_cut(&mut self, page: u32) -> Option<String> {
        if !self.can_cut() {
            return None;
        }
        let view = self.page(page as usize)?;
        if let Some(cut) = view.cut.filter(|cut| cut.can_change) {
            let name = if cut.is_made {
                "app.pages.join"
            } else {
                "app.pages.cut"
            };
            self.change_choice(|chooser, form| {
                chooser.change(form, name, None, |pages| pages.toggle_cut(page))
            });
        }
        Some(self.page(page as usize)?.label)
    }

    /// The document can be cut between its pages now.
    pub fn can_cut(&self) -> bool {
        let is_open = |one: &PageChooser| one.is_splitting() && one.is_open();
        self.stage == Stage::Options && self.page_chooser().is_some_and(is_open)
    }

    /// Where new pages go, for [`Desk::add`]: after those selected, or at the end.
    pub fn insert_position(&self, selected: &BTreeSet<PageId>) -> Option<usize> {
        let pages = self.page_editor()?.pages();
        let last = pages.iter().rposition(|page| selected.contains(&page.id))?;
        Some(last + 1)
    }

    /// Whether a command makes sense now, with some pages selected or none.
    pub fn can_do_with_pages(&self, command: PageCommand, has_selection: bool) -> bool {
        if self.stage != Stage::Options {
            return false;
        }
        let editor = self.page_editor();
        match command {
            PageCommand::RotateLeft
            | PageCommand::RotateRight
            | PageCommand::Duplicate
            | PageCommand::Delete
            | PageCommand::Earlier
            | PageCommand::Later => editor.is_some() && has_selection,
            PageCommand::Insert => editor.is_some(),
            PageCommand::Reset => editor.is_some_and(PageEditor::is_changed),
            PageCommand::Divide => self.can_cut() && has_selection,
        }
    }

    /// Does something with the pages selected. Gives what to say to who listens.
    pub fn do_with_pages(
        &mut self,
        command: PageCommand,
        ids: &BTreeSet<PageId>,
    ) -> Option<String> {
        if !self.can_do_with_pages(command, !ids.is_empty()) {
            return None;
        }
        let count = counted(self.lang, "app.pages", ids.len());
        let named = |desk: &Desk, key| format!("{}, {count}", desk.text(key, &[]));
        match command {
            PageCommand::RotateLeft => {
                self.edit_pages(|editor| editor.rotate(ids, -90));
                Some(named(self, "app.pages.rotate-left"))
            }
            PageCommand::RotateRight => {
                self.edit_pages(|editor| editor.rotate(ids, 90));
                Some(named(self, "app.pages.rotate-right"))
            }
            PageCommand::Duplicate => {
                self.edit_pages(|editor| editor.duplicate(ids, None));
                Some(named(self, "app.pages.duplicate"))
            }
            PageCommand::Delete => {
                let editor = self.page_editor()?;
                let first = editor
                    .pages()
                    .iter()
                    .position(|page| ids.contains(&page.id));
                self.edit_pages(|editor| editor.remove(ids));
                // Going on deleting must not need a new selection.
                let pages = self.page_editor()?.pages();
                if let Some(next) = pages.get(first?).or(pages.last()) {
                    let next = [next.id].into();
                    self.select_pages(next);
                }
                Some(named(self, "app.pages.delete"))
            }
            PageCommand::Earlier | PageCommand::Later => {
                let by = if command == PageCommand::Later { 1 } else { -1 };
                self.shift_pages(ids, by)
            }
            PageCommand::Reset => {
                self.edit_pages(PageEditor::reset);
                Some(self.text("app.pages.reset", &[]))
            }
            PageCommand::Divide => {
                let chosen = ids.iter().map(|id| id.0).collect();
                self.change_choice(|chooser, form| {
                    let divide = |pages: &mut PageSelection| pages.divide_around(&chosen);
                    chooser.change(form, "app.pages.divide", None, divide)
                });
                Some(named(self, "app.pages.divide"))
            }
            PageCommand::Insert => None,
        }
    }

    /// Moves some pages, together, some places later, or earlier when it is negative, such as by
    /// as many as there are in a row. Gives what to say to who listens.
    pub fn shift_pages(&mut self, ids: &BTreeSet<PageId>, by: isize) -> Option<String> {
        self.edit_pages(|editor| editor.shift(ids, by));
        self.place_of_pages(ids)
    }

    /// Moves some pages, together, before the one that is now at `position`, as when they are
    /// dropped there. Gives what to say to who listens.
    pub fn move_pages(&mut self, ids: &BTreeSet<PageId>, position: usize) -> Option<String> {
        self.edit_pages(|editor| editor.move_to(ids, position));
        self.place_of_pages(ids)
    }

    fn place_of_pages(&self, ids: &BTreeSet<PageId>) -> Option<String> {
        let pages = self
            .page_editor()
            .filter(|_| self.stage == Stage::Options)?;
        let pages = pages.pages();
        let position = pages.iter().position(|page| ids.contains(&page.id))?;
        Some(self.position_in_words(position, pages.len()))
    }

    /// Which pages are in the grid. `None` when it is not on screen.
    pub fn page_set(&self) -> Option<PageSet> {
        if let Some(chooser) = self.page_chooser() {
            return Some(PageSet::Chosen(chooser.file()));
        }
        let arranged = self.arranged.as_ref().filter(|_| self.shows_arranged);
        arranged.map(|arranged| PageSet::Arranged(arranged.number))
    }

    /// The person has selected these pages of the document being put together, and no others. To
    /// be called at every change: they are still selected after going to the results and back.
    /// For the tools that take a range see [`choose_pages`](Self::choose_pages).
    pub fn select_pages(&mut self, pages: BTreeSet<PageId>) {
        if self.shows_arranged
            && let Some(arranged) = &mut self.arranged
        {
            arranged.selected = pages;
        }
    }

    /// The pages selected in the grid, all of them: those chosen for the tool or, when a document
    /// is put together, those that the last change moved or made, or that the person has selected
    /// since then. A new document has none.
    pub fn pages_to_select(&self) -> BTreeSet<PageId> {
        if let Some(chooser) = self.page_chooser() {
            return chooser.pages().into_iter().map(PageId).collect();
        }
        let arranged = self.arranged.as_ref().filter(|_| self.shows_arranged);
        arranged.map_or_else(BTreeSet::new, |arranged| arranged.selected.clone())
    }
}

impl Arranged {
    /// After a change: selects the pages it moved or made. When there are none, such as after
    /// taking an insertion back, those selected before that are still there.
    pub fn select_touched(&mut self) {
        let touched = self.editor.touched();
        if touched.is_empty() {
            let present: BTreeSet<PageId> =
                self.editor.pages().iter().map(|page| page.id).collect();
            self.selected.retain(|page| present.contains(page));
        } else {
            self.selected = touched.clone();
        }
    }
}
