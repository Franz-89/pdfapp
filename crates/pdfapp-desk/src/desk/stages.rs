//! From the tools to the options, to the job, to the results, and back.

use pdfapp_core::{OptionValue, ToolId, ToolSpec, tools};

use super::Desk;
use crate::catalogue::{ToolGroup, ToolView, best_first, grouped, matches, view};
use crate::changes::{Changes, DeskEvent};
use crate::item::FileId;
use crate::options::{OptionView, OptionsForm};
use crate::words::counted;

/// Which panel is to be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Choosing a tool, with or without files.
    Tools,
    /// A tool is chosen: its options.
    Options,
    Running,
    Results,
}

impl Desk {
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// The tool chosen, if any.
    pub fn tool(&self) -> Option<ToolView> {
        self.tool.map(|tool| view(self.lang, tool.id))
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    /// What is typed in the search field. Searching while a tool is chosen is looking for the
    /// next one: for the results, if there are any.
    pub fn search_for(&mut self, typed: &str) {
        if self.stage == Stage::Running || typed == self.search {
            return;
        }
        if !typed.is_empty() {
            let has_created = |desk: &Desk| {
                let summary = desk.summary.as_ref();
                summary.is_some_and(|summary| !summary.created().is_empty())
            };
            if self.stage == Stage::Results && has_created(self) {
                self.continue_with_results();
            } else {
                while matches!(self.stage, Stage::Results | Stage::Options) {
                    self.go_back();
                }
            }
        }
        typed.clone_into(&mut self.search);
        self.changed(Changes::TOOLS);
    }

    /// The tools that take all the files on the desk and match the search: in their groups, or,
    /// while searching, in one list without a title, the best first.
    pub fn offered_tools(&self) -> Vec<ToolGroup> {
        let editor = (self.offers_editor && self.files.len() < 2).then(|| ToolId::Edit.spec());
        let offered: Vec<&ToolSpec> = editor
            .into_iter()
            .chain(tools())
            .filter(|tool| self.files.iter().all(|&id| self.is_taken_by(tool, id)))
            .filter(|tool| matches(view(self.lang, tool.id), &self.search))
            .collect();
        if self.search.trim().is_empty() {
            grouped(self.lang, &offered)
        } else {
            best_first(self.lang, &offered, &self.search)
        }
    }

    /// Chooses a tool, also instead of another. The files that it does not take are left out,
    /// and it is told. When it takes none of them nothing changes, and that is told; choosing the
    /// tool whose options are already on screen keeps what was chosen in them.
    pub fn choose(&mut self, tool: ToolId) {
        let is_open = self.stage == Stage::Options && self.tool.is_some_and(|now| now.id == tool);
        if self.stage == Stage::Running || is_open {
            return;
        }
        if tool == ToolId::Edit && self.files.len() > 1 {
            return self.tell_one_document();
        }
        let is_taken = |id: &FileId| self.is_taken_by(tool.spec(), *id);
        if !self.files.is_empty() && !self.files.iter().any(is_taken) {
            let name = view(self.lang, tool).name;
            let message = self.text("app.choose.none", &[name]);
            self.events.push(DeskEvent::Skipped { message });
            return;
        }
        let spec = tool.spec();
        let (kept, left): (Vec<FileId>, Vec<FileId>) = self
            .files
            .iter()
            .partition(|&&id| self.is_taken_by(spec, id));
        if self.asks_before_losing(&kept, move |desk| desk.choose(tool)) {
            return;
        }
        if self.stage == Stage::Results {
            self.leave_results();
        }
        self.files = kept;
        self.tool = Some(spec);
        self.start_failure = None;
        self.form = Some(OptionsForm::new(tool, &self.preferences.options(tool)));
        self.form_number += 1;
        self.search.clear();
        self.stage = Stage::Options;
        self.to_select.clear();
        if !left.is_empty() {
            self.undo.clear();
            self.drop_arranged_without(&left);
            self.forget(&left);
            let message = counted(self.lang, "app.skipped", left.len());
            self.events.push(DeskEvent::Skipped { message });
        }
        self.tell_changes();
        self.changed(Changes::STAGE | Changes::FILES | Changes::OPTIONS | Changes::TOOLS);
        self.look_again();
        self.follow_editor();
    }

    /// One step back: from the results to the options, from the options to the tools.
    pub fn go_back(&mut self) {
        match self.stage {
            Stage::Tools | Stage::Running => return,
            Stage::Results => {
                self.leave_results();
                self.stage = Stage::Options;
            }
            Stage::Options => {
                self.tool = None;
                self.form = None;
                self.stage = Stage::Tools;
            }
        }
        self.start_failure = None;
        self.changed(Changes::STAGE | Changes::FILES | Changes::OPTIONS | Changes::TOOLS);
        self.follow_editor();
    }

    pub fn can_go_back(&self) -> bool {
        matches!(self.stage, Stage::Options | Stage::Results)
    }

    /// The results become the files for another tool.
    pub fn continue_with_results(&mut self) {
        let Some(summary) = &self.summary else { return };
        if self.stage != Stage::Results || summary.created().is_empty() {
            return;
        }
        if self.asks_first_and_stays(Desk::continue_with_results) {
            return;
        }
        // Not the originals that failed: they may be beside the results.
        let next: Vec<FileId> = self
            .results
            .iter()
            .filter(|id| !self.files.contains(id))
            .copied()
            .collect();
        let before = std::mem::replace(&mut self.files, next);
        self.results.clear();
        self.summary = None;
        self.start_afresh(&before);
        self.tool = None;
        self.form = None;
        self.search.clear();
        self.stage = Stage::Tools;
        self.changed(Changes::STAGE | Changes::FILES | Changes::OPTIONS | Changes::TOOLS);
    }

    /// The files of before have had their turn: nothing of them is to come back.
    pub(super) fn start_afresh(&mut self, before: &[FileId]) {
        self.untold = None;
        self.undo.clear();
        self.to_select.clear();
        self.drop_arranged();
        self.start_failure = None;
        self.forget(before);
    }

    /// The results are no longer shown. The files they come from stay.
    pub(super) fn leave_results(&mut self) {
        for id in &self.files {
            if let Some(item) = self.items.get_mut(id) {
                item.job_failure = None;
            }
        }
        let results = std::mem::take(&mut self.results);
        let gone: Vec<FileId> = results
            .into_iter()
            .filter(|id| !self.files.contains(id))
            .collect();
        self.forget(&gone);
        self.summary = None;
    }

    // ------------------------------------------------------------------------------ the options

    /// The options of the tool chosen, for the tools that have any: those to show now, with
    /// their values and what is wrong with them.
    pub fn options(&self) -> Vec<OptionView> {
        self.form
            .as_ref()
            .map(|form| form.view(self.lang, self.only_page_count()))
            .unwrap_or_default()
    }

    /// The value of an option, for a control that is not a text field.
    pub fn set_option(&mut self, key: &str, value: impl Into<OptionValue>) {
        self.edit_form(|form| form.set(key, value));
    }

    /// What was typed in the field of an option, whatever its kind: also a password.
    pub fn type_option(&mut self, key: &str, typed: &str) {
        let chosen = match (&self.chooser, &self.form) {
            (Some((_, chooser)), Some(form)) => chooser.before_typing(key, form),
            _ => None,
        };
        let is_other = self.edit_form(|form| form.type_text(key, typed));
        if let (Some(before), Some((_, chooser))) = (chosen, &mut self.chooser)
            && is_other
        {
            chooser.typed(before);
        }
    }

    /// Returns whether something is different.
    fn edit_form(&mut self, edit: impl FnOnce(&mut OptionsForm) -> bool) -> bool {
        let is_other = self.stage == Stage::Options && self.form.as_mut().is_some_and(edit);
        if is_other {
            self.start_failure = None;
            self.changed(Changes::OPTIONS);
        }
        is_other
    }

    /// The number of pages, when there is one document: then the pages typed can be checked at
    /// once.
    pub(super) fn only_page_count(&self) -> Option<u32> {
        match self.files.as_slice() {
            [file] => self.items[file].document().map(|one| one.page_count()),
            _ => None,
        }
    }
}
