//! What was added to a document and is in no file yet is never lost without a question, and there
//! is one question for all the ways of leaving it: closing the window, removing the document, undoing
//! its addition, going on with the results, and whatever else takes the document away.
//!
//! A command that would do it calls [`Desk::asks_first`] with itself: it is done after the answer.
//! It lives and dies with the question: when there is nothing to lose any more, both go.
//!
//! An answer to save is worth one saving, whatever remains after it: see [`Step`].

use std::collections::BTreeSet;

use pdfapp_core::{ToolId, ToolSpec};

use super::{Desk, Stage};
use crate::changes::Changes;
use crate::editor::Editor;
use crate::item::{FileId, State};
use crate::options::OptionsForm;

/// What to ask before something that would lose what was added. See [`Desk::leave_question`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaveQuestion {
    pub title: String,
    pub detail: String,
    /// The three buttons. The first is the usual one, and Escape is the last.
    pub save: String,
    /// It cannot be saved as it is: `detail` says why.
    pub can_save: bool,
    pub discard: String,
    pub stay: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LeaveAnswer {
    /// Saves once, and when the file is made goes on with what was asked: without what could not be
    /// in it, as the question said. If the file cannot be made, or the person stops it, nothing else
    /// happens, and the results say why. What is added while it is being saved is asked about.
    Save,
    /// Goes on. What was added is lost.
    Discard,
    /// As if nothing had been asked.
    Stay,
}

type Then = Box<dyn FnOnce(&mut Desk)>;

pub(super) struct Leaving {
    then: Then,
    step: Step,
    /// How many objects the question said that cannot be saved.
    told_lost: usize,
    /// Where to go back to after saving, to do it from there.
    from: Option<Place>,
}

/// Each goes to the next one, and only [`Step::Asking`] is come back to: with one answer there is one
/// saving at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The question is on screen.
    Asking,
    /// It will be saved, after the images still on their way and the job in progress, which may be
    /// saving it already.
    Waiting,
    /// The job in progress is the one that was waited for.
    Saving,
    /// It has made its file.
    Saved,
}

/// What was on screen.
struct Place {
    stage: Stage,
    tool: Option<&'static ToolSpec>,
    form: Option<OptionsForm>,
}

impl Desk {
    /// The question to ask now, with [`Changes::QUESTION`] when it comes and when it goes away. It is
    /// about something that the person asked for and that would lose what they added to a document:
    /// it has not been done yet. Answer with [`Desk::answer_leaving`].
    pub fn leave_question(&self) -> Option<LeaveQuestion> {
        if self
            .leaving
            .as_ref()
            .is_none_or(|leaving| leaving.step != Step::Asking)
        {
            return None;
        }
        let editor = self.editor.as_ref()?;
        let name = self.items.get(&editor.file()).map(crate::item::Item::name);
        let text = |key: &str| self.text(key, &[]);
        let missing = self.why_not_saved();
        let is_wanted = editor.has_new() || editor.is_loading();
        let can_save = !editor.is_outdated() && missing.is_none() && is_wanted;
        let lost = editor.lost_text();
        let detail = if editor.is_outdated() {
            Some(editor.outdated_text())
        } else if let Some(missing) = missing {
            Some(format!("{missing}\n{}", text("app.editor.unsaved.detail")))
        } else if can_save || lost.is_none() {
            Some(text("app.editor.unsaved.detail"))
        } else {
            None
        };
        let lines: Vec<String> = detail.into_iter().chain(lost).collect();
        Some(LeaveQuestion {
            title: self.text("app.editor.unsaved.title", &[&name.unwrap_or_default()]),
            can_save,
            detail: lines.join("\n"),
            save: text("app.editor.unsaved.save"),
            discard: text("app.editor.unsaved.discard"),
            stay: text("app.action.cancel"),
        })
    }

