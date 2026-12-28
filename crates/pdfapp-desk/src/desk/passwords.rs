//! Asking for the passwords and trying them. They are kept only in memory, and only while
//! their file is here.

use pdfapp_core::{InputFile, Secret};

use super::Desk;
use crate::background::Urgency;
use crate::changes::DeskEvent;
use crate::item::{FileId, Opened, State};

/// The question that is open: one at a time.
#[derive(Clone, Copy)]
pub(super) struct Asking {
    pub file: FileId,
    purpose: Purpose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    /// This file alone.
    One,
    /// Every locked file, one after the other.
    All,
    /// The same, and then the job starts.
    Start,
    /// To take the pages of the file.
    Insert,
}

/// A password being tried: on one file, and then on the others that are locked.
pub(super) struct Attempt {
    number: u32,
    file: FileId,
    left: usize,
}

impl Desk {
    pub(super) fn locked_files(&self) -> Vec<FileId> {
        self.those(&self.files)
            .filter(|(_, item)| item.state == State::Locked)
            .map(|(id, _)| id)
            .collect()
    }

    /// The file whose password is being asked for. When it is no longer the one of
    /// [`DeskEvent::PasswordNeeded`] the question can go away: the file has left, does not need
    /// a password any more, or something else is being done.
    pub fn password_asked_for(&self) -> Option<FileId> {
        self.asking.map(|asking| asking.file)
    }

    /// Asks for the password of a file, with [`DeskEvent::PasswordNeeded`].
    pub fn ask_password(&mut self, file: FileId) {
        if self.can_edit_files() && self.locked_files().contains(&file) {
            self.ask(file, Purpose::One);
        }
    }

    /// Asks for the passwords of all the locked files, one after the other. Giving up on one
    /// stops everything.
    pub fn ask_passwords(&mut self) {
        // Beside the results the originals are out of sight.
        if self.can_edit_files() {
            self.ask_first(Purpose::All);
        }
    }

    /// Returns false when there is nothing to ask.
    pub(super) fn ask_first(&mut self, purpose: Purpose) -> bool {
        if self.asking.is_none() {
            self.skipped.clear();
        }
        self.ask_next(purpose)
    }

    pub(super) fn ask_next(&mut self, purpose: Purpose) -> bool {
        let mut locked = self.locked_files().into_iter();
        let next = locked.find(|file| !self.skipped.contains(file));
        next.inspect(|&file| self.ask(file, purpose)).is_some()
    }

    fn ask(&mut self, file: FileId, purpose: Purpose) {
        // There is a question already.
        if self.asking.is_some() {
            return;
        }
        self.asking = Some(Asking { file, purpose });
        let title = self.text("app.password.title", &[&self.items[&file].name()]);
        self.events.push(DeskEvent::PasswordNeeded { file, title });
    }

    /// Asks for the password of a file whose pages are wanted, if no other question is open.
    pub(super) fn ask_to_insert(&mut self, file: FileId) {
        self.ask(file, Purpose::Insert);
    }

    /// Goes on without the password that was asked for: the next question comes, if there is
    /// one. After the last, a job that was to start does, when it can do something without the
    /// files skipped.
    pub fn skip_password(&mut self) {
        let Some(asking) = self.asking else { return };
        let goes_on = matches!(asking.purpose, Purpose::All | Purpose::Start);
        if !goes_on {
            return self.give_up_password();
        }
        self.asking = None;
        self.skipped.push(asking.file);
        if asking.purpose == Purpose::Start {
            self.go_on_starting();
        } else {
            self.ask_next(Purpose::All);
        }
        self.go_on_inserting();
    }

    /// No more questions: nothing starts, and of the files being added among the pages those
    /// that need a password are left out.
    pub fn stop_passwords(&mut self) {
        if self
            .asking
            .is_some_and(|asking| asking.purpose == Purpose::Insert)
        {
            self.leave_out_locked();
        }
        self.give_up_password();
    }

    /// How many other files need a password in the questions going on now, as far as it is
    /// known. When there are none, skipping this one and stopping are the same.
    pub fn passwords_after_this(&self) -> usize {
        let Some(asking) = self.asking else { return 0 };
        let locked = match asking.purpose {
            Purpose::One => return 0,
            Purpose::All | Purpose::Start => self.locked_files(),
            Purpose::Insert => self.locked_to_insert(),
        };
        let others = locked.iter().filter(|file| **file != asking.file);
        others.filter(|file| !self.skipped.contains(file)).count()
    }

