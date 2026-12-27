//! Recovers what is possible from a damaged PDF.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct Repair;

impl Tool for Repair {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "repair"))
    }
}
