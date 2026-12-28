//! Which documents are selected.

use std::collections::BTreeSet;

use adw::prelude::*;
use pdfapp_desk::{FileId, FileView};

use super::{DeskView, id_of};

impl DeskView {
    /// How many documents show their first page.
    pub fn pictures(&self) -> usize {
        let cells = self.cells.borrow();
        let has_picture =
            |cell: &crate::cell::Cell| cell.file().is_some() && cell.sheet.has_picture();
        cells.iter().filter(|(_, cell)| has_picture(cell)).count()
    }

    pub fn when_selection_changes(&self, run: impl Fn() + 'static) {
        self.on_selection.borrow_mut().push(Box::new(run));
    }

    /// The selected documents, in order.
    pub fn selected(&self) -> Vec<FileId> {
        let chosen = self.selection.selection();
        (0..chosen.size() as u32)
            .filter_map(|index| id_of(self.ids.item(chosen.nth(index))))
            .collect()
    }

    pub fn selection_set(&self) -> BTreeSet<FileId> {
        self.selected().into_iter().collect()
    }

    /// What the commands work on: the selected documents, or the only one there is.
    pub fn target(&self) -> Vec<FileView> {
        let mut ids = self.selected();
        if ids.is_empty() && self.ids.n_items() == 1 {
            ids.extend(id_of(self.ids.item(0)));
        }
        self.session
            .read(|desk| ids.iter().filter_map(|&id| desk.file(id)).collect())
    }

    /// Selects a document if it is not among those selected, as before opening its menu.
    pub(super) fn select_for_menu(&self, position: u32) {
        if !self.selection.is_selected(position) {
            self.selection.select_item(position, true);
        }
    }

    /// Whether the window shows where the keyboard is, because it is being used.
    pub(super) fn is_by_keyboard(&self) -> bool {
        let window = self.grid.root().and_downcast::<gtk::Window>();
        window.is_some_and(|window| window.gets_focus_visible())
    }

    /// Selects the document with the keyboard, when none is.
    pub(super) fn select_focused(&self) {
        if !self.selection.selection().is_empty() {
            return;
        }
        if let Some(position) = self.focused() {
            self.selection.select_item(position, true);
        }
    }
}

impl crate::menu::WithMenu for DeskView {
    fn over(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn grid(&self) -> &gtk::GridView {
        &self.grid
    }

    fn has_menu(&self) -> bool {
        self.ids.n_items() > 0
    }

    fn take(&self, place: u32) {
        self.select_for_menu(place);
    }

    fn take_focused(&self) -> bool {
        self.select_focused();
        !self.target().is_empty()
    }

    fn focused(&self) -> Option<u32> {
        DeskView::focused(self)
    }

    fn focus_again(&self, place: Option<u32>) {
        DeskView::focus_again(self, place);
    }
}
