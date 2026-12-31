//! The right side of the window: what to do with the documents. It goes from the list of the
//! tools to the options of one, to the progress, to the results.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_desk::{Changes, Stage};

use crate::editor::EditorView;
use crate::editor::properties::PropertiesPage;
use crate::options::OptionsPage;
use crate::progress::ProgressPage;
use crate::results;
use crate::session::Session;
use crate::tools::ToolsPage;

/// Most jobs end before anyone could read how far they are: that appears only for the others.
const UNNOTICED: Duration = Duration::from_millis(250);

/// Escape pressed again within this time is about the job that has just been stopped.
const TWICE: Duration = Duration::from_secs(2);

pub struct Panel {
    pub root: adw::ToolbarView,
    session: Rc<Session>,
    search: gtk::SearchEntry,
    back: gtk::Button,
    pages: gtk::Stack,
    tools: Rc<ToolsPage>,
    options: RefCell<Option<Rc<OptionsPage>>>,
    /// In the place of the options and of all that follows, while there are pages in the editor.
    editor: Rc<EditorView>,
    properties: RefCell<Option<Rc<PropertiesPage>>>,
    progress: RefCell<Option<ProgressPage>>,
    /// The first button of the results, when there are some.
    first_to_do: RefCell<Option<gtk::Button>>,
    shown: Cell<Option<Stage>>,
    /// The last stage of the desk, which may not have been shown.
    stage: Cell<Option<Stage>>,
    waiting: RefCell<Option<glib::SourceId>>,
    /// The keyboard was here before a button that had it stopped working or went away.
    has_keyboard: Cell<bool>,
    /// The page has changed: the keyboard goes there, once all of it is as it must be.
    wants_keyboard: Cell<bool>,
    /// It is the page of before the job, as it was.
    is_same_page: Cell<bool>,
    /// The person has asked the job of now to stop.
    is_stopping: Cell<bool>,
    stopped: Cell<Option<Instant>>,
}

impl Panel {
    pub fn new(session: &Rc<Session>, editor: &Rc<EditorView>) -> Rc<Panel> {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(session.text("app.search"))
            .hexpand(true)
            .build();
        search.update_property(&[Property::Label(session.text("app.search"))]);
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .action_name("win.back")
            .tooltip_text(crate::commands::tooltip(session, "back"))
            .visible(false)
            .build();
        back.update_property(&[Property::Label(session.text("app.menu.back"))]);
        let header = adw::HeaderBar::builder().title_widget(&search).build();
        header.pack_start(&back);

        let tools = ToolsPage::new(session);
        let pages = gtk::Stack::builder()
            .transition_duration(180)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .vexpand(true)
            .build();
        pages.add_child(&tools.root);
        let root = adw::ToolbarView::builder().content(&pages).build();
        root.add_top_bar(&header);

        let panel = Rc::new(Panel {
            root,
            session: session.clone(),
            search,
            back,
            pages,
            tools,
            options: RefCell::default(),
            editor: editor.clone(),
            properties: RefCell::default(),
            progress: RefCell::default(),
            first_to_do: RefCell::default(),
            shown: Cell::new(Some(Stage::Tools)),
            stage: Cell::new(Some(Stage::Tools)),
            waiting: RefCell::default(),
            has_keyboard: Cell::new(false),
            wants_keyboard: Cell::new(false),
            is_same_page: Cell::new(false),
            is_stopping: Cell::new(false),
            stopped: Cell::new(None),
        });
        panel.follow_the_search();
        let this = Rc::downgrade(&panel);
        editor.when_it_changes(move || {
            if let Some(panel) = this.upgrade()
                && let Some(properties) = &*panel.properties.borrow()
            {
                properties.refresh();
            }
        });
        panel
    }

    // --------------------------------------------------------------------------- the search

