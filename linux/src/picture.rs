//! The picture of a page on its sheet: which one to ask for, and putting it there when it is ready.

use std::cell::RefCell;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};
use pdfapp_core::Bitmap;
use pdfapp_desk::{FileId, PreviewRequest, preview_pixels};

use crate::session::Session;
use crate::sheet::Sheet;

/// The picture on a sheet now.
#[derive(Default)]
pub struct Picture {
    /// What it is of, not to make it again.
    shown: RefCell<Option<Arc<Bitmap>>>,
}

impl Picture {
    /// The picture to ask for, at the size the sheet has on this screen.
    pub fn request(sheet: &Sheet, file: FileId, page: u32) -> PreviewRequest {
        let longest = sheet.width().max(sheet.height()) * sheet.scale_factor();
        PreviewRequest {
            file,
            page,
            pixels: preview_pixels(f64::from(longest)),
        }
    }

    pub fn clear(&self, sheet: &Sheet) {
        self.shown.take();
        sheet.set_picture(None);
    }

    /// Shows the picture there is now, if it is another.
    pub fn refresh(&self, sheet: &Sheet, session: &Session, request: PreviewRequest) {
        let picture = session.read(|desk| desk.preview(request));
        let mut shown = self.shown.borrow_mut();
        let is_same = match (&picture, &*shown) {
            (Some(now), Some(before)) => Arc::ptr_eq(now, before),
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            sheet.set_picture(picture.clone().map(texture));
            *shown = picture;
        }
    }
}

struct Pixels(Arc<Bitmap>);

impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.rgba
    }
}

/// The same pixels, without a copy.
pub fn texture(bitmap: Arc<Bitmap>) -> gdk::Texture {
    let size = (bitmap.width, bitmap.height);
    texture_with(size, glib::Bytes::from_owned(Pixels(bitmap)))
}

struct Shared(Arc<pdfapp_desk::editor::Picture>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0.bitmap.rgba
    }
}

/// The same for a picture of the editor.
pub fn texture_of(picture: Arc<pdfapp_desk::editor::Picture>) -> gdk::Texture {
    let size = (picture.bitmap.width, picture.bitmap.height);
    texture_with(size, glib::Bytes::from_owned(Shared(picture)))
}

fn texture_with((width, height): (u32, u32), pixels: glib::Bytes) -> gdk::Texture {
    let format = gdk::MemoryFormat::R8g8b8a8;
    let row = width as usize * 4;
    gdk::MemoryTexture::new(width as i32, height as i32, format, &pixels, row).upcast()
}
