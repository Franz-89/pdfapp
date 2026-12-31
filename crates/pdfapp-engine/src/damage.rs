//! Telling a document that has lost something from one with harmless oddities.
//!
//! qpdf repairs what it can and leaves warnings. Many healthy files have some: a wrong count of
//! objects, an unusual space. The `qpdf` crate only says whether there are any, so to know which
//! ones the file is read again with the functions of the C library. It happens only for files
//! with warnings.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::rc::Rc;
use std::sync::Once;

use pdfapp_core::{InputFile, Stamp};
use qpdf::QPdf;

use crate::rebuilt::Place;
use crate::{document, open};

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

/// Parts of what qpdf says of pages that PDFium would not show, or would number differently.
const SHOWN_DIFFERENTLY: &[&str] = &[
    "non-dictionary object; ignoring",
    "/Type key should be /Page but is not",
    "doesn't point to the root of the page tree",
    "Loop detected in /Pages structure",
];

/// What qpdf says of a file up to the end of its pages.
#[derive(Default)]
pub(crate) struct Report {
    said: Vec<Said>,
    /// Where to look, when some pages were left out before the file was open.
    pub left_out: Option<Place>,
    /// How many points one unit of each page is. `None` when the pages cannot be read.
    pub units: Option<Vec<f64>>,
    /// The number of pages that the file says is that of the pages.
    pub count_is_right: bool,
    /// The root of the pages has one page in place of a list.
    has_no_list: bool,
}

struct Said {
    /// Without the name of the file, which can have any words in it.
    text: String,
    /// With the object that it is about.
    whole: String,
}

thread_local! {
    /// Reading a damaged file takes long, and opening it to change it, for the small pictures and
    /// for the editor needs the same answer.
    static LAST: RefCell<Option<(InputFile, Stamp, Rc<Report>)>> = const { RefCell::new(None) };
}

thread_local! {
    /// What qpdf says without saying of which file, while a report is made. It has no other way to
    /// tell of something in the list of the pages that does not exist.
    static ASIDE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// From now on qpdf writes to [`ASIDE`] what it would write to the standard error. It uses the thread
/// that called it.
fn listen() {
    unsafe extern "C" fn keep(text: *const c_char, length: usize, _: *mut c_void) -> c_int {
        if !text.is_null() {
            // SAFETY: qpdf gives this many bytes.
            let text = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), length) };
            ASIDE.with_borrow_mut(|aside| {
                if let Some(aside) = aside {
                    aside.extend_from_slice(text);
                }
            });
        }
        0
    }
    static ONCE: Once = Once::new();
    // SAFETY: the function is there for ever, and does not need the last argument. The handle is
    // closed once, and only it.
    ONCE.call_once(|| unsafe {
        let mut logger = qpdf_sys::qpdflogger_default_logger();
        qpdf_sys::qpdflogger_set_error(
            logger,
            qpdf_sys::qpdf_log_dest_e_qpdf_log_dest_custom,
            Some(keep),
            ptr::null_mut(),
        );
        qpdf_sys::qpdflogger_cleanup(&mut logger);
    });
}

/// Forgets the last file and its password.
pub(crate) fn forget() {
    LAST.take();
}

impl Report {
    /// Reads the file again, or its bytes when they are known.
    pub fn of(input: &InputFile, bytes: Option<&[u8]>) -> Rc<Report> {
        if bytes.is_some() {
            return Rc::new(report(input, bytes, Depth::Pages));
        }
        // qpdf would wait for ever for a pipe.
        if open::file(input).is_err() {
            return Rc::default();
        }
        let stamp = Stamp::of(&input.path);
        let last = LAST.with_borrow(|last| {
            let same = last
                .as_ref()
                .filter(|(file, was, _)| file == input && Some(*was) == stamp);
            same.map(|(_, _, report)| report.clone())
        });
        last.unwrap_or_else(|| {
            let mended = open::mended(input);
            let report = Rc::new(report(input, mended.as_deref(), Depth::Pages));
            LAST.set(stamp.map(|stamp| (input.clone(), stamp, report.clone())));
            report
        })
    }

    /// Whether something may be missing.
    pub fn is_serious(&self) -> bool {
        is_serious(&self.said)
    }

    /// Whether PDFium would show other pages than those of qpdf, reading the file as it is.
    pub fn is_shown_differently(&self) -> bool {
        self.left_out.is_some()
            || self.has_no_list
            || SHOWN_DIFFERENTLY.iter().any(|part| any(&self.said, part))
    }
}

fn any(said: &[Said], part: &str) -> bool {
    said.iter().any(|said| said.text.contains(part))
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
    let said = report(input, Some(bytes), Depth::Everything).said;
    if is_serious(&said) {
        Harm::Lost
    } else if REPAIRED.iter().any(|part| any(&said, part)) {
        Harm::Repaired
    } else {
        Harm::None
    }
}