    /// The document being edited cannot be read any more, so no copy of it can be made: it was deleted, or
    /// has a password now.
    fn why_not_saved(&self) -> Option<String> {
        let item = self.items.get(&self.editor.as_ref()?.file())?;
        match &item.state {
            State::Failed(error) => Some(error.message(self.lang)),
            State::Locked => Some(self.text("error.password-required", &[])),
            _ => None,
        }
    }

    pub fn answer_leaving(&mut self, answer: LeaveAnswer) {
        let can_save = self.leave_question().map(|question| question.can_save);
        let Some(can_save) = can_save else { return };
        match answer {
            LeaveAnswer::Save if !can_save => return,
            LeaveAnswer::Save => {
                let told_lost = self.editor.as_ref().map_or(0, Editor::lost);
                if let Some(leaving) = &mut self.leaving {
                    leaving.step = Step::Waiting;
                    leaving.told_lost = told_lost;
                }
            }
            LeaveAnswer::Discard => self.leave_without_the_rest(),
            LeaveAnswer::Stay => self.leaving = None,
        }
        self.changed(Changes::QUESTION);
        self.go_on_leaving();
    }

    /// Something that the person asked for waits for an answer, or for the file to be saved. When it
    /// is no longer so, without [`DeskEvent::CanClose`](crate::DeskEvent::CanClose), a window that
    /// was closing stays open.
    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// Whether to stop here, because there is something to ask before: `then` is done after the
    /// answer.
    pub(super) fn asks_first(&mut self, then: impl FnOnce(&mut Desk) + 'static) -> bool {
        self.asks(true, false, Box::new(then))
    }

    /// The same for what is done beside the results of the saving.
    pub(super) fn asks_first_and_stays(&mut self, then: impl FnOnce(&mut Desk) + 'static) -> bool {
        self.asks(false, false, Box::new(then))
    }

    /// The same for [`Desk::close`], which wins over what was asked before.
    pub(super) fn asks_before_closing(&mut self) -> bool {
        self.asks(false, true, Box::new(Desk::close))
    }

    fn asks(&mut self, goes_back: bool, is_closing: bool, then: Then) -> bool {
        if !self.has_unsaved_edits() {
            return false;
        }
        // One question at a time, and one saving: only what comes after them can change.
        if let Some(leaving) = &mut self.leaving {
            if is_closing {
                leaving.then = then;
                leaving.from = None;
            }
        } else {
            let goes_back = goes_back && self.stage != Stage::Running;
            let from = goes_back.then(|| Place {
                stage: self.stage,
                tool: self.tool,
                form: self.form.clone(),
            });
            self.leaving = Some(Leaving {
                then,
                step: Step::Asking,
                told_lost: 0,
                from,
            });
            self.changed(Changes::QUESTION);
        }
        true
    }

