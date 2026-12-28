//! Dragging: files from outside onto the window, the documents to put them in order, and the
//! results out of it.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_desk::{FileId, Stage, counted};
use pdfapp_linux::layout::{self, Gap};

use crate::cell::Cell;
use crate::desk::DeskView;

/// The documents being moved. It means something only in this program.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "DeskMoving")]
struct Moving(Vec<FileId>);

/// How thick the line that shows where they will go is.
const MARK: f32 = 4.0;

/// Lets a document be taken with the pointer: to move it, or out of the window if it is a
/// result.
pub fn let_go(desk: &Rc<DeskView>, item: &gtk::ListItem, cell: &Rc<Cell>) {
    let source = gtk::DragSource::new();
    let (this, taken, from) = (Rc::downgrade(desk), Rc::downgrade(cell), item.clone());
    source.connect_prepare(move |source, _, _| {
        let (desk, file) = (this.upgrade()?, taken.upgrade()?.file()?);
        // One that is not among those selected goes alone.
        let files = match desk.selection.is_selected(from.position()) {
            true => desk.selected(),
            false => vec![file],
        };
        let (stage, can_order) = desk
            .session
            .read(|desk| Some((desk.stage(), desk.can_order_files())))?;
        let content = if stage == Stage::Results {
            source.set_actions(gdk::DragAction::COPY);
            let path = |id| desk.session.read(|desk| Some(desk.file(id)?.path));
            let files = files.into_iter().filter_map(path).map(gio::File::for_path);
            gdk::FileList::from_array(&files.collect::<Vec<_>>()).to_value()
        } else if can_order {
            source.set_actions(gdk::DragAction::MOVE);
            Moving(files).to_value()
        } else {
            return None;
        };
        Some(gdk::ContentProvider::for_value(&content))
    });
    let taken = Rc::downgrade(cell);
    source.connect_drag_begin(move |source, _| {
        if let Some(cell) = taken.upgrade() {
            let picture = gtk::WidgetPaintable::new(Some(&cell.sheet)).current_image();
            let middle = (cell.sheet.width() / 2, cell.sheet.height() / 2);
            source.set_icon(Some(&picture), middle.0, middle.1);
        }
    });
    cell.sheet.add_controller(source);
}

/// Takes files anywhere in the window: between two documents if they are let go there,
/// otherwise after the last.
pub fn take_in(desk: &Rc<DeskView>, window: &impl IsA<gtk::Widget>) {
    let target = gtk::DropTarget::new(
        gdk::FileList::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    target.set_types(&[gdk::FileList::static_type(), Moving::static_type()]);
    // To know what it is before it is let go.
    target.set_preload(true);

    let this = Rc::downgrade(desk);
    target.connect_accept(move |_, drop| {
        let Some(desk) = this.upgrade() else {
            return false;
        };
        let formats = drop.formats();
        if formats.contains_type(Moving::static_type()) {
            return desk.session.read(|desk| desk.can_order_files());
        }
        // Not the results of this window, which are on the desk already.
        drop.drag().is_none()
            && formats.contains_type(gdk::FileList::static_type())
            && desk.session.read(|desk| desk.can_add_files())
    });

    let this = Rc::downgrade(desk);
    let over = move |target: &gtk::DropTarget, x: f64, y: f64| {
        let none = gdk::DragAction::empty();
        let Some(desk) = this.upgrade() else {
            return none;
        };
        let value = target.value();
        if let Some(files) = value
            .as_ref()
            .and_then(|value| value.get::<gdk::FileList>().ok())
        {
            let (paths, _) = paths_of(&files);
            if !desk.session.read(|desk| desk.could_drop(&paths)) {
                show_drop(&desk, false, None);
                return none;
            }
        }
        let is_moving = value.is_some_and(|value| value.is::<Moving>());
        show_drop(&desk, !is_moving, gap_at(&desk, target, x, y));
        match is_moving {
            true => gdk::DragAction::MOVE,
            false => gdk::DragAction::COPY,
        }
    };
    target.connect_enter(over.clone());
    target.connect_motion(over);
    let this = Rc::downgrade(desk);
    target.connect_leave(move |_| {
        if let Some(desk) = this.upgrade() {
            show_drop(&desk, false, None);
        }
    });

    let this = Rc::downgrade(desk);
    target.connect_drop(move |target, value, x, y| {
        let Some(desk) = this.upgrade() else {
            return false;
        };
        let position = gap_at(&desk, target, x, y).map(|gap| gap.index as usize);
        show_drop(&desk, false, None);
        if let Ok(Moving(files)) = value.get() {
            let files = files.into_iter().collect();
            desk.session.run(|desk| {
                let last = desk.shown().len();
                desk.move_to(&files, position.unwrap_or(last));
            });
            return true;
        }
        let Ok(files) = value.get::<gdk::FileList>() else {
            return false;
        };
        let (paths, without_path) = paths_of(&files);
        if without_path > 0 {
            let message = counted(desk.session.lang, "app.skipped", without_path);
            crate::files::tell(&desk.root, &message);
        }
        desk.session.add(paths, position);
        true
    });
    window.add_controller(target);
}

/// The files that are on this computer, and how many are not.
fn paths_of(files: &gdk::FileList) -> (Vec<PathBuf>, usize) {
    let files = files.files();
    let paths: Vec<PathBuf> = files.iter().filter_map(|file| file.path()).collect();
    let without_path = files.len() - paths.len();
    (paths, without_path)
}

fn gap_at(desk: &DeskView, target: &gtk::DropTarget, x: f64, y: f64) -> Option<Gap> {
    // New files after a job do not go among the results.
    if !desk.session.read(|desk| desk.can_edit_files()) {
        return None;
    }
    let point = gtk::graphene::Point::new(x as f32, y as f32);
    let point = target.widget()?.compute_point(&desk.root, &point)?;
    let is_over = (0.0..desk.root.width() as f32).contains(&point.x());
    is_over
        .then(|| layout::gap(&desk.places(), point.x(), point.y()))
        .flatten()
}

/// Shows that something can be let go here, and where it would go.
fn show_drop(desk: &DeskView, is_open: bool, gap: Option<Gap>) {
    desk.papers.set_open(is_open);
    if is_open {
        desk.root.add_css_class("open");
    } else {
        desk.root.remove_css_class("open");
    }
    desk.mark.set_visible(gap.is_some());
    if let Some(gap) = gap {
        let left = (gap.x - MARK / 2.0).clamp(0.0, desk.root.width() as f32 - MARK);
        desk.mark.set_margin_start(left as i32);
        desk.mark.set_margin_top(gap.y.max(0.0) as i32);
        desk.mark.set_size_request(MARK as i32, gap.height as i32);
    }
}
