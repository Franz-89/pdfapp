//! What an app has to look at again, and what it has to ask or tell.

use std::ops::{BitOr, BitOrAssign};

use crate::FileId;

/// What changed, so that the interface draws again only that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes(u16);

impl Changes {
    pub const NONE: Changes = Changes(0);
    /// Which panel is to be shown.
    pub const STAGE: Changes = Changes(1);
    /// Which files there are, or their order.
    pub const FILES: Changes = Changes(1 << 1);
    /// What is known of some file.
    pub const DETAILS: Changes = Changes(1 << 2);
    /// The options, what they lack, the advice and whether the job can start.
    pub const OPTIONS: Changes = Changes(1 << 3);
    pub const PROGRESS: Changes = Changes(1 << 4);
    /// Which tools are offered.
    pub const TOOLS: Changes = Changes(1 << 5);
    /// The pages of the document being put together. See
    /// [`Desk::pages_to_select`](crate::Desk::pages_to_select). The pages of a grid also depend
    /// on the files, on what is known of them, on the options and on the stage.
    pub const PAGES: Changes = Changes(1 << 6);
    /// Some previews are ready. See [`Desk::take_drawn`](crate::Desk::take_drawn).
    pub const PREVIEWS: Changes = Changes(1 << 7);
    /// Where the results go, also when another window chose it.
    pub const DESTINATION: Changes = Changes(1 << 8);
    /// Something in the editor of the pages: ask for a new [`Frame`](crate::editor::Frame), and look
    /// at [`Editor::take_events`](crate::editor::Editor::take_events).
    pub const EDITOR: Changes = Changes(1 << 9);
    /// There is a question before leaving a document, or there is no longer: see
    /// [`Desk::leave_question`](crate::Desk::leave_question).
    pub const QUESTION: Changes = Changes(1 << 10);

    pub fn contains(self, all: Changes) -> bool {
        self.0 & all.0 == all.0
    }

    /// Whether any of these is there.
    pub fn intersects(self, any: Changes) -> bool {
        self.0 & any.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for Changes {
    type Output = Changes;

    fn bitor(self, other: Changes) -> Changes {
        Changes(self.0 | other.0)
    }
}

impl BitOrAssign for Changes {
    fn bitor_assign(&mut self, other: Changes) {
        self.0 |= other.0;
    }
}

/// What the interface must ask or tell, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeskEvent {
    /// Some files cannot be used, with what to say. It is not a mistake of the app: a passing
    /// message is enough.
    Skipped { message: String },
    /// The password of a file is needed to go on. Answer with [`Desk::unlock`](crate::Desk::unlock)
    /// or [`Desk::give_up_password`](crate::Desk::give_up_password). The question may go away by
    /// itself: see [`Desk::password_asked_for`](crate::Desk::password_asked_for).
    PasswordNeeded { file: FileId, title: String },
    /// The answer to a password. When it is not right the question stays open.
    PasswordTried { file: FileId, is_right: bool },
    /// The answer to [`Desk::close`](crate::Desk::close): nothing is left to wait for, nor to ask.
    CanClose,
}
