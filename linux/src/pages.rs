//! The pages one by one: those of a document being put together, or those of the only document,
//! to choose some.
//!
//! The grid holds places, not pages: when the pages change order nothing in it moves, and each
//! place shows another page. So the view stays where it is, and thousands of pages change at once.
//! While a place is being filled, the widget GTK puts around it has no owner yet: taking it would
//! free it.
//!
//! - `cell`: a page;
//! - `sight`: how large the pages are, where they are, and which pictures they need;
//! - `selection`: which pages are selected, and which has the keyboard;
//! - `choice`: which pages are chosen where a document is split;
//! - `keys`: the keyboard;
//! - `drag`: taking pages with the pointer;
//! - `bar`: what is under the pages;
//! - `actions`: the buttons in the panel;
//! - `measure`: how smooth thousands of pages are.

pub mod actions;
mod bar;
mod cell;
mod choice;
mod drag;
mod keys;
mod measure;
mod selection;
mod sight;

use std::cell::{Cell as Value, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gio, glib};
use pdfapp_desk::{Changes, FileId, PageCommand, PageId, PageLayout, PageSet, PageTile, Stage};

pub use drag::Moving;

use crate::session::Session;
use bar::Bar;
use cell::PageCell;

pub struct PagesView {
    pub root: gtk::Box,
    pub grid: gtk::GridView,
    pub(crate) session: Rc<Session>,
    pub(crate) scrolled: gtk::ScrolledWindow,
    bar: Bar,
    empty: gtk::Box,
    /// As many as the pages, all alike.
    places: gio::ListStore,
    selection: gtk::MultiSelection,
    /// The places that exist now as widgets, with a page or without.
    cells: RefCell<Vec<(gtk::ListItem, Rc<PageCell>)>>,
    tiles: RefCell<Vec<PageTile>>,
    /// Being dragged.
    lifted: RefCell<BTreeSet<PageId>>,
    layout: Value<PageLayout>,
    set: Value<Option<PageSet>>,
    /// How far the pages were scrolled when they went out of sight.
    view_before: Value<Option<(PageSet, f64)>>,
    /// How far to scroll once the pages have their places.
    view_to_find: Value<Option<f64>>,
    /// The page whose menu is open.
    in_menu: Value<Option<u32>>,
    is_looking: Value<bool>,
    is_fitting: Value<bool>,
    /// The selection is following the desk, and not the person.
    is_following: Value<bool>,
    /// Where a choice made with Shift starts, when a document is split.
    anchor: Value<Option<u32>>,
    /// What to do again when the selection changes.
    on_selection: RefCell<Vec<Box<dyn Fn()>>>,
}

