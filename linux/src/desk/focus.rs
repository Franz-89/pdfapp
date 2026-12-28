//! Where the keyboard goes on this side, when what had it is gone.

use adw::prelude::*;

use super::DeskView;
use crate::keyboard::{give, holder};

impl DeskView {
    /// The place of the document with the keyboard.
    pub fn focused(&self) -> Option<u32> {
        let focus = Some(holder(&self.grid)?);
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
        let cells = self.cells.borrow().clone();
        let elements = cells.iter().map(|(item, cell)| (item, &cell.root));
        give(&self.grid, place, elements);
    }

    /// The button that chooses some files is all there is on an empty desk.
    pub(super) fn focus_invitation(&self) {
        if let Some(choose) = self.invitation.child() {
            choose.grab_focus();
        }
    }
}
