//! The original of a page that a person changes, and the same page with the changes, for the editor.
//!
//! The changes are made on a document with that page only, by the code that saves them, and the
//! original stays as it is for the next ones. It is built in memory: nothing is written on the disk.

use std::collections::BTreeMap;

use pdfapp_core::{ErrorCode, InputFile, PageChanges, PageRef, PdfError, Stamp, pages};
use pdfapp_page::{Change, EditList, Fonts, Letters, PageKey, PieceId, Warning};
use qpdf::QPdf;

use crate::assemble::{Source, assemble};
use crate::changes::{self, letters};
use crate::content::pieces::{Original, Pieces};
use crate::content::{ContentReader, PageContent};
use crate::open::{self, qpdf_error};
use crate::render::to_memory;
use crate::{document, edits, images};

/// The document whose pages were asked for last.
#[derive(Default)]
pub(crate) struct Originals {
    open: Option<Open>,
}

pub(crate) struct Open {
    input: InputFile,
    /// To notice that the file has changed.
    stamp: Option<Stamp>,
    kind: Kind,
    /// The page read last. One only: a crowded one takes hundreds of megabytes.
    page: Option<(u32, PageContent, Pieces)>,
}

enum Kind {
    /// Its pages can be taken one at a time.
    Divisible(Vec<Source>),
    /// Such as a form of Adobe, which stands for itself only when it is whole.
    Whole(QPdf),
}

/// A document in memory, without protection.
pub(crate) struct Made {
    pub bytes: Vec<u8>,
    /// Where the page is in it, from 0.
    pub page: u32,
    /// The points in one unit of the page.
    pub unit: f64,
}

impl Originals {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn open(&mut self, input: &InputFile) -> Result<&mut Open, PdfError> {
        let stamp = Stamp::of(&input.path);
        let same = |open: &Open| stamp.is_some() && open.stamp == stamp && open.input == *input;
        if !self.open.as_ref().is_some_and(same) {
            // Closed first, so that there are never two in memory.
            self.open = None;
            let kind = match Source::new(open::pdf(input)?, None) {
                Ok(source) => Kind::Divisible(vec![source]),
                Err(_) => Kind::Whole(open::pdf(input)?),
            };
            self.open = Some(Open {
                input: input.clone(),
                stamp,
                kind,
                page: None,
            });
        }
        Ok(self.open.as_mut().expect("just opened"))
    }

    pub fn pieces(
        &mut self,
        input: &InputFile,
        page: u32,
    ) -> Result<pdfapp_page::Pieces, PdfError> {
        if images::is_image(input) {
            return Ok(pdfapp_page::Pieces {
                pieces: Vec::new(),
                is_complete: true,
            });
        }
        Ok(self.open(input)?.page(page)?.1.seen.clone())
    }

    pub fn letters(&mut self, input: &InputFile, piece: PieceId) -> Result<Letters, PdfError> {
        let (content, pieces) = self.open(input)?.page(piece.page.0)?;
        match pieces.originals.get(piece.index as usize) {
            Some(Original::Line(line)) => Ok(letters::of(content, line, true)?.letters),
            _ => Err(changes::not_there(0)),
        }
    }

    pub fn foresee(
        &mut self,
        input: &InputFile,
        page: u32,
        list: &[Change],
    ) -> Result<Vec<Warning>, PdfError> {
        let open = self.open(input)?;
        open.check(page)?;
        changes::foresee(open.pdf(), page, list)
    }

    /// The page with the changes.
    pub fn changed(
        &mut self,
        input: &InputFile,
        page: u32,
        changes: &PageChanges,
    ) -> Result<Made, PdfError> {
        if changes
            .list
            .iter()
            .any(|change| change.piece.page.0 != page)
        {
            return Err(PdfError::internal("changes of another page"));
        }
        let fonts = Fonts::new();
        let mut files = BTreeMap::new();
        for image in changes.list.iter().filter_map(Change::image) {
            let index = image.0 as usize;
            let file = changes.images.get(index);
            let file = file.ok_or_else(|| PdfError::internal("a new image without its file"))?;
            files.insert(image, images::read(open::file(file)?)?);
        }
        self.open(input)?.make(page, |pdf, page| {
            let mut list = changes.list.clone();
            for change in &mut list {
                change.piece.page = PageKey(page);
            }
            let list = EditList::new(Vec::new()).with_changes(list);
            list.validate().map_err(|error| {
                PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits")
            })?;
            edits::write(pdf, &list, &fonts, &files, &mut |_, _| {}).map(drop)
        })
    }

    /// One piece alone: the page is as large as what it paints.
    pub fn alone(&mut self, input: &InputFile, piece: PieceId) -> Result<Made, PdfError> {
        let make = |pdf: &QPdf, page| changes::alone(pdf, page, piece.index);
        self.open(input)?.make(piece.page.0, make)
    }
}

impl Open {
    fn pdf(&self) -> &QPdf {
        match &self.kind {
            Kind::Divisible(sources) => sources[0].pdf(),
            Kind::Whole(pdf) => pdf,
        }
    }

    fn check(&self, page: u32) -> Result<(), PdfError> {
        let count = document::pages(self.pdf())?.len() as u32;
        if page < count {
            Ok(())
        } else {
            Err(pages::out_of_range(page + 1, count))
        }
    }

    fn page(&mut self, index: u32) -> Result<(&PageContent, &Pieces), PdfError> {
        if self.page.as_ref().is_none_or(|(page, ..)| *page != index) {
            self.check(index)?;
            self.page = None;
            let content = ContentReader::new(self.pdf())?.page(index)?;
            let pieces = Pieces::of(&content);
            self.page = Some((index, content, pieces));
        }
        let (_, content, pieces) = self.page.as_ref().expect("just read");
        Ok((content, pieces))
    }

    /// `change` works on a page of a document that is written after, and not kept.
    fn make(
        &mut self,
        page: u32,
        change: impl Fn(&QPdf, u32) -> Result<(), PdfError>,
    ) -> Result<Made, PdfError> {
        self.check(page)?;
        let made = |pdf: &QPdf, page: u32| {
            change(pdf, page)?;
            let pages = document::pages(pdf)?;
            Ok(Made {
                bytes: to_memory(pdf).map_err(|error| qpdf_error(&error))?,
                page,
                unit: document::user_unit(&pages[page as usize]),
            })
        };
        if let Kind::Divisible(sources) = &mut self.kind {
            let only = PageRef {
                source: 0,
                page,
                rotate: 0,
            };
            if let Ok(one) = assemble(sources, &[only]) {
                return made(&one.pdf, 0);
            }
        }
        made(&open::pdf(&self.input)?, page)
    }
}
