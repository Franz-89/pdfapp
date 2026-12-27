//! Creates a PDF from images.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct ImagesToPdf;

impl Tool for ImagesToPdf {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "images-to-pdf"))
    }
}
