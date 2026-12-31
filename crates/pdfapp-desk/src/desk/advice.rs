//! What is missing to start, and what to know before.

use pdfapp_core::{ErrorCode, ToolId, ToolSpec, texts};

use super::arranging::takes_pages;
use super::{Desk, Stage};
use crate::item::{FileId, Item, State};
use crate::words::counted;

/// Something to know before starting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advice {
    pub kind: AdviceKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdviceKind {
    /// Some files could not be opened. It goes with a button for [`Desk::retry`].
    Failed,
    /// Some files need their password. It goes with a button for [`Desk::ask_passwords`].
    Locked,
    Damaged,
    Signed,
    PasswordLost,
    /// The job could not start, or cannot with these files, or some file has changed.
    NotStarted,
}

impl AdviceKind {
    /// The key of the text for the button that goes with it.
    pub fn action(self) -> Option<&'static str> {
        match self {
            AdviceKind::Failed => Some("app.action.retry"),
            AdviceKind::Locked => Some("app.action.enter-password"),
            _ => None,
        }
    }
}

impl Desk {
    /// What is missing to start, or `None`.
    pub fn what_is_missing(&self) -> Option<String> {
        let tool = self.tool?;
        if self.is_adding_slow() {
            return Some(self.text("app.adding", &[]));
        }
        if self.files.is_empty() {
            // Some are on their way.
            return (!self.is_adding()).then(|| self.text("app.needs.files", &[]));
        }
        if self.files.len() < tool.min_files {
            let min = tool.min_files.to_string();
            return Some(self.text("error.too-few-files", &[&min]));
        }
        if let Some(refused) = self.form_without_pages(tool) {
            return Some(refused);
        }
        if let Some(editor) = self.page_editor() {
            if editor.pages().is_empty() {
                return Some(self.text("app.pages.none", &[]));
            }
            if !editor.is_worth_saving() {
                return Some(self.text("app.pages.unchanged", &[]));
            }
        }
        if let Some(max) = tool.max_files.filter(|&max| self.files.len() > max) {
            return Some(self.text("error.too-many-files", &[&max.to_string()]));
        }
        if self.is_editing()
            && let Some(missing) = self.edits_missing()
        {
            return Some(missing);
        }
        // An option filled in badly says it by itself, beside its field.
        let empty = || {
            let option = self.form.as_ref()?.missing()?;
            let label = texts::option_label(self.lang, tool.id, option.key);
            Some(self.text("app.needs.option", &[label]))
        };
        self.refusal_of_only_file(tool).or_else(empty)
    }

    /// With more files the results tell it, one by one.
    fn refusal_of_only_file(&self, tool: &ToolSpec) -> Option<String> {
        match self.files.as_slice() {
            [file] => self.refusal(&self.items[file], tool),
            _ => None,
        }
    }

    /// The files that give pages to the result, or whose pages are changed.
    fn used_files(&self) -> Vec<FileId> {
        match self.page_editor() {
            Some(editor) => editor.request().0,
            None => self.files.clone(),
        }
    }

    /// A form that only Adobe Acrobat shows has no pages of its own to take or to change. To say so only in the
    /// end would cost the person all that they did in the meantime.
    fn form_without_pages(&self, tool: &ToolSpec) -> Option<String> {
        let takes_real_pages = matches!(
            tool.id,
            ToolId::Edit | ToolId::Merge | ToolId::Organize | ToolId::Split | ToolId::Extract
        );
        if !takes_real_pages {
            return None;
        }
        let used = self.used_files();
        let is_refused = |file: &Item| file.document().is_some_and(|one| one.needs_adobe);
        let refused = self.those(&used).find(|(_, file)| is_refused(file));
        let (_, refused) = refused?;
        let words = self.text(&format!("error.{}", ErrorCode::UnsupportedForm), &[]);
        match used.len() {
            1 => Some(words),
            // One of them is enough to stop a job with all of them. Otherwise the others have their results.
            _ if self.is_ordered() => Some(format!("{}: {words}", refused.name())),
            _ => None,
        }
    }

    /// Why a tool can do nothing with a file, when what is known of it already says so.
    fn refusal(&self, file: &Item, tool: &ToolSpec) -> Option<String> {
        let message = |code: ErrorCode| self.text(&format!("error.{code}"), &[]);
        let is_encrypted = file.document().map(|document| document.encrypted);
        match (tool.id, &file.state) {
            (ToolId::Repair, _) => None,
            (_, State::Failed(error)) => Some(error.message(self.lang)),
            (ToolId::Protect, State::Locked) => Some(message(ErrorCode::AlreadyProtected)),
            (ToolId::Protect, _) if is_encrypted == Some(true) => {
                Some(message(ErrorCode::AlreadyProtected))
            }
            (ToolId::Unlock, _) if is_encrypted == Some(false) => {
                Some(message(ErrorCode::NotProtected))
            }
            _ => None,
        }
    }

