//! What the app must do or tell.

use super::Event;

/// The events that the app has not taken yet. Only here can one be added, and it is then something new
/// to look at: without that the app would find it at the next change of the pages.
#[derive(Debug, Default)]
pub(super) struct Events {
    waiting: Vec<Event>,
    has_new: bool,
}

impl Events {
    pub fn add(&mut self, event: Event) {
        self.waiting.push(event);
        self.has_new = true;
    }

    /// One that is no longer so.
    pub fn withdraw(&mut self, is_it: impl Fn(&Event) -> bool) {
        self.waiting.retain(|event| !is_it(event));
    }

    pub fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.waiting)
    }

    /// Whether some were added since this was asked last.
    pub fn take_new(&mut self) -> bool {
        std::mem::take(&mut self.has_new)
    }
}
