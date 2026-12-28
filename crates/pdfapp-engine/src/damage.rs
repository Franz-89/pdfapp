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

/// Whether something may be missing from `pdf`, which was opened from `input`. Call it after
/// reading the pages: their problems are found then.
pub fn is_damaged(input: &InputFile, pdf: &QPdf) -> bool {
    pdf.more_warnings() && is_serious(&warnings(input, Depth::Pages))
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
pub(crate) fn examine(input: &InputFile, pdf: &QPdf) -> Harm {
    if !pdf.more_warnings() {
        return Harm::None;
    }
    let warnings = warnings(input, Depth::Everything);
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
pub(crate) fn pages_without_box(input: &InputFile) -> Vec<(u32, u32)> {
    warnings(input, Depth::Pages)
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

struct WrongPassword;

/// The warnings of qpdf while opening the file and reading it.
fn warnings(input: &InputFile, depth: Depth) -> Vec<String> {
    let Some(path) = c_path(&input.path) else {
        return Vec::new();
    };
    let read = |password: Option<&str>| {
        let password = password.map(CString::new).transpose();
        read_warnings(&path, password.unwrap_or_default().as_deref(), depth)
    };
    open::with_password(input, |WrongPassword| true, read).unwrap_or_default()
}

fn read_warnings(
    path: &CStr,
    password: Option<&CStr>,
    depth: Depth,
) -> Result<Vec<String>, WrongPassword> {
    let password = password.map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: the handle lives until the end of the function, the strings are valid C strings
    // for the whole call, and the texts are copied before the next call that replaces them.
    unsafe {
        let handle = Handle(qpdf_sys::qpdf_init());
        let qpdf = handle.0;
        qpdf_sys::qpdf_set_suppress_warnings(qpdf, 1);
        qpdf_sys::qpdf_silence_errors(qpdf);
        qpdf_sys::qpdf_read(qpdf, path.as_ptr(), password);
        if qpdf_sys::qpdf_has_error(qpdf) != 0 {
            let error = qpdf_sys::qpdf_get_error(qpdf);
            let code = qpdf_sys::qpdf_get_error_code(qpdf, error);
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_password {
                return Err(WrongPassword);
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
