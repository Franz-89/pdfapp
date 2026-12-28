//! Taking some pages with the pointer, to move them. Where they are let go is in `crate::drag`.

use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use pdfapp_desk::{PageId, PageSet};

use super::PagesView;
use super::cell::PageCell;
use crate::drag::{Held, picture};

/// The pages being moved. It means something only in this window.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "PagesMoving")]
pub struct Moving {
    /// The document they are of: in another the same ids are of other pages.
    set: PageSet,
    pages: Vec<PageId>,
}

impl PagesView {
    pub(super) fn let_go(self: &Rc<Self>, item: &gtk::ListItem, cell: &Rc<PageCell>) {
        // From a page the pointer drags it; from the space between them it selects those it goes
        // over. Where pages are only chosen, it always selects.
        let pointer = gtk::EventControllerMotion::new();
        let this = Rc::downgrade(self);
        pointer.connect_contains_pointer_notify(move |pointer| {
            if let Some(view) = this.upgrade() {
                let drags = pointer.contains_pointer() && view.can_arrange();
                view.grid.set_enable_rubberband(!drags);
            }
        });
        cell.body.add_controller(pointer);

        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE | gdk::DragAction::COPY);
        let (this, taken, from) = (Rc::downgrade(self), Rc::downgrade(cell), item.clone());
        source.connect_prepare(move |_, _, _| {
            let (view, page) = (this.upgrade()?, taken.upgrade()?.tile()?);
            if !view.can_arrange() || view.session.held.is_refused() {
                return None;
            }
            // One that is not among those selected goes alone.
            let pages: Vec<PageId> = match view.selection.is_selected(from.position()) {
                true => view.selected().into_iter().collect(),
                false => vec![page.id],
            };
            let set = view.set.get()?;
            let moving = Moving { set, pages };
            Some(gdk::ContentProvider::for_value(&moving.to_value()))
        });
        Held::follow(&self.session, &source);
        let (this, taken) = (Rc::downgrade(self), Rc::downgrade(cell));
        source.connect_drag_begin(move |source, drag| {
            let (Some(view), Some(cell)) = (this.upgrade(), taken.upgrade()) else {
                return;
            };
            let moving = drag.content().value(Moving::static_type());
            let pages = moving.ok().and_then(|value| value.get::<Moving>().ok());
            let pages = pages.map_or(Vec::new(), |moving| moving.pages);
            let (picture, middle) = picture(&cell.sheet, pages.len());
            source.set_icon(picture.as_ref(), middle.0, middle.1);
            view.lift(pages);
        });
        let this = Rc::downgrade(self);
        source.connect_drag_end(move |_, _, _| {
            if let Some(view) = this.upgrade() {
                view.lift(Vec::new());
            }
        });
        cell.sheet.add_controller(source);
    }

    /// Whether these pages are still those in the grid: their file may have changed while they
    /// were being dragged.
    pub fn has(&self, moving: &Moving) -> bool {
        self.can_arrange() && self.set.get() == Some(moving.set)
    }

    /// Some pages have been let go before the one at a position.
    pub fn let_go_at(&self, moving: Moving, position: usize, copies: bool) {
        let pages: &BTreeSet<PageId> = &moving.pages.into_iter().collect();
        if copies {
            self.session
                .run(|desk| desk.edit_pages(|editor| editor.duplicate(pages, Some(position))));
        } else {
            let said = self.session.run(|desk| desk.move_pages(pages, position));
            self.announce(said);
        }
    }

    /// Those being dragged are paler where they were.
    fn lift(&self, pages: Vec<PageId>) {
        self.lifted.replace(pages.into_iter().collect());
        self.refresh();
    }
}
