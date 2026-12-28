//! The pages chosen for a tool that takes a range.

use std::collections::BTreeSet;

use pdfapp_core::{OptionKind, OptionValue, ToolId, pages};

use super::PageSelection;
use crate::FileId;
use crate::history::History;
use crate::options::OptionsForm;

/// The pages chosen in one document for a tool that takes a range. The text in the options and
/// the pages in the grid are always the same thing: whichever changes, the other follows.
#[derive(Debug)]
pub struct PageChooser {
    file: FileId,
    count: u32,
    tool: ToolId,
    /// The option with the range.
    key: &'static str,
    selection: PageSelection,
    /// The text that `selection` comes from.
    known: Option<String>,
    is_open: bool,
    /// What was chosen before each change. The person sees the pages, and not the document that
    /// was added before them: it is these that undo takes back.
    history: History<Choice>,
    /// The last change is still going on: what comes next is a part of it.
    ongoing: Option<Ongoing>,
}

/// What was chosen at some moment. The cuts are not all in the text.
#[derive(Clone, Debug)]
pub(crate) struct Choice {
    text: String,
    selection: PageSelection,
}

/// A change made of many little ones, which is one for undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ongoing {
    Typing,
    /// A rectangle that selects.
    Sweep,
}

impl PageChooser {
    /// `None` when the tool does not choose pages.
    pub fn new(file: FileId, count: u32, form: &OptionsForm) -> Option<PageChooser> {
        let is_range = |kind| matches!(kind, OptionKind::PageRange { .. });
        let option = form.tool().options.iter().find(|one| is_range(one.kind))?;
        let mut chooser = PageChooser {
            file,
            count,
            tool: form.tool().id,
            key: option.key,
            selection: PageSelection::new(count, Vec::new()),
            known: None,
            is_open: false,
            history: History::default(),
            ongoing: None,
        };
        chooser.refresh(form);
        Some(chooser)
    }

    pub fn file(&self) -> FileId {
        self.file
    }

    pub fn page_count(&self) -> u32 {
        self.count
    }

    pub fn selection(&self) -> &PageSelection {
        &self.selection
    }

    /// Each part of the range is a file.
    pub fn is_splitting(&self) -> bool {
        self.tool == ToolId::Split
    }

    /// The pages can be chosen now: with "every so many pages" there is nothing to choose.
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Reads again what is in the options.
    pub fn refresh(&mut self, form: &OptionsForm) {
        self.is_open = form.visible().any(|option| option.key == self.key);
        if !self.is_open {
            let parts = match form.value("every") {
                Some(&OptionValue::Int(size)) if size > 0 => self.every(size),
                _ => Vec::new(),
            };
            self.selection = PageSelection::new(self.count, parts);
            self.known = None;
            return;
        }
        let typed = form.text(self.key);
        if self.known.as_deref() == Some(typed) {
            return;
        }
        self.known = Some(typed.to_owned());
        // While something wrong is being typed, nothing is chosen: the options say what to
        // correct.
        let parts = pages::parse_groups(typed, self.count).unwrap_or_default();
        // Not a new selection, or the cuts already made would be forgotten.
        if parts != self.selection.parts() {
            self.selection = PageSelection::new(self.count, parts);
        }
    }

    fn every(&self, size: i64) -> Vec<std::ops::RangeInclusive<u32>> {
        let size = u32::try_from(size).unwrap_or(u32::MAX);
        (0..self.count)
            .step_by(size as usize)
            .map(|start| start..=start.saturating_add(size - 1).min(self.count - 1))
            .collect()
    }

    /// Changes the pages chosen, and the option with them. Returns whether they are others. `name`
    /// is the key of the text for undo.
    pub(crate) fn change(
        &mut self,
        form: &mut OptionsForm,
        name: &'static str,
        ongoing: Option<Ongoing>,
        edit: impl FnOnce(&mut PageSelection),
    ) -> bool {
        let mut next = self.selection.clone();
        edit(&mut next);
        if !self.is_open || next == self.selection {
            return false;
        }
        let before = self.now(form);
        self.did(name, ongoing, before);
        let text = next.text();
        self.selection = next;
        self.known = Some(text.clone());
        form.set(self.key, text);
        true
    }

    fn did(&mut self, name: &'static str, ongoing: Option<Ongoing>, before: Choice) {
        if ongoing.is_none() || self.ongoing != ongoing {
            self.history.did(name, before);
        }
        self.ongoing = ongoing;
    }

    fn now(&self, form: &OptionsForm) -> Choice {
        Choice {
            text: form.text(self.key).to_owned(),
            selection: self.selection.clone(),
        }
    }

    /// What is chosen now, if an option is the one with the pages: to call before it is typed.
    pub(crate) fn before_typing(&self, key: &str, form: &OptionsForm) -> Option<Choice> {
        (self.is_open && key == self.key).then(|| self.now(form))
    }

    /// The option has been typed.
    pub(crate) fn typed(&mut self, before: Choice) {
        self.did("app.pages.choose", Some(Ongoing::Typing), before);
    }

    /// The rectangle is over: another one is another change.
    pub(crate) fn end_sweep(&mut self) {
        self.ongoing = None;
    }

    /// Takes back what the rectangle has chosen, as if it had never been. Returns whether there
    /// was something.
    pub(crate) fn give_up_sweep(&mut self, form: &mut OptionsForm) -> bool {
        if self.ongoing != Some(Ongoing::Sweep) {
            return false;
        }
        let before = self.history.give_up();
        self.restore(form, before)
    }

    pub(crate) fn undo(&mut self, form: &mut OptionsForm) -> bool {
        let now = self.now(form);
        let before = self.is_open.then(|| self.history.undo(now)).flatten();
        self.restore(form, before)
    }

    pub(crate) fn redo(&mut self, form: &mut OptionsForm) -> bool {
        let now = self.now(form);
        let after = self.is_open.then(|| self.history.redo(now)).flatten();
        self.restore(form, after)
    }

    fn restore(&mut self, form: &mut OptionsForm, choice: Option<Choice>) -> bool {
        self.ongoing = None;
        let Some(Choice { text, selection }) = choice else {
            return false;
        };
        self.selection = selection;
        self.known = Some(text.clone());
        form.set(self.key, text);
        true
    }

    /// The key of the text for what undo would take back.
    pub(crate) fn undo_name(&self) -> Option<&'static str> {
        self.history.undo_name().filter(|_| self.is_open)
    }

    pub(crate) fn redo_name(&self) -> Option<&'static str> {
        self.history.redo_name().filter(|_| self.is_open)
    }

    /// How a page will be turned, clockwise.
    pub fn angle_of(&self, page: u32, form: &OptionsForm) -> u16 {
        // No pages means all of them, but not while there is a mistake.
        let is_turned =
            form.text(self.key).trim().is_empty() || self.selection.part_of(page).is_some();
        if is_turned { form.angle() } else { 0 }
    }

    /// The pages chosen, from 0.
    pub fn pages(&self) -> BTreeSet<u32> {
        self.selection.pages()
    }
}
