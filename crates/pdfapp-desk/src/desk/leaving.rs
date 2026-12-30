//! What was added to a document and is in no file yet is never lost without a question, and there
//! is one question for all the ways of leaving it: closing the window, removing the document, undoing
//! its addition, going on with the results, and whatever else takes the document away.
//!
//! A command that would do it calls [`Desk::asks_first`] with itself: it is done after the answer.

use std::collections::BTreeSet;

use pdfapp_core::{ToolId, ToolSpec};

use super::{Desk, Stage};
use crate::changes::Changes;
use crate::item::FileId;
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
    /// Saves, and when the file is made goes on with what was asked. If it cannot be made nothing
    /// else happens, and the results say why.
    Save,
    /// Goes on. What was added is lost.
    Discard,
    /// As if nothing had been asked.
    Stay,
}

type Then = Box<dyn FnOnce(&mut Desk)>;

pub(super) struct Leaving {
    then: Then,
    is_saving: bool,
    /// Where to go back to after saving, to do it from there.
    from: Option<Place>,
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
            .is_none_or(|leaving| leaving.is_saving)
        {
            return None;
        }
        let editor = self.editor.as_ref()?;
        let name = self.items.get(&editor.file()).map(crate::item::Item::name);
        let reason = editor.is_outdated().then(|| editor.outdated_text());
        let text = |key: &str| self.text(key, &[]);
        Some(LeaveQuestion {
            title: self.text("app.editor.unsaved.title", &[&name.unwrap_or_default()]),
            can_save: reason.is_none(),
            detail: reason.unwrap_or_else(|| text("app.editor.unsaved.detail")),
            save: text("app.editor.unsaved.save"),
            discard: text("app.editor.unsaved.discard"),
            stay: text("app.action.cancel"),
        })
    }

    pub fn answer_leaving(&mut self, answer: LeaveAnswer) {
        let can_save = self.leave_question().map(|question| question.can_save);
        let Some(can_save) = can_save else { return };
        match answer {
            LeaveAnswer::Save if !can_save => return,
            LeaveAnswer::Save => {
                if let Some(leaving) = &mut self.leaving {
                    leaving.is_saving = true;
                }
            }
            LeaveAnswer::Discard => {
                self.close_editor();
                if let Some(leaving) = self.leaving.take() {
                    (leaving.then)(self);
                }
                self.update_editor();
            }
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
        self.asks(true, Box::new(then))
    }

    /// The same for what is done beside the results of the saving.
    pub(super) fn asks_first_and_stays(&mut self, then: impl FnOnce(&mut Desk) + 'static) -> bool {
        self.asks(false, Box::new(then))
    }

    fn asks(&mut self, goes_back: bool, then: Then) -> bool {
        if !self.has_unsaved_edits() {
            return false;
        }
        // One question at a time: it is the first that has to be answered.
        if self.leaving.is_none() {
            let from = goes_back.then(|| Place {
                stage: self.stage,
                tool: self.tool,
                form: self.form.clone(),
            });
            self.leaving = Some(Leaving {
                then,
                is_saving: false,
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

    /// After an answer to save: saves, waits, and at the end does what was asked.
    pub(super) fn go_on_leaving(&mut self) {
        if self
            .leaving
            .as_ref()
            .is_none_or(|leaving| !leaving.is_saving)
        {
            return;
        }
        let is_loading = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.is_loading());
        if self.stage == Stage::Running || is_loading {
            return;
        }
        if self.has_unsaved_edits() {
            if self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.is_outdated())
            {
                // Of a document that has changed meanwhile.
                return self.give_up_leaving();
            }
            return self.save_edits();
        }
        let Some(leaving) = self.leaving.take() else {
            return;
        };
        if let Some(from) = leaving.from {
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
        (leaving.then)(self);
    }

    /// The file could not be made: what was added is still here, and so is the person.
    pub(super) fn give_up_leaving(&mut self) {
        if self
            .leaving
            .as_ref()
            .is_some_and(|leaving| leaving.is_saving)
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
