//! A document that gives pages, with everything about it that is read only once.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use qpdf::{
    QPdf, QPdfDictionary, QPdfError, QPdfErrorCode, QPdfObject, QPdfObjectLike, QPdfObjectType,
};

use super::destinations::{Destinations, read_name_tree};
use super::form::Form;
use super::labels::Labels;
use super::object::{Id, id};
use super::outline;
use super::outline::Bookmark;
use super::resources::Known;
use crate::document::{self, array, dict};
use crate::{open, run::RunCx};

/// A document to take pages from. Reading it once and assembling many times is fast.
pub struct Source {
    pub(super) pdf: QPdf,
    /// To give its protection to the result. An image has none.
    pub(super) input: Option<InputFile>,
    pub(super) root: QPdfDictionary,
    pub(super) pages: Pages,
    pub(super) destinations: Destinations,
    pub(super) bookmarks: Vec<Bookmark>,
    pub(super) form: Option<Form>,
    pub(super) labels: Option<Labels>,
    pub(super) has_layers: bool,
    /// The form is described also in XFA.
    pub(super) has_xfa: bool,
    /// The files attached to the document, if the result can have them.
    pub(super) attachments: Vec<(Vec<u8>, QPdfObject)>,
    pub(super) drawings: Known,
    /// See [`Source::new_document`].
    empty: OnceCell<Empty>,
}

impl Source {
    /// Opens an input of the tool. The error says which one it is about.
    pub fn open(cx: &RunCx, index: usize) -> Result<Source, PdfError> {
        Source::new(cx.open(index)?, Some(cx.inputs()[index].clone()))
            .map_err(|error| error.at_input(index))
    }

    /// `input` is the file the document comes from, if any.
    pub fn new(pdf: QPdf, input: Option<InputFile>) -> Result<Source, PdfError> {
        let pages = Pages::new(document::pages(&pdf)?);
        let root = pdf
            .get_root()
            .ok_or_else(|| PdfError::new(ErrorCode::DamagedPdf, "no catalog"))?;
        let destinations = Destinations::read(&root, &pages);
        let form = Form::read(&root, &pages);
        let has_xfa = form.as_ref().is_some_and(Form::has_xfa);
        check_placeholder(&root, &pages, form.as_ref())?;
        Ok(Source {
            bookmarks: outline::read(&root, &pages, &destinations),
            form,
            has_xfa,
            has_layers: root.has("/OCProperties"),
            attachments: read_name_tree(&root, "/EmbeddedFiles"),
            drawings: Known::default(),
            empty: OnceCell::new(),
            labels: Labels::read(&root),
            input,
            root,
            pages,
            destinations,
            pdf,
        })
    }

    /// The result does not get the password and the restrictions of this document.
    pub fn without_protection(mut self) -> Source {
        self.input = None;
        self
    }

    /// The result does not get the files attached to this document. Returns how many there are.
    pub fn leave_attachments(&mut self) -> u32 {
        std::mem::take(&mut self.attachments).len() as u32
    }

    /// An empty document with the protection of this one, or with none. A protected one is always
    /// the same, emptied again, unless it must be `fresh`: only a document that was read can be
    /// written with the same protection, and checking a password is slow on purpose.
    pub(super) fn new_document(&self, fresh: bool) -> Result<QPdf, PdfError> {
        let Some(input) = self.input.as_ref().filter(|_| self.pdf.is_encrypted()) else {
            return Ok(QPdf::empty());
        };
        let empty = match self.empty.get() {
            Some(empty) => empty,
            None => {
                let empty = Empty::read(input)?;
                self.empty.get_or_init(|| empty)
            }
        };
        if fresh {
            return open_bytes(input, &empty.bytes);
        }
        clear(&empty.pdf)?;
        Ok(empty.pdf.clone())
    }

    pub fn pdf(&self) -> &QPdf {
        &self.pdf
    }

    pub fn page_count(&self) -> u32 {
        self.pages.list.len() as u32
    }
}

/// Fails for a form whose pages are made only by Adobe Reader, from its XFA part. For the tools that
/// change the pages of a document as they are.
pub fn check_real_pages(pdf: &QPdf) -> Result<(), PdfError> {
    let Some(root) = pdf.get_root().filter(|root| root.has("/AcroForm")) else {
        return Ok(());
    };
    let pages = Pages::new(document::pages(pdf)?);
    let form = Form::read(&root, &pages);
    check_placeholder(&root, &pages, form.as_ref())
}

