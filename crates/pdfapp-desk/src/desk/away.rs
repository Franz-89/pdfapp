//! The file of the editor, when it cannot be read: another program has it, a disk of the network misses
//! an answer, a folder that is kept up to date moves it for a moment. No page is to blame, and what was
//! asked is asked again when the file is there.
//!
//! While it is so the editor may hold, that is ask nothing of the engine. **Every hold ends**, whatever
//! the stage of the desk: the same file is back and the editor goes on by itself, or another one is
//! there and the person is asked, or the time is over and the pages say that they cannot be shown.
//! There is no hold without a next look, nor without an end that waits for no disk.

use std::time::Duration;

use pdfapp_core::{ErrorCode, PdfError};

use super::Desk;
use crate::background::Urgency;
use crate::item::{FileId, Opened, State};

/// How long to wait before each look, in milliseconds.
const PAUSES: [u64; 8] = [0, 500, 1000, 2000, 4000, 8000, 16_000, 32_000];

/// When a hold ends in any case. All the pauses take a little less.
const LONGEST: Duration = Duration::from_secs(70);

#[derive(Default)]
pub(super) struct Away {
    is_so: bool,
    /// So many in a row, since something was read.
    looks: usize,
    /// There will be a look, or there is one that has not ended.
    is_looking: bool,
    /// Grows at every look: an older one is nobody's.
    turn: u64,
    /// Grows at every hold.
    holds: u64,
}

impl Away {
    /// The look that was to come is given up.
    fn stop(&mut self) {
        self.turn += 1;
        self.is_looking = false;
        self.is_so = false;
    }

    fn is_over(&self) -> bool {
        self.looks >= PAUSES.len()
    }
}

/// It says nothing about the pages of the file.
pub(crate) fn cannot_be_read(error: &PdfError) -> bool {
    use ErrorCode::{FileChanged, FileInUse, FileNotFound, FileNotReadable};
    [FileChanged, FileInUse, FileNotFound, FileNotReadable].contains(&error.code)
}

impl Desk {
    /// Something of the file of the editor was read just now.
    pub(super) fn file_was_read(&mut self) {
        self.away.looks = 0;
    }

    /// Something of the file of the editor could not be read. Tells whether to wait for the file:
    /// after the last look it is told as a page that cannot be drawn.
    pub(super) fn file_was_not_read(&mut self) -> bool {
        self.away.is_so = true;
        let is_worth_it = !self.away.is_over();
        if is_worth_it {
            self.look_for_the_file();
        }
        is_worth_it
    }

    /// The editor has begun to hold: it will not be for ever, not even if the disk never answers.
    pub(super) fn end_the_hold_in_time(&mut self) {
        self.away.holds += 1;
        let hold = self.away.holds;
        let end = move |desk: &mut Desk| {
            if desk.away.holds == hold {
                desk.give_up_the_file();
            }
        };
        self.outbox.send_after(LONGEST, Box::new(end));
    }

    /// The person is here: the pauses are short again.
    pub(super) fn look_for_the_file_again(&mut self) {
        self.away.looks = 0;
        if self.away.is_so {
            self.away.stop();
            self.look_for_the_file();
        }
    }

    /// The editor is about another file now, or about none.
    pub(super) fn forget_the_file(&mut self) {
        self.away.stop();
        self.away.looks = 0;
    }

    /// If it could not be opened, that may be only for a moment.
    pub(super) fn file_was_reopened(&mut self, id: FileId) {
        let Some(editor) = self.editor.as_ref().filter(|one| one.file() == id) else {
            return;
        };
        let had_stamp = editor.stamp.is_some();
        self.away.stop();
        let item = self.items.get(&id);
        if item.is_some_and(|item| item.is_failed() || (had_stamp && item.stamp.is_none())) {
            self.look_for_the_file();
        }
    }

    /// At once the first time, then after longer and longer pauses, and not for ever. After that it is
    /// looked at when the window comes to the front.
    fn look_for_the_file(&mut self) {
        self.away.is_so = true;
        if self.away.is_looking {
            return;
        }
        // After the last one a hold ends by itself: see `end_the_hold_in_time`.
        let Some(&pause) = PAUSES.get(self.away.looks) else {
            return;
        };
        self.away.looks += 1;
        self.away.is_looking = true;
        self.away.turn += 1;
        let turn = self.away.turn;
        if pause == 0 {
            return self.look_at_the_file(turn);
        }
        let look = move |desk: &mut Desk| desk.look_at_the_file(turn);
        let pause = Duration::from_millis(pause);
        self.outbox.send_after(pause, Box::new(look));
    }

    /// Opens it, to know that it can be read and that it is the same: the stamp alone may be that of
    /// another one, written in its place at the same moment.
    fn look_at_the_file(&mut self, turn: u64) {
        let file = self.editor.as_ref().map(|editor| editor.file());
        let item = file.and_then(|file| self.items.get(&file));
        let Some(item) = item.filter(|_| self.away.turn == turn) else {
            return;
        };
        self.open_file(Urgency::Urgent, item.input(), move |desk, opened| {
            if desk.away.turn == turn {
                desk.away.is_looking = false;
                desk.the_file_is(&opened);
            }
        });
    }

    fn the_file_is(&mut self, opened: &Opened) {
        let can_reopen = self.can_edit_files();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let file = editor.file();
        let Some(item) = self.items.get_mut(&file) else {
            return;
        };
        let is_away = match &opened.state {
            State::Failed(error) => cannot_be_read(error),
            _ => opened.stamp.is_none() && editor.stamp.is_some(),
        };
        // It is being opened for the desk: that will tell.
        if is_away || item.state == State::Checking {
            return self.look_for_the_file();
        }
        self.away.is_so = false;
        let is_same = match &opened.state {
            State::Pdf(document) => {
                opened.stamp == editor.stamp && editor.has_pages(&document.pages)
            }
            _ => false,
        };
        let is_known = item.version == editor.version() && item.document().is_some();
        if is_same && is_known {
            let version = item.version;
            editor.go_on(version);
            self.previews.try_again(file);
            self.draw_previews();
        } else if can_reopen && (is_known || item.stamp != opened.stamp || item.is_unread()) {
            self.reopen(vec![file]);
        } else if can_reopen && item.document().is_none() {
            // It cannot be opened, or needs its password: the desk has said so.
            editor.end_hold();
        } else {
            editor.outdate();
            if !can_reopen {
                // For it to be opened as soon as the files are looked at: not beside the results.
                item.stamp = None;
            }
        }
        self.follow_editor();
    }

    /// It is not looked for any more. What the editor was waiting for is asked for once more, and if
    /// it cannot be read the pages say so, with a way to try again.
    fn give_up_the_file(&mut self) {
        let Some(editor) = self.editor.as_mut().filter(|editor| editor.is_held()) else {
            return;
        };
        self.away.looks = PAUSES.len();
        editor.end_hold();
        self.follow_editor();
    }
}
