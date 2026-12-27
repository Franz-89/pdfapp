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
    // An empty password is what qpdf tries by itself.
    with_password(input, wrong_for_qpdf, |password| match password {
        Some(password) => QPdf::read_encrypted(&input.path, password),
        None => QPdf::read(&input.path),
    })
    .map_err(|error| opening_error(input, &error))
}

/// Like [`damaged_pdf`], for the bytes of the file, possibly changed to make it readable.
pub fn from_memory(input: &InputFile, bytes: &[u8]) -> Result<QPdf, PdfError> {
    with_password(input, wrong_for_qpdf, |password| match password {
        Some(password) => QPdf::read_from_memory_encrypted(bytes, password),
        None => QPdf::read_from_memory(bytes),
    })
    .map_err(|error| opening_error(input, &error))
}

/// Whether a document that opens with the password of the person would not open without it.
pub fn needs_password(input: &InputFile) -> bool {
    QPdf::read(&input.path).is_err_and(|error| wrong_for_qpdf(&error))
}

fn wrong_for_qpdf(error: &QPdfError) -> bool {
    error.error_code() == QPdfErrorCode::InvalidPassword
}

fn opening_error(input: &InputFile, error: &QPdfError) -> PdfError {
    if wrong_for_qpdf(error) {
        password_error(input)
    } else {
        qpdf_error(error)
    }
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

/// Tries the password as typed, then written the way other programs wrote it, then none:
/// the same password is often given for many files, and those that open without one must not
/// fail because of it.
///
/// AES-256 takes UTF-8, normalized with SASLprep by the standard. RC4 and AES-128 take bytes:
/// PDFDocEncoding by the standard, the Windows code page for some programs. A reader cannot
/// know which before opening. These are spellings of the one password given, not guesses.
pub(crate) fn with_password<T, E>(
    input: &InputFile,
    wrong: impl Fn(&E) -> bool,
    mut attempt: impl FnMut(Option<&str>) -> Result<T, E>,
) -> Result<T, E> {
    let password = input.password.as_ref().map(|p| p.reveal());
    let mut result = attempt(password);
    let Some(password) = password else {
        return result;
    };
    for bytes in other_spellings(password) {
        if !result.as_ref().is_err_and(&wrong) {
            break;
        }
        // SAFETY: not UTF-8, against the rule of `str`. Both libraries ask for a `&str` only
        // to copy its bytes into a C string (`CString::new`), which reads no characters, and
        // the text goes nowhere else.
        let bytes = unsafe { std::str::from_utf8_unchecked(&bytes) };
        result = attempt(Some(bytes));
    }
    if result.as_ref().is_err_and(&wrong) {
        result = attempt(None);
    }
    result
}

/// The password normalized, in PDFDocEncoding and in Windows-1252, when they can write it and
/// differ from what was typed.
fn other_spellings(password: &str) -> Vec<Vec<u8>> {
    /// The characters from byte 0x80 on; `\0` where there is none.
    const PDF_DOC: &str = "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž\0€";
    const WINDOWS: &str = "€\0‚ƒ„…†‡ˆ‰Š‹Œ\0Ž\0\0‘’“”•–—˜™š›œ\0žŸ\u{a0}";

    let mut spellings: Vec<Vec<u8>> = Vec::new();
    if password.is_ascii() {
        return spellings;
    }
    if let Ok(normalized) = stringprep::saslprep(password)
        && normalized != password
    {
        spellings.push(normalized.into_owned().into_bytes());
    }
    for table in [PDF_DOC, WINDOWS] {
        let bytes: Option<Vec<u8>> = password
            .chars()
            .map(|c| match c {
                '\0' => None,
                c if c.is_ascii() => Some(c as u8),
                c => match table.chars().position(|other| other == c) {
                    Some(index) => u8::try_from(0x80 + index).ok(),
                    // Above the table both are Latin-1.
                    None => u8::try_from(u32::from(c)).ok().filter(|&b| b > 0xa0),
                },
            })
            .collect();
        if let Some(bytes) = bytes
            && !spellings.contains(&bytes)
        {
            spellings.push(bytes);
        }
    }
    spellings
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
