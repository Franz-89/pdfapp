//! Where the keyboard goes on this side, when what had it is gone.

use adw::prelude::*;

use super::DeskView;

impl DeskView {
    /// The place of the document with the keyboard.
    pub fn focused(&self) -> Option<u32> {
        let focus = Some(self.grid.focus_child()?);
        let cells = self.cells.borrow();
        let focused = cells.iter().find(|(_, cell)| cell.root.parent() == focus);
        focused.map(|(item, _)| item.position())
    }

    /// Gives the keyboard back to the documents, to the one at `position` if it is still
    /// among those selected.
    pub fn focus_again(&self, position: Option<u32>) {
        if self.ids.n_items() == 0 {
            return self.focus_invitation();
        }
        let chosen = self.selection.selection();
        let position = position.filter(|&position| chosen.contains(position));
        let first = || (!chosen.is_empty()).then(|| chosen.minimum());
        let place = position.or_else(first).unwrap_or(0);
        self.grid
            .scroll_to(place, gtk::ListScrollFlags::FOCUS, None);
        // From outside, the grid gives it to its first document whatever it is told.
        let cells = self.cells.borrow().clone();
        let cell = cells.iter().find(|(item, _)| item.position() == place);
        if let Some(item) = cell.and_then(|(_, cell)| cell.root.parent()) {
            item.grab_focus();
        }
    }

    /// The button that chooses some files is all there is on an empty desk.
    pub(super) fn focus_invitation(&self) {
        if let Some(choose) = self.invitation.child() {
            choose.grab_focus();
        }
    }
}
