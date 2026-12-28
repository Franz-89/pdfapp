//! A document on the desk: its sheet, its name and what is known of it.

use std::cell::{Cell as Value, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, glib, pango};
use pdfapp_core::Bitmap;
use pdfapp_desk::{Desk, FileId, FileState, FileView, PreviewRequest, preview_pixels};
use pdfapp_linux::icons;
use pdfapp_linux::layout::{Fit, PADDING};

use crate::session::Session;
use crate::sheet::Sheet;

/// One of the places that go around among the documents in sight.
pub struct Cell {
    pub root: gtk::Box,
    pub sheet: Sheet,
    name: gtk::Label,
    caption: gtk::Label,
    unlock: gtk::Button,
    session: Weak<Session>,
    file: Value<Option<FileId>>,
    /// What the picture is of, not to make it again.
    shown: RefCell<Option<std::sync::Arc<Bitmap>>>,
    /// Whether the document can be removed now.
    is_removable: Value<bool>,
}

fn words(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .justify(gtk::Justification::Center)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .attributes(&crate::panel::without_hyphens())
        .lines(2)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes([class])
        .build()
}

impl Cell {
    pub fn new(session: &Rc<Session>) -> Rc<Cell> {
        let sheet = Sheet::default();
        let name = words("name");
        let caption = words("caption");
        caption.add_css_class("dim-label");
        let ask = session.text("app.action.enter-password");
        let unlock = gtk::Button::builder()
            .child(
                &gtk::Label::builder()
                    .label(ask)
                    .ellipsize(pango::EllipsizeMode::End)
                    .build(),
            )
            .halign(gtk::Align::Center)
            .css_classes(["unlock"])
            .visible(false)
            .build();
        unlock.update_property(&[Property::Label(ask)]);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["file"])
            .margin_top(PADDING)
            .margin_bottom(PADDING)
            .margin_start(PADDING)
            .margin_end(PADDING)
            .build();
        root.append(&sheet);
        root.append(&name);
        root.append(&caption);
        root.append(&unlock);

        let remove = sheet.remove_button();
        remove.set_tooltip_text(Some(session.text("app.action.remove")));
        let cell = Rc::new(Cell {
            root,
            sheet,
            name,
            caption,
            unlock,
            session: Rc::downgrade(session),
            file: Value::new(None),
            shown: RefCell::default(),
            is_removable: Value::new(false),
        });

        cell.on_file(&remove, |desk, file| desk.remove(&[file].into()));
        cell.on_file(&cell.unlock, Desk::ask_password);
        let pointer = gtk::EventControllerMotion::new();
        let this = Rc::downgrade(&cell);
        pointer.connect_contains_pointer_notify(move |pointer| {
            if let Some(cell) = this.upgrade() {
                let remove = cell.sheet.remove_button();
                remove.set_visible(cell.is_removable.get() && pointer.contains_pointer());
            }
        });
        cell.root.add_controller(pointer);
        cell
    }

    fn on_file(self: &Rc<Self>, button: &gtk::Button, run: fn(&mut Desk, FileId)) {
        let cell = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            let Some(cell) = cell.upgrade() else { return };
            if let (Some(session), Some(file)) = (cell.session.upgrade(), cell.file.get()) {
                session.run(|desk| run(desk, file));
            }
        });
    }

    pub fn file(&self) -> Option<FileId> {
        self.file.get()
    }

    pub fn set_fit(&self, fit: Fit) {
        self.sheet.set_room(fit.width, fit.height);
        self.root.set_width_request(fit.width);
    }

    /// Shows a document, which may be the same with something new to say.
    pub fn show(&self, file: &FileView, can_edit: bool) {
        let is_same = self.file.replace(Some(file.id)) == Some(file.id);
        if !is_same {
            self.shown.take();
            self.sheet.set_picture(None);
            self.sheet.remove_button().set_visible(false);
        }
        self.is_removable.set(can_edit);
        if !can_edit {
            self.sheet.remove_button().set_visible(false);
        }

        set_label(&self.name, &file.name);
        self.root
            .set_tooltip_text(Some(&file.path.to_string_lossy()));
        let lines = [Some(file.caption.as_str()), file.mark.as_deref()];
        let lines: Vec<&str> = lines
            .into_iter()
            .flatten()
            .filter(|one| !one.is_empty())
            .collect();
        set_label(&self.caption, &lines.join("\n"));

        self.sheet
            .set_page(file.size.map(|size| (size.width, size.height)));
        self.sheet.set_symbol(match file.state {
            FileState::Locked => Some(icons::LOCKED),
            FileState::Failed => Some(icons::UNREADABLE),
            FileState::Checking | FileState::Ready => None,
        });
        self.sheet.set_angle(file.angle, is_same);
        self.sheet
            .set_number(file.number.map(|number| number.to_string()).as_deref());
        self.sheet.set_marks(file.has_warning, file.is_signed);
        self.unlock
            .set_visible(can_edit && file.state == FileState::Locked);
        self.refresh_picture();
    }

    /// It goes to another document, or to none.
    pub fn clear(&self) {
        self.file.set(None);
        self.shown.take();
        self.sheet.set_picture(None);
    }

    /// The picture to ask for, at the size it has on this screen.
    pub fn request(&self) -> Option<PreviewRequest> {
        let longest = self.sheet.width().max(self.sheet.height()) * self.root.scale_factor();
        Some(PreviewRequest {
            file: self.file.get()?,
            page: 0,
            pixels: preview_pixels(f64::from(longest)),
        })
    }

    pub fn refresh_picture(&self) {
        let (Some(session), Some(request)) = (self.session.upgrade(), self.request()) else {
            return;
        };
        let picture = session.read(|desk| desk.preview(request));
        let mut shown = self.shown.borrow_mut();
        let is_same = match (&picture, &*shown) {
            (Some(now), Some(before)) => std::sync::Arc::ptr_eq(now, before),
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            self.sheet.set_picture(picture.clone().map(texture));
            *shown = picture;
        }
    }
}

/// A label that is set again to what it says would be measured again.
fn set_label(label: &gtk::Label, text: &str) {
    if label.label() != text {
        label.set_label(text);
    }
    label.set_visible(!text.is_empty());
}

struct Pixels(std::sync::Arc<Bitmap>);

impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.rgba
    }
}

/// The same pixels, without a copy.
fn texture(bitmap: std::sync::Arc<Bitmap>) -> gdk::Texture {
    let (width, height) = (bitmap.width, bitmap.height);
    let pixels = glib::Bytes::from_owned(Pixels(bitmap));
    let format = gdk::MemoryFormat::R8g8b8a8;
    let row = width as usize * 4;
    gdk::MemoryTexture::new(width as i32, height as i32, format, &pixels, row).upcast()
}
