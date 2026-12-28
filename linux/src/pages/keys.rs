//! The keyboard among the pages. The grid itself has the arrows, with Shift and Ctrl, the space
//! that selects, and the keys for the first page, the last and the next screen.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::PagesView;

impl PagesView {
    pub(super) fn follow_the_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let modifiers = state & gtk::accelerator_get_default_mod_mask();
            let view = this.upgrade();
            match view.filter(|_| modifiers == gdk::ModifierType::ALT_MASK) {
                Some(view) => view.move_with(key),
                None => glib::Propagation::Proceed,
            }
        });
        self.grid.add_controller(keys);
    }

    /// Alt with an arrow moves the selected pages, where the arrow alone would move the keyboard.
    fn move_with(&self, key: gdk::Key) -> glib::Propagation {
        if !self.can_arrange() {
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
