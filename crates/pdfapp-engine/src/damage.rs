//! Telling a document that has lost something from one with harmless oddities.
//!
//! qpdf repairs what it can and leaves warnings. Many healthy files have some: a wrong count of
//! objects, an unusual space. The `qpdf` crate only says whether there are any, so to know which
//! ones the file is read again with the functions of the C library. It happens only for files
//! with warnings.

use std::ffi::{CStr, CString, c_char};
use std::path::Path;
use std::ptr;

use pdfapp_core::InputFile;
use qpdf::QPdf;

use crate::open;
use crate::rebuilt::Place;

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

/// Parts of what qpdf says when, opening a file, it leaves out pages that are there, or refuses them.
const PAGES_LEFT_OUT: &[&str] = &[
    "ignoring duplicate",
    "ignoring page",
    "Loop detected in /Pages structure",
    WRONG_COUNT,
];

/// qpdf gives it as an error of the system.
pub(crate) const WRONG_COUNT: &str = "/Count is wrong after flattening pages tree";

/// What qpdf says of a file up to the end of its pages.
#[derive(Default)]
pub(crate) struct Report {
    warnings: Vec<String>,
    /// Where to look, when some pages were left out before the file was open.
    pub left_out: Option<Place>,
}

impl Report {
    /// Reads the file again, or its bytes when they are known.
    pub fn of(input: &InputFile, bytes: Option<&[u8]>) -> Report {
        report(input, bytes, Depth::Pages)
    }

    /// Whether something may be missing.
    pub fn is_serious(&self) -> bool {
        is_serious(&self.warnings)
    }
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

/// How bad the damage is, after reading every object and not only the pages: for repairing. Call
/// it after `check_pdf`.
pub(crate) fn examine(input: &InputFile, bytes: &[u8], pdf: &QPdf) -> Harm {
    if !pdf.more_warnings() {
        return Harm::None;
    }
    let warnings = report(input, Some(bytes), Depth::Everything).warnings;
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
    report(input, Some(bytes), Depth::Pages)
        .warnings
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

fn report(input: &InputFile, bytes: Option<&[u8]>, depth: Depth) -> Report {
    let read = |source: &Source| {
        let is_wrong = |failure: &Failure| *failure == Failure::WrongPassword;
        open::with_password(input, is_wrong, |password| {
            let password = password.map(CString::new).transpose();
            read_report(source, password.unwrap_or_default().as_deref(), depth)
        })
    };
    if let Some(bytes) = bytes {
        return read(&Source::Bytes(bytes)).unwrap_or_default();
    }
    let by_path = c_path(&input.path).map(|path| read(&Source::Path(path)));
    match by_path {
        Some(result) if !matches!(result, Err(Failure::Refused)) => result.unwrap_or_default(),
        _ => {
            let report = open::bytes(input).map(|bytes| read(&Source::Bytes(&bytes)));
            report.map_or_else(|_| Report::default(), Result::unwrap_or_default)
        }
    }
}

fn read_report(source: &Source, password: Option<&CStr>, depth: Depth) -> Result<Report, Failure> {
    let password = password.map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: the handle lives until the end of the function, the strings are valid C strings
    // and the bytes stay where they are for the whole call, and the texts are copied before the
    // next call that replaces them.
    unsafe {
        let mut said = Vec::new();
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
            let text = copied(qpdf_sys::qpdf_get_error_full_text(qpdf, error));
            let text = text.unwrap_or_default();
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_password {
                return Err(Failure::WrongPassword);
            }
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_system && !text.contains(WRONG_COUNT) {
                return Err(Failure::Refused);
            }
            said.push(text);
        }
        said.extend(waiting(qpdf));
        let is_left_out = |text: &String| PAGES_LEFT_OUT.iter().any(|part| text.contains(part));
        let left_out = said.iter().any(is_left_out).then(|| {
            // Also of a file that was refused as much as this is known.
            let root = qpdf_sys::qpdf_get_root(qpdf);
            let tree = qpdf_sys::qpdf_oh_get_key(qpdf, root, c"/Pages".as_ptr());
            let id = |object| {
                (
                    qpdf_sys::qpdf_oh_get_object_id(qpdf, object) as u32,
                    qpdf_sys::qpdf_oh_get_generation(qpdf, object) as u32,
                )
            };
            Place {
                catalog: id(root),
                tree: id(tree),
            }
        });
        match depth {
            Depth::Pages => {
                qpdf_sys::qpdf_get_num_pages(qpdf);
            }
            Depth::Everything => {
                qpdf_sys::qpdf_check_pdf(qpdf);
            }
        }
        // Taken, or it is printed when the handle is closed.
        if qpdf_sys::qpdf_has_error(qpdf) != 0 {
            qpdf_sys::qpdf_get_error(qpdf);
        }
        said.extend(waiting(qpdf));
        Ok(Report {
            warnings: said,
            left_out: left_out.filter(|place| place.catalog.0 != 0 && place.tree.0 != 0),
        })
    }
}

/// The warnings that nobody has taken yet.
///
/// # Safety
///
/// The handle is open.
unsafe fn waiting(qpdf: qpdf_sys::qpdf_data) -> Vec<String> {
    let mut warnings = Vec::new();
    // SAFETY: as promised, and each text is copied before the next call.
    unsafe {
        while qpdf_sys::qpdf_more_warnings(qpdf) != 0 {
            let warning = qpdf_sys::qpdf_next_warning(qpdf);
            warnings.extend(copied(qpdf_sys::qpdf_get_error_full_text(qpdf, warning)));
        }
    }
    warnings
}

/// # Safety
///
/// The text is null or a valid C string.
unsafe fn copied(text: *const c_char) -> Option<String> {
    // SAFETY: as promised.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    })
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