    /// The job can start. With a document in the editor also from beside the results, where saving
    /// again makes another file.
    pub fn can_run(&self) -> bool {
        let is_ready = |form: &crate::options::OptionsForm| form.is_ready(self.only_page_count());
        // The pages of what is on the desk, and not a list made for something else.
        let has_pages = self.page_editor().is_some();
        let is_place =
            self.stage == Stage::Options || self.stage == Stage::Results && self.is_editing();
        is_place
            && (has_pages || !self.tool.is_some_and(takes_pages))
            && (self.editor.is_some() || !self.is_editing())
            && self.form.as_ref().is_some_and(is_ready)
            && !self.is_checking()
            && !self.is_adding()
            && !self.is_inserting()
            && !self.is_reopening()
            && self.what_is_missing().is_none()
    }

    /// What to know about the files before starting.
    pub fn advice(&self) -> Vec<Advice> {
        let (Stage::Options, Some(tool), Some(form)) = (self.stage, self.tool, &self.form) else {
            return Vec::new();
        };
        let mut advice = Vec::new();
        let mut add = |kind, message| advice.push(Advice { kind, message });

        let refusal = self.refusal_of_only_file(tool);
        let files = || self.those(&self.files);
        let failed = files().filter(|(_, item)| item.is_failed()).count();
        // To repair a file it does not have to open.
        if failed > 0 && tool.id != ToolId::Repair {
            let count = || counted(self.lang, "app.advice.failed", failed);
            add(AdviceKind::Failed, refusal.clone().unwrap_or_else(count));
        }
        let locked = self.locked_files().len();
        // Asking for a password that would be of no use is only a waste of time.
        if locked > 0 && refusal.is_none() {
            let message = counted(self.lang, "app.advice.locked", locked);
            add(AdviceKind::Locked, message);
        }
        if let Some(message) = self.form_without_pages(tool) {
            add(AdviceKind::NotStarted, message);
        }
        let used = self.used_files();
        let documents = || self.those(&used).filter_map(|(_, item)| item.document());
        let damaged = documents().filter(|document| document.damaged).count();
        if damaged > 0 && tool.id != ToolId::Repair {
            let message = counted(self.lang, "app.advice.damaged", damaged);
            add(AdviceKind::Damaged, message);
        }
        let signed = documents().filter(|document| document.signed).count();
        // Making images of a signed file says nothing about the signature.
        if signed > 0 && self.makes_documents() {
            let message = counted(self.lang, "app.advice.signed", signed);
            add(AdviceKind::Signed, message);
        }
        let mut options = tool.options.iter();
        let can_set_password =
            options.any(|option| option.kind == pdfapp_core::OptionKind::Password);
        if self.is_ordered()
            && can_set_password
            && form.new_password().is_none()
            && documents().any(|document| document.encrypted)
        {
            let message = self.text("app.advice.password-lost", &[]);
            add(AdviceKind::PasswordLost, message);
        }
        advice
    }

    /// The notes above the button that starts: the advice, and why the job could not start.
    pub fn notes(&self) -> Vec<Advice> {
        let mut notes = self.advice();
        if let (Stage::Options, Some(message)) = (self.stage, &self.start_failure) {
            notes.push(Advice {
                kind: AdviceKind::NotStarted,
                message: message.clone(),
            });
        }
        notes
    }

    /// The line under the button that starts: what is missing, unless a note already says it.
    pub fn needs(&self) -> Option<String> {
        let missing = self.what_is_missing()?;
        let mut advice = self.advice().into_iter();
        (!advice.any(|one| one.message == missing)).then_some(missing)
    }

    /// The title and the line under it for a desk without files.
    pub fn empty_words(&self) -> (&'static str, &'static str) {
        let title = match self.tool.map(|tool| tool.accepts) {
            Some(accepts) if accepts.pdf && !accepts.images => "app.empty.pdf",
            Some(accepts) if accepts.images && !accepts.pdf => "app.empty.images",
            _ => "app.empty.any",
        };
        (
            texts::get(self.lang, title),
            texts::get(self.lang, "app.empty.detail"),
        )
    }
}
