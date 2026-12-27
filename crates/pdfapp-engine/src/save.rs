//! Writing results, always to a temporary file given by [`RunCx::temp_out`].
//!
//! [`RunCx::temp_out`]: crate::RunCx::temp_out

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pdfapp_core::{ErrorCode, PdfError};
use qpdf::{QPdf, QPdfError, QPdfErrorCode, QPdfWriter};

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
    writer.write(path).map_err(|error| write_error(&error))?;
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