impl PagesView {
    pub fn new(session: &Rc<Session>, menu: &gio::Menu) -> Rc<PagesView> {
        let places = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(places.clone()));
        let grid = gtk::GridView::builder()
            .model(&selection)
            .enable_rubberband(true)
            .css_classes(["pages"])
            .build();
        grid.update_property(&[Property::Label(session.text("app.group.pages"))]);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&grid)
            .build();
        // It can have the keyboard, when no page is left to have it: a label cannot.
        let words = session.text("app.pages.none");
        let empty = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .focusable(true)
            .can_target(false)
            .visible(false)
            .css_classes(["no-pages"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        empty.append(
            &gtk::Label::builder()
                .label(words)
                .css_classes(["title-4", "dim-label"])
                .build(),
        );
        empty.update_property(&[Property::Label(words)]);
        let sheets = gtk::Overlay::builder().child(&scrolled).build();
        sheets.add_overlay(&empty);
        let bar = Bar::new(session);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.append(&sheets);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&bar.root);

        let view = Rc::new(PagesView {
            root,
            grid,
            session: session.clone(),
            scrolled,
            bar,
            empty,
            places,
            selection,
            cells: RefCell::default(),
            tiles: RefCell::default(),
            lifted: RefCell::default(),
            layout: Value::default(),
            set: Value::default(),
            view_before: Value::default(),
            view_to_find: Value::default(),
            in_menu: Value::default(),
            is_looking: Value::default(),
            is_fitting: Value::default(),
            is_following: Value::default(),
            anchor: Value::default(),
            on_selection: RefCell::default(),
        });
        view.fill_the_grid(menu);
        view.follow_the_view();
        view.follow_the_choice();
        let this = Rc::downgrade(&view);
        view.selection.connect_selection_changed(move |_, _, _| {
            if let Some(view) = this.upgrade().filter(|view| !view.is_following.get()) {
                view.chosen_by_the_person();
            }
        });
        view
    }

    fn fill_the_grid(self: &Rc<Self>, menu: &gio::Menu) {
        let factory = gtk::SignalListItemFactory::new();
        let (this, menu) = (Rc::downgrade(self), menu.clone());
        factory.connect_setup(move |_, item| {
            if let (Some(view), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                view.set_up(item, &menu);
            }
        });
        let on_cell = |run: fn(&Rc<PagesView>, &gtk::ListItem, &Rc<PageCell>)| {
            let this = Rc::downgrade(self);
            move |_: &gtk::SignalListItemFactory, item: &glib::Object| {
                let (Some(view), Some(item)) =
                    (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
                else {
                    return;
                };
                let cells = view.cells.borrow();
                let found = cells.iter().find(|(other, _)| other == item);
                if let Some(cell) = found.map(|(_, cell)| cell.clone()) {
                    drop(cells);
                    run(&view, item, &cell);
                }
            }
        };
        factory.connect_bind(on_cell(|view, item, cell| {
            view.show(item, cell);
            view.look_later();
        }));
        factory.connect_unbind(on_cell(|_, _, cell| cell.clear()));
        let this = Rc::downgrade(self);
        factory.connect_teardown(move |_, item| {
            if let (Some(view), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                view.cells.borrow_mut().retain(|(other, _)| other != item);
            }
        });
        self.grid.set_factory(Some(&factory));
    }

    fn set_up(self: &Rc<Self>, item: &gtk::ListItem, menu: &gio::Menu) {
        let cell = PageCell::new(self);
        cell.set_layout(self.layout.get());
        item.set_child(Some(&cell.root));
        // Two clicks do nothing on a page, and waiting for the second one would keep the pointer
        // from dragging a page that has just been clicked.
        item.set_activatable(false);
        self.let_go(item, &cell);
        self.choose_with_the_pointer(item, &cell);
        crate::menu::open_with_the_pointer(self, item, &cell.root, menu);
        self.cells.borrow_mut().push((item.clone(), cell));
    }

    // --------------------------------------------------------------------- showing the pages

    /// The pages can be moved, and what else is done putting a document together.
    pub fn can_arrange(&self) -> bool {
        self.session
            .read(|desk| desk.stage() == Stage::Options && desk.page_editor().is_some())
    }

    pub fn update(self: &Rc<Self>, changes: Changes) {
        let on_pages =
            Changes::PAGES | Changes::FILES | Changes::DETAILS | Changes::OPTIONS | Changes::STAGE;
        if changes.intersects(on_pages) {
            self.reload(changes);
        }
        if changes.contains(Changes::PREVIEWS) && !self.tiles.borrow().is_empty() {
            let (drawn, failed) = self
                .session
                .run(|desk| (desk.take_drawn(), desk.take_failed_previews()));
            let key = |one: pdfapp_desk::PreviewRequest| (one.file, one.page);
            let drawn: HashSet<(FileId, u32)> = drawn.into_iter().map(key).collect();
            let failed: HashSet<(FileId, u32)> = failed.into_iter().map(key).collect();
            for (item, cell) in self.cells.borrow().clone() {
                let Some(tile) = cell.tile() else { continue };
                if failed.contains(&(tile.file, tile.page)) {
                    self.show(&item, &cell);
                } else if drawn.contains(&(tile.file, tile.page)) {
                    cell.refresh_picture();
                }
            }
        }
    }

    fn reload(self: &Rc<Self>, changes: Changes) {
        let (tiles, wanted, set, is_splitting) = self.session.read(|desk| {
            let chooser = desk.page_chooser();
            (
                desk.page_tiles(),
                desk.pages_to_select(),
                desk.page_set(),
                chooser.is_some_and(|chooser| chooser.is_splitting()),
            )
        });
        let before = self.tiles.replace(tiles.clone());
        // Another document has its own places, and its pages have the same ids.
        let is_another = self.set.get() != set;
        if tiles.is_empty() && !before.is_empty() {
            self.remember_the_view();
        }
        self.set.set(set);
        if is_another {
            self.lifted.take();
            self.anchor.set(None);
        }

        if self.grid.has_css_class("splitting") != is_splitting {
            // There the files say it all: a selection would be one more thing.
            if is_splitting {
                self.grid.add_css_class("splitting");
            } else {
                self.grid.remove_css_class("splitting");
            }
        }
        let is_same = before == tiles;
        if !is_same || changes.contains(Changes::DETAILS) {
            self.fit_later();
        }
        let focused = self.focused();
        let has_keyboard = focused.is_some() || self.empty.has_focus();
        let keyboard = focused.filter(|_| !is_another);
        let keyboard = keyboard.and_then(|place| Some(before.get(place as usize)?.id));
        self.empty.set_visible(tiles.is_empty() && set.is_some());
        if tiles.is_empty() && has_keyboard {
            // It must not end on whatever is left under the pages.
            self.empty.grab_focus();
        }
        self.is_following.set(true);
        self.set_count(tiles.len());
        self.refresh();
        self.select(&wanted, keyboard, has_keyboard);
        self.is_following.set(false);
        if is_another && !tiles.is_empty() {
            self.start_from_the_view_of_before();
        }
        if before.is_empty() && !tiles.is_empty() {
            self.measure_if_asked();
        }
        self.tell_selection();
        self.look_later();
    }

    fn set_count(&self, count: usize) {
        let (before, count) = (self.places.n_items(), count as u32);
        if count < before {
            let none: [glib::BoxedAnyObject; 0] = [];
            self.places.splice(count, before - count, &none);
        } else if count > before {
            let new: Vec<_> = (before..count)
                .map(|_| glib::BoxedAnyObject::new(()))
                .collect();
            self.places.splice(before, 0, &new);
        }
    }

    fn refresh(&self) {
        for (item, cell) in self.cells.borrow().clone() {
            // The places kept ready for later have nothing in them.
            if item.item().is_some() {
                self.show(&item, &cell);
            }
        }
    }

    fn show(&self, item: &gtk::ListItem, cell: &Rc<PageCell>) {
        let place = item.position();
        let (page, has_details) = self.session.read(|desk| {
            let has_details = desk
                .page_chooser()
                .is_none_or(|chooser| chooser.is_splitting());
            (desk.page(place as usize), has_details)
        });
        let Some(page) = page else { return };
        if *cell.said.borrow() != page.label {
            item.set_accessible_label(&page.label);
            cell.said.replace(page.label.clone());
        }
        // Where a document is split the parts are seen, and not which pages are selected: a click or
        // an arrow would change them in secret. See `choice`.
        item.set_selectable(!self.splits());
        let is_lifted = self.lifted.borrow().contains(&page.tile.id);
        cell.show(&page, has_details, is_lifted);
    }

    // --------------------------------------------------------------------------- the commands

    fn announce(&self, words: Option<String>) {
        if let Some(words) = words.filter(|words| !words.is_empty()) {
            self.grid
                .announce(&words, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    pub fn perform(&self, command: PageCommand) {
        let selected = self.selected();
        let said = self
            .session
            .run(|desk| desk.do_with_pages(command, &selected));
        self.announce(said);
    }

    /// Moves the selected pages, by a place or by a row.
    fn shift(&self, by: isize) {
        let selected = self.selected();
        let said = self.session.run(|desk| desk.shift_pages(&selected, by));
        self.announce(said);
    }

    /// Cuts the document before a page, or joins it again there.
    pub fn toggle_cut(&self, page: u32) {
        let said = self.session.run(|desk| desk.toggle_cut(page));
        self.announce(said);
    }

    /// The same, before the page whose menu is open, or with the keyboard.
    pub fn cut_here(&self) {
        if let Some(place) = self.in_menu.get().or_else(|| self.focused()) {
            self.toggle_cut(place);
        }
    }

    pub fn zoom(&self, steps: i32) {
        self.bar.zoom(steps);
    }
}

impl crate::menu::WithMenu for PagesView {
    fn over(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn grid(&self) -> &gtk::GridView {
        &self.grid
    }

    fn has_menu(&self) -> bool {
        self.session.read(|desk| {
            let is_splitting =
                |chooser: &pdfapp_desk::PageChooser| chooser.is_splitting() && chooser.is_open();
            desk.stage() == Stage::Options
                && (desk.page_editor().is_some() || desk.page_chooser().is_some_and(is_splitting))
        })
    }

    fn take(&self, place: u32) {
        // The menu will have the keyboard, and no page of the grid.
        self.in_menu.set(Some(place));
        self.select_for_menu(place);
    }

    fn take_focused(&self) -> bool {
        let place = PagesView::focused(self);
        place.inspect(|&place| self.take(place)).is_some()
    }

    fn focused(&self) -> Option<u32> {
        PagesView::focused(self)
    }

    fn focus_again(&self, place: Option<u32>) {
        self.in_menu.set(None);
        PagesView::focus_again(self, place);
    }
}