    fn follow_the_search(self: &Rc<Self>) {
        let session = self.session.clone();
        // At every letter: the list is short, there is nothing to wait for.
        self.search.connect_changed(move |search| {
            let typed = search.text();
            session.run(|desk| desk.search_for(&typed));
        });
        let panel = Rc::downgrade(self);
        self.search.connect_activate(move |search| {
            if let Some(panel) = panel.upgrade()
                && !search.text().is_empty()
            {
                // The keyboard goes along with the choice, as from the list.
                panel.tools.take_focus();
                panel.tools.choose_first();
            }
        });
        let session = self.session.clone();
        self.search.connect_stop_search(move |search| {
            if !search.text().is_empty() {
                search.set_text("");
                return;
            }
            // Nothing to clear: the key has its other meaning.
            session.run(|desk| desk.go_back());
        });
        let keys = gtk::EventControllerKey::new();
        let panel = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let panel = panel.upgrade();
            let is_down = key == gtk::gdk::Key::Down;
            match panel.filter(|_| is_down) {
                Some(panel) if panel.shown.get() == Some(Stage::Tools) => {
                    panel.tools.take_focus();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.search.add_controller(keys);
    }

    /// Puts the keyboard in the search field.
    pub fn search(&self) {
        self.search.grab_focus();
        self.search.select_region(0, -1);
    }

    // --------------------------------------------------------------------------- the pages

    pub fn update(self: &Rc<Self>, changes: Changes) {
        self.follow_the_keyboard();
        if changes.contains(Changes::TOOLS) {
            self.tools.refresh();
            let search = self.session.read(|desk| desk.search().to_owned());
            if self.search.text() != search {
                self.search.set_text(&search);
            }
        }
        let is_editing = self.properties.borrow().is_some();
        if changes.contains(Changes::STAGE) || is_editing != self.editor.is_open() {
            self.show_stage();
            let (can_go_back, is_running) = self
                .session
                .read(|desk| (desk.can_go_back(), desk.stage() == Stage::Running));
            self.back.set_visible(can_go_back);
            if is_running && self.search.focus_child().is_some() {
                // GTK does not tell a field that it has lost the keyboard in this way.
                let window = self.root.root().and_downcast::<gtk::Window>();
                if let Some(window) = window {
                    gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
                }
            }
            self.search.set_sensitive(!is_running);
        }
        let on_options = Changes::OPTIONS
            | Changes::FILES
            | Changes::DETAILS
            | Changes::STAGE
            | Changes::DESTINATION;
        if changes.intersects(on_options)
            && let Some(options) = &*self.options.borrow()
        {
            options.refresh();
        }
        if changes.intersects(Changes::PROGRESS | Changes::STAGE)
            && let Some(progress) = &*self.progress.borrow()
        {
            progress.refresh();
        }
        if changes.contains(Changes::PROGRESS) && self.session.read(|desk| desk.is_stopping()) {
            self.is_stopping.set(true);
        }
        self.give_the_keyboard();
    }

    /// Remembers whether the keyboard is on this side. When nobody has it, it is because the
    /// element that had it can no longer be used: it is where it was before.
    fn follow_the_keyboard(&self) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
        if let Some(focus) = focus {
            let is_here = focus.is_ancestor(&self.pages) || focus == self.back;
            self.has_keyboard.set(is_here);
        }
    }

    /// Nobody else has taken it meanwhile. What had it elsewhere may have lost it, such as the
    /// search, which cannot be used during a job.
    fn give_the_keyboard(&self) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
        let is_lost = focus.is_none_or(|focus| !focus.is_sensitive());
        if !self.wants_keyboard.take() || !(self.has_keyboard.get() || is_lost) {
            return;
        }
        let options = self.options.borrow().clone();
        match (options, self.shown.get()) {
            (Some(options), Some(Stage::Options)) if self.is_same_page.take() => {
                options.focus_start();
            }
            (Some(options), Some(Stage::Options)) => options.take_focus(),
            (_, Some(Stage::Running)) => {
                if let Some(progress) = &*self.progress.borrow() {
                    progress.take_focus();
                }
            }
            (_, Some(Stage::Results)) if self.first_to_do.borrow().is_some() => {
                if let Some(first) = self.first_to_do.borrow().clone() {
                    first.grab_focus();
                }
            }
            _ => {
                if let Some(page) = self.pages.visible_child() {
                    page.child_focus(gtk::DirectionType::TabForward);
                }
            }
        }
    }

    /// A job has been stopped a moment ago.
    pub fn has_just_stopped(&self) -> bool {
        let stopped = self.stopped.get();
        stopped.is_some_and(|stopped| stopped.elapsed() < TWICE)
    }

    fn show_stage(self: &Rc<Self>) {
        if let Some(waiting) = self.waiting.take() {
            waiting.remove();
        }
        let Some(stage) = self.session.read(|desk| Some(desk.stage())) else {
            return;
        };
        let before = self.stage.replace(Some(stage));
        if before == Some(Stage::Running) && self.is_stopping.take() {
            self.stopped.set(Some(Instant::now()));
        }
        if self.editor.is_open() {
            return self.show_the_properties();
        }
        if stage != Stage::Running {
            // The job did not start, or was stopped at once: the options are where they were.
            let has_options = self.options.borrow().is_some();
            let is_back = stage == Stage::Options && before == Some(Stage::Running) && has_options;
            return self.show(stage, is_back);
        }
        let panel = Rc::downgrade(self);
        let show = glib::timeout_add_local_once(UNNOTICED, move || {
            if let Some(panel) = panel.upgrade() {
                panel.waiting.take();
                panel.follow_the_keyboard();
                panel.show(Stage::Running, false);
                panel.give_the_keyboard();
            }
        });
        self.waiting.replace(Some(show));
    }

