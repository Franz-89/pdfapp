//! What is pressed or dragged belongs to who began it: a mouse that lies on the page while a pen draws, or
//! a palm, does not touch it.

use std::time::{Duration, Instant};

use super::View;

/// Where a movement or a press comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Mouse,
    /// The mouse that Windows makes of a finger or a pen, where the window does not follow them.
    MadeOfFinger,
    /// A finger or a pen on the large pages.
    Finger,
}

/// Nothing tells whether the finger of a made mouse is still there: when it has been silent for so long,
/// who presses with something else has the window.
const SILENCE: Duration = Duration::from_secs(1);

pub(super) struct Holder {
    /// Of what comes now.
    source: Source,
    /// Who began what is going on.
    who: Source,
    heard: Instant,
}

impl Default for Holder {
    fn default() -> Holder {
        Holder {
            source: Source::Mouse,
            who: Source::Mouse,
            heard: Instant::now(),
        }
    }
}

impl View {
    /// What follows comes from there, until something else is said.
    pub fn comes_from(&mut self, source: Source) {
        self.holder.source = source;
    }

    /// Something of the fingers: afterwards the source is that of before.
    pub(super) fn with_fingers<T>(&mut self, work: impl FnOnce(&mut View) -> T) -> T {
        let before = std::mem::replace(&mut self.holder.source, Source::Finger);
        let done = work(self);
        self.holder.source = before;
        done
    }

    fn is_held(&self) -> bool {
        self.drag.is_some() || self.pressed.is_some() || self.has_fingers()
    }

    /// Somebody else holds something: what comes now is not for it.
    pub fn is_of_another(&self) -> bool {
        let Holder { source, who, heard } = self.holder;
        let is_silent = who == Source::MadeOfFinger && heard.elapsed() > SILENCE;
        self.is_held() && source != who && !is_silent
    }

    /// Before a movement or a release.
    pub(super) fn is_for_holder(&mut self) -> bool {
        let is_ours = !self.is_held() || self.holder.source == self.holder.who;
        if is_ours {
            self.holder.heard = Instant::now();
        }
        is_ours
    }

    /// Before a press, which has the window from now on.
    pub(super) fn takes_hold(&mut self) -> bool {
        if self.is_of_another() {
            return false;
        }
        if self.holder.source != self.holder.who {
            // The one before has been silent: its release was lost.
            self.pointer_cancelled();
        }
        self.holder.who = self.holder.source;
        self.holder.heard = Instant::now();
        true
    }

    /// As if nothing had come for so long.
    #[cfg(test)]
    pub fn hears_nothing_for(&mut self, time: Duration) {
        self.holder.heard -= time;
    }

    /// Windows has given the mouse to somebody else. What a finger or a pen holds is not of the mouse.
    pub fn mouse_is_taken(&mut self) {
        if self.is_held() && self.holder.who != Source::Finger {
            self.pointer_cancelled();
        }
    }
}
