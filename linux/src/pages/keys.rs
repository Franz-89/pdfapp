//! The keys that move the selected pages. The grid itself has the arrows, with Shift and Ctrl, the
//! space that selects, and the keys for the first page, the last and the next screen.

use gtk::{gdk, glib};

use super::PagesView;

impl PagesView {
    /// Alt with an arrow moves the selected pages, where the arrow alone would move the keyboard.
    /// It is the same wherever the keyboard is in the window: after a click on a button of the
    /// panel, these keys must not do something else.
    pub fn move_with(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        let modifiers = state & gtk::accelerator_get_default_mod_mask();
        if modifiers != gdk::ModifierType::ALT_MASK || !self.can_arrange() {
            return glib::Propagation::Proceed;
        }
        let (row, rows) = self.rows();
        let (row, screen) = (row as isize, (row * rows) as isize);
        let count = self.tiles.borrow().len() as isize;
        let by = match key {
            gdk::Key::Left | gdk::Key::KP_Left => -1,
            gdk::Key::Right | gdk::Key::KP_Right => 1,
            gdk::Key::Up | gdk::Key::KP_Up => -row,
            gdk::Key::Down | gdk::Key::KP_Down => row,
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => -screen,
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => screen,
            gdk::Key::Home | gdk::Key::KP_Home => -count,
            gdk::Key::End | gdk::Key::KP_End => count,
            _ => return glib::Propagation::Proceed,
        };
        // Also with no page selected: the same keys elsewhere leave the tool.
        self.shift(by);
        glib::Propagation::Stop
    }
}
