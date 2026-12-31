//! The pages in small, beside the large ones: to see where one is in the document and to go elsewhere.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, gio, glib, graphene, gsk};
use pdfapp_core::{Bitmap, texts};
use pdfapp_desk::editor::{Mark, Picture};
use pdfapp_desk::{PreviewRequest, preview_pixels};
use pdfapp_page::{ImageRef, Matrix, PageKey, Size};

use super::EditorView;
use super::canvas::Canvas;
use super::painting::{Painter, With};
use crate::session::Session;

/// How wide a small picture is, and how high at most.
const WIDTH: f64 = 140.0;
const HEIGHT: f64 = 280.0;
/// The room for them, with what is around.
pub const ROOM: f64 = 184.0;

pub struct Thumbs {
    pub root: gtk::ScrolledWindow,
    list: gtk::ListView,
    session: Rc<Session>,
    painter: Rc<Painter>,
    pages: gio::ListStore,
    selection: gtk::SingleSelection,
    /// The rows that exist now.
    rows: RefCell<Vec<(gtk::ListItem, Row)>>,
    /// The selection is following the pages, and not the person.
    is_following: Cell<bool>,
    is_looking: Cell<bool>,
}

#[derive(Clone)]
struct Row {
    thumb: Thumb,
    number: gtk::Label,
}

impl Thumbs {
    pub fn new(session: &Rc<Session>, canvas: &Canvas) -> Rc<Thumbs> {
        let pages = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder()
            .model(&pages)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let list = gtk::ListView::builder()
            .model(&selection)
            .css_classes(["thumbs"])
            // One stop for Tab, and not one for each page: the arrows go from one to the next.
            .tab_behavior(gtk::ListTabBehavior::Item)
            .build();
        list.update_property(&[Property::Label(session.text("app.editor.pages"))]);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .vexpand(true)
            .build();
        Rc::new(Thumbs {
            root,
            list,
            session: session.clone(),
            painter: canvas.painter(),
            pages,
            selection,
            rows: RefCell::default(),
            is_following: Cell::default(),
            is_looking: Cell::default(),
        })
    }