    /// These files are about to leave the desk.
    pub(super) fn asks_before_losing(
        &mut self,
        stays: &[FileId],
        then: impl FnOnce(&mut Desk) + 'static,
    ) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| !stays.contains(&editor.file())) && self.asks_first(then)
    }

    /// Without anything to lose any more, because it was undone or saved or the document is closed,
    /// there is no question, and what waited for its answer is not done.
    pub(super) fn check_leaving(&mut self) {
        let is_asking = self
            .leaving
            .as_ref()
            .is_some_and(|leaving| leaving.step == Step::Asking);
        if is_asking && !self.has_unsaved_edits() {
            self.leaving = None;
            self.changed(Changes::QUESTION);
        }
    }

    /// After an answer to save: waits, saves once, and at the end does what was asked.
    pub(super) fn go_on_leaving(&mut self) {
        self.check_leaving();
        let Some(leaving) = &self.leaving else { return };
        let (step, told_lost) = (leaving.step, leaving.told_lost);
        let editor = self.editor.as_ref();
        let is_loading = editor.is_some_and(Editor::is_loading);
        let is_outdated = editor.is_some_and(Editor::is_outdated);
        let has_new = editor.is_some_and(Editor::has_new);
        // The file is being read again: whether it can be saved is known in a moment.
        let is_reading = self.is_reopening()
            || editor.is_some_and(|editor| {
                let item = self.items.get(&editor.file());
                item.is_some_and(|item| item.state == State::Checking)
            });
        let has_more = has_new || is_loading || editor.map_or(0, Editor::lost) > told_lost;
        match step {
            Step::Asking | Step::Saving => {}
            Step::Waiting if self.stage == Stage::Running || is_loading || is_reading => {}
            // It could be saved when the person answered, and now it cannot: the question says why.
            Step::Waiting if has_new && !is_outdated && self.why_not_saved().is_some() => {
                self.leaving_is_at(Step::Asking);
                self.changed(Changes::QUESTION);
            }
            // Of a document that has changed meanwhile.
            Step::Waiting if is_outdated && has_new => self.give_up_leaving(),
            Step::Waiting if has_new => {
                self.leaving_is_at(Step::Saving);
                self.save_edits();
                if self.stage != Stage::Running {
                    self.give_up_leaving();
                }
            }
            // Something was added meanwhile, that nobody has been asked about.
            Step::Waiting | Step::Saved if has_more => {
                self.leaving_is_at(Step::Asking);
                self.changed(Changes::QUESTION);
            }
            // The job that was in progress has saved it.
            Step::Waiting | Step::Saved => self.leave(),
        }
    }

    fn leaving_is_at(&mut self, step: Step) {
        if let Some(leaving) = &mut self.leaving {
            leaving.step = step;
        }
    }

    /// The file is made: what was asked can be done, from where it was asked.
    fn leave(&mut self) {
        let from = self
            .leaving
            .as_mut()
            .and_then(|leaving| leaving.from.take());
        if let Some(from) = from {
            self.tool = from.tool;
            self.form = from.form;
            self.form_number += 1;
            if from.stage != Stage::Results {
                self.leave_results();
                self.stage = from.stage;
            }
            self.changed(Changes::STAGE | Changes::FILES | Changes::OPTIONS | Changes::TOOLS);
        }
        self.changed(Changes::QUESTION);
        if self.has_unsaved_edits() {
            // What could not be in the file, as the question said.
            self.leave_without_the_rest();
        } else if let Some(leaving) = self.leaving.take() {
            (leaving.then)(self);
        }
    }

    /// Does what was asked, and what is in no file is lost.
    fn leave_without_the_rest(&mut self) {
        let leaving = self.leaving.take();
        self.close_editor();
        if let Some(leaving) = leaving {
            (leaving.then)(self);
        }
        self.update_editor();
    }

    /// The job that was saving the edits has ended. When the file could not be made they are still
    /// here, and so is the person.
    pub(super) fn leaving_has_saved(&mut self, is_saved: bool) {
        let step = self.leaving.as_ref().map(|leaving| leaving.step);
        match step {
            Some(Step::Saving) if is_saved => self.leaving_is_at(Step::Saved),
            _ if !is_saved => self.give_up_leaving(),
            _ => {}
        }
    }

    pub(super) fn give_up_leaving(&mut self) {
        if self
            .leaving
            .as_ref()
            .is_some_and(|leaving| leaving.step != Step::Asking)
        {
            self.leaving = None;
            self.changed(Changes::QUESTION);
        }
    }

    /// Saves from wherever the person is.
    fn save_edits(&mut self) {
        if self.stage == Stage::Results {
            self.leave_results();
        }
        if !self.is_editing() {
            let edit = ToolId::Edit;
            self.tool = Some(edit.spec());
            self.form = Some(OptionsForm::new(edit, &self.preferences.options(edit)));
            self.form_number += 1;
        }
        self.stage = Stage::Options;
        self.launch();
    }
}

/// The files that would remain without these.
pub(super) fn without(files: &[FileId], ids: &BTreeSet<FileId>) -> Vec<FileId> {
    let rest = files.iter().filter(|id| !ids.contains(id));
    rest.copied().collect()
}
