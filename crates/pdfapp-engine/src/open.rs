//! The only place that opens the files of the person. Later, each system can put the worker
//! in a sandbox that allows exactly these.

use std::fs::File;
use std::io::Read;
use std::sync::Mutex;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfium_render::prelude::{PdfDocument, Pdfium, PdfiumError, PdfiumInternalError};
use qpdf::{QPdf, QPdfError, QPdfErrorCode};

/// Opens a file for reading, for what is not a PDF.
pub fn file(input: &InputFile) -> Result<File, PdfError> {
    let file = File::open(&input.path).map_err(|error| PdfError::reading(&error))?;
    let meta = file.metadata().map_err(|error| PdfError::reading(&error))?;
    if meta.is_dir() {
        return Err(PdfError::new(ErrorCode::FileNotReadable, "it is a folder"));
    }
    Ok(file)
}

/// Opens a PDF to change it. A document with small mistakes is repaired silently; one without
/// pages is an error.
pub fn pdf(input: &InputFile) -> Result<QPdf, PdfError> {
    let pdf = damaged_pdf(input)?;
    match pdf.get_num_pages() {
        Ok(0) => Err(PdfError::new(ErrorCode::EmptyPdf, "no pages")),
        Ok(_) => Ok(pdf),
        Err(error) => Err(qpdf_error(&error)),
    }
}

/// Like [`pdf`], but does not check that there are pages. For repairing.
pub fn damaged_pdf(input: &InputFile) -> Result<QPdf, PdfError> {
    if !has_pdf_header(file(input)?)? {
        return Err(PdfError::new(ErrorCode::NotAPdf, "no %PDF- header"));
    }
    // An empty password is what qpdf tries by itself.
    let password = input.password.as_ref().map(|p| p.reveal());
    let opened = match password {
        Some(password) => QPdf::read_encrypted(&input.path, password),
        None => QPdf::read(&input.path),
    };
    opened.map_err(|error| match error.error_code() {
        QPdfErrorCode::InvalidPassword => password_error(input),
        _ => qpdf_error(&error),
    })
}

/// Opens a PDF to draw it.
pub fn pdfium<'a>(library: &'a Pdfium, input: &InputFile) -> Result<PdfDocument<'a>, PdfError> {
    // PDFium keeps the reason of a failure in a global variable. A worker has one thread, but
    // the tests have many.
    static LOADING: Mutex<()> = Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(|error| error.into_inner());

    let file = file(input)?;
    let password = input.password.as_ref().map(|p| p.reveal());
    library
        .load_pdf_from_reader(file, password)
        .map_err(|error| match error {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                password_error(input)
            }
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
                PdfError::new(ErrorCode::UnsupportedPdf, "PDFium: security handler")
            }
            _ => PdfError::new(ErrorCode::DamagedPdf, format!("PDFium: {error:?}")),
        })
}

fn password_error(input: &InputFile) -> PdfError {
    let given = input
        .password
        .as_ref()
        .is_some_and(|p| !p.reveal().is_empty());
    if given {
        PdfError::new(ErrorCode::WrongPassword, "the password does not open it")
    } else {
        PdfError::new(ErrorCode::PasswordRequired, "a password is needed")
    }
}

/// Like the other readers, accepts some garbage before the header.
fn has_pdf_header(file: File) -> Result<bool, PdfError> {
    let mut start = Vec::with_capacity(1024);
    file.take(1024)
        .read_to_end(&mut start)
        .map_err(|error| PdfError::reading(&error))?;
    Ok(start.windows(5).any(|bytes| bytes == b"%PDF-"))
}

/// An error of qpdf while reading or changing a document. For writing see [`crate::save`].
pub fn qpdf_error(error: &QPdfError) -> PdfError {
    let code = match error.error_code() {
        QPdfErrorCode::InvalidPassword => ErrorCode::WrongPassword,
        QPdfErrorCode::DamagedPdf | QPdfErrorCode::PagesError | QPdfErrorCode::ObjectError => {
            ErrorCode::DamagedPdf
        }
        QPdfErrorCode::Unsupported => ErrorCode::UnsupportedPdf,
        QPdfErrorCode::SystemError => ErrorCode::FileNotReadable,
        _ => ErrorCode::Internal,
    };
    PdfError::new(code, format!("qpdf: {error}"))
}