    pub fn follow(self: &Rc<Self>, view: &Rc<EditorView>) {
        let factory = gtk::SignalListItemFactory::new();
        let this = Rc::downgrade(self);
        factory.connect_setup(move |_, item| {
            let (Some(thumbs), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let row = Row::new(&thumbs);
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["thumb"])
                .build();
            column.append(&row.thumb);
            column.append(&row.number);
            item.set_child(Some(&column));
            thumbs.rows.borrow_mut().push((item.clone(), row));
        });
        let this = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(thumbs), Some(item)) = (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let rows = thumbs.rows.borrow();
            if let Some((_, row)) = rows.iter().find(|(other, _)| other == item) {
                thumbs.show(item, row);
            }
            drop(rows);
            thumbs.look_later();
        });
        let this = Rc::downgrade(self);
        factory.connect_teardown(move |_, item| {
            if let (Some(thumbs), Some(item)) =
                (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                thumbs.rows.borrow_mut().retain(|(other, _)| other != item);
            }
        });
        self.list.set_factory(Some(&factory));

        let (this, over) = (Rc::downgrade(self), Rc::downgrade(view));
        self.selection.connect_selected_notify(move |selection| {
            let (Some(thumbs), Some(view)) = (this.upgrade(), over.upgrade()) else {
                return;
            };
            let place = selection.selected();
            if !thumbs.is_following.get() && place != gtk::INVALID_LIST_POSITION {
                view.edit(|editor| editor.go_to(PageKey(place)));
            }
        });
        // Also the one that is selected already: its top may be out of sight.
        let over = Rc::downgrade(view);
        self.list.connect_activate(move |_, place| {
            if let Some(view) = over.upgrade() {
                view.edit(|editor| editor.go_to(PageKey(place)));
                view.leave_the_pictures();
            }
        });
        // Chosen with the pointer, and the keys are again for the pages. With the arrows they stay here.
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let over = Rc::downgrade(view);
        click.connect_released(move |_, _, _, _| {
            let over = over.clone();
            // The list takes the keyboard for the row after this.
            glib::idle_add_local_once(move || {
                if let Some(view) = over.upgrade() {
                    view.leave_the_pictures();
                }
            });
        });
        self.list.add_controller(click);
        let place = self.root.vadjustment();
        let this = Rc::downgrade(self);
        place.connect_value_changed(move |_| {
            if let Some(thumbs) = this.upgrade() {
                thumbs.look_later();
            }
        });
        let this = Rc::downgrade(self);
        self.root.connect_map(move |_| {
            if let Some(thumbs) = this.upgrade() {
                thumbs.look_later();
            }
        });
    }

    pub fn clear(&self) {
        self.is_following.set(true);
        self.pages.remove_all();
        self.is_following.set(false);
        // The rows are kept for the next document, and their pictures are large.
        for (_, row) in &*self.rows.borrow() {
            row.thumb.set_picture(None);
            row.thumb.imp().marks.take();
        }
    }

    /// Follows the page in sight, and what was added to each.
    pub fn refresh(self: &Rc<Self>) {
        let shown = self.session.read(|desk| {
            let editor = desk.editor()?;
            Some((editor.page_count(), editor.view().current_page().0))
        });
        let Some((count, current)) = shown else {
            return;
        };
        self.is_following.set(true);
        if self.pages.n_items() as usize != count {
            self.pages.remove_all();
            let pages = (0..count).map(|_| glib::BoxedAnyObject::new(()));
            self.pages.splice(0, 0, &pages.collect::<Vec<_>>());
        }
        if self.selection.selected() != current {
            self.selection.set_selected(current);
            // Where the keyboard goes in, when it comes: from outside this does not call it here.
            self.list
                .scroll_to(current, gtk::ListScrollFlags::FOCUS, None);
        }
        self.is_following.set(false);
        for (item, row) in &*self.rows.borrow() {
            if item.item().is_some() {
                self.show(item, row);
            }
        }
        self.look_later();
    }

    fn show(&self, item: &gtk::ListItem, row: &Row) {
        let page = PageKey(item.position());
        let shown = self.session.read(|desk| {
            let editor = desk.editor()?;
            let size = editor.view().page_size(page)?;
            let pixels = scale_of(size) * f64::from(row.thumb.scale_factor());
            let marks = editor.marks_on_at(page, pixels);
            Some((size, marks, editor.page_count()))
        });
        let Some((size, marks, count)) = shown else {
            return;
        };
        let number = (page.0 + 1).to_string();
        if row.number.label() != number {
            row.number.set_label(&number);
            let name = texts::format(
                self.session.lang,
                "app.editor.page-of",
                &[&number, &count.to_string()],
            );
            item.set_accessible_label(&name);
        }
        row.thumb.show(page, size, marks);
        self.refresh_picture(row);
    }

    fn request(&self, thumb: &Thumb) -> Option<PreviewRequest> {
        let (width, height) = thumb.size()?;
        let longest = width.max(height) * f64::from(thumb.scale_factor());
        self.session.read(|desk| {
            Some(PreviewRequest {
                file: desk.editor()?.file(),
                page: thumb.page().0,
                pixels: preview_pixels(longest),
            })
        })
    }

    fn refresh_picture(&self, row: &Row) {
        let picture = self
            .request(&row.thumb)
            .and_then(|request| self.session.read(|desk| desk.preview(request)));
        row.thumb.set_picture(picture);
    }

    /// Some pictures have come.
    pub fn take_drawn(&self) {
        self.session.run(|desk| {
            // A page that cannot be drawn stays a plain sheet.
            desk.take_failed_previews();
            desk.take_drawn();
        });
        for (item, row) in &*self.rows.borrow() {
            if item.item().is_some() {
                self.refresh_picture(row);
            }
        }
    }

    /// Asks for the pictures in sight and for those near them.
    fn look_later(self: &Rc<Self>) {
        if self.is_looking.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(thumbs) = this.upgrade() {
                thumbs.is_looking.set(false);
                thumbs.look();
            }
        });
    }

    fn look(&self) {
        if !self.root.is_mapped() || self.session.read(|desk| desk.editor().is_none()) {
            return;
        }
        let height = self.root.height() as f32;
        let mut near = Vec::new();
        for (item, row) in &*self.rows.borrow() {
            let place = row.thumb.compute_bounds(&self.root);
            let (Some(place), Some(_)) = (place, item.item()) else {
                continue;
            };
            let far = match place.y() + place.height() < 0.0 {
                true => -(place.y() + place.height()),
                false => (place.y() - height).max(0.0),
            };
            if far <= height
                && row.thumb.is_mapped()
                && let Some(request) = self.request(&row.thumb)
            {
                near.push((far as u32, item.position(), request));
            }
        }
        near.sort_by_key(|(far, position, _)| (*far, *position));
        let wanted: Vec<PreviewRequest> = near.into_iter().map(|(.., request)| request).collect();
        self.session.run(|desk| desk.want_previews(&wanted));
    }
}

