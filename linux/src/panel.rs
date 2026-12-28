//! The right side of the window: what to do with the documents. It goes from the list of the
//! tools to the options of one, to the progress, to the results.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_desk::{Changes, Stage};

use crate::options::OptionsPage;
use crate::progress::ProgressPage;
use crate::results;
use crate::session::Session;
use crate::tools::ToolsPage;

/// Most jobs end before anyone could read how far they are: that appears only for the others.
const UNNOTICED: Duration = Duration::from_millis(250);

pub struct Panel {
    pub root: adw::ToolbarView,
    session: Rc<Session>,
    search: gtk::SearchEntry,
    back: gtk::Button,
    pages: gtk::Stack,
    tools: Rc<ToolsPage>,
    options: RefCell<Option<Rc<OptionsPage>>>,
    progress: RefCell<Option<ProgressPage>>,
    shown: Cell<Option<Stage>>,
    /// The last stage of the desk, which may not have been shown.
    stage: Cell<Option<Stage>>,
    waiting: RefCell<Option<glib::SourceId>>,
}

impl Panel {
    pub fn new(session: &Rc<Session>) -> Rc<Panel> {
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
            progress: RefCell::default(),
            shown: Cell::new(Some(Stage::Tools)),
            stage: Cell::new(Some(Stage::Tools)),
            waiting: RefCell::default(),
        });
        panel.follow_the_search();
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
        if changes.contains(Changes::TOOLS) {
            self.tools.refresh();
            let search = self.session.read(|desk| desk.search().to_owned());
            if self.search.text() != search {
                self.search.set_text(&search);
            }
        }
        if changes.contains(Changes::STAGE) {
            self.show_stage();
            let (can_go_back, is_running) = self
                .session
                .read(|desk| (desk.can_go_back(), desk.stage() == Stage::Running));
            self.back.set_visible(can_go_back);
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
    }

    fn show_stage(self: &Rc<Self>) {
        if let Some(waiting) = self.waiting.take() {
            waiting.remove();
        }
        let Some(stage) = self.session.read(|desk| Some(desk.stage())) else {
            return;
        };
        let before = self.stage.replace(Some(stage));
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
                panel.show(Stage::Running, false);
            }
        });
        self.waiting.replace(Some(show));
    }

    fn show(self: &Rc<Self>, stage: Stage, is_back: bool) {
        let before = self.shown.replace(Some(stage));
        if before == Some(stage) && (stage != Stage::Options || is_back) {
            return;
        }
        let had_focus = self.pages.focus_child().is_some();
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
            Stage::Results => results::page(&self.session),
        };
        self.turn_to(&next, before.map(order) <= Some(order(stage)));
        if stage != Stage::Running {
            self.progress.take();
        }
        if had_focus {
            let options = self.options.borrow().clone();
            match options.filter(|_| stage == Stage::Options) {
                Some(options) => options.take_focus(),
                None => drop(next.child_focus(gtk::DirectionType::TabForward)),
            }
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
        Page { root, body, footer }
    }
}

/// Some words that take as many lines as they need.
pub fn words(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(classes.to_vec())
        .build()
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
