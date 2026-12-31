//! The crate as the apps and the engine use it.

mod format;
mod hostile;
mod looks;
mod pictures;
mod pieces;
mod pointer;
mod raster;
mod rewriting;
mod rewriting_model;
mod text;
mod typing;
mod typing_model;

use pdfapp_page::{Content, Object, ObjectId, PageKey, Placement, Rect};

/// On the first page, not turned.
fn object(id: u64, place: Rect, content: Content) -> Object {
    Object {
        id: ObjectId(id),
        page: PageKey(0),
        placement: Placement::new(place),
        opacity: 1.0,
        content,
    }
}
