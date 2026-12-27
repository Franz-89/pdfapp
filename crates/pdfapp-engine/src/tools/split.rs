//! Divides a PDF into several files.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct Split;

impl Tool for Split {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "split"))
    }
}
