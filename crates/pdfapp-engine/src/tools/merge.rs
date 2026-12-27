//! Joins PDFs and images into one PDF.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct Merge;

impl Tool for Merge {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "merge"))
    }
}
