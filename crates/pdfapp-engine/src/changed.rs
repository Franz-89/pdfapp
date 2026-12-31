//! The original of a page that a person changes, and the same page with the changes, for the editor.
//!
//! Each page is taken alone out of its document, once, and kept in memory: the file is closed at once.
//! qpdf reads a file as it needs it, and on Windows nobody else could write or replace it meanwhile, for as
//! long as a person has a line changed. The changes are made on a copy of that page, by the code that saves
//! them. Nothing is written on the disk.

use std::collections::BTreeMap;
use std::rc::Rc;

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

/// Pages kept to be taken again without their file, and the bytes of all of them. The one used last stays
/// whatever its size: a scan can be large.
const MOST_PAGES: usize = 16;
const MOST_BYTES: usize = 64 << 20;

/// The pages asked for last, of one document.
#[derive(Default)]
pub(crate) struct Originals {
    open: Option<Open>,
}

struct Open {
    input: InputFile,
    /// To notice that the file has changed.
    stamp: Option<Stamp>,
    /// The one used last is at the end.
    pages: Vec<Page>,
    /// What was read of the last one. One only: a crowded page takes hundreds of megabytes.
    read: Option<(u32, PageContent, Pieces)>,
}

struct Page {
    /// In its document, from 0.
    index: u32,
    /// A document with only this page, without protection. `None` for one that cannot be divided, such as
    /// a form of Adobe: its file is opened each time.
    alone: Option<Rc<[u8]>>,
}

/// A document in memory, without protection.
pub(crate) struct Made {
    pub bytes: Vec<u8>,
    /// Where the page is in it, from 0.
    pub page: u32,
    /// The points in one unit of the page.
    pub unit: f64,
    /// How long the content that changed is, unpacked.
    pub read: usize,
}

impl Originals {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// Takes a page out of its document, unless it is kept from before and the file is the same.
    pub fn open(&mut self, input: &InputFile, page: u32) -> Result<(), PdfError> {
        self.page(input, page).map(drop)
    }

    fn page(&mut self, input: &InputFile, page: u32) -> Result<&mut Open, PdfError> {
        let stamp = Stamp::of(&input.path);
        let same = |open: &Open| stamp.is_some() && open.stamp == stamp && open.input == *input;
        if !self.open.as_ref().is_some_and(same) {
            self.open = Some(Open {
                input: input.clone(),
                stamp,
                pages: Vec::new(),
                read: None,
            });
        }
        let open = self.open.as_mut().expect("just made");
        let known = open.pages.iter().position(|one| one.index == page);
        let page = match known {
            Some(at) => open.pages.remove(at),
            None => Page {
                index: page,
                alone: alone(input, page)?,
            },
        };
        open.pages.push(page);
        open.trim();
        Ok(open)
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
        let found = self
            .page(input, page)?
            .read(|_, pieces| Ok(pieces.seen.clone()));
        let mut found = found?;
        for piece in &mut found.pieces {
            piece.id.page = PageKey(page);
        }
        Ok(found)
    }

    pub fn letters(&mut self, input: &InputFile, piece: PieceId) -> Result<Letters, PdfError> {
        let open = self.page(input, piece.page.0)?;
        open.read(
            |content, pieces| match pieces.originals.get(piece.index as usize) {
                Some(Original::Line(line)) => Ok(letters::of(content, line, true)?.letters),
                _ => Err(changes::not_there(0)),
            },
        )
    }

    /// In the whole document, where the same form or image can be on other pages. It is opened for this
    /// only: it is asked when a person has stopped.
    pub fn foresee(
        &mut self,
        input: &InputFile,
        page: u32,
        list: &[Change],
    ) -> Result<Vec<Warning>, PdfError> {
        let pdf = open::pdf(input)?;
        check(&pdf, page)?;
        changes::foresee(&pdf, page, list)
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
        self.page(input, page)?.make(|pdf, page| {
            let mut list = changes.list.clone();
            for change in &mut list {
                change.piece.page = PageKey(page);
            }
            let list = EditList::new(Vec::new()).with_changes(list);
            list.validate().map_err(|error| {
                PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits")
            })?;
            edits::write(pdf, &list, &fonts, &files, &mut |_, _| {}).map(|written| written.read)
        })
    }

