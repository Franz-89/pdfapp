//! Telling a document that has lost something from one with harmless oddities.
//!
//! qpdf repairs what it can and leaves warnings. Many healthy files have some: a wrong count of
//! objects, an unusual space. The `qpdf` crate only says whether there are any, so to know which
//! ones the file is read again with the functions of the C library. It happens only for files
//! with warnings.

use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr;

use pdfapp_core::InputFile;
use qpdf::QPdf;

use crate::open;

/// Parts of the warnings that mean that something is, or may be, missing. The version of qpdf
/// is fixed in `Cargo.lock`, and the tests fail if these texts change.
const SERIOUS: &[&str] = &[
    "Attempting to reconstruct cross-reference table",
    "not found in file after regenerating",
    "error reading object",
    // Pages.
    "non-dictionary object; ignoring",
    "ignoring page",
];

/// Only some garbage after the end of the file. qpdf first believes that it is damaged, then
/// finds that everything is there.
const FALSE_ALARM: &str = "startxref was more than 1024 bytes before end of file";

/// Whether something may be missing from `pdf`, which was opened from `input`, or from `bytes`
/// when they are known. Call it after reading the pages: their problems are found then.
pub fn is_damaged(input: &InputFile, bytes: Option<&[u8]>, pdf: &QPdf) -> bool {
    pdf.more_warnings() && is_serious(&warnings(input, bytes, Depth::Pages))
}

/// Parts of the warnings about something that was wrong and could be put right.
const REPAIRED: &[&str] = &["recover stream length", "can't find PDF header"];

/// What was wrong with a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Harm {
    /// Nothing, or harmless oddities.
    None,
    Repaired,
    /// Something is, or may be, missing.
    Lost,
}

/// Like [`is_damaged`], after reading every object and not only the pages: for repairing. Call
/// it after `check_pdf`.
pub(crate) fn examine(input: &InputFile, bytes: &[u8], pdf: &QPdf) -> Harm {
    if !pdf.more_warnings() {
        return Harm::None;
    }
    let warnings = warnings(input, Some(bytes), Depth::Everything);
    if is_serious(&warnings) {
        Harm::Lost
    } else if REPAIRED
        .iter()
        .any(|text| warnings.iter().any(|warning| warning.contains(text)))
    {
        Harm::Repaired
    } else {
        Harm::None
    }
}

/// The pages to which qpdf gave a Letter size because they had none, by object number and
/// generation.
pub(crate) fn pages_without_box(input: &InputFile, bytes: &[u8]) -> Vec<(u32, u32)> {
    warnings(input, Some(bytes), Depth::Pages)
        .iter()
        .filter(|warning| warning.contains("MediaBox is undefined"))
        .filter_map(|warning| {
            let (_, object) = warning.rsplit_once(", object ")?;
            let mut words = object.split_ascii_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect()
}

fn is_serious(warnings: &[String]) -> bool {
    let any = |text: &str| warnings.iter().any(|warning| warning.contains(text));
    let reconstructed = SERIOUS[0];
    SERIOUS
        .iter()
        .any(|text| any(text) && !(*text == reconstructed && any(FALSE_ALARM)))
}

/// How much of the file is read to collect the warnings.
#[derive(Clone, Copy)]
enum Depth {
    Pages,
    Everything,
}

struct Handle(qpdf_sys::qpdf_data);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle comes from `qpdf_init` and is not used after this.
        unsafe { qpdf_sys::qpdf_cleanup(&mut self.0) }
    }
}

/// Where qpdf reads the document from.
enum Source<'a> {
    Path(CString),
    Bytes(&'a [u8]),
}

/// Why there are no warnings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    WrongPassword,
    /// The file cannot be read by qpdf: see [`open::bytes`].
    Refused,
}

/// The warnings of qpdf while opening the file and reading it.
fn warnings(input: &InputFile, bytes: Option<&[u8]>, depth: Depth) -> Vec<String> {
    let read = |source: &Source| {
        let is_wrong = |failure: &Failure| *failure == Failure::WrongPassword;
        open::with_password(input, is_wrong, |password| {
            let password = password.map(CString::new).transpose();
            read_warnings(source, password.unwrap_or_default().as_deref(), depth)
        })
    };
    if let Some(bytes) = bytes {
        return read(&Source::Bytes(bytes)).unwrap_or_default();
    }
    let by_path = c_path(&input.path).map(|path| read(&Source::Path(path)));
    match by_path {
        Some(result) if result != Err(Failure::Refused) => result.unwrap_or_default(),
        _ => {
            let warnings = open::bytes(input).map(|bytes| read(&Source::Bytes(&bytes)));
            warnings.map_or_else(|_| Vec::new(), Result::unwrap_or_default)
        }
    }
}

fn read_warnings(
    source: &Source,
    password: Option<&CStr>,
    depth: Depth,
) -> Result<Vec<String>, Failure> {
    let password = password.map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: the handle lives until the end of the function, the strings are valid C strings
    // and the bytes stay where they are for the whole call, and the texts are copied before the
    // next call that replaces them.
    unsafe {
        let handle = Handle(qpdf_sys::qpdf_init());
        let qpdf = handle.0;
        qpdf_sys::qpdf_set_suppress_warnings(qpdf, 1);
        qpdf_sys::qpdf_silence_errors(qpdf);
        match source {
            Source::Path(path) => {
                qpdf_sys::qpdf_read(qpdf, path.as_ptr(), password);
            }
            Source::Bytes(bytes) => {
                qpdf_sys::qpdf_read_memory(
                    qpdf,
                    c"memory".as_ptr(),
                    bytes.as_ptr().cast(),
                    bytes.len() as _,
                    password,
                );
            }
        }
        if qpdf_sys::qpdf_has_error(qpdf) != 0 {
            let error = qpdf_sys::qpdf_get_error(qpdf);
            let code = qpdf_sys::qpdf_get_error_code(qpdf, error);
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_password {
                return Err(Failure::WrongPassword);
            }
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_system {
                return Err(Failure::Refused);
            }
        }
        match depth {
            Depth::Pages => {
                qpdf_sys::qpdf_get_num_pages(qpdf);
            }
            Depth::Everything => {
                qpdf_sys::qpdf_check_pdf(qpdf);
                // Taken, or it is printed when the handle is closed.
                if qpdf_sys::qpdf_has_error(qpdf) != 0 {
                    qpdf_sys::qpdf_get_error(qpdf);
                }
            }
        }
        let mut warnings = Vec::new();
        while qpdf_sys::qpdf_more_warnings(qpdf) != 0 {
            let warning = qpdf_sys::qpdf_next_warning(qpdf);
            let text = qpdf_sys::qpdf_get_error_full_text(qpdf, warning);
            if !text.is_null() {
                warnings.push(CStr::from_ptr(text).to_string_lossy().into_owned());
            }
        }
        Ok(warnings)
    }
}

#[cfg(unix)]
fn c_path(path: &Path) -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).ok()
}

/// qpdf takes UTF-8 on Windows.
#[cfg(not(unix))]
fn c_path(path: &Path) -> Option<CString> {
    CString::new(crate::paths::for_qpdf(path)?.to_str()?).ok()
}
