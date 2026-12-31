//! Changes an image: where it is, how large, which one it is, whether it is there.

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Piece, To};
use qpdf::QPdf;

use super::Out;
use crate::assemble::object::Id;
use crate::content::PageContent;

/// All the images of a page that change, once for each page: their numbers are in
/// [`PageContent::images`].
pub fn change(
    _page: &PageContent,
    changes: &[(&[u32], &Piece, &To)],
    _out: &mut Out,
) -> Result<(), PdfError> {
    if changes.is_empty() {
        return Ok(());
    }
    let detail = "images are not changed yet";
    Err(PdfError::new(ErrorCode::InvalidOption, detail).arg("edits"))
}

/// Once for the whole document, with all the pages written. `removed` are the images that are not
/// drawn any more where they were.
pub fn after_all(_pdf: &QPdf, _removed: &[Id]) -> Result<(), PdfError> {
    Ok(())
}
