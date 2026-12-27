//! Sets a password.

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};
use qpdf::{EncryptionParams, EncryptionParamsR6, PrintPermission};

use crate::run::{Produced, RunCx, Tool};
use crate::{document, save};

const MAX_PASSWORD_BYTES: usize = 127;

pub struct Protect;

impl Tool for Protect {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let password = cx
            .options()
            .password("new-password")
            .map(|secret| secret.reveal())
            .filter(|password| !password.is_empty())
            .ok_or_else(|| {
                PdfError::new(ErrorCode::MissingOption, "new-password").arg("new-password")
            })?;
        let refused = |why| Err(PdfError::new(ErrorCode::InvalidOption, why).arg("new-password"));
        // C strings end at the first null: the rest would be dropped in silence.
        if password.contains('\0') {
            return refused("a null character");
        }
        // AES-256 uses no more than this, and readers do not agree on how to cut the rest.
        if password.len() > MAX_PASSWORD_BYTES {
            return refused("longer than 127 bytes");
        }

        let already =
            || PdfError::new(ErrorCode::AlreadyProtected, "the file is encrypted").at_input(0);
        let pdf = cx.open(0).map_err(|error| match error.code {
            ErrorCode::PasswordRequired | ErrorCode::WrongPassword => already(),
            _ => error,
        })?;
        if pdf.is_encrypted() {
            return Err(already());
        }

        cx.notice_changed(&pdf);
        // The standard of PDF/A forbids encryption.
        if document::traits(&pdf).pdfa {
            cx.notice(Notice::PdfaLost);
        }

        // AES-256 (revision 6). The owner password is the one that lifts restrictions. There
        // are none, so it has nothing more to give than the password itself, and using the
        // same one lets the person change the protection later in any program. It must not be
        // empty: with revision 6 an empty owner password opens the file for anyone.
        let params = EncryptionParamsR6 {
            user_password: password.to_owned(),
            owner_password: password.to_owned(),
            allow_accessibility: true,
            allow_extract: true,
            allow_assemble: true,
            allow_annotate_and_form: true,
            allow_form_filling: true,
            allow_modify_other: true,
            allow_print: PrintPermission::Full,
            encrypt_metadata: true,
        };
        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            writer.encryption_params(EncryptionParams::R6(params));
        })?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
        }])
    }
}
