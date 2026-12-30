//! The main window: the desk on the left, the panel of the tools on the right.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_core::APP_NAME;
use pdfapp_desk::{Changes, Desk, DeskEvent, LeaveAnswer, Stage};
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
/// Narrower than this the editor has no panel beside the pages, and then no small pictures.
const PANEL_FROM: f64 = 899.0;
const PICTURES_FROM: f64 = 699.0;

pub struct Window {
    this: Weak<Window>,
    pub root: adw::ApplicationWindow,
    pub session: Rc<Session>,
    pub desk: Rc<DeskView>,
    pub panel: Rc<Panel>,
    title: adw::WindowTitle,
    add: gtk::Button,
    undo: gtk::Button,
    redo: gtk::Button,
    /// Back to the tools, while the panel with its own button is away.
    back: gtk::Button,
    split: adw::OverlaySplitView,
    /// Shows the panel over the pages, where there is no room for both.
    show_panel: gtk::ToggleButton,
    is_narrow: Cell<bool>,
    asking: RefCell<Option<Rc<PasswordDialog>>>,
    /// The question before leaving a job in the middle.
    stopping: RefCell<Option<adw::AlertDialog>>,
    /// The question before losing what was added to a document.
    leaving: RefCell<Option<adw::AlertDialog>>,
    /// What to give back for the session to be able to end again, during a job.
    holding: Cell<Option<u32>>,
}

