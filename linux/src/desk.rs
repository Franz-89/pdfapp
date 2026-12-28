//! The left side of the window: the documents, or an invitation to bring some.
//!
//! A tool that works on single pages has its own view in the place of the documents: see
//! [`crate::pages`].

mod adding;
mod sight;

use std::cell::{Cell as Value, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gio, glib};
use pdfapp_desk::{Changes, FileId, FileState, FileView, Stage};
use pdfapp_linux::layout::Fit;

use crate::cell::Cell;
use crate::pages::PagesView;
use crate::papers::Papers;
use crate::session::Session;

pub struct DeskView {
    pub root: gtk::Overlay,
    pub grid: gtk::GridView,
    pub pages: Rc<PagesView>,
    pub(crate) session: Rc<Session>,
    /// The invitation, the documents or the pages.
    documents: gtk::Stack,
    scrolled: gtk::ScrolledWindow,
    ids: gio::ListStore,
    pub(crate) selection: gtk::MultiSelection,
    /// The places of the grid that exist now, with a document or without.
    cells: RefCell<Vec<(gtk::ListItem, Rc<Cell>)>>,
    fit: Value<Fit>,
    is_looking: Value<bool>,
    is_fitting: Value<bool>,
    pub(crate) papers: Papers,
    invitation: adw::StatusPage,
    pub(crate) mark: gtk::Box,
    /// What is over the window now, about to be let go.
    pub(crate) hovering: RefCell<Option<crate::drag::Hovering>>,
    adding: Rc<adding::Adding>,
    /// What to do again when the selection changes.
    on_selection: RefCell<Vec<Box<dyn Fn()>>>,
}

fn id_of(item: Option<glib::Object>) -> Option<FileId> {
    let item = item.and_downcast::<glib::BoxedAnyObject>()?;
    let id = *item.borrow::<FileId>();
    Some(id)
}

