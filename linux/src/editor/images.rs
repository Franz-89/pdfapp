//! Images for the pages: chosen, dropped on them, or pasted.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_core::ToolId;
use pdfapp_page::Point;

use super::EditorView;

/// What the engine reads as it is. Every other image is made into the first of these.
pub const READ: [&str; 2] = ["image/png", "image/jpeg"];

/// Whether a file is an image, by its name.
pub fn is_image(path: &std::path::Path) -> bool {
    ToolId::ImagesToPdf.spec().accepts.path(path)
}

impl EditorView {
    /// Asks for some images, and puts them in the middle of what is in sight.
    pub(super) fn choose_images(self: &Rc<Self>) {
        let dialog = self.image_dialog();
        let this = Rc::downgrade(self);
        let window = self.session_window();
        glib::spawn_future_local(async move {
            // An error is the person changing their mind.
            let chosen = dialog.open_multiple_future(window.as_ref()).await;
            let Some(view) = this.upgrade() else { return };
            if let Ok(files) = chosen {
                let files = files.iter::<gio::File>().flatten();
                let files = files.filter_map(|file| file.path()).collect();
                view.edit(|editor| editor.add_images(files, None));
            }
            view.take_the_keyboard();
        });
    }

    /// For the images that the engine reads.
    pub(super) fn image_dialog(&self) -> gtk::FileDialog {
        let kinds = gtk::FileFilter::new();
        let name = self.session.text("app.editor.tool.image");
        kinds.set_name(Some(name));
        for ending in ["jpg", "jpeg", "png"] {
            kinds.add_suffix(ending);
        }
        gtk::FileDialog::builder()
            .title(name)
            .modal(true)
            .default_filter(&kinds)
            .build()
    }

    /// Images dropped on the pages go where they are let go. Everything else is for the desk, which says
    /// what it does not take.
    pub(super) fn take_drops(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        target.set_types(&[gdk::FileList::static_type(), gdk::Texture::static_type()]);
        let this = Rc::downgrade(self);
        target.connect_drop(move |_, value, x, y| {
            let Some(view) = this.upgrade() else {
                return false;
            };
            let at = view.canvas.to_editor(x, y);
            if let Ok(picture) = value.get::<gdk::Texture>() {
                view.add_texture(&picture, Some(at));
                return true;
            }
            let Ok(files) = value.get::<gdk::FileList>() else {
                return false;
            };
            let paths: Vec<PathBuf> = files
                .files()
                .iter()
                .filter_map(|file| file.path())
                .collect();
            let (images, others) = paths.into_iter().partition(|path| is_image(path));
            view.add_files(images, Some(at));
            view.session.add(others, None);
            true
        });
        self.canvas.add_controller(target);
    }

    pub(super) fn add_files(&self, images: Vec<PathBuf>, at: Option<Point>) {
        if !images.is_empty() {
            self.edit(|editor| editor.add_images(images, at));
        }
    }

    /// Pixels that another program gives, in whatever form it has them.
    pub(super) fn add_texture(self: &Rc<Self>, picture: &gdk::Texture, at: Option<Point>) {
        let (this, picture) = (Rc::downgrade(self), picture.clone());
        glib::spawn_future_local(async move {
            // A large one takes a while.
            let bytes = gio::spawn_blocking(move || picture.save_to_png_bytes().to_vec()).await;
            if let (Some(view), Ok(bytes)) = (this.upgrade(), bytes) {
                view.edit(|editor| editor.add_image_bytes(bytes, at));
            }
        });
    }
}