/// The pages to which qpdf gave a Letter size because they had none, by object number and
/// generation.
pub(crate) fn pages_without_box(input: &InputFile, bytes: &[u8]) -> Vec<(u32, u32)> {
    report(input, Some(bytes), Depth::Pages)
        .said
        .iter()
        .filter(|said| said.text.contains("MediaBox is undefined"))
        .filter_map(|said| {
            let (_, object) = said.whole.rsplit_once(", object ")?;
            let mut words = object.split_ascii_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect()
}

fn is_serious(said: &[Said]) -> bool {
    let reconstructed = SERIOUS[0];
    SERIOUS
        .iter()
        .any(|part| any(said, part) && !(*part == reconstructed && any(said, FALSE_ALARM)))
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
    listen();
    ASIDE.set(Some(Vec::new()));
    let mut report = read_from(source, password, depth);
    let aside = ASIDE.take().unwrap_or_default();
    if let Ok(report) = &mut report {
        let lines = String::from_utf8_lossy(&aside);
        report.said.extend(lines.lines().map(|line| Said {
            text: line.to_owned(),
            whole: line.to_owned(),
        }));
    }
    report
}

fn read_from(source: &Source, password: Option<&CStr>, depth: Depth) -> Result<Report, Failure> {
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
            let what = Said::from(qpdf, error);
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_password {
                return Err(Failure::WrongPassword);
            }
            if code == qpdf_sys::qpdf_error_code_e_qpdf_e_system && !what.text.contains(WRONG_COUNT)
            {
                return Err(Failure::Refused);
            }
            said.push(what);
        }
        said.extend(waiting(qpdf));
        let is_left_out = PAGES_LEFT_OUT.iter().any(|part| any(&said, part));
        let left_out = is_left_out.then(|| {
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
        let mut units = None;
        let mut count_is_right = false;
        let mut has_no_list = false;
        match depth {
            Depth::Pages => {
                let root = qpdf_sys::qpdf_get_root(qpdf);
                let tree = qpdf_sys::qpdf_oh_get_key(qpdf, root, c"/Pages".as_ptr());
                let kids = qpdf_sys::qpdf_oh_get_key(qpdf, tree, c"/Kids".as_ptr());
                has_no_list = qpdf_sys::qpdf_oh_is_array(qpdf, kids) == 0;
                let count = qpdf_sys::qpdf_oh_get_key(qpdf, tree, c"/Count".as_ptr());
                let count = (qpdf_sys::qpdf_oh_is_integer(qpdf, count) != 0)
                    .then(|| qpdf_sys::qpdf_oh_get_int_value(qpdf, count));
                let pages = qpdf_sys::qpdf_get_num_pages(qpdf);
                if qpdf_sys::qpdf_has_error(qpdf) == 0 && pages >= 0 {
                    count_is_right = count == Some(pages.into());
                    units = Some((0..pages as _).map(|page| unit(qpdf, page)).collect());
                }
            }
            Depth::Everything => {
                qpdf_sys::qpdf_check_pdf(qpdf);
            }
        }
        // Taken, or it is printed when the handle is closed.
        if qpdf_sys::qpdf_has_error(qpdf) != 0 {
            let error = qpdf_sys::qpdf_get_error(qpdf);
            said.push(Said::from(qpdf, error));
        }
        said.extend(waiting(qpdf));
        Ok(Report {
            said,
            left_out: left_out.filter(|place| place.catalog.0 != 0 && place.tree.0 != 0),
            units,
            count_is_right,
            has_no_list,
        })
    }
}

/// How many points one unit of a page is.
///
/// # Safety
///
/// The handle is open and has this page.
unsafe fn unit(qpdf: qpdf_sys::qpdf_data, page: usize) -> f64 {
    // SAFETY: as promised. What is not a number is looked at only as such.
    unsafe {
        let page = qpdf_sys::qpdf_get_page_n(qpdf, page);
        let key = c"/UserUnit".as_ptr();
        let unit = (qpdf_sys::qpdf_oh_has_key(qpdf, page, key) != 0).then(|| {
            let value = qpdf_sys::qpdf_oh_get_key(qpdf, page, key);
            let is_number = qpdf_sys::qpdf_oh_is_number(qpdf, value) != 0;
            let number = is_number.then(|| qpdf_sys::qpdf_oh_get_numeric_value(qpdf, value));
            qpdf_sys::qpdf_oh_release(qpdf, value);
            number
        });
        qpdf_sys::qpdf_oh_release(qpdf, page);
        document::usable_unit(unit.flatten())
    }
}

/// The warnings that nobody has taken yet.
///
/// # Safety
///
/// The handle is open.
unsafe fn waiting(qpdf: qpdf_sys::qpdf_data) -> Vec<Said> {
    let mut warnings = Vec::new();
    // SAFETY: as promised, and each text is copied before the next call.
    unsafe {
        while qpdf_sys::qpdf_more_warnings(qpdf) != 0 {
            let warning = qpdf_sys::qpdf_next_warning(qpdf);
            warnings.push(Said::from(qpdf, warning));
        }
    }
    warnings
}

impl Said {
    /// # Safety
    ///
    /// The handle is open and gave this error, or warning, last.
    unsafe fn from(qpdf: qpdf_sys::qpdf_data, error: qpdf_sys::qpdf_error) -> Said {
        // SAFETY: as promised. A text is null or a valid C string.
        let copied = |text: *const c_char| match text.is_null() {
            true => String::new(),
            false => unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned(),
        };
        // SAFETY: as promised.
        unsafe {
            Said {
                text: copied(qpdf_sys::qpdf_get_error_message_detail(qpdf, error)),
                whole: copied(qpdf_sys::qpdf_get_error_full_text(qpdf, error)),
            }
        }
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
