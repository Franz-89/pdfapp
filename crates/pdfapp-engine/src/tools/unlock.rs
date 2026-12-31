//! Removes the password and the restrictions.

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};

use crate::run::{Produced, RunCx, Tool};
use crate::{document, open, save};

pub struct Unlock;

impl Tool for Unlock {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        // Only the password that was given is used: nothing tries to find one.
        let pdf = cx.open(0)?;
        let pages = document::page_count(&pdf)?;
        if !pdf.is_encrypted() {
            return Err(PdfError::new(ErrorCode::NotProtected, "not encrypted"));
        }

        cx.notice_changed(&pdf);
        if open::needs_password(cx.input()) {
            cx.notice(Notice::PasswordRemoved);
        }
        if document::is_restricted(&pdf) {
            cx.notice(Notice::RestrictionsRemoved);
        }

        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            writer.preserve_encryption(false);
        })?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(pages),
        }])
    }
}