/// The same as a question, for who only looks at a document. Without an XFA part the form is not read.
pub fn needs_adobe(pdf: &QPdf) -> bool {
    let root = pdf.get_root();
    let form = root.and_then(|root| root.get("/AcroForm"));
    let form = form.filter(|form| form.get_type() == QPdfObjectType::Dictionary);
    let has_xfa = form.is_some_and(|form| QPdfDictionary::from(form).has("/XFA"));
    has_xfa && check_real_pages(pdf).is_err_and(|error| error.code == ErrorCode::UnsupportedForm)
}

fn check_placeholder(
    root: &QPdfDictionary,
    pages: &Pages,
    form: Option<&Form>,
) -> Result<(), PdfError> {
    if form.is_some_and(Form::has_xfa) && is_placeholder(root, pages, form) {
        return Err(PdfError::new(
            ErrorCode::UnsupportedForm,
            "dynamic XFA form",
        ));
    }
    Ok(())
}

/// Whether the only page is the one that says to open the file with Adobe Reader.
fn is_placeholder(root: &QPdfDictionary, pages: &Pages, form: Option<&Form>) -> bool {
    let rendering = root
        .get("/NeedsRendering")
        .is_some_and(|value| value.get_type() == QPdfObjectType::Boolean && value.as_bool());
    rendering || (pages.list.len() == 1 && !form.is_some_and(Form::has_widgets))
}

/// A protected document without its content.
struct Empty {
    bytes: Vec<u8>,
    pdf: QPdf,
}

impl Empty {
    fn read(input: &InputFile) -> Result<Empty, PdfError> {
        let pdf = open::pdf(input)?;
        clear(&pdf)?;
        // What nothing refers to any more is not written: what is read again is really empty.
        let bytes = pdf
            .writer()
            .preserve_encryption(true)
            .write_to_memory()
            .map_err(|error| open::qpdf_error(&error))?;
        let pdf = open_bytes(input, &bytes)?;
        Ok(Empty { bytes, pdf })
    }
}

fn open_bytes(input: &InputFile, bytes: &[u8]) -> Result<QPdf, PdfError> {
    let wrong = |error: &QPdfError| error.error_code() == QPdfErrorCode::InvalidPassword;
    open::with_password(input, wrong, |password| match password {
        Some(password) => QPdf::read_from_memory_encrypted(bytes, password),
        None => QPdf::read_from_memory(bytes),
    })
    .map_err(|error| open::qpdf_error(&error))
}

/// Removes the pages and everything that belongs to the whole document.
fn clear(pdf: &QPdf) -> Result<(), PdfError> {
    for page in document::pages(pdf)?.iter().rev() {
        pdf.remove_page(page)
            .map_err(|error| open::qpdf_error(&error))?;
    }
    let root = pdf
        .get_root()
        .ok_or_else(|| PdfError::new(ErrorCode::DamagedPdf, "no catalog"))?;
    keep_only(&root, &["/Type", "/Pages"]);
    if let Some(pages) = root.get("/Pages").and_then(dict) {
        keep_only(&pages, &["/Type", "/Kids", "/Count"]);
    }
    if let Some(trailer) = pdf.get_trailer() {
        trailer.remove("/Info");
    }
    Ok(())
}

fn keep_only(dictionary: &QPdfDictionary, keys: &[&str]) {
    for key in dictionary.keys() {
        if !keys.contains(&key.as_str()) {
            dictionary.remove(&key);
        }
    }
}

pub struct Pages {
    pub list: Vec<QPdfDictionary>,
    by_id: HashMap<Id, u32>,
}

impl Pages {
    fn new(list: Vec<QPdfDictionary>) -> Pages {
        let by_id = (0..)
            .zip(&list)
            .filter_map(|(index, page)| Some((id(page)?, index)))
            .collect();
        Pages { list, by_id }
    }

    pub fn index(&self, id: Id) -> Option<u32> {
        self.by_id.get(&id).copied()
    }

    /// The annotations of a page, always in the same order and each one once.
    pub fn annotations(&self, page: u32) -> Vec<QPdfDictionary> {
        let Some(all) = self.list[page as usize].get("/Annots").and_then(array) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        all.iter()
            .filter_map(dict)
            .filter(|annotation| {
                !annotation.is_indirect() || id(annotation).is_some_and(|id| seen.insert(id))
            })
            .collect()
    }
}