    /// One piece alone: the page is as large as what it paints.
    pub fn alone(&mut self, input: &InputFile, piece: PieceId) -> Result<Made, PdfError> {
        let make = |pdf: &QPdf, page| changes::alone(pdf, page, piece.index).map(|()| 0);
        self.page(input, piece.page.0)?.make(make)
    }
}

impl Open {
    fn last(&self) -> &Page {
        self.pages.last().expect("a page was just asked for")
    }

    /// Gives up the pages used longest ago.
    fn trim(&mut self) {
        let size = |page: &Page| page.alone.as_ref().map_or(0, |bytes| bytes.len());
        while self.pages.len() > 1
            && (self.pages.len() > MOST_PAGES
                || self.pages.iter().map(size).sum::<usize>() > MOST_BYTES)
        {
            self.pages.remove(0);
        }
    }

    /// The document that has the last page, and where the page is in it.
    fn document(&self) -> Result<(QPdf, u32), PdfError> {
        let page = self.last();
        match &page.alone {
            Some(bytes) => {
                let pdf = QPdf::read_from_memory(bytes).map_err(|error| qpdf_error(&error))?;
                Ok((pdf, 0))
            }
            None => Ok((open::pdf(&self.input)?, page.index)),
        }
    }

    /// What is on the last page.
    fn read<T>(
        &mut self,
        look: impl FnOnce(&PageContent, &Pieces) -> Result<T, PdfError>,
    ) -> Result<T, PdfError> {
        let index = self.last().index;
        if let Some((page, content, pieces)) = &self.read
            && *page == index
        {
            return look(content, pieces);
        }
        self.read = None;
        let (pdf, page) = self.document()?;
        let content = ContentReader::new(&pdf)?.page(page)?;
        let pieces = Pieces::of(&content);
        let found = look(&content, &pieces);
        // The objects of a page keep their document open.
        if self.last().alone.is_some() {
            self.read = Some((index, content, pieces));
        }
        found
    }

    /// `change` works on the last page, in a document that is written after, and not kept.
    fn make(
        &mut self,
        change: impl FnOnce(&QPdf, u32) -> Result<usize, PdfError>,
    ) -> Result<Made, PdfError> {
        let (pdf, page) = self.document()?;
        let read = change(&pdf, page)?;
        let pages = document::pages(&pdf)?;
        Ok(Made {
            bytes: to_memory(&pdf).map_err(|error| qpdf_error(&error))?,
            page,
            unit: document::user_unit(&pages[page as usize]),
            read,
        })
    }
}

fn check(pdf: &QPdf, page: u32) -> Result<(), PdfError> {
    let count = document::pages(pdf)?.len() as u32;
    if page < count {
        Ok(())
    } else {
        Err(pages::out_of_range(page + 1, count))
    }
}

/// A document with one page of another one, or `None` when it cannot be divided. The file is closed when
/// this is done.
fn alone(input: &InputFile, page: u32) -> Result<Option<Rc<[u8]>>, PdfError> {
    let pdf = open::pdf(input)?;
    check(&pdf, page)?;
    let Ok(source) = Source::new(pdf, None) else {
        return Ok(None);
    };
    let only = PageRef {
        source: 0,
        page,
        rotate: 0,
    };
    let mut sources = [source];
    let Ok(one) = assemble(&mut sources, &[only]) else {
        return Ok(None);
    };
    let bytes = to_memory(&one.pdf).map_err(|error| qpdf_error(&error))?;
    Ok(Some(bytes.into()))
}
