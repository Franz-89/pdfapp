//! A document that gives pages, with everything about it that is read only once.

use std::collections::{HashMap, HashSet};

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use qpdf::{QPdf, QPdfDictionary, QPdfObjectLike};

use super::destinations::Destinations;
use super::form::Form;
use super::labels::Labels;
use super::object::{Id, id};
use super::outline::Bookmark;
use super::{outline, resources};
use crate::document::{self, array, dict};
use crate::run::RunCx;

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
    /// Resources used by more than one page.
    pub(super) shared: HashSet<Id>,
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
        Ok(Source {
            bookmarks: outline::read(&root, &pages, &destinations),
            form: Form::read(&root, &pages),
            labels: Labels::read(&root),
            shared: resources::shared(&pages.list),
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

    pub fn pdf(&self) -> &QPdf {
        &self.pdf
    }

    pub fn page_count(&self) -> u32 {
        self.pages.list.len() as u32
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
