//! Sets a password.

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};

use crate::run::{Produced, RunCx, Tool};
use crate::{document, save};

pub struct Protect;

impl Tool for Protect {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let password = cx.options().password("new-password").ok_or_else(|| {
            PdfError::new(ErrorCode::MissingOption, "new-password").arg("new-password")
        })?;
        let protection = save::new_protection(password)?;

        let already =
            || PdfError::new(ErrorCode::AlreadyProtected, "the file is encrypted").at_input(0);
        let pdf = cx.open(0).map_err(|error| match error.code {
            ErrorCode::PasswordRequired | ErrorCode::WrongPassword => already(),
            _ => error,
        })?;
        if pdf.is_encrypted() {
            return Err(already());
        }
        let pages = document::page_count(&pdf)?;

        cx.notice_changed(&pdf);
        // The standard of PDF/A forbids encryption.
        if document::traits(&pdf).pdfa {
            cx.notice(Notice::PdfaLost);
        }

        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            writer.encryption_params(protection);
        })?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(pages),
        }])
    }
}
