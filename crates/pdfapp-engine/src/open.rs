//! The only place that opens the files of the person. Later, each system can put the worker
//! in a sandbox that allows exactly these.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfium_render::prelude::{PdfDocument, Pdfium, PdfiumError, PdfiumInternalError};
use qpdf::{QPdf, QPdfError, QPdfErrorCode};
use unicode_normalization::UnicodeNormalization;

use crate::damage::{Report, WRONG_COUNT};
use crate::pdf_file::PdfFile;
use crate::{document, page_tree, paths, rebuilt};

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
    whole(input).map(|opened| opened.pdf)
}

/// A PDF with all its pages, each a different object.
pub(crate) struct Opened {
    pub pdf: QPdf,
    /// Something is, or may be, missing.
    pub damaged: bool,
}

/// Like [`pdf`], with what was found on the way.
pub(crate) fn whole(input: &InputFile) -> Result<Opened, PdfError> {
    // The bytes are here only if qpdf could not read the file. They are also what to look at again:
    // the file may change.
    let (opened, bytes) = match read(input) {
        Ok((pdf, bytes)) => (Ok(pdf), bytes),
        Err(error) => (Err(error), None),
    };
    let mut report = is_suspect(&opened).then(|| Report::of(input, bytes.as_deref()));
    let left_out = report.as_ref().and_then(|report| report.left_out);
    let pdf = match left_out {
        Some(place) => {
            drop(opened);
            match &bytes {
                Some(bytes) => rebuilt::with_its_tree(input, bytes, place)?,
                None => rebuilt::with_its_tree(input, &self::bytes(input)?, place)?,
            }
        }
        None => opened?,
    };
    give_size(&pdf);
    let tree = page_tree::settle(&pdf)?;
    let pages = document::page_count(&pdf)?;
    match tree.pages {
        // Better no result than one without a page, which nobody would notice.
        Some(listed) if listed != pages => {
            let detail = format!("{listed} pages are listed and {pages} can be read");
            return Err(PdfError::new(ErrorCode::DamagedPdf, detail));
        }
        _ if pages == 0 => return Err(PdfError::new(ErrorCode::EmptyPdf, "no pages")),
        _ => {}
    }
    // Some problems are found only while reading the pages.
    let mut is_serious = || {
        let report = report.get_or_insert_with(|| Report::of(input, bytes.as_deref()));
        report.is_serious()
    };
    Ok(Opened {
        // What qpdf says stops at the first node that is listed twice.
        damaged: tree.missing || (pdf.more_warnings() && is_serious()),
        pdf,
    })
}

/// qpdf writes how many objects there are only if the original said it, and nobody opens a result
/// without it. The number is not used: it writes the right one.
fn give_size(pdf: &QPdf) {
    if let Some(trailer) = pdf.get_trailer()
        && !trailer.has("/Size")
    {
        trailer.set("/Size", pdf.new_integer(1));
    }
}

/// Whether qpdf may have read the pages while it opened the file, and left some out.
fn is_suspect(opened: &Result<QPdf, PdfError>) -> bool {
    match opened {
        Ok(pdf) => pdf.more_warnings(),
        Err(error) => error.code == ErrorCode::DamagedPdf,
    }
}

/// How many pages every program finds in a file, `None` when they may not agree, and whether it is
/// protected.
pub(crate) fn listed_pages(input: &InputFile) -> Result<(Option<u32>, bool), PdfError> {
    let (pdf, _) = read(input)?;
    let tree = page_tree::settle(&pdf)?;
    let pages = tree.pages.filter(|_| !tree.changed && !tree.missing);
    Ok((pages, pdf.is_encrypted()))
}

fn read(input: &InputFile) -> Result<(QPdf, Option<Vec<u8>>), PdfError> {
    let by_bytes = || {
        let bytes = bytes(input)?;
        Ok((parse(input, &bytes)?, Some(bytes)))
    };
    if !has_pdf_header(file(input)?)? {
        return Err(PdfError::new(ErrorCode::NotAPdf, "no %PDF- header"));
    }
    if let Some(bytes) = mended(input) {
        return Ok((parse(input, &bytes)?, Some(bytes)));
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

/// The bytes of a file that ends with an object, and something after it: with nothing there, qpdf
/// does not read that object, which can be a page. `None` for any other file.
pub(crate) fn mended(input: &InputFile) -> Option<Vec<u8>> {
    const TAIL: u64 = 64;
    let mut file = file(input).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail).ok()?;
    if !tail.trim_ascii_end().ends_with(b"endobj") {
        return None;
    }
    let mut bytes = bytes(input).ok()?;
    bytes.extend_from_slice(b"\n%%EOF\n");
    Some(bytes)
}

/// The whole file, for when qpdf cannot read it by itself.
pub(crate) fn bytes(input: &InputFile) -> Result<Vec<u8>, PdfError> {
    std::fs::read(&input.path).map_err(|error| PdfError::reading(&error))
}

/// Like [`pdf`], for the bytes of the file, possibly changed to make it readable. For repairing: it
/// does not check that there are pages, and what cannot be read is left out.
pub fn from_memory(input: &InputFile, bytes: &[u8]) -> Result<QPdf, PdfError> {
    let opened = parse(input, bytes);
    let left_out = is_suspect(&opened).then(|| Report::of(input, Some(bytes)).left_out);
    if let Some(place) = left_out.flatten()
        && let Ok(pdf) = rebuilt::with_its_tree(input, bytes, place)
        && page_tree::settle(&pdf).is_ok()
    {
        give_size(&pdf);
        return Ok(pdf);
    }
    let pdf = opened?;
    page_tree::settle(&pdf)?;
    give_size(&pdf);
    Ok(pdf)
}

pub(crate) fn parse(input: &InputFile, bytes: &[u8]) -> Result<QPdf, PdfError> {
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
    pdfium_reading(library, input, false)
}

/// Like [`pdfium`]. With `hides_count` the pages are counted, whatever the file says: see
/// [`PdfFile`].
pub(crate) fn pdfium_reading<'a>(
    library: &'a Pdfium,
    input: &InputFile,
    hides_count: bool,
) -> Result<PdfDocument<'a>, PdfError> {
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
        library.load_pdf_from_reader(PdfFile::new(file, hides_count), password)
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
        QPdfErrorCode::SystemError if error.to_string().contains(WRONG_COUNT) => {
            ErrorCode::DamagedPdf
        }
        QPdfErrorCode::SystemError => ErrorCode::FileNotReadable,
        _ => ErrorCode::Internal,
    };
    PdfError::new(code, format!("qpdf: {error}"))
}
