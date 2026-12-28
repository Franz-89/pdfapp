//! What is in sight: how large the pages are, where they are, and which pictures they need.

use std::cell::Cell as Value;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{glib, graphene};
use pdfapp_desk::{PageLayout, Place, PreviewRequest};

use super::PagesView;
use super::cell::PageCell;

/// How far beyond the edges the pictures are made ready, for the height of the view.
const AHEAD: f32 = 0.75;

impl PagesView {
    pub(super) fn follow_the_view(self: &Rc<Self>) {
        fn look(view: &Weak<PagesView>) {
            if let Some(view) = view.upgrade() {
                view.look_later();
            }
        }
        let place = self.scrolled.vadjustment();
        let this = Rc::downgrade(self);
        place.connect_value_changed(move |_| look(&this));
        let this = Rc::downgrade(self);
        place.connect_changed(move |_| look(&this));
        let this = Rc::downgrade(self);
        self.root.connect_scale_factor_notify(move |_| look(&this));

        let this = Rc::downgrade(self);
        self.bar.size.connect_value_changed(move |size| {
            if let Some(view) = this.upgrade() {
                let width = size.value().round() as u32;
                view.session.run(|desk| desk.set_page_width(width));
                view.fit_later();
            }
        });
        // As in the programs that show documents.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        wheel.connect_scroll(move |wheel, _, down| {
            let state = wheel.current_event_state();
            let is_zoom = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            if let Some(view) = this.upgrade() {
                view.view_to_find.set(None);
            }
            match this.upgrade().filter(|_| is_zoom) {
                Some(view) => {
                    let size = &view.bar.size;
                    size.set_value(size.value() * 1.1_f64.powf(-down));
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        self.scrolled.add_controller(wheel);
        let this = Rc::downgrade(self);
        crate::beside::when_clicked(&self.scrolled, &self.grid, move || {
            if let Some(view) = this.upgrade().filter(|view| !view.splits()) {
                view.selection.unselect_all();
            }
        });
    }

    /// Before the pages go out of sight, such as when a job has made its results.
    pub(super) fn remember_the_view(&self) {
        // They may go before they have found the place of the last time.
        let wanted = self.view_to_find.take();
        let place = wanted.unwrap_or_else(|| self.scrolled.vadjustment().value());
        self.view_before.set(self.set.get().map(|set| (set, place)));
    }

    /// The pages have come into sight: where they were, if they are those of before, or from the
    /// first.
    pub(super) fn start_from_the_view_of_before(self: &Rc<Self>) {
        let before = self.view_before.take();
        let before = before.filter(|(set, _)| Some(*set) == self.set.get());
        self.view_to_find.set(before.map(|(_, place)| place));
        if before.is_some() {
            self.find_the_view();
        } else if !self.has_selection() {
            self.grid.scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }

    /// The view goes where it was as soon as there is enough under it: the grid learns how high
    /// it is only when its pages are placed, in a few frames. In a larger window there may never
    /// be enough: then it goes to the end, and does not wait for more.
    fn find_the_view(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let last_end = Value::new(None);
        self.grid.add_tick_callback(move |_, _| {
            let Some(view) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // The person has gone elsewhere, or there is another document.
            let Some(wanted) = view.view_to_find.get() else {
                return glib::ControlFlow::Break;
            };
            if view.is_fitting.get() || view.scrolled.height() == 0 {
                return glib::ControlFlow::Continue;
            }
            let place = view.scrolled.vadjustment();
            let end = (place.upper() - place.page_size()).max(0.0);
            let is_settled = last_end.replace(Some(end)) == Some(end);
            if end < wanted && !is_settled {
                return glib::ControlFlow::Continue;
            }
            view.view_to_find.set(None);
            place.set_value(wanted.min(end));
            glib::ControlFlow::Break
        });
    }

    /// Not while the widgets are being placed: the size of the pages changes the grid.
    pub fn fit_later(self: &Rc<Self>) {
        if self.is_fitting.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(view) = this.upgrade() {
                view.is_fitting.set(false);
                view.fit();
                view.look_later();
            }
            glib::ControlFlow::Break
        });
    }

    fn fit(&self) {
        // The desk is as wide as this view, also before the view is shown for the first time.
        let room = self.root.parent().map_or(0, |parent| parent.width());
        if room == 0 || self.tiles.borrow().is_empty() {
            return;
        }
        self.bar.fit(room);
        let (width, tallest) = self
            .session
            .read(|desk| (desk.page_width(), desk.tallest_page()));
        let layout = PageLayout::new(room as u32, width, tallest);
        if self.layout.replace(layout) == layout {
            return;
        }
        // Each page has its space on its left. After the last ones a part of it is in the styles
        // of the grid, which hides what goes out of it: the ring of a selected page needs it.
        self.grid
            .set_margin_end((layout.gap - PageLayout::LEAST_GAP / 2) as i32);
        // The largest first: one can never be under the other.
        if layout.columns > self.grid.min_columns() {
            self.grid.set_max_columns(layout.columns);
            self.grid.set_min_columns(layout.columns);
        } else {
            self.grid.set_min_columns(layout.columns);
            self.grid.set_max_columns(layout.columns);
        }
        let cells = self.cells.borrow();
        cells.iter().for_each(|(_, cell)| cell.set_layout(layout));
    }

    /// Asks for the pictures once everything is in its place.
    pub(super) fn look_later(self: &Rc<Self>) {
        if self.is_looking.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        // After the frame, when the places are known.
        glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            if let Some(view) = this.upgrade() {
                view.is_looking.set(false);
                if !view.tiles.borrow().is_empty() {
                    let wanted = view.pictures_wanted();
                    view.session.run(|desk| desk.want_previews(&wanted));
                    // One that is ready says nothing.
                    let cells = view.cells.borrow();
                    cells.iter().for_each(|(_, cell)| cell.refresh_picture());
                }
            }
            glib::ControlFlow::Break
        });
    }

    /// Those in sight first, and then those next to them. The grid keeps many more places ready.
    fn pictures_wanted(&self) -> Vec<PreviewRequest> {
        let height = self.scrolled.height() as f32;
        let mut wanted: Vec<(f32, u32, PreviewRequest)> = Vec::new();
        for (item, cell) in &*self.cells.borrow() {
            let Some(bounds) = bounds(cell, &self.scrolled) else {
                continue;
            };
            let above = -(bounds.y() + bounds.height());
            let beyond = above.max(bounds.y() - height).max(0.0);
            if beyond < height * AHEAD
                && let Some(request) = cell.request()
            {
                wanted.push((beyond, item.position(), request));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        wanted.into_iter().map(|(_, _, request)| request).collect()
    }

    /// Where the pages in sight are, over another widget: each with half of the space on its
    /// sides, where the mark of a drop goes.
    pub fn places_over(&self, over: &gtk::Overlay) -> Vec<Place> {
        let height = over.height() as f32;
        let cells = self.cells.borrow();
        let places = cells.iter().filter_map(|(item, cell)| {
            let bounds = bounds(cell, over)?;
            let place = Place {
                index: item.position(),
                x: bounds.x() + self.layout.get().gap as f32 / 2.0,
                y: bounds.y(),
                width: bounds.width(),
                height: cell.sheet.height() as f32,
            };
            (place.y < height && place.y + bounds.height() > 0.0).then_some(place)
        });
        places.collect()
    }

    /// How many pages there are in a row, and how many rows in sight.
    pub(super) fn rows(&self) -> (u32, u32) {
        let row = self.cells.borrow().iter().find_map(|(_, cell)| {
            let height = bounds(cell, &self.scrolled)?.height();
            (height > 0.0).then_some(height)
        });
        let rows = row.map_or(1.0, |row| self.scrolled.height() as f32 / row);
        (self.layout.get().columns.max(1), rows.max(1.0) as u32)
    }
}

fn bounds(cell: &PageCell, over: &impl IsA<gtk::Widget>) -> Option<graphene::Rect> {
    let is_placed = cell.tile().is_some() && cell.root.is_mapped();
    is_placed.then(|| cell.root.compute_bounds(over)).flatten()
}
