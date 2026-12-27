//! Turns pages into images, or extracts the images in a document.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct PdfToImages;

impl Tool for PdfToImages {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "pdf-to-images"))
    }
}
