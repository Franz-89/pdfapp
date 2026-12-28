//! The pages chosen for a tool that takes a range.

use std::collections::BTreeSet;

use pdfapp_core::{OptionKind, OptionValue, ToolId, pages};

use super::PageSelection;
use crate::FileId;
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

    /// Changes the pages chosen, and the option with them. Returns whether they are others.
    pub(crate) fn change(
        &mut self,
        form: &mut OptionsForm,
        edit: impl FnOnce(&mut PageSelection),
    ) -> bool {
        let mut next = self.selection.clone();
        edit(&mut next);
        if !self.is_open || next == self.selection {
            return false;
        }
        let text = next.text();
        self.selection = next;
        self.known = Some(text.clone());
        form.set(self.key, text);
        true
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