impl DeskView {
    pub fn new(session: &Rc<Session>, menu: &gio::Menu, on_pages: &gio::Menu) -> Rc<DeskView> {
        let ids = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(ids.clone()));
        let grid = gtk::GridView::builder()
            .model(&selection)
            .enable_rubberband(true)
            .css_classes(["documents"])
            .build();
        grid.update_property(&[Property::Label(session.text("app.desk"))]);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&grid)
            .build();

        let papers = Papers::default();
        let choose = gtk::Button::builder()
            .label(session.text("app.action.choose-files"))
            .action_name("win.add-files")
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        let invitation = adw::StatusPage::builder().child(&choose).build();
        let inviting = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .css_classes(["invitation"])
            .build();
        inviting.append(&papers);
        inviting.append(&invitation);
        let empty = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&inviting)
            .build();

        let documents = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .build();
        documents.add_named(&empty, Some("empty"));
        documents.add_named(&scrolled, Some("files"));
        let pages = PagesView::new(session, on_pages);
        documents.add_named(&pages.root, Some("pages"));

        // It only tells the size of the desk.
        let ruler = gtk::DrawingArea::builder().can_target(false).build();
        let mark = gtk::Box::builder()
            .css_classes(["mark"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .can_target(false)
            .visible(false)
            .build();
        let root = gtk::Overlay::builder()
            .child(&ruler)
            .vexpand(true)
            .css_classes(["desk"])
            .build();
        root.add_overlay(&documents);
        root.add_overlay(&mark);
        let adding = adding::Adding::new(session);
        root.add_overlay(&adding.root);

        let desk = Rc::new(DeskView {
            root,
            grid,
            pages,
            session: session.clone(),
            documents,
            scrolled,
            ids,
            selection,
            cells: RefCell::default(),
            fit: Value::default(),
            is_looking: Value::new(false),
            is_fitting: Value::new(false),
            papers,
            invitation,
            mark,
            hovering: RefCell::default(),
            adding,
            on_selection: RefCell::default(),
        });
        let this = Rc::downgrade(&desk);
        ruler.connect_resize(move |_, _, _| {
            if let Some(desk) = this.upgrade() {
                desk.fit_later();
                desk.pages.fit_later();
            }
        });
        desk.fill_the_grid(menu);
        desk.follow_the_view();
        desk.invite();
        desk
    }

    fn fill_the_grid(self: &Rc<Self>, menu: &gio::Menu) {
        let factory = gtk::SignalListItemFactory::new();
        let (this, menu) = (Rc::downgrade(self), menu.clone());
        factory.connect_setup(move |_, item| {
            if let (Some(desk), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                desk.set_up(item, &menu);
            }
        });
        let on_cell = |run: fn(&Rc<DeskView>, &gtk::ListItem, &Cell)| {
            let this = Rc::downgrade(self);
            move |_: &gtk::SignalListItemFactory, item: &glib::Object| {
                let (Some(desk), Some(item)) =
                    (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
                else {
                    return;
                };
                if let Some(cell) = desk.cell_of(item) {
                    run(&desk, item, &cell);
                }
            }
        };
        factory.connect_bind(on_cell(|desk, item, cell| {
            if let Some(id) = id_of(item.item()) {
                desk.show(item, cell, id);
            }
            desk.look_later();
        }));
        factory.connect_unbind(on_cell(|_, _, cell| cell.clear()));
        let this = Rc::downgrade(self);
        factory.connect_teardown(move |_, item| {
            if let (Some(desk), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                desk.cells.borrow_mut().retain(|(other, _)| other != item);
            }
        });
        self.grid.set_factory(Some(&factory));

        let this = Rc::downgrade(self);
        self.grid.connect_activate(move |_, position| {
            if let Some(desk) = this.upgrade() {
                desk.activate(position);
            }
        });
        let this = Rc::downgrade(self);
        self.selection.connect_selection_changed(move |_, _, _| {
            if let Some(desk) = this.upgrade() {
                desk.on_selection.borrow().iter().for_each(|run| run());
            }
        });
    }

    fn set_up(self: &Rc<Self>, item: &gtk::ListItem, menu: &gio::Menu) {
        let cell = Cell::new(&self.session);
        cell.set_fit(self.fit.get());
        item.set_child(Some(&cell.root));
        crate::drag::let_go(self, item, &cell);
        // From a document the pointer drags it; from the desk it selects those it goes over.
        let pointer = gtk::EventControllerMotion::new();
        let grid = self.grid.downgrade();
        pointer.connect_contains_pointer_notify(move |pointer| {
            if let Some(grid) = grid.upgrade() {
                grid.set_enable_rubberband(!pointer.contains_pointer());
            }
        });
        cell.root.add_controller(pointer);
        crate::menu::open_with_the_pointer(self, item, &cell.root, menu);
        self.cells.borrow_mut().push((item.clone(), cell));
    }

    fn cell_of(&self, item: &gtk::ListItem) -> Option<Rc<Cell>> {
        let cells = self.cells.borrow();
        let found = cells.iter().find(|(other, _)| other == item)?;
        Some(found.1.clone())
    }

    /// Looks for pictures when the documents move, and when there is more room for them.
    fn follow_the_view(self: &Rc<Self>) {
        let place = self.scrolled.vadjustment();
        let this = Rc::downgrade(self);
        place.connect_value_changed(move |_| look(&this));
        let this = Rc::downgrade(self);
        place.connect_changed(move |_| look(&this));
        let this = Rc::downgrade(self);
        self.root.connect_scale_factor_notify(move |_| look(&this));
        fn look(desk: &Weak<DeskView>) {
            if let Some(desk) = desk.upgrade() {
                desk.look_later();
            }
        }
        // Reaching the documents with the keyboard selects one: Delete and the menu work on it.
        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            let this = this.clone();
            // Which one has the keyboard is known just after.
            glib::idle_add_local_once(move || {
                if let Some(desk) = this.upgrade().filter(|desk| desk.is_by_keyboard()) {
                    desk.select_focused();
                }
            });
        });
        self.grid.add_controller(focus);
        let this = Rc::downgrade(self);
        crate::beside::when_clicked(&self.scrolled, &self.grid, move || {
            if let Some(desk) = this.upgrade() {
                desk.selection.unselect_all();
            }
        });
    }

    // ------------------------------------------------------------------ showing the documents

    pub fn update(self: &Rc<Self>, changes: Changes) {
        if changes.intersects(Changes::FILES | Changes::STAGE) {
            self.reload();
        }
        if changes.intersects(Changes::FILES | Changes::STAGE | Changes::DETAILS) {
            self.fit_later();
        }
        if changes.intersects(Changes::FILES | Changes::STAGE | Changes::DETAILS | Changes::OPTIONS)
        {
            self.refresh();
        }
        if changes.contains(Changes::OPTIONS) {
            self.adding.refresh();
        }
        self.pages.update(changes);
        self.show_what_there_is();
        if changes.contains(Changes::PREVIEWS) && !self.shows_pages() {
            let drawn = self.session.run(|desk| {
                // A page that cannot be drawn stays a plain sheet.
                desk.take_failed_previews();
                desk.take_drawn()
            });
            let drawn: HashSet<FileId> = drawn.into_iter().map(|one| one.file).collect();
            let cells = self.cells.borrow();
            let shown = cells
                .iter()
                .filter(|(_, cell)| cell.file().is_some_and(|file| drawn.contains(&file)));
            shown.for_each(|(_, cell)| cell.refresh_picture());
        }
    }

    /// Changes only the part of the list that is different, so that the rest does not move.
    fn reload(self: &Rc<Self>) {
        let ids = self.session.read(|desk| desk.shown().to_vec());
        self.invite();
        let before: Vec<FileId> = self
            .ids
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|item| id_of(Some(item)))
            .collect();
        let to_select = self.session.read(|desk| desk.files_to_select().to_vec());
        if before != ids {
            let selected: HashSet<FileId> = if to_select.is_empty() {
                self.selected().into_iter().collect()
            } else {
                to_select.into_iter().collect()
            };
            // Also from the button that invites to choose some files.
            let has_focus = self.documents.focus_child().is_some();
            let same = |one: &(&FileId, &FileId)| one.0 == one.1;
            let start = before.iter().zip(&ids).take_while(same).count();
            let (left, new) = (&before[start..], &ids[start..]);
            let end = left
                .iter()
                .rev()
                .zip(new.iter().rev())
                .take_while(same)
                .count();
            let new: Vec<glib::BoxedAnyObject> = new[..new.len() - end]
                .iter()
                .map(|&id| glib::BoxedAnyObject::new(id))
                .collect();
            self.ids
                .splice(start as u32, (left.len() - end) as u32, &new);
            self.show_what_there_is();
            self.select(&selected, has_focus);
        }
    }

    /// What scrolls now.
    pub(crate) fn view(&self) -> &gtk::ScrolledWindow {
        match self.shows_pages() {
            true => &self.pages.scrolled,
            false => &self.scrolled,
        }
    }

    pub fn shows_pages(&self) -> bool {
        self.session.read(|desk| desk.shows_pages())
    }

    /// Turns to the pages, to the documents or to the invitation.
    fn show_what_there_is(&self) {
        let next = match (self.shows_pages(), self.ids.n_items()) {
            (true, _) => "pages",
            (false, 0) => "empty",
            (false, _) => "files",
        };
        if self.documents.visible_child_name().as_deref() == Some(next) {
            return;
        }
        let has_focus = self.documents.focus_child().is_some();
        self.documents.set_visible_child_name(next);
        if has_focus {
            self.take_focus();
        }
    }

    fn select(&self, files: &HashSet<FileId>, has_focus: bool) {
        let count = self.ids.n_items();
        let chosen = gtk::Bitset::new_empty();
        for position in 0..count {
            if id_of(self.ids.item(position)).is_some_and(|id| files.contains(&id)) {
                chosen.add(position);
            }
        }
        self.selection
            .set_selection(&chosen, &gtk::Bitset::new_range(0, count));
        // The keyboard goes with the documents.
        if has_focus && count > 0 {
            let first = if chosen.is_empty() {
                0
            } else {
                chosen.minimum()
            };
            self.grid
                .scroll_to(first, gtk::ListScrollFlags::FOCUS, None);
        }
    }

    fn invite(&self) {
        let words = self.session.read(|desk| Some(desk.empty_words()));
        if let Some((title, detail)) = words {
            self.invitation.set_title(title);
            // It is read as markup.
            self.invitation
                .set_description(Some(&glib::markup_escape_text(detail)));
        }
    }

    fn refresh(&self) {
        let cells = self.cells.borrow().clone();
        for (item, cell) in cells {
            if let Some(id) = cell.file() {
                self.show(&item, &cell, id);
            }
        }
    }

    fn show(&self, item: &gtk::ListItem, cell: &Cell, id: FileId) {
        let (file, can_edit) = self
            .session
            .read(|desk| (desk.file(id), desk.can_edit_files()));
        if let Some(file) = file {
            item.set_accessible_label(&file.label);
            cell.show(&file, can_edit);
        }
    }

    // -------------------------------------------------------------------------- the selection

    pub fn when_selection_changes(&self, run: impl Fn() + 'static) {
        self.on_selection.borrow_mut().push(Box::new(run));
    }

    /// The selected documents, in order.
    pub fn selected(&self) -> Vec<FileId> {
        let chosen = self.selection.selection();
        (0..chosen.size() as u32)
            .filter_map(|index| id_of(self.ids.item(chosen.nth(index))))
            .collect()
    }

    pub fn selection_set(&self) -> BTreeSet<FileId> {
        self.selected().into_iter().collect()
    }

    /// What the commands work on: the selected documents, or the only one there is.
    pub fn target(&self) -> Vec<FileView> {
        let mut ids = self.selected();
        if ids.is_empty() && self.ids.n_items() == 1 {
            ids.extend(id_of(self.ids.item(0)));
        }
        self.session
            .read(|desk| ids.iter().filter_map(|&id| desk.file(id)).collect())
    }

    /// Selects a document if it is not among those selected, as before opening its menu.
    fn select_for_menu(&self, position: u32) {
        if !self.selection.is_selected(position) {
            self.selection.select_item(position, true);
        }
    }

    /// Whether the window shows where the keyboard is, because it is being used.
    fn is_by_keyboard(&self) -> bool {
        let window = self.grid.root().and_downcast::<gtk::Window>();
        window.is_some_and(|window| window.gets_focus_visible())
    }

    /// Selects the document with the keyboard, when none is.
    fn select_focused(&self) {
        if !self.selection.selection().is_empty() {
            return;
        }
        let focus = self.grid.focus_child();
        let cells = self.cells.borrow().clone();
        let focused = cells.iter().find(|(_, cell)| cell.root.parent() == focus);
        if let (Some(_), Some((item, _))) = (&focus, focused) {
            self.selection.select_item(item.position(), true);
        }
    }

    /// Return or two clicks.
    fn activate(&self, position: u32) {
        let Some(id) = id_of(self.ids.item(position)) else {
            return;
        };
        let file = self
            .session
            .read(|desk| Some((desk.file(id)?, desk.can_edit_files())));
        match file {
            Some((file, true)) if file.state == FileState::Locked => {
                self.session.run(|desk| desk.ask_password(id));
            }
            Some((file, _)) => crate::files::open(&self.grid, &file.path, &self.session),
            None => {}
        }
    }

    /// One place earlier or later, saying where they are now.
    pub fn shift(&self, is_later: bool) {
        let files = self.selection_set();
        if let Some(position) = self.session.run(|desk| desk.shift(&files, is_later)) {
            self.grid
                .announce(&position, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    pub fn is_running(&self) -> bool {
        self.session.read(|desk| Some(desk.stage())) == Some(Stage::Running)
    }

    /// The first thing the keyboard reaches.
    pub fn take_focus(&self) {
        if let Some(shown) = self.documents.visible_child() {
            shown.child_focus(gtk::DirectionType::TabForward);
        }
    }
}

impl crate::menu::WithMenu for DeskView {
    fn over(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn grid(&self) -> &gtk::GridView {
        &self.grid
    }

    fn has_menu(&self) -> bool {
        self.ids.n_items() > 0
    }

    fn take(&self, place: u32) {
        self.select_for_menu(place);
    }

    fn take_focused(&self) -> bool {
        self.select_focused();
        !self.target().is_empty()
    }
}
