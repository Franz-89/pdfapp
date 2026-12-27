//! Removes the password and the restrictions.

use pdfapp_core::{ErrorCode, PdfError};

use crate::run::{Produced, RunCx, Tool};

pub struct Unlock;

impl Tool for Unlock {
    fn run(&self, _cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        Err(PdfError::new(ErrorCode::NotImplemented, "unlock"))
    }
}
