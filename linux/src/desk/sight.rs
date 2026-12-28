//! What is in sight: how large the documents are, where they are, and which pictures they need.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, graphene};
use pdfapp_desk::{FileId, Place, PreviewRequest};
use pdfapp_linux::layout;
use pdfapp_linux::style;

use super::DeskView;
use crate::cell::Cell;

/// How far beyond the edges the pictures are made ready, in rows.
const ROWS_AHEAD: f32 = 1.0;

impl DeskView {
    // ------------------------------------------------------------------------------- the size

    /// Not while the widgets are being placed: the size of the documents changes the grid.
    pub(super) fn fit_later(self: &Rc<Self>) {
        if self.is_fitting.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(desk) = this.upgrade() {
                desk.is_fitting.set(false);
                desk.fit();
                desk.look_later();
            }
            glib::ControlFlow::Break
        });
    }

    fn fit(&self) {
        let (count, tallest) = self.session.read(|desk| {
            let aspect = |&id: &FileId| {
                let size = desk.file(id)?.size?;
                Some(f64::from(size.height / size.width.max(1.0)))
            };
            // All of them would be too many to ask at every step.
            let shown = desk.shown();
            // One not known yet counts as a portrait page.
            let aspects = shown
                .iter()
                .take(60)
                .map(|id| aspect(id).unwrap_or(f64::MAX));
            (shown.len(), aspects.fold(0.0, f64::max))
        });
        let size = (self.root.width(), self.root.height());
        if count == 0 || size.0 == 0 {
            return;
        }
        // Two lines of name and two under it, smaller.
        let line = self.root.pango_context().metrics(None, None).height();
        let words = (f64::from(line) / f64::from(gtk::pango::SCALE) * 3.8) as i32 + 8;
        let fit = layout::fit(count, size, tallest, words, style::text_scale());
        if self.fit.replace(fit) == fit {
            return;
        }
        self.grid.set_margin_start(fit.left);
        self.grid.set_margin_end(fit.left);
        self.grid.set_margin_top(fit.top);
        // The largest first: one can never be under the other.
        if fit.columns > self.grid.min_columns() {
            self.grid.set_max_columns(fit.columns);
            self.grid.set_min_columns(fit.columns);
        } else {
            self.grid.set_min_columns(fit.columns);
            self.grid.set_max_columns(fit.columns);
        }
        self.cells
            .borrow()
            .iter()
            .for_each(|(_, cell)| cell.set_fit(fit));
    }

    // --------------------------------------------------------------------------- the pictures

    /// Once everything is in its place.
    pub(super) fn look_later(self: &Rc<Self>) {
        if self.is_looking.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        // After the frame, when the places are known.
        glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            if let Some(desk) = this.upgrade() {
                desk.is_looking.set(false);
                // The pages ask for theirs.
                if desk.shows_pages() {
                    return glib::ControlFlow::Break;
                }
                let wanted = desk.pictures_wanted();
                desk.session.run(|desk| desk.want_previews(&wanted));
                // One that is ready says nothing.
                desk.cells
                    .borrow()
                    .iter()
                    .for_each(|(_, cell)| cell.refresh_picture());
            }
            glib::ControlFlow::Break
        });
    }

    /// Those in sight first, and then those next to them. The grid keeps many more ready.
    fn pictures_wanted(&self) -> Vec<PreviewRequest> {
        let height = self.scrolled.height() as f32;
        let mut wanted: Vec<(f32, PreviewRequest)> = Vec::new();
        for (_, cell) in &*self.cells.borrow() {
            let Some(bounds) = bounds(cell, &self.scrolled) else {
                continue;
            };
            let above = -(bounds.y() + bounds.height());
            let beyond = above.max(bounds.y() - height).max(0.0);
            if beyond < bounds.height() * ROWS_AHEAD
                && let Some(request) = cell.request()
            {
                wanted.push((beyond, request));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        wanted.into_iter().map(|(_, request)| request).collect()
    }

    /// Where the documents in sight are, over the desk.
    pub fn places(&self) -> Vec<Place> {
        let height = self.root.height() as f32;
        let cells = self.cells.borrow();
        let places = cells.iter().filter_map(|(item, cell)| {
            let bounds = bounds(cell, &self.root)?;
            let place = Place {
                index: item.position(),
                x: bounds.x() - layout::PADDING as f32,
                y: bounds.y(),
                width: bounds.width() + 2.0 * layout::PADDING as f32,
                height: bounds.height(),
            };
            (place.y < height && place.y + place.height > 0.0).then_some(place)
        });
        places.collect()
    }
}

fn bounds(cell: &Cell, over: &impl IsA<gtk::Widget>) -> Option<graphene::Rect> {
    let is_placed = cell.file().is_some() && cell.root.is_mapped();
    is_placed.then(|| cell.root.compute_bounds(over)).flatten()
}
