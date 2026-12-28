//! Writing results, always to a temporary file given by [`RunCx::temp_out`].
//!
//! [`RunCx::temp_out`]: crate::RunCx::temp_out

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pdfapp_core::{ErrorCode, PdfError, Secret};
use qpdf::{
    EncryptionParams, EncryptionParamsR6, PrintPermission, QPdf, QPdfError, QPdfErrorCode,
    QPdfWriter,
};
use unicode_normalization::UnicodeNormalization;

use crate::paths;

/// AES-256 uses no more bytes of a password, and readers do not agree on how to cut the rest.
const MAX_PASSWORD_BYTES: usize = 127;

/// The protection with a new password of the person, the value of the option `new-password`.
/// Every tool that sets a password uses it: `writer.encryption_params(new_protection(p)?)`.
///
/// It is AES-256 (revision 6) and, once opened, everything is allowed.
pub fn new_protection(password: &Secret) -> Result<EncryptionParams, PdfError> {
    let password = as_the_standard_writes_it(password.reveal())?;
    // The owner password is the one that lifts restrictions. There are none, so it has nothing
    // more to give than the password itself, and using the same one lets the person change the
    // protection later in any program. It must not be empty: with revision 6 an empty owner
    // password opens the file for anyone.
    Ok(EncryptionParams::R6(EncryptionParamsR6 {
        user_password: password.clone(),
        owner_password: password,
        allow_accessibility: true,
        allow_extract: true,
        allow_assemble: true,
        allow_annotate_and_form: true,
        allow_form_filling: true,
        allow_modify_other: true,
        allow_print: PrintPermission::Full,
        encrypt_metadata: true,
    }))
}

/// Readers that follow the standard prepare what is typed with SASLprep, so the password must
/// be written that way, or the same keys would not open the file.
fn as_the_standard_writes_it(typed: &str) -> Result<String, PdfError> {
    let refused = |code, why: &str| Err(PdfError::new(code, why).arg("new-password"));
    // C strings end at the first null: the rest would be dropped in silence.
    if typed.contains('\0') {
        return refused(ErrorCode::InvalidOption, "a null character");
    }
    // SASLprep refuses some texts, such as a mix of writing directions. They are still
    // normalized, so that composed and decomposed accents are the same password.
    let password = match stringprep::saslprep(typed) {
        Ok(prepared) => prepared.into_owned(),
        Err(_) => typed.nfc().collect(),
    };
    // Invisible characters disappear, and an empty password would protect nothing.
    if password.is_empty() {
        return refused(ErrorCode::MissingOption, "nothing is left of the password");
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return refused(ErrorCode::PasswordTooLong, "longer than 127 bytes");
    }
    Ok(password)
}

/// Writes a document. A document that was protected keeps the same passwords and restrictions.
pub fn save(pdf: &QPdf, path: &Path) -> Result<(), PdfError> {
    save_with(pdf, path, |_| {})
}

/// Like [`save`], with other settings: compression, a new password
/// (`writer.encryption_params(...)`), no password (`writer.preserve_encryption(false)`).
pub fn save_with(
    pdf: &QPdf,
    path: &Path,
    configure: impl FnOnce(&mut QPdfWriter),
) -> Result<(), PdfError> {
    let mut writer = pdf.writer();
    writer.preserve_encryption(true);
    configure(&mut writer);
    match paths::for_qpdf(path) {
        Some(path) => writer.write(path).map_err(|error| write_error(&error))?,
        None => {
            let bytes = writer.write_to_memory();
            let bytes = bytes.map_err(|error| write_error(&error))?;
            std::fs::write(path, bytes).map_err(|error| PdfError::writing(&error))?;
        }
    }
    // qpdf does not notice when the last bytes do not fit on the disk.
    if is_complete(path).map_err(|error| PdfError::writing(&error))? {
        Ok(())
    } else {
        Err(PdfError::new(ErrorCode::DiskFull, "the file is cut short"))
    }
}

fn is_complete(path: &Path) -> std::io::Result<bool> {
    const END: &[u8] = b"%%EOF";
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(16)))?;
    let mut tail = Vec::new();
    file.take(16).read_to_end(&mut tail)?;
    Ok(tail.windows(END.len()).any(|bytes| bytes == END))
}

fn write_error(error: &QPdfError) -> PdfError {
    let text = error.to_string();
    let code = match error.error_code() {
        // The reason is only in the text, which comes from the C library in English.
        QPdfErrorCode::SystemError => {
            if text.contains("No space left") || text.contains("quota") {
                ErrorCode::DiskFull
            } else if text.contains("denied") || text.contains("Read-only") {
                ErrorCode::DestinationNotWritable
            } else {
                ErrorCode::WriteFailed
            }
        }
        // While writing, qpdf reads the parts of the original it has not read yet.
        _ => return crate::open::qpdf_error(error),
    };
    PdfError::new(code, format!("qpdf: {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_its_end_is_not_complete() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        let bytes = pdfapp_testkit::numbered(1);
        std::fs::write(&path, &bytes).unwrap();
        assert!(is_complete(&path).unwrap());
        std::fs::write(&path, &bytes[..bytes.len() - 10]).unwrap();
        assert!(!is_complete(&path).unwrap());
        std::fs::write(&path, "").unwrap();
        assert!(!is_complete(&path).unwrap());
    }

    /// `/dev/full` answers every write with "no space left".
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_is_reported() {
        for pages in [1, 2000] {
            let pdf = QPdf::read_from_memory(pdfapp_testkit::numbered(pages)).unwrap();
            let error = save(&pdf, Path::new("/dev/full")).unwrap_err();
            assert_eq!(error.code, ErrorCode::DiskFull, "{error}");
        }
    }
}