    /// The person does not give the password that was asked for. When files are being added
    /// among the pages the next is asked for; otherwise there are no more questions. See also
    /// [`skip_password`](Self::skip_password) and [`stop_passwords`](Self::stop_passwords).
    pub fn give_up_password(&mut self) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        if asking.purpose == Purpose::Insert {
            self.leave_out(asking.file);
        }
        // Another question may have been waiting for this one.
        self.go_on_inserting();
    }

    /// Tries a password, and answers with [`DeskEvent::PasswordTried`]. When it is right it is
    /// also tried on the other locked files, because files that arrive together often have the
    /// same one.
    pub fn unlock(&mut self, file: FileId, password: Secret) {
        if !self.is_here(file) {
            return;
        }
        self.next_attempt += 1;
        let number = self.next_attempt;
        self.attempts.push(Attempt {
            number,
            file,
            left: 1,
        });
        let then = password.clone();
        self.try_password(file, password, move |desk, is_right| {
            let mut others = desk.locked_files();
            // Not on this one: if it is locked again, it is because its password was forgotten.
            others.retain(|other| is_right && *other != file);
            for attempt in &mut desk.attempts {
                if attempt.number == number {
                    attempt.left = others.len();
                }
            }
            if others.is_empty() {
                return desk.tried(number);
            }
            for other in others {
                desk.try_password(other, then.clone(), move |desk, _| {
                    let mut attempts = desk.attempts.iter_mut();
                    if let Some(attempt) = attempts.find(|one| one.number == number) {
                        attempt.left -= 1;
                        if attempt.left == 0 {
                            desk.tried(number);
                        }
                    }
                });
            }
        });
    }

    fn try_password(
        &mut self,
        file: FileId,
        password: Secret,
        done: impl FnOnce(&mut Desk, bool) + Send + 'static,
    ) {
        let Some(item) = self.items.get(&file) else {
            return;
        };
        let generation = item.generation;
        let input = InputFile {
            path: item.path.clone(),
            password: Some(password.clone()),
        };
        self.open_file(Urgency::Urgent, input, move |desk, opened: Opened| {
            let is_right = !matches!(opened.state, State::Locked);
            // A file that has left meanwhile does not get its password back.
            let is_current = desk.is_here(file)
                && desk.items.get(&file).is_some_and(|item| {
                    item.generation == generation && item.state == State::Locked
                });
            if is_current && is_right {
                let is_open = !matches!(opened.state, State::Failed(_));
                desk.opened(file, generation, opened);
                if let Some(item) = desk.items.get_mut(&file) {
                    item.password = is_open.then_some(password);
                }
                desk.has_details = true;
            }
            done(desk, is_right);
        });
    }

    /// The end of an attempt.
    fn tried(&mut self, number: u32) {
        let Some(at) = self.attempts.iter().position(|one| one.number == number) else {
            return;
        };
        let file = self.attempts.remove(at).file;
        let state = self.items.get(&file).map(|item| &item.state);
        // How the file is now, and not what this attempt found: another one may have opened it,
        // or the file may have changed meanwhile. The question goes away only when it is open.
        let is_right = state.is_none_or(|state| *state != State::Locked);
        if self.is_here(file) {
            self.events
                .push(DeskEvent::PasswordTried { file, is_right });
        }
        if !is_right {
            return;
        }
        let Some(asking) = self.asking.filter(|asking| asking.file == file) else {
            return;
        };
        self.asking = None;
        match asking.purpose {
            Purpose::One | Purpose::Insert => {}
            Purpose::All => drop(self.ask_next(Purpose::All)),
            Purpose::Start => self.go_on_starting(),
        }
        self.go_on_inserting();
    }

    /// A question about a file that is no longer locked here has no more reason to be.
    pub(super) fn check_question(&mut self) {
        let Some(asking) = self.asking else { return };
        let is_locked = |id: &FileId| {
            let item = self.items.get(id);
            item.is_some_and(|item| item.state == State::Locked)
        };
        // An attempt that is about to end goes on from there, if the file is still here.
        let is_tried = self.attempts.iter().any(|one| one.file == asking.file);
        if !self.is_here(asking.file) || (!is_locked(&asking.file) && !is_tried) {
            self.asking = None;
            self.go_on_inserting();
        }
    }
}
