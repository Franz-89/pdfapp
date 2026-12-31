//! Dragging: files from outside onto the window, the documents to put them in order, and the
//! results out of it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use pdfapp_desk::{FileId, Gap, Stage, counted, gap};
use pdfapp_linux::style;

use crate::cell::Cell as FileCell;
use crate::desk::DeskView;
use crate::pages;
use crate::session::Session;
use crate::sheet::Sheet;

/// The documents being moved. It means something only in this program.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "DeskMoving")]
struct Moving(Vec<FileId>);

/// What the pointer is dragging from this window.
#[derive(Default)]
pub struct Held {
    source: RefCell<Option<gtk::DragSource>>,
    /// Escape was pressed with the button down before anything moved: nothing begins until the
    /// button is pressed again.
    is_refused: Cell<bool>,
}

impl Held {
    /// Follows a source of the window from when it is taken to when it is let go.
    pub fn follow(session: &Rc<Session>, source: &gtk::DragSource) {
        let this = Rc::downgrade(session);
        source.connect_drag_begin(move |source, _| {
            if let Some(session) = this.upgrade() {
                session.held.source.replace(Some(source.clone()));
            }
        });
        let this = Rc::downgrade(session);
        source.connect_drag_end(move |_, _, _| {
            if let Some(session) = this.upgrade() {
                session.held.source.take();
            }
        });
    }

    /// Lets it go where it was. False when nothing is held.
    pub fn cancel(&self) -> bool {
        let drag = self
            .source
            .borrow()
            .as_ref()
            .and_then(|source| source.drag());
        // Not `DragSource::drag_cancel`, which on X11 forgets it while the pointer still holds it.
        let reason = gdk::DragCancelReason::UserCancelled;
        drag.inspect(|drag| drag.emit_by_name::<()>("cancel", &[&reason]))
            .is_some()
    }

    /// What the button is down on will not be dragged.
    pub fn refuse(&self) {
        self.is_refused.set(true);
    }

    pub fn is_refused(&self) -> bool {
        self.is_refused.get()
    }

    /// The button has been pressed again.
    pub fn press(&self) {
        self.is_refused.set(false);
    }
}

/// How thick the line that shows where they will go is.
const MARK: f32 = 4.0;

