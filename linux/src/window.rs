//! The main window: the desk on the left, the panel of the tools on the right.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_core::APP_NAME;
use pdfapp_desk::{Changes, Desk, DeskEvent, Stage};
use pdfapp_linux::style;

use crate::desk::DeskView;
use crate::panel::Panel;
use crate::password::PasswordDialog;
use crate::session::{Session, Views};
use crate::{commands, drag, menu};

/// The size the window opens at, as in the Mac app.
const DEFAULT_SIZE: (i32, i32) = (960, 640);
/// The smallest it can be. No wider than half the screen of a small laptop, 1280 points:
/// otherwise GNOME does not put the window on one side of it.
const MINIMUM_SIZE: (i32, i32) = (640, 540);
/// The width of the panel. It grows with the text of the system, up to a part of the window.
const PANEL_WIDTH: f64 = 300.0;
const PANEL_SHARE: f64 = 0.45;

pub struct Window {
    pub root: adw::ApplicationWindow,
    pub session: Rc<Session>,
    pub desk: Rc<DeskView>,
    pub panel: Rc<Panel>,
    title: adw::WindowTitle,
    undo: gtk::Button,
    redo: gtk::Button,
    asking: RefCell<Option<Rc<PasswordDialog>>>,
    /// The question before leaving a job in the middle.
    stopping: RefCell<Option<adw::AlertDialog>>,
    /// What to give back for the session to be able to end again, during a job.
    holding: Cell<Option<u32>>,
}

impl Window {
    pub fn open(application: &adw::Application, session: &Rc<Session>) -> Rc<Window> {
        let menus = (menu::documents(session.lang), menu::pages(session.lang));
        let desk = DeskView::new(session, &menus.0, &menus.1);
        let panel = Panel::new(session);
        let title = adw::WindowTitle::new(APP_NAME, "");
        let icon_button = |icon: &str, name: &str| {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .action_name(format!("win.{name}"))
                .tooltip_text(commands::tooltip(session, name))
                .build();
            let command = commands::COMMANDS
                .iter()
                .find(|command| command.name == name);
            let label = command.map_or("", |command| session.text(command.text));
            button.update_property(&[Property::Label(label)]);
            button
        };
        let undo = icon_button("edit-undo-symbolic", "undo");
        let redo = icon_button("edit-redo-symbolic", "redo");
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu::main(session.lang))
            .tooltip_text(session.text("app.menu.main"))
            // It opens with F10.
            .primary(true)
            .build();
        menu_button.update_property(&[Property::Label(session.text("app.menu.main"))]);
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&icon_button("list-add-symbolic", "add-files"));
        header.pack_start(&undo);
        header.pack_start(&redo);
        header.pack_end(&menu_button);
        let left = adw::ToolbarView::builder().content(&desk.root).build();
        left.add_top_bar(&header);

        let split = adw::OverlaySplitView::builder()
            .content(&left)
            .sidebar(&panel.root)
            .sidebar_position(gtk::PackType::End)
            .sidebar_width_unit(adw::LengthUnit::Px)
            .sidebar_width_fraction(PANEL_SHARE)
            .build();
        follow_the_size_of_the_text(&split);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&split));

        let root = adw::ApplicationWindow::builder()
            .application(application)
            .title(APP_NAME)
            .default_width(DEFAULT_SIZE.0)
            .default_height(DEFAULT_SIZE.1)
            .width_request(MINIMUM_SIZE.0)
            .height_request(MINIMUM_SIZE.1)
            .content(&toasts)
            .build();
        let window = Rc::new(Window {
            root,
            session: session.clone(),
            desk,
            panel,
            title,
            undo,
            redo,
            asking: RefCell::default(),
            stopping: RefCell::default(),
            holding: Cell::default(),
        });
        drag::take_in(&window.desk, &split);
        menu::open_with_the_keyboard(&window.desk, &menus.0);
        menu::open_with_the_keyboard(&window.desk.pages, &menus.1);
        commands::install(&window);
        window.follow();
        let views: Rc<dyn Views> = window.clone();
        session.tell(Rc::downgrade(&views));
        window.show_title();
        window.show_undo();
        window.root.present();
        // The keyboard starts on the documents, not on the first button of the window.
        window.desk.take_focus();
        window
    }

    fn follow(self: &Rc<Self>) {
        let refresh = || {
            let this = Rc::downgrade(self);
            move || {
                if let Some(window) = this.upgrade() {
                    commands::refresh(&window);
                }
            }
        };
        self.desk.when_selection_changes(refresh());
        self.desk.pages.when_selection_changes(refresh());
        let this = Rc::downgrade(self);
        self.root.connect_is_active_notify(move |root| {
            // Another program may have changed the files.
            if let (Some(window), true) = (this.upgrade(), root.is_active()) {
                window.session.run(Desk::look_again);
            }
        });
        let this = Rc::downgrade(self);
        self.root.connect_close_request(move |_| {
            this.upgrade()
                .map_or(glib::Propagation::Proceed, |window| window.close())
        });
    }

    fn show_title(&self) {
        let (title, detail) = self.session.read(|desk| desk.title());
        self.title.set_title(&title);
        self.title
            .set_subtitle(detail.as_deref().unwrap_or_default());
        self.root.set_title(Some(
            match self.session.read(|desk| desk.shown().is_empty()) {
                true => APP_NAME,
                false => &title,
            },
        ));
    }

    fn show_undo(&self) {
        let names = self
            .session
            .read(|desk| [desk.undo_name(), desk.redo_name()]);
        let is_there = names.iter().any(Option::is_some);
        for (button, name, what) in [
            (&self.undo, &names[0], "undo"),
            (&self.redo, &names[1], "redo"),
        ] {
            button.set_visible(is_there);
            let words = commands::tooltip(&self.session, what);
            let words = match name {
                Some(name) => format!("{words}\n{name}"),
                None => words,
            };
            button.set_tooltip_text(Some(&words));
        }
    }

    // --------------------------------------------------------------------------- the closing

    /// It really closes when the job has cleaned up after itself.
    fn close(self: &Rc<Self>) -> glib::Propagation {
        if !self.session.read(|desk| desk.must_ask_to_close()) {
            self.session.run(Desk::close);
        } else if self.stopping.borrow().is_none() {
            self.ask_to_stop();
        }
        glib::Propagation::Stop
    }

    /// Going on is what happens by mistake, with Return or Escape.
    fn ask_to_stop(self: &Rc<Self>) {
        let text = |key| self.session.text(key);
        let dialog = adw::AlertDialog::new(
            Some(text("app.close.title")),
            Some(text("app.close.detail")),
        );
        dialog.add_responses(&[
            ("continue", text("app.close.continue")),
            ("stop", text("app.close.stop")),
        ]);
        dialog.set_response_appearance("stop", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("continue"));
        dialog.set_close_response("continue");
        let this = Rc::downgrade(self);
        dialog.connect_response(None, move |_, answer| {
            let Some(window) = this.upgrade() else { return };
            window.stopping.take();
            if answer == "stop" {
                window.session.run(Desk::close);
            }
        });
        dialog.present(Some(&self.root));
        self.stopping.replace(Some(dialog));
    }

    /// During a job the desktop asks before ending the session, and says why.
    fn hold_the_session(&self) {
        let Some(application) = self.root.application() else {
            return;
        };
        if let Some(cookie) = self.holding.take() {
            application.uninhibit(cookie);
        }
        let job = self.session.read(|desk| {
            let tool = desk.tool().filter(|_| desk.stage() == Stage::Running);
            tool.map(|tool| tool.name)
        });
        if job.is_some() {
            let what = gtk::ApplicationInhibitFlags::LOGOUT;
            let cookie = application.inhibit(Some(&self.root), what, job);
            // Zero: this desktop has no such thing.
            self.holding.set((cookie != 0).then_some(cookie));
        }
    }

    /// The job has ended by itself: there is nothing left to stop, and there is what it made.
    fn drop_stale_question(&self) {
        if !self.session.read(|desk| desk.must_ask_to_close())
            && let Some(question) = self.stopping.take()
        {
            question.force_close();
        }
    }
}

