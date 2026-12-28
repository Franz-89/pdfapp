//! What is said while files are on their way and take long, such as those on a slow disk, with
//! a way to give them up.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::session::Session;

/// A wait shorter than this is not worth a word.
const UNNOTICED: Duration = Duration::from_millis(500);

pub struct Adding {
    pub root: gtk::Box,
    session: Rc<Session>,
    waiting: RefCell<Option<glib::SourceId>>,
}

impl Adding {
    pub fn new(session: &Rc<Session>) -> Rc<Adding> {
        let root = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .margin_bottom(18)
            .css_classes(["card", "adding"])
            .visible(false)
            .build();
        root.append(&adw::Spinner::new());
        root.append(&gtk::Label::new(Some(session.text("app.adding"))));
        let cancel = gtk::Button::with_label(session.text("app.action.cancel"));
        let this = session.clone();
        cancel.connect_clicked(move |_| this.stop_adding());
        root.append(&cancel);
        Rc::new(Adding {
            root,
            session: session.clone(),
            waiting: RefCell::default(),
        })
    }

    pub fn refresh(self: &Rc<Self>) {
        let is_adding = self
            .session
            .read(|desk| desk.is_adding() || desk.is_inserting());
        if !is_adding && !self.session.is_expecting_files() {
            self.root.set_visible(false);
            if let Some(waiting) = self.waiting.take() {
                waiting.remove();
            }
            return;
        }
        if self.root.is_visible() || self.waiting.borrow().is_some() {
            return;
        }
        let this = Rc::downgrade(self);
        let show = glib::timeout_add_local_once(UNNOTICED, move || {
            if let Some(adding) = this.upgrade() {
                adding.waiting.take();
                adding.root.set_visible(true);
            }
        });
        self.waiting.replace(Some(show));
    }
}
