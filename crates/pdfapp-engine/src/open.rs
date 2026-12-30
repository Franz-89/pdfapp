//! The only place that opens the files of the person. Later, each system can put the worker
//! in a sandbox that allows exactly these.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfium_render::prelude::{PdfDocument, Pdfium, PdfiumError, PdfiumInternalError};
use qpdf::{QPdf, QPdfError, QPdfErrorCode};
use unicode_normalization::UnicodeNormalization;

use crate::paths;

/// Opens a file for reading, for what is not a PDF.
pub fn file(input: &InputFile) -> Result<File, PdfError> {
    // Before opening: for a folder, Windows may answer that it does not exist. A pipe would wait for
    // ever, and a device such as `/dev/zero` never ends.
    if let Ok(found) = std::fs::metadata(&input.path)
        && !found.is_file()
    {
        let what = if found.is_dir() {
            "it is a folder"
        } else {
            "it is not a regular file"
        };
        return Err(PdfError::new(ErrorCode::FileNotReadable, what));
    }
    let file = File::open(&input.path).map_err(|error| PdfError::reading(&error))?;
    // Windows tells it only of what is open: a pipe or a device has none of these.
    if file.metadata().is_ok_and(|found| found.is_file()) {
        Ok(file)
    } else {
        Err(PdfError::new(
            ErrorCode::FileNotReadable,
            "it is not a regular file",
        ))
    }
}

/// Opens a PDF to change it. A broken document is repaired as far as possible, and one without
/// pages is an error. Tools use [`RunCx::open`], which also tells the person about the damage.
///
/// [`RunCx::open`]: crate::RunCx::open
pub fn pdf(input: &InputFile) -> Result<QPdf, PdfError> {
    pdf_and_bytes(input).map(|(pdf, _)| pdf)
}

/// Like [`pdf`], with the bytes when they were read here because qpdf could not. Whoever has
/// something else to look for in the file uses them: read again, it may not be the same.
pub(crate) fn pdf_and_bytes(input: &InputFile) -> Result<(QPdf, Option<Vec<u8>>), PdfError> {
    let (pdf, bytes) = read(input)?;
    match pdf.get_num_pages() {
        Ok(0) => Err(PdfError::new(ErrorCode::EmptyPdf, "no pages")),
        Ok(_) => Ok((pdf, bytes)),
        Err(error) => Err(qpdf_error(&error)),
    }
}

/// Like [`pdf`], but does not check that there are pages. For repairing.
pub fn damaged_pdf(input: &InputFile) -> Result<QPdf, PdfError> {
    read(input).map(|(pdf, _)| pdf)
}

fn read(input: &InputFile) -> Result<(QPdf, Option<Vec<u8>>), PdfError> {
    let by_bytes = || {
        let bytes = bytes(input)?;
        Ok((from_memory(input, &bytes)?, Some(bytes)))
    };
    if !has_pdf_header(file(input)?)? {
        return Err(PdfError::new(ErrorCode::NotAPdf, "no %PDF- header"));
    }
    let Some(path) = paths::for_qpdf(&input.path) else {
        return by_bytes();
    };
    // An empty password is what qpdf tries by itself.
    let opened = with_password(input, wrong_for_qpdf, |password| match password {
        Some(password) => QPdf::read_encrypted(&path, password),
        None => QPdf::read(&path),
    });
    match opened {
        Err(error) if is_refused(&error) => by_bytes(),
        Err(error) => Err(opening_error(input, &error)),
        Ok(pdf) => Ok((pdf, None)),
    }
}

/// On Windows qpdf wants a file that nobody else is writing, also when who writes it lets the
/// others read. The standard library does not, so the bytes can come from there.
fn is_refused(error: &QPdfError) -> bool {
    cfg!(windows) && error.error_code() == QPdfErrorCode::SystemError
}

/// The whole file, for when qpdf cannot read it by itself.
pub(crate) fn bytes(input: &InputFile) -> Result<Vec<u8>, PdfError> {
    std::fs::read(&input.path).map_err(|error| PdfError::reading(&error))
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
    let opened = paths::for_qpdf(&input.path).map(QPdf::read);
    let opened = match opened {
        Some(opened) if !opened.as_ref().is_err_and(is_refused) => opened,
        _ => match bytes(input) {
            Ok(bytes) => QPdf::read_from_memory(bytes),
            Err(_) => return false,
        },
    };
    opened.is_err_and(|error| wrong_for_qpdf(&error))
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
    // A null character would cut a C string: such a password opens nothing.
    let password = input
        .password
        .as_ref()
        .map(|p| p.reveal())
        .filter(|password| !password.contains('\0'));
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
    // As [`crate::save::new_protection`] writes it.
    let normalized = stringprep::saslprep(password).map_or_else(
        |_| password.nfc().collect(),
        |prepared| prepared.into_owned(),
    );
    if normalized != password {
        spellings.push(normalized.into_bytes());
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
    if !given && only_attachments_are_encrypted(&input.path) {
        PdfError::new(
            ErrorCode::AttachmentsEncrypted,
            "only the embedded files are encrypted, and qpdf asks for the password anyway",
        )
    } else if given {
        PdfError::new(ErrorCode::WrongPassword, "the password does not open it")
    } else {
        PdfError::new(ErrorCode::PasswordRequired, "a password is needed")
    }
}

/// Whether pages and texts are in clear and only the attached files are encrypted. A reader
/// shows such a document without a password, but qpdf cannot open it, and working around that
/// would destroy the attachments. The encryption dictionary is never compressed, so it can be
/// looked for in the bytes.
fn only_attachments_are_encrypted(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let name_after = |key: &[u8]| {
        let at = bytes.windows(key.len()).rposition(|window| window == key)?;
        let rest = bytes[at + key.len()..]
            .trim_ascii_start()
            .strip_prefix(b"/")?;
        let end = rest
            .iter()
            .position(|b| !b.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        Some(&rest[..end])
    };
    let identity: Option<&[u8]> = Some(b"Identity");
    name_after(b"/StmF") == identity
        && name_after(b"/StrF") == identity
        && name_after(b"/EFF").is_some_and(|filter| filter != b"Identity")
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