impl Views for Window {
    fn update(&self, changes: Changes) {
        // A question about something that is no longer there goes away.
        let asked = self.session.read(|desk| desk.password_asked_for());
        let is_stale = |asking: &Rc<PasswordDialog>| Some(asking.file) != asked;
        let stale = self.asking.borrow_mut().take_if(|asking| is_stale(asking));
        if let Some(stale) = stale {
            stale.close();
        }
        if let Some(asking) = &*self.asking.borrow() {
            asking.refresh();
        }
        if changes.contains(Changes::STAGE) {
            self.drop_stale_question();
            self.hold_the_session();
        }
        self.desk.update(changes);
        self.panel.update(changes);
        let on_title =
            Changes::STAGE | Changes::FILES | Changes::DETAILS | Changes::PAGES | Changes::OPTIONS;
        if changes.intersects(on_title | Changes::PROGRESS) {
            self.show_title();
            self.show_undo();
            commands::refresh(self);
        }
    }

    fn event(&self, event: DeskEvent) {
        match event {
            DeskEvent::Skipped { message } => crate::files::tell(&self.desk.root, &message),
            DeskEvent::PasswordNeeded { file, title } => {
                let asking = PasswordDialog::ask(&self.session, &self.root, file, &title);
                if let Some(before) = self.asking.replace(Some(asking)) {
                    before.close();
                }
            }
            DeskEvent::PasswordTried { file, is_right } => {
                let asking = self.asking.borrow().clone();
                if let Some(asking) = asking.filter(|asking| asking.file == file) {
                    asking.tried(is_right);
                }
            }
            DeskEvent::CanClose => {
                self.session.end();
                self.root.destroy();
            }
        }
    }
}

/// The panel has room for the words also when the text of the system is larger.
fn follow_the_size_of_the_text(split: &adw::OverlaySplitView) {
    fn fit(split: &glib::WeakRef<adw::OverlaySplitView>) {
        if let Some(split) = split.upgrade() {
            split.set_max_sidebar_width(PANEL_WIDTH * style::text_scale().max(1.0));
            split.set_min_sidebar_width(PANEL_WIDTH);
        }
    }
    let split = split.downgrade();
    fit(&split);
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_xft_dpi_notify(move |_| fit(&split));
    }
}