/// Lets a document be taken with the pointer: to move it, or out of the window if it is a
/// result.
pub fn let_go(desk: &Rc<DeskView>, item: &gtk::ListItem, cell: &Rc<FileCell>) {
    let source = gtk::DragSource::new();
    let (this, taken, from) = (Rc::downgrade(desk), Rc::downgrade(cell), item.clone());
    source.connect_prepare(move |source, _, _| {
        let (desk, file) = (this.upgrade()?, taken.upgrade()?.file()?);
        // One that is not among those selected goes alone.
        let files = match desk.selection.is_selected(from.position()) {
            true => desk.selected(),
            false => vec![file],
        };
        if desk.session.held.is_refused() {
            return None;
        }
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
    Held::follow(&desk.session, &source);
    let taken = Rc::downgrade(cell);
    source.connect_drag_begin(move |source, drag| {
        if let Some(cell) = taken.upgrade() {
            let (picture, middle) = picture(&cell.sheet, count_of(drag));
            source.set_icon(picture.as_ref(), middle.0, middle.1);
        }
    });
    cell.sheet.add_controller(source);
}

/// How many documents are being dragged.
fn count_of(drag: &gdk::Drag) -> usize {
    let content = drag.content();
    if let Ok(value) = content.value(Moving::static_type()) {
        return value.get().map_or(0, |Moving(files)| files.len());
    }
    let files = content.value(gdk::FileList::static_type());
    let files = files.ok().and_then(|value| value.get().ok());
    files.map_or(0, |files: gdk::FileList| files.files().len())
}

/// How large a sheet is while it is dragged: the mark of where it would go must be seen around it.
const DRAGGED: f32 = 0.6;

/// What is under the pointer: the sheet and, when there are more, how many. Also gives its middle.
pub fn picture(sheet: &Sheet, count: usize) -> (Option<gdk::Paintable>, (i32, i32)) {
    let snapshot = gtk::Snapshot::new();
    let (width, height) = sheet.draw_alone(&snapshot, DRAGGED);
    let middle = (width as i32 / 2, height as i32 / 2);
    if count < 2 {
        return (snapshot.to_paintable(None), middle);
    }
    let words = sheet.create_pango_layout(Some(&count.to_string()));
    let bold = pango::AttrList::new();
    bold.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
    words.set_attributes(Some(&bold));
    let (across, down) = words.pixel_size();
    let (wide, high) = ((across + 14).max(down + 6) as f32, (down + 6) as f32);
    let (x, y) = ((width - wide) / 2.0, (height - high) / 2.0);
    let badge = graphene::Rect::new(x, y, wide, high);
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(badge, high / 2.0));
    let accent = style::accent(adw::StyleManager::default().is_dark()).background;
    let accent = gdk::RGBA::parse(accent).unwrap_or(gdk::RGBA::BLACK);
    snapshot.append_color(&accent, &badge);
    snapshot.pop();
    snapshot.translate(&graphene::Point::new(
        x + (wide - across as f32) / 2.0,
        y + (high - down as f32) / 2.0,
    ));
    snapshot.append_layout(&words, &gdk::RGBA::WHITE);
    (snapshot.to_paintable(None), middle)
}

/// What is about to be let go in the window.
#[derive(Clone, Copy)]
pub struct Hovering {
    /// Where, over the desk.
    x: f32,
    y: f32,
    /// Files from outside: the whole desk takes them.
    are_files: bool,
}

/// How near to an edge of the view what is dragged scrolls it, and how fast at most, in points a
/// second.
const EDGE: f32 = 56.0;
const SPEED: f32 = 1100.0;

/// Takes files anywhere in the window: between two documents or pages if they are let go there,
/// otherwise after the last.
pub fn take_in(desk: &Rc<DeskView>, window: &impl IsA<gtk::Widget>) {
    let target = gtk::DropTarget::new(
        gdk::FileList::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    target.set_types(&[
        gdk::FileList::static_type(),
        Moving::static_type(),
        pages::Moving::static_type(),
    ]);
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
        if formats.contains_type(pages::Moving::static_type()) {
            return desk.pages.can_arrange();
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
                show_drop(&desk, None);
                return none;
            }
        }
        let moving = value
            .as_ref()
            .and_then(|value| value.get::<pages::Moving>().ok());
        if moving
            .as_ref()
            .is_some_and(|moving| !desk.pages.has(moving))
        {
            show_drop(&desk, None);
            return none;
        }
        let is_page = moving.is_some();
        let is_file = value.is_some_and(|value| value.is::<Moving>());
        show_drop(&desk, hovering(&desk, target, (x, y), !is_page && !is_file));
        match (is_page, is_file) {
            (true, _) if copies(target) => gdk::DragAction::COPY,
            (false, false) => gdk::DragAction::COPY,
            _ => gdk::DragAction::MOVE,
        }
    };
    target.connect_enter(over.clone());
    target.connect_motion(over);
    let this = Rc::downgrade(desk);
    target.connect_leave(move |_| {
        if let Some(desk) = this.upgrade() {
            show_drop(&desk, None);
        }
    });

    let this = Rc::downgrade(desk);
    desk.editor.when_something_is_dropped(move || {
        if let Some(desk) = this.upgrade() {
            show_drop(&desk, None);
        }
    });

    let this = Rc::downgrade(desk);
    target.connect_drop(move |target, value, x, y| {
        let Some(desk) = this.upgrade() else {
            return false;
        };
        // Not where it was seen last: it may have left before it could be read.
        let over = hovering(&desk, target, (x, y), false);
        let gap = over.and_then(|over| gap_at(&desk, over));
        let position = gap.map(|gap| gap.index as usize);
        show_drop(&desk, None);
        if let Ok(moving) = value.get::<pages::Moving>() {
            let position = position.filter(|_| desk.pages.has(&moving));
            if let Some(position) = position {
                desk.pages.let_go_at(moving, position, copies(target));
            }
            return position.is_some();
        }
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

fn hovering(
    desk: &DeskView,
    target: &gtk::DropTarget,
    (x, y): (f64, f64),
    are_files: bool,
) -> Option<Hovering> {
    let point = graphene::Point::new(x as f32, y as f32);
    let point = target.widget()?.compute_point(&desk.root, &point)?;
    Some(Hovering {
        x: point.x(),
        y: point.y(),
        are_files,
    })
}

/// With Ctrl the system offers only to copy.
fn copies(target: &gtk::DropTarget) -> bool {
    let offered = target.current_drop().map(|drop| drop.actions());
    offered == Some(gdk::DragAction::COPY)
}

/// The files that are on this computer, and how many are not.
fn paths_of(files: &gdk::FileList) -> (Vec<PathBuf>, usize) {
    let files = files.files();
    let paths: Vec<PathBuf> = files.iter().filter_map(|file| file.path()).collect();
    let without_path = files.len() - paths.len();
    (paths, without_path)
}

fn gap_at(desk: &DeskView, over: Hovering) -> Option<Gap> {
    let places = if desk.shows_pages() {
        // Files for a tool that takes a range are other documents, with no place among the pages.
        desk.pages
            .can_arrange()
            .then(|| desk.pages.places_over(&desk.root))
    } else {
        // New files after a job do not go among the results.
        let can_edit = desk.session.read(|desk| desk.can_edit_files());
        can_edit.then(|| desk.places())
    };
    let is_over = (0.0..desk.root.width() as f32).contains(&over.x);
    places
        .filter(|_| is_over)
        .and_then(|places| gap(&places, over.x, over.y))
}

/// Shows that something can be let go here, and where it would go.
fn show_drop(desk: &Rc<DeskView>, over: Option<Hovering>) {
    let before = desk.hovering.replace(over);
    let is_open = over.is_some_and(|over| over.are_files);
    desk.papers.set_open(is_open);
    if is_open {
        desk.root.add_css_class("open");
    } else {
        desk.root.remove_css_class("open");
    }
    show_mark(desk);
    if before.is_none() && over.is_some() {
        scroll_at_the_edges(desk);
    }
}

fn show_mark(desk: &DeskView) {
    let over = *desk.hovering.borrow();
    let gap = over.and_then(|over| gap_at(desk, over));
    desk.mark.set_visible(gap.is_some());
    if let Some(gap) = gap {
        let left = (gap.x - MARK / 2.0).clamp(0.0, desk.root.width() as f32 - MARK);
        let (top, bottom) = (gap.y.max(0.0), gap.y + gap.height);
        let bottom = bottom.min(desk.view().height() as f32).max(top + MARK);
        desk.mark.set_margin_start(left as i32);
        desk.mark.set_margin_top(top as i32);
        desk.mark
            .set_size_request(MARK as i32, (bottom - top) as i32);
    }
}

/// While something is held near the top or the bottom, what is there comes into view. It ends
/// when nothing is held any more.
fn scroll_at_the_edges(desk: &Rc<DeskView>) {
    let this = Rc::downgrade(desk);
    let before = Cell::new(None);
    desk.root.add_tick_callback(move |_, clock| {
        let now = clock.frame_time();
        let elapsed = before.replace(Some(now)).map_or(0, |before| now - before);
        let Some(desk) = this.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let Some(over) = *desk.hovering.borrow() else {
            return glib::ControlFlow::Break;
        };
        let view = desk.view();
        let below = over.y - (view.height() as f32 - EDGE);
        let above = EDGE - over.y;
        let share = below.max(0.0) - above.max(0.0);
        let is_over = (0.0..desk.root.width() as f32).contains(&over.x);
        if share != 0.0 && is_over {
            let speed = SPEED * (share / EDGE).clamp(-1.0, 1.0);
            let place = view.vadjustment();
            let from = place.value();
            place.set_value(from + f64::from(speed) * elapsed as f64 / 1e6);
            if place.value() != from {
                show_mark(&desk);
            }
        }
        glib::ControlFlow::Continue
    });
}
