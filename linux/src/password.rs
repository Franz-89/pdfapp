//! Asks for the password of a file, and stays until it is right or the person gives up.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::{Property, State};
use pdfapp_core::Secret;
use pdfapp_desk::{Changes, FileId};
use pdfapp_linux::icons;

use crate::panel::words;
use crate::session::Session;

pub struct PasswordDialog {
    dialog: adw::Dialog,
    pub file: FileId,
    session: Rc<Session>,
    field: gtk::PasswordEntry,
    problem: gtk::Label,
    open: gtk::Button,
    skip: gtk::Button,
    waiting: adw::Spinner,
    /// The question has its answer, or is no longer of use.
    is_over: Rc<Cell<bool>>,
}

impl PasswordDialog {
    pub fn ask(
        session: &Rc<Session>,
        window: &adw::ApplicationWindow,
        file: FileId,
        title: &str,
    ) -> Rc<Self> {
        let icon = gtk::Image::builder()
            .icon_name(icons::LOCKED)
            .pixel_size(32)
            .margin_top(6)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let heading = words(title, &["title-3"]);
        let detail = words(session.text("app.password.detail"), &["dim-label"]);
        for label in [&heading, &detail] {
            label.set_xalign(0.5);
            label.set_justify(gtk::Justification::Center);
        }
        let field = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .activates_default(true)
            .margin_top(10)
            .build();
        field.update_property(&[Property::Label(session.text("app.password"))]);
        let problem = words(session.text("error.wrong-password"), &["caption", "error"]);
        problem.set_visible(false);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_start(24)
            .margin_end(24)
            .margin_bottom(24)
            .build();
        content.append(&icon);
        content.append(&heading);
        content.append(&detail);
        content.append(&field);
        content.append(&problem);
        let skip = gtk::Button::builder()
            .label(session.text("app.password.skip"))
            .halign(gtk::Align::Center)
            .margin_top(6)
            .css_classes(["flat"])
            .build();
        content.append(&skip);

        let cancel = gtk::Button::with_label(session.text("app.action.cancel"));
        let open = gtk::Button::builder()
            .label(session.text("app.password.open"))
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build();
        let waiting = adw::Spinner::builder().visible(false).build();
        let header = adw::HeaderBar::builder()
            .show_title(false)
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&open);
        header.pack_end(&waiting);
        let view = adw::ToolbarView::builder().content(&content).build();
        view.add_top_bar(&header);

        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(380)
            .child(&view)
            .default_widget(&open)
            .focus_widget(&field)
            .build();
        let this = Rc::new(PasswordDialog {
            dialog,
            file,
            session: session.clone(),
            field,
            problem,
            open,
            skip,
            waiting,
            is_over: Rc::default(),
        });
        this.follow(&cancel);
        this.refresh();
        this.dialog.present(Some(window));
        this
    }

    fn follow(self: &Rc<Self>, cancel: &gtk::Button) {
        let this = Rc::downgrade(self);
        self.field.connect_changed(move |field| {
            if let Some(asking) = this.upgrade() {
                asking.open.set_sensitive(!field.text().is_empty());
                asking.show_problem(false);
            }
        });
        let this = Rc::downgrade(self);
        self.open.connect_clicked(move |_| {
            if let Some(asking) = this.upgrade() {
                asking.try_password();
            }
        });
        // What was typed goes away with the dialog: nothing in it may hold it.
        let dialog = self.dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        let this = Rc::downgrade(self);
        self.skip.connect_clicked(move |_| {
            if let Some(asking) = this.upgrade() {
                asking.close();
                asking.session.run(|desk| desk.skip_password());
            }
        });
        // Also with Escape.
        let (session, is_over) = (self.session.clone(), self.is_over.clone());
        self.dialog.connect_closed(move |_| {
            if !is_over.replace(true) {
                session.run(|desk| desk.stop_passwords());
            }
            // The desk has nothing to say about it, and the window still has this dialog.
            session.changed(Changes::OPTIONS, Vec::new());
        });
    }

    /// Skipping a file makes sense only when there are others to go on with.
    pub fn refresh(&self) {
        let others = self.session.read(|desk| desk.passwords_after_this());
        self.skip.set_visible(others > 0);
    }

    fn try_password(&self) {
        let typed = self.field.text();
        if typed.is_empty() {
            return;
        }
        self.open.set_sensitive(false);
        self.waiting.set_visible(true);
        let file = self.file;
        self.session
            .run(|desk| desk.unlock(file, Secret::new(typed.as_str())));
    }

    /// The answer has come.
    pub fn tried(&self, is_right: bool) {
        self.waiting.set_visible(false);
        if is_right {
            return self.close();
        }
        self.open.set_sensitive(true);
        self.show_problem(true);
        self.field.grab_focus();
        self.field.select_region(0, -1);
        self.field.announce(
            &self.problem.label(),
            gtk::AccessibleAnnouncementPriority::High,
        );
    }

    fn show_problem(&self, is_wrong: bool) {
        self.problem.set_visible(is_wrong);
        if is_wrong {
            self.field.add_css_class("error");
        } else {
            self.field.remove_css_class("error");
        }
        let state = match is_wrong {
            true => gtk::AccessibleInvalidState::True,
            false => gtk::AccessibleInvalidState::False,
        };
        self.field.update_state(&[State::Invalid(state)]);
    }

    /// It goes away without giving up anything.
    pub fn close(&self) {
        self.is_over.set(true);
        self.dialog.force_close();
    }
}