impl Row {
    fn new(thumbs: &Thumbs) -> Row {
        let thumb: Thumb = glib::Object::new();
        let _ = thumb.imp().painter.set(thumbs.painter.clone());
        let session = Rc::downgrade(&thumbs.session);
        let _ = thumb.imp().pictures.set(Box::new(move |image| {
            let session = session.upgrade()?;
            session.read(|desk| desk.editor()?.picture(image))
        }));
        thumb.set_halign(gtk::Align::Center);
        let number = gtk::Label::builder()
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        Row { thumb, number }
    }
}

glib::wrapper! {
    pub struct Thumb(ObjectSubclass<imp::Thumb>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Units of the window in a point of the page.
fn scale_of(page: Size) -> f64 {
    (WIDTH / page.width).min(HEIGHT / page.height)
}

impl Thumb {
    fn page(&self) -> PageKey {
        self.imp().page.get()
    }

    /// Of the sheet, in units of the window.
    fn size(&self) -> Option<(f64, f64)> {
        let page = self.imp().on_paper.get()?;
        let scale = scale_of(page);
        Some((
            (page.width * scale).round().max(1.0),
            (page.height * scale).round().max(1.0),
        ))
    }

    fn show(&self, page: PageKey, size: Size, marks: Vec<Mark>) {
        let imp = self.imp();
        imp.page.set(page);
        if imp.on_paper.replace(Some(size)) != Some(size) {
            self.queue_resize();
        }
        if *imp.marks.borrow() != marks {
            imp.marks.replace(marks);
            self.queue_draw();
        }
    }

    fn set_picture(&self, picture: Option<Arc<Bitmap>>) {
        let imp = self.imp();
        let is_same = match (&picture, &*imp.picture.borrow()) {
            (Some(now), Some((before, _))) => Arc::ptr_eq(now, before),
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            let picture = picture.map(|bitmap| (bitmap.clone(), crate::picture::texture(bitmap)));
            imp.picture.replace(picture);
            self.queue_draw();
        }
    }
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    type Pictures = Box<dyn Fn(ImageRef) -> Option<Arc<Picture>>>;

    #[derive(Default)]
    pub struct Thumb {
        pub page: Cell<PageKey>,
        pub on_paper: Cell<Option<Size>>,
        pub marks: RefCell<Vec<Mark>>,
        pub picture: RefCell<Option<(Arc<Bitmap>, gdk::Texture)>>,
        pub painter: OnceCell<Rc<Painter>>,
        pub pictures: OnceCell<Pictures>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Thumb {
        const NAME: &'static str = "DeskThumb";
        type Type = super::Thumb;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("sheet-in-small");
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Thumb {}

    impl WidgetImpl for Thumb {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // A4, for one that shows nothing yet.
            let (width, height) = self.obj().size().unwrap_or((WIDTH, 198.0));
            let size = match orientation {
                gtk::Orientation::Horizontal => width,
                _ => height,
            };
            (size as i32, size as i32, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let thumb = self.obj();
            let (Some(size), Some(on_paper)) = (thumb.size(), self.on_paper.get()) else {
                return;
            };
            let place = graphene::Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
            let sheet = gtk::Snapshot::new();
            sheet.append_color(&gdk::RGBA::WHITE, &place);
            if let Some((_, picture)) = &*self.picture.borrow() {
                sheet.append_texture(picture, &place);
            }
            snapshot.push_clip(&place);
            if let (Some(below), Some(painter), Some(pictures)) =
                (sheet.to_node(), self.painter.get(), self.pictures.get())
            {
                let to_window = Matrix {
                    a: size.0 / on_paper.width,
                    d: size.1 / on_paper.height,
                    ..Matrix::IDENTITY
                };
                let pixels = f64::from(thumb.scale_factor());
                let marks = self.marks.borrow();
                let letters = |text: &str| thumb.create_pango_layout(Some(text));
                let with = With {
                    pixels,
                    pictures,
                    letters: &letters,
                    accent: gdk::RGBA::BLACK,
                };
                painter.paint_marks(snapshot, &below, &marks, to_window, with);
            }
            snapshot.pop();
            // White on a light panel still has an edge.
            let is_sharp = adw::StyleManager::default().is_high_contrast();
            let edge = gdk::RGBA::new(0.0, 0.0, 0.0, if is_sharp { 0.8 } else { 0.15 });
            let outline = gsk::RoundedRect::from_rect(place, 0.0);
            snapshot.append_border(&outline, &[1.0; 4], &[edge; 4]);
        }
    }
}
