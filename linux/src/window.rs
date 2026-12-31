//! The main window: the desk on the left, the panel of the tools on the right.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_core::{APP_NAME, texts};
use pdfapp_desk::{Changes, Desk, DeskEvent, LeaveAnswer, Stage};
use pdfapp_linux::style;

use crate::desk::DeskView;
use crate::files::ask_folder;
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
const PANEL_FROM: f64 = 900.0;
const PICTURES_FROM: f64 = 700.0;
/// How long saving can take when the app has been told to end.
const TIME_TO_SAVE: Duration = Duration::from_secs(5);
const PICTURES_WIDTH: f64 = crate::editor::PICTURES_WIDTH;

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
    is_arranging: Cell<bool>,
    /// The app has been told to end, and is saving.
    is_ending: Cell<bool>,
    /// Who has the keyboard, to know when it goes out of sight.
    keyboard: glib::WeakRef<gtk::Widget>,
    asking: RefCell<Option<Rc<PasswordDialog>>>,
    /// The question before leaving a job in the middle.
    stopping: RefCell<Option<adw::AlertDialog>>,
    /// The question before losing what was added to a document.
    leaving: RefCell<Option<adw::AlertDialog>>,
    /// What to give back for the session to be able to end again, during a job.
    holding: RefCell<Option<(Option<u32>, String)>>,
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
        let editor = Rc::downgrade(&desk.editor);
        menu_button.connect_active_notify(move |button| {
            if let Some(view) = editor.upgrade().filter(|_| !button.is_active()) {
                view.after_a_menu(button);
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
            is_arranging: Cell::default(),
            is_ending: Cell::default(),
            keyboard: glib::WeakRef::new(),
            asking: RefCell::default(),
            stopping: RefCell::default(),
            leaving: RefCell::default(),
            holding: RefCell::default(),
        });
        drag::take_in(&window.desk, &split);
        menu::open_with_the_keyboard(&window.desk, &menus.0);
        menu::open_with_the_keyboard(&window.desk.pages, &menus.1);
        commands::install(&window);
        window.follow();
        window.follow_the_width();
        window.listen_to_the_system();
        window.follow_the_keyboard();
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
                window.hold_the_session();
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
    ///
    /// The breakpoints of libadwaita are not used: while they change something they take all the content away
    /// for a moment, and with it the keyboard, which then is on the first button of the window.
    fn follow_the_width(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.root.connect_realize(move |root| {
            let this = this.clone();
            if let Some(surface) = root.surface() {
                surface.connect_layout(move |_, _, _| {
                    if let Some(window) = this.upgrade() {
                        window.arrange_later();
                    }
                });
            }
        });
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

    /// Not while the widgets are being placed.
    fn arrange_later(&self) {
        if self.is_arranging.replace(true) {
            return;
        }
        let this = self.this.clone();
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(window) = this.upgrade() {
                window.is_arranging.set(false);
                window.arrange();
            }
            glib::ControlFlow::Break
        });
    }

    /// The panel is over the pages only in the editor: elsewhere it is all there is to do.
    fn arrange(&self) {
        let is_editing = self.desk.editor.is_open();
        let width = f64::from(self.root.width());
        // It has no size yet.
        let is_known = width > 0.0;
        // Larger text makes the panel wider, and by so much there must be more room.
        let text = style::text_scale().max(1.0);
        let panel = (PANEL_WIDTH * text).min(width * PANEL_SHARE);
        let is_over = is_editing && is_known && width < PANEL_FROM + PANEL_WIDTH * (text - 1.0);
        let beside = if is_over { width } else { width - panel };
        // The page has at least half of what is left.
        let are_pictures_away = width < PICTURES_FROM || beside < 2.0 * PICTURES_WIDTH;
        let keyboard = gtk::prelude::GtkWindowExt::focus(&self.root);
        self.show_panel.set_visible(is_over);
        if self.split.is_collapsed() != is_over {
            self.split.set_collapsed(is_over);
            self.split.set_show_sidebar(!is_over);
        }
        self.desk
            .editor
            .set_narrow(is_editing && is_known && are_pictures_away);
        self.add.set_visible(!is_editing);
        self.show_the_way_back();
        let Some(keyboard) = keyboard else { return };
        let panel = self.split.sidebar();
        let is_in_the_panel = panel.is_some_and(|panel| keyboard.is_ancestor(&panel));
        if is_in_the_panel && !self.split.shows_sidebar() {
            // It slides away, and until then it would have the keys.
            self.desk.editor.take_the_keyboard();
        } else if gtk::prelude::GtkWindowExt::focus(&self.root).as_ref() != Some(&keyboard)
            && keyboard.is_mapped()
        {
            // Whatever goes away, who had the keyboard and is still there has it.
            keyboard.grab_focus();
        }
    }

    /// When who has the keyboard goes out of sight GTK gives it to the first button of the window, which undoes:
    /// in the editor it goes to the pages.
    fn follow_the_keyboard(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.root.connect_focus_widget_notify(move |root| {
            let Some(window) = this.upgrade() else { return };
            let now = gtk::prelude::GtkWindowExt::focus(root);
            let before = window.keyboard.upgrade();
            window.keyboard.set(now.as_ref());
            // A menu that is closed gives it back by itself.
            let was_in_the_window = before.filter(|before| {
                before.ancestor(gtk::Popover::static_type()).is_none()
                    && before.ancestor(adw::Dialog::static_type()).is_none()
            });
            let Some(before) = was_in_the_window else {
                return;
            };
            let this = Rc::downgrade(&window);
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
                if let Some(window) = this.upgrade()
                    && !before.is_mapped()
                    && window.desk.editor.is_open()
                    && window.root.visible_dialog().is_none()
                    && gtk::prelude::GtkWindowExt::focus(&window.root) == now
                {
                    window.desk.editor.take_the_keyboard();
                }
                glib::ControlFlow::Break
            });
        });
    }

    /// What is over the pages in a narrow window goes away. False when there is nothing.
    pub fn uncover_the_pages(&self) -> bool {
        let is_panel_over = self.split.is_collapsed() && self.split.shows_sidebar();
        if is_panel_over {
            self.desk.editor.leave_the_panel();
        }
        is_panel_over || self.desk.editor.uncover_the_pages()
    }

    /// Puts the keyboard in the search of the tools, also where the panel is away.
    pub fn search(&self) {
        if self.split.is_collapsed() {
            self.split.set_show_sidebar(true);
        }
        self.panel.search();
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
                "save" => return window.save_and_leave(),
                "discard" => LeaveAnswer::Discard,
                _ => LeaveAnswer::Stay,
            };
            window.session.run(|desk| desk.answer_leaving(answer));
        });
        dialog.present(Some(&self.root));
        self.leaving.replace(Some(dialog));
    }

    /// The same way as saving without leaving: when there is no folder for the file it is asked for first, and
    /// without an answer nothing is left.
    fn save_and_leave(self: &Rc<Self>) {
        if !self.session.needs_destination() {
            return self
                .session
                .run(|desk| desk.answer_leaving(LeaveAnswer::Save));
        }
        let window = self.clone();
        glib::spawn_future_local(async move {
            let answer = match ask_folder(&window.root, &window.session).await {
                true => LeaveAnswer::Save,
                false => LeaveAnswer::Stay,
            };
            window.session.run(|desk| desk.answer_leaving(answer));
        });
    }

    /// At the end of the session the desktop asks first, because the app holds it: see
    /// [`Self::hold_the_session`]. Who goes on all the same, or ends the app from outside, sends one of these
    /// signals, or two of them one after the other, and there may be nobody to answer a question any more.
    fn listen_to_the_system(self: &Rc<Self>) {
        const ENDS: [i32; 3] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM];
        for signal in ENDS {
            let this = Rc::downgrade(self);
            glib_unix::unix_signal_add_local(signal, move || {
                this.upgrade().map_or(glib::ControlFlow::Break, |window| {
                    window.told_to_end();
                    glib::ControlFlow::Continue
                })
            });
        }
        crate::signals::give_room(&ENDS);
    }

    /// What was added, also the text being written, is saved in a new file as always. Only when there is no
    /// place for it the question is asked, and the app stays.
    fn told_to_end(self: &Rc<Self>) {
        if self.is_ending.replace(true) {
            return;
        }
        self.desk.editor.finish_signing();
        self.desk.editor.finish_what_is_begun();
        // A question that is open may be about something else, and its answer would do that.
        self.session
            .run(|desk| desk.answer_leaving(LeaveAnswer::Stay));
        // The saving can also have begun before, and never end.
        let can_be_lost = self
            .session
            .read(|desk| desk.has_unsaved_edits() || desk.is_leaving());
        // It stops a job too, and removes what it had half done.
        self.session.run(Desk::close);
        let question = self.session.read(|desk| desk.leave_question());
        if let Some(question) = question {
            if !question.can_save || self.session.needs_destination() {
                self.is_ending.set(false);
                return;
            }
            self.session
                .run(|desk| desk.answer_leaving(LeaveAnswer::Save));
        }
        if !can_be_lost {
            return;
        }
        // The session does not wait for ever, and neither does a disk that does not answer: then the app ends
        // as it was told to.
        let this = Rc::downgrade(self);
        glib::timeout_add_local_once(TIME_TO_SAVE, move || {
            if let Some(window) = this.upgrade() {
                eprintln!("pdfapp: told to end, and what was added could not be saved");
                window.session.end();
                window.root.destroy();
            }
        });
    }

    // --------------------------------------------------------------------------- the closing

    /// It really closes when the job has cleaned up after itself.
    fn close(self: &Rc<Self>) -> glib::Propagation {
        // What is drawn on the sheet to sign on is nowhere else: it is to be used or sent away first.
        if self.desk.editor.is_signing() {
            self.root.error_bell();
            return glib::Propagation::Stop;
        }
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

    /// During a job, and while something that was added is in no file, the desktop asks before ending the
    /// session, and says why.
    fn hold_the_session(&self) {
        let Some(application) = self.root.application() else {
            return;
        };
        let before = self.holding.borrow().as_ref().map(|(_, why)| why.clone());
        let reason = self.session.read(|desk| {
            if desk.stage() == Stage::Running {
                return desk.tool().map(|tool| tool.name.to_owned());
            }
            if !desk.has_unsaved_edits() {
                return None;
            }
            // At the tools the document is out of sight, and it is still the same.
            let Some(editor) = desk.editor() else {
                return before.clone();
            };
            let file = desk.file(editor.file())?;
            let title = "app.editor.unsaved.title";
            Some(texts::format(self.session.lang, title, &[&file.name]))
        });
        if before == reason {
            return;
        }
        if let Some((Some(cookie), _)) = self.holding.take() {
            application.uninhibit(cookie);
        }
        if let Some(reason) = reason {
            let what = gtk::ApplicationInhibitFlags::LOGOUT;
            let cookie = application.inhibit(Some(&self.root), what, Some(&reason));
            // Zero: this desktop has no such thing.
            let cookie = (cookie != 0).then_some(cookie);
            self.holding.replace(Some((cookie, reason)));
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
