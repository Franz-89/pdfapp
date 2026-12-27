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
    // Before opening: for a folder, Windows may answer that it does not exist.
    if input.path.is_dir() {
        return Err(PdfError::new(ErrorCode::FileNotReadable, "it is a folder"));
    }
    File::open(&input.path).map_err(|error| PdfError::reading(&error))
}

/// Opens a PDF to change it. A broken document is repaired as far as possible, and one without
/// pages is an error. Tools use [`RunCx::open`], which also tells the person about the damage.
///
/// [`RunCx::open`]: crate::RunCx::open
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
    let wrong = |error: &QPdfError| error.error_code() == QPdfErrorCode::InvalidPassword;
    with_password(input, wrong, |password| match password {
        Some(password) => QPdf::read_encrypted(&input.path, password),
        None => QPdf::read(&input.path),
    })
    .map_err(|error| {
        if wrong(&error) {
            password_error(input)
        } else {
            qpdf_error(&error)
        }
    })
}

/// Tries the password of the person, then none: the same password is often given for many
/// files, and those that open without one must not fail because of it.
pub(crate) fn with_password<T, E>(
    input: &InputFile,
    wrong: impl Fn(&E) -> bool,
    mut attempt: impl FnMut(Option<&str>) -> Result<T, E>,
) -> Result<T, E> {
    let password = input.password.as_ref().map(|p| p.reveal());
    let mut result = attempt(password);
    if password.is_some() && result.as_ref().is_err_and(&wrong) {
        result = attempt(None);
    }
    result
}

/// Opens a PDF to draw it.
pub fn pdfium<'a>(library: &'a Pdfium, input: &InputFile) -> Result<PdfDocument<'a>, PdfError> {
    // PDFium keeps the reason of a failure in a global variable. A worker has one thread, but
    // the tests have many.
    static LOADING: Mutex<()> = Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(|error| error.into_inner());

    let wrong = |error: &PdfiumError| {
        matches!(
            error,
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)
        )
    };
    // Checked once here, so that a failure to reopen it below cannot be anything unusual.
    let mut first = Some(file(input)?);
    with_password(input, wrong, |password| {
        let file = match first.take() {
            Some(file) => file,
            None => File::open(&input.path).map_err(PdfiumError::IoError)?,
        };
        library.load_pdf_from_reader(file, password)
    })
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
        // The reason is only in the text, which comes from the C library in English.
        QPdfErrorCode::SystemError if error.to_string().contains("Too many open files") => {
            ErrorCode::TooManyOpenFiles
        }
        QPdfErrorCode::SystemError => ErrorCode::FileNotReadable,
        _ => ErrorCode::Internal,
    };
    PdfError::new(code, format!("qpdf: {error}"))
}
