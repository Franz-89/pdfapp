//! What is for somebody who is not there: said after a moment, for who listens, and near what has
//! the keyboard, for who does not use the mouse.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use super::tips::KeyTip;
use super::{Shell, TIMER_TELL, TIMER_TIP, automation, system};
use crate::ui::{Change, Id, Rect};

/// The person may still be writing, or what is said of the keyboard may still be on its way.
const BEFORE_TELLING: u32 = 500;

/// As with the pointer, when the keyboard stays on something.
const BEFORE_TIP: u32 = 700;

/// What the app asks to say: of each kind only the last, or nobody would hear them.
#[derive(Default)]
pub(super) struct Told {
    pub at_once: Option<String>,
    pub later: Option<String>,
}

/// What has not been said yet.
#[derive(Default)]
pub(super) struct Untold {
    texts: Vec<Id>,
    words: Option<String>,
}

/// The tip of what has the keyboard.
#[derive(Default)]
pub(super) struct Beside {
    of: Option<(Id, String, Rect)>,
    shown: Option<KeyTip>,
}

impl Shell {
    /// Where the keyboard is, also when it has not moved: the person comes back to it.
    pub(super) fn tell_focus(&self) {
        let mut changes = {
            let mut view = self.view.borrow_mut();
            let mut changes = view.take_changes();
            changes.retain(|change| !matches!(change, Change::Focus(_)));
            changes.push(Change::Focus(view.focus().cloned()));
            changes
        };
        // What was waiting to be said still is.
        automation::announce(&self.this, &changes);
        changes.pop();
        self.keep_told(&changes);
    }

    pub(super) fn forget_mention(&self) {
        self.untold.borrow_mut().words = None;
    }

    /// Says what the app has asked to say.
    pub(super) fn say(&self, told: Told) {
        if let Some(words) = told.at_once {
            automation::say(&self.this, &words, true);
        }
        if told.later.is_some() {
            self.untold.borrow_mut().words = told.later;
            self.set_timer(TIMER_TELL, Some(BEFORE_TELLING));
        }
    }

    /// Keeps the texts that must be said, until nothing else has changed for a moment.
    pub(super) fn keep_told(&self, changes: &[Change]) {
        let told = changes.iter().filter_map(|change| match change {
            Change::Told(id) => Some(id.clone()),
            _ => None,
        });
        let mut untold = self.untold.borrow_mut();
        // The person has gone elsewhere: that is no longer about where they are.
        if changes
            .iter()
            .any(|change| matches!(change, Change::Focus(_)))
        {
            untold.words = None;
        }
        let before = untold.texts.len();
        untold.texts.extend(told);
        if untold.texts.len() > before {
            drop(untold);
            self.set_timer(TIMER_TELL, Some(BEFORE_TELLING));
        }
    }

    pub(super) fn tell_all(&self) {
        self.set_timer(TIMER_TELL, None);
        let mut untold = self.untold.take();
        if let Some(words) = untold.words {
            automation::say(&self.this, &words, false);
        }
        untold.texts.sort_unstable();
        untold.texts.dedup();
        let is_there = |id: &Id| self.view().item(id).is_some_and(|item| !item.is_covered);
        untold.texts.retain(is_there);
        automation::tell(&self.this, &untold.texts);
    }

    /// Follows the keyboard. With a screen reader it would say again what has just been said.
    pub(super) fn follow_with_tip(&self, has_other: bool) {
        let of = {
            let view = self.view();
            let tip = view
                .tip_of_focus()
                .filter(|_| self.is_active() && !has_other);
            tip.map(|(id, tip, place)| (id.clone(), tip.to_owned(), place))
        };
        if self.beside.borrow().of == of {
            return;
        }
        let is_wanted = of.is_some() && !system::has_screen_reader();
        self.beside.replace(Beside { of, shown: None });
        self.set_timer(TIMER_TIP, is_wanted.then_some(BEFORE_TIP));
    }

    /// Shows the tip, and later takes it away.
    pub(super) fn tip_is_due(&self) {
        self.set_timer(TIMER_TIP, None);
        let mut beside = self.beside.take();
        if beside.shown.take().is_none()
            && let Some((_, text, place)) = &beside.of
        {
            let mut corner = POINT::default();
            // SAFETY: a window of ours and a place for the result.
            let _ = unsafe { ClientToScreen(self.window(), &mut corner) };
            let whole = |value: f32| (value * self.scale()).round() as i32;
            let place = RECT {
                left: corner.x + whole(place.x),
                top: corner.y + whole(place.y),
                right: corner.x + whole(place.right()),
                bottom: corner.y + whole(place.bottom()),
            };
            let palette = self.palette.get();
            let screen = self.free_screen();
            beside.shown = KeyTip::open(self.window(), &palette, text, place, screen, self.scale());
            let time = system::message_time().as_millis() as u32;
            self.set_timer(TIMER_TIP, Some(time));
        }
        self.beside.replace(beside);
    }
}