impl Window {
    pub fn open(application: &adw::Application, session: &Rc<Session>) -> Rc<Window> {
        let menus = (menu::documents(session.lang), menu::pages(session.lang));
        let desk = DeskView::new(session, &menus.0, &menus.1);
        let panel = Panel::new(session, &desk.editor);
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
            .tooltip_text(session.text("app.menu.main"))
            // It opens with F10.
            .primary(true)
            .build();
        menu_button.update_property(&[Property::Label(session.text("app.menu.main"))]);
        let (session_, editor) = (session.clone(), Rc::downgrade(&desk.editor));
        menu_button.set_create_popup_func(move |button| {
            let of_the_editor = editor.upgrade();
            match of_the_editor.and_then(|view| menu::of_the_editor(&view)) {
                Some(menu) => {
                    menu.give_to(button);
                    button.set_menu_model(Some(&menu.model));
                }
                None => button.set_menu_model(Some(&menu::main(session_.lang))),
            }
        });
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let back = icon_button("go-previous-symbolic", "back");
        back.set_visible(false);
        header.pack_start(&back);
        let add = icon_button("list-add-symbolic", "add-files");
        header.pack_start(&add);
        header.pack_start(&undo);
        header.pack_start(&redo);
        header.pack_end(&menu_button);
        let label = session.text("app.editor.panel");
        let show_panel = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(label)
            .visible(false)
            .build();
        show_panel.update_property(&[Property::Label(label)]);
        header.pack_end(&show_panel);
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
        let window = Rc::new_cyclic(|this| Window {
            this: this.clone(),
            root,
            session: session.clone(),
            desk,
            panel,
            title,
            add,
            undo,
            redo,
            back,
            split: split.clone(),
            show_panel,
            is_narrow: Cell::default(),
            asking: RefCell::default(),
            stopping: RefCell::default(),
            leaving: RefCell::default(),
            holding: Cell::default(),
        });
        drag::take_in(&window.desk, &split);
        menu::open_with_the_keyboard(&window.desk, &menus.0);
        menu::open_with_the_keyboard(&window.desk.pages, &menus.1);
        commands::install(&window);
        window.follow();
        window.follow_the_width();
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
        self.desk.editor.when_it_changes(move || {
            if let Some(window) = this.upgrade() {
                window.show_title();
                window.show_undo();
                commands::refresh(&window);
            }
        });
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
        let (title, detail) = self.session.read(|desk| {
            let (title, detail) = desk.title();
            // As the text editors of this desktop do.
            let title = match desk.has_unsaved_edits() {
                true => format!("• {title}"),
                false => title,
            };
            (title, detail)
        });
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
        // The tools of the editor would move when the first of them comes.
        let is_there = names.iter().any(Option::is_some) || self.desk.editor.is_open();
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

    // ----------------------------------------------------------------------------- the editor

    /// In the editor there is a third thing beside the pages and the panel: where there is no room for all,
    /// the panel goes away first and then the small pictures, each with a button to show it over the pages.
    fn follow_the_width(self: &Rc<Self>) {
        fn at(width: f64) -> adw::BreakpointCondition {
            let kind = adw::BreakpointConditionLengthType::MaxWidth;
            adw::BreakpointCondition::new_length(kind, width, adw::LengthUnit::Px)
        }
        // With larger text only the panel is wider, and by so much there must be more room.
        let with_the_panel = || at(PANEL_FROM + PANEL_WIDTH * (style::text_scale().max(1.0) - 1.0));
        let narrow = adw::Breakpoint::new(with_the_panel());
        let narrower = adw::Breakpoint::new(at(PICTURES_FROM));
        if let Some(settings) = gtk::Settings::default() {
            let narrow = narrow.downgrade();
            settings.connect_gtk_xft_dpi_notify(move |_| {
                if let Some(narrow) = narrow.upgrade() {
                    narrow.set_condition(Some(&with_the_panel()));
                }
            });
        }
        for (breakpoint, are_pictures_away) in [(&narrow, false), (&narrower, true)] {
            for is_there in [true, false] {
                let this = Rc::downgrade(self);
                let change = move |_: &adw::Breakpoint| {
                    if let Some(window) = this.upgrade() {
                        window.is_narrow.set(is_there);
                        window.desk.editor.set_narrow(is_there && are_pictures_away);
                        window.arrange();
                    }
                };
                match is_there {
                    true => breakpoint.connect_apply(change),
                    false => breakpoint.connect_unapply(change),
                };
            }
        }
        self.root.add_breakpoint(narrow);
        // Of those that hold, the last one counts.
        self.root.add_breakpoint(narrower);
        let show = self
            .split
            .bind_property("show-sidebar", &self.show_panel, "active");
        show.bidirectional().sync_create().build();
        crate::editor::stay_where_there_is_room(&self.split);
        let split = self.split.downgrade();
        self.desk.editor.when_the_panel_is_left(move || {
            if let Some(split) = split.upgrade().filter(|split| split.is_collapsed()) {
                split.set_show_sidebar(false);
            }
        });
        let this = Rc::downgrade(self);
        self.split.connect_show_sidebar_notify(move |_| {
            if let Some(window) = this.upgrade() {
                window.show_the_way_back();
            }
        });
    }

    /// The panel is over the pages only in the editor: elsewhere it is all there is to do.
    fn arrange(&self) {
        let is_over = self.desk.editor.is_open() && self.is_narrow.get();
        self.show_panel.set_visible(is_over);
        if self.split.is_collapsed() != is_over {
            self.split.set_collapsed(is_over);
            self.split.set_show_sidebar(!is_over);
        }
        self.add.set_visible(!self.desk.editor.is_open());
        self.show_the_way_back();
    }

    fn show_the_way_back(&self) {
        let can_go_back = self.session.read(|desk| desk.can_go_back());
        self.back
            .set_visible(can_go_back && self.split.is_collapsed());
    }

    /// The desk asks before losing what was added to a document, whatever the person did.
    fn ask_before_leaving(self: &Rc<Self>) {
        let question = self.session.read(|desk| desk.leave_question());
        let Some(question) = question else {
            if let Some(dialog) = self.leaving.take() {
                dialog.force_close();
            }
            return;
        };
        if self.leaving.borrow().is_some() {
            return;
        }
        let dialog = adw::AlertDialog::new(Some(&question.title), Some(&question.detail));
        dialog.add_responses(&[
            ("stay", &question.stay),
            ("discard", &question.discard),
            ("save", &question.save),
        ]);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("save", question.can_save);
        dialog.set_default_response(Some(if question.can_save { "save" } else { "stay" }));
        dialog.set_close_response("stay");
        let this = Rc::downgrade(self);
        dialog.connect_response(None, move |_, answer| {
            let Some(window) = this.upgrade() else { return };
            window.leaving.take();
            let answer = match answer {
                "save" => LeaveAnswer::Save,
                "discard" => LeaveAnswer::Discard,
                _ => LeaveAnswer::Stay,
            };
            window.session.run(|desk| desk.answer_leaving(answer));
        });
        dialog.present(Some(&self.root));
        self.leaving.replace(Some(dialog));
    }

    // --------------------------------------------------------------------------- the closing

    /// It really closes when the job has cleaned up after itself.
    fn close(self: &Rc<Self>) -> glib::Propagation {
        self.desk.editor.confirm_typed();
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
        self.arrange();
        if changes.contains(Changes::QUESTION)
            && let Some(window) = self.this.upgrade()
        {
            window.ask_before_leaving();
        }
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
