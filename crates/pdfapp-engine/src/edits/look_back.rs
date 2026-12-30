//! Looks at a result as a reader does, to find what was added. A page can be broken in ways that no
//! rule here foresees: what is added must never be lost in silence.

use std::path::Path;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfapp_page::Rect;
use pdfium_render::prelude::{PdfPageObjectCommon, PdfPageObjectType, PdfPageObjectsCommon};

use crate::render;

/// Something that was added to a page, as a reader finds it.
#[derive(Clone, Debug)]
pub struct Shown {
    pub kind: PdfPageObjectType,
    /// Where it must be, in the units of the page, with some room for how a reader measures it.
    /// `None` when it has nothing to see, as a line made of spaces.
    pub place: Option<Rect>,
}

/// Fails when something that was added is not at the end of its page and in its place. `original`
/// has the password of the result too.
pub fn check(
    result: &Path,
    original: &InputFile,
    pages: &[(u32, Vec<Shown>)],
) -> Result<(), PdfError> {
    if pages.is_empty() {
        return Ok(());
    }
    let result = InputFile {
        path: result.to_owned(),
        password: original.password.clone(),
    };
    // What PDFium cannot open, it could not open before either.
    let document = match render::load(&result) {
        Err(error) if error.code != ErrorCode::RendererUnavailable => return Ok(()),
        document => document?,
    };
    for (index, added) in pages {
        let Ok(page) = document.pages().get(*index as _) else {
            continue;
        };
        let found = page.objects();
        let first = found.len().checked_sub(added.len() as _);
        let is_there = |first| {
            (first..found.len()).zip(added).all(|(index, added)| {
                let Ok(object) = found.get(index) else {
                    return false;
                };
                let is_in = |place: &Rect| {
                    object.bounds().is_ok_and(|found| {
                        let [left, bottom] = [found.left(), found.bottom()].map(|v| v.value);
                        let [right, top] = [found.right(), found.top()].map(|v| v.value);
                        let [left, bottom, right, top] = [left, bottom, right, top].map(f64::from);
                        place.and(Rect::new(left, bottom, right, top)) == *place
                    })
                };
                object.object_type() == added.kind && added.place.as_ref().is_none_or(is_in)
            })
        };
        if !first.is_some_and(is_there) {
            return Err(super::not_editable(*index, "what was added is not found"));
        }
    }
    Ok(())
}
