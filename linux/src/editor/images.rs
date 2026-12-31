//! Images for the pages: chosen, or dropped on them.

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

fn is_one_image(held: &glib::Value) -> bool {
    match held.get::<gdk::FileList>() {
        Ok(files) => {
            matches!(&files.files()[..], [only] if only.path().is_some_and(|path| is_image(&path)))
        }
        Err(_) => held.get::<gdk::Texture>().is_ok(),
    }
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
        // What is held is asked for at once, to know whether it is one image.
        target.set_preload(true);
        let this = Rc::downgrade(self);
        target.connect_motion(move |target, x, y| {
            if let Some(view) = this.upgrade() {
                let is_one = target.value().is_some_and(|value| is_one_image(&value));
                view.mark_the_target(is_one.then(|| view.canvas.to_editor(x, y)));
            }
            gdk::DragAction::COPY
        });
        let this = Rc::downgrade(self);
        target.connect_leave(move |_| {
            if let Some(view) = this.upgrade() {
                view.mark_the_target(None);
            }
        });
        let this = Rc::downgrade(self);
        target.connect_drop(move |_, value, x, y| {
            let Some(view) = this.upgrade() else {
                return false;
            };
            // The frame around the pages is of the desk, which does not hear of what was let go here.
            view.on_drop.borrow().iter().for_each(|run| run());
            view.mark_the_target(None);
            let at = view.canvas.to_editor(x, y);
            if let Ok(picture) = value.get::<gdk::Texture>() {
                view.drop_texture(&picture, at);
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
            let (images, others): (Vec<_>, Vec<_>) =
                paths.into_iter().partition(|path| is_image(path));
            if !images.is_empty() {
                view.edit(|editor| editor.drop_images(images, at));
            }
            view.session.add(others, None);
            true
        });
        self.canvas.add_controller(target);
    }

    /// The image of the document that what is held would replace, if it were let go here.
    fn mark_the_target(&self, at: Option<Point>) {
        let place = at.and_then(|at| {
            self.session.read(|desk| {
                let editor = desk.editor()?;
                let target = editor.drop_target(at)?;
                let mut objects = editor.objects().into_iter();
                Some(objects.find(|one| one.id == target)?.place)
            })
        });
        self.canvas.mark(place);
    }

    pub(super) fn add_files(&self, images: Vec<PathBuf>, at: Option<Point>) {
        if !images.is_empty() {
            self.edit(|editor| editor.add_images(images, at));
        }
    }
}