    /// They stay there while the document is saved, and beside its results. The keyboard is on the pages.
    fn show_the_properties(&self) {
        if self.properties.borrow().is_some() {
            return;
        }
        let page = PropertiesPage::new(&self.editor);
        let root = page.root();
        self.properties.replace(Some(page));
        self.options.take();
        self.progress.take();
        self.shown.set(None);
        self.turn_to(&root, true);
        self.editor.take_the_keyboard();
    }

    fn show(self: &Rc<Self>, stage: Stage, is_back: bool) {
        self.properties.take();
        let before = self.shown.replace(Some(stage));
        self.wants_keyboard.set(true);
        self.is_same_page.set(is_back);
        if before == Some(stage) && (stage != Stage::Options || is_back) {
            return;
        }
        let next: gtk::Widget = match stage {
            Stage::Tools => {
                self.options.take();
                self.tools.root.clone().upcast()
            }
            Stage::Options => {
                let kept = self.options.borrow().clone().filter(|_| is_back);
                let page = kept.unwrap_or_else(|| OptionsPage::new(&self.session));
                let root = page.root();
                self.options.replace(Some(page));
                root
            }
            Stage::Running => {
                let page = ProgressPage::new(&self.session);
                let root = page.root();
                self.progress.replace(Some(page));
                root
            }
            Stage::Results => {
                let (page, first) = results::page(&self.session);
                self.first_to_do.replace(first);
                page
            }
        };
        self.turn_to(&next, before.map(order) <= Some(order(stage)));
        if stage != Stage::Running {
            self.progress.take();
        }
    }

    fn turn_to(&self, next: &gtk::Widget, is_forward: bool) {
        if next.parent().is_none() {
            self.pages.add_child(next);
        }
        let before = self.pages.visible_child();
        self.pages.set_transition_type(match is_forward {
            true => gtk::StackTransitionType::SlideLeft,
            false => gtk::StackTransitionType::SlideRight,
        });
        self.pages.set_visible_child(next);
        // Those no longer needed go once they are out of sight, except the one the job may
        // come back to.
        let is_needed = |page: &gtk::Widget| {
            let options = self.options.borrow();
            page == next
                || page == self.tools.root.upcast_ref::<gtk::Widget>()
                || options
                    .as_ref()
                    .is_some_and(|options| *page == options.root())
        };
        let mut page = self.pages.first_child();
        while let Some(one) = page {
            page = one.next_sibling();
            if !is_needed(&one) && Some(&one) != before.as_ref() {
                self.pages.remove(&one);
            }
        }
    }

    // ------------------------------------------------------------------------ the commands

    /// The button that starts, also from the keyboard.
    pub fn start(&self) {
        if self.properties.borrow().is_some() {
            return self.editor.save();
        }
        if let Some(options) = self.options.borrow().clone() {
            options.start();
        }
    }
}

/// The pages from left to right.
fn order(stage: Stage) -> u8 {
    match stage {
        Stage::Tools => 0,
        Stage::Options => 1,
        Stage::Running => 2,
        Stage::Results => 3,
    }
}

/// The parts the pages of the panel share: a title, something that scrolls, and the buttons
/// that stay in sight.
pub struct Page {
    pub root: adw::ToolbarView,
    pub title: gtk::Label,
    pub body: gtk::Box,
    pub footer: gtk::Box,
}

impl Page {
    pub fn new(title: &str, detail: Option<&str>) -> Page {
        let column = |class: &str, spacing| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .css_classes([class])
                .build()
        };
        let (body, footer) = (column("page", 18), column("footer", 12));
        let header = column("top", 4);
        let title = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["title-2"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        header.append(&title);
        if let Some(detail) = detail {
            header.append(&words(detail, &["dim-label"]));
        }
        body.append(&header);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&body)
            .build();
        let root = adw::ToolbarView::builder().content(&scrolled).build();
        root.add_bottom_bar(&footer);
        Page {
            root,
            title,
            body,
            footer,
        }
    }
}

/// Some words that take as many lines as they need.
pub fn words(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .attributes(&without_hyphens())
        .css_classes(classes.to_vec())
        .build()
}

/// The name of a file is not a word: a hyphen where it goes to another line would seem a part
/// of it.
pub fn without_hyphens() -> gtk::pango::AttrList {
    let attributes = gtk::pango::AttrList::new();
    attributes.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    attributes
}

/// A button as wide as the panel.
pub fn wide_button(label: &str, is_main: bool) -> gtk::Button {
    let words = gtk::Label::builder()
        .label(label)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let button = gtk::Button::builder()
        .child(&words)
        .css_classes(["pill"])
        .build();
    button.update_property(&[Property::Label(label)]);
    if is_main {
        button.add_css_class("suggested-action");
    }
    button
}
