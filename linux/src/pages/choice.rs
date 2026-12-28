//! Which pages are chosen where a document is split. The grid does not select there: a click and
//! the arrows only move the keyboard, or one of them too many would lose the parts already made.
//! With Ctrl a click adds a page or takes it away, and so does the space; with Shift the pages
//! from the last one clicked are chosen.

use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::PagesView;
use super::cell::PageCell;

impl PagesView {
    /// Each part of what is chosen is a file.
    pub(super) fn splits(&self) -> bool {
        self.session.read(|desk| {
            desk.page_chooser()
                .is_some_and(|chooser| chooser.is_splitting())
        })
    }

    pub(super) fn choose_with_the_pointer(
        self: &Rc<Self>,
        item: &gtk::ListItem,
        cell: &Rc<PageCell>,
    ) {
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        let (this, item) = (Rc::downgrade(self), item.downgrade());
        click.connect_released(move |click, _, _, _| {
            let (Some(view), Some(item)) = (this.upgrade(), item.upgrade()) else {
                return;
            };
            if !view.splits() {
                return;
            }
            let place = item.position();
            view.focus_again(Some(place));
            view.choose_at(place, click.current_event_state());
        });
        cell.body.add_controller(click);
    }

    fn choose_at(&self, place: u32, state: gdk::ModifierType) {
        if state.contains(gdk::ModifierType::SHIFT_MASK) {
            self.choose_until(place);
            return;
        }
        self.anchor.set(Some(place));
        if state.contains(gdk::ModifierType::CONTROL_MASK) {
            self.add_or_take_away(place);
        }
    }

    pub(super) fn follow_the_choice(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        // Before the grid, which answers to the same keys.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(view) = this.upgrade().filter(|view| view.splits()) else {
                return glib::Propagation::Proceed;
            };
            let Some(place) = view.focused() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::space | gdk::Key::KP_Space => {
                    if state.contains(gdk::ModifierType::SHIFT_MASK) {
                        view.choose_until(place);
                    } else {
                        view.anchor.set(Some(place));
                        view.add_or_take_away(place);
                    }
                    glib::Propagation::Stop
                }
                _ if moves(key) => {
                    if state.contains(gdk::ModifierType::SHIFT_MASK) {
                        view.follow_with_shift(place);
                    } else if !state.contains(gdk::ModifierType::CONTROL_MASK) {
                        view.anchor.set(None);
                    }
                    glib::Propagation::Proceed
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.grid.add_controller(keys);
    }

    /// The grid moves the keyboard after this key: the pages up to there are chosen then.
    fn follow_with_shift(self: &Rc<Self>, from: u32) {
        if self.anchor.get().is_none() {
            self.anchor.set(Some(from));
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(view) = this.upgrade() else { return };
            if let Some(place) = view.focused().filter(|place| *place != from) {
                view.choose_until(place);
            }
        });
    }

    fn choose_until(&self, place: u32) {
        let anchor = self.anchor.get().unwrap_or(place);
        self.anchor.set(Some(anchor));
        self.choose((anchor.min(place)..=anchor.max(place)).collect());
    }

    fn add_or_take_away(&self, place: u32) {
        let mut chosen: BTreeSet<u32> = self.selected().iter().map(|id| id.0).collect();
        if !chosen.remove(&place) {
            chosen.insert(place);
        }
        self.choose(chosen);
    }

    /// The pages of the only document have their places as ids.
    fn choose(&self, pages: BTreeSet<u32>) {
        self.session
            .run(|desk| desk.choose_pages(|chosen| chosen.choose(&pages)));
    }
}

/// The keys that take the keyboard from a page to another.
fn moves(key: gdk::Key) -> bool {
    use gdk::Key;
    matches!(
        key,
        Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::Page_Up
            | Key::Page_Down
            | Key::KP_Left
            | Key::KP_Right
            | Key::KP_Up
            | Key::KP_Down
            | Key::KP_Home
            | Key::KP_End
            | Key::KP_Page_Up
            | Key::KP_Page_Down
    )
}
