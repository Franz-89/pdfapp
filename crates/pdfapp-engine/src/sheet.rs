//! Rectangles of pages in layers, and the documents and pages kept for them.
//!
//! It talks to PDFium directly: its handles are needed to draw the annotations and form fields
//! without the content, which the safe library cannot do. A few documents and the pages drawn
//! last stay loaded, and their pixels in [`Cells`], so that the next rectangle reads nothing
//! again.
//!
//! PDFium rounds by where it draws: the same line or letter, drawn from another corner, differs
//! by some shades. So a page at a size is a grid of cells, each always drawn the same way, and
//! every rectangle is cut out of them.

use std::any::Any;
use std::collections::HashMap;
use std::ffi::{c_int, c_uchar, c_ulong, c_void};
use std::io::{Read, Seek, SeekFrom};
use std::ops::RangeInclusive;
use std::ptr;
use std::rc::Rc;
use std::sync::Mutex;

use pdfapp_core::{
    Area, Bitmap, ErrorCode, InputFile, Layer, PageChanges, PageLayers, PageText, PdfError, Stamp,
    pages,
};
use pdfium_render::prelude::*;

use crate::cells::{CELL, Cell, CellKey, Cells};
use crate::changed::Made;
use crate::pdf_file::PdfFile;
use crate::render::{Listed, Reading, library, to_memory};
use crate::{images, open, text};

// Values of PDFium's headers.
const ANNOT: c_int = 0x01;
const RGBA_ORDER: c_int = 0x10;
const BGRA: c_int = 4;
const IMAGE: c_int = 3;
const FORM: c_int = 5;
const WHITE: u32 = 0xffff_ffff;
const BLACK: u32 = 0xff00_0000;
const GRAY: u32 = 0xff80_8080;
/// A colour with three different shades, which shows a mode that mixes the channels. PDFium
/// fills the pictures, which are RGBA, as if they were BGRA: this is (40, 150, 220).
const MIXED: u32 = 0xffdc_9628;
const FORMAT_ERROR: c_ulong = 3;
const PASSWORD_ERROR: c_ulong = 4;
const SECURITY_ERROR: c_ulong = 5;

/// Beyond this a coordinate loses precision, and no screen asks for it.
const MAX_PAGE_SIDE: f64 = (1 << 24) as f64;

/// Drawn around a block of cells, above and on the left, and thrown away. PDFium cuts toward
/// zero where a letter goes, so one that starts before the picture would move by a pixel and
/// break at the edge. Larger letters are drawn as paths, which do not move.
const MARGIN: u32 = 64;

/// PDFium decodes a picture again for every drawing: a page with this many pixels of pictures
/// is drawn in blocks of [`HEAVY_BLOCK`] cells a side instead of one cell at a time.
const HEAVY_PICTURES: u64 = 4_000_000;
const HEAVY_BLOCK: u32 = 4;

/// What the loaded pages may weigh, by estimate: the pictures that PDFium holds decoded are
/// most of it. The one in use stays whatever it weighs.
const KEPT_PAGES: u64 = 96 << 20;

/// Each open document holds its file.
const MAX_DOCUMENTS: usize = 8;

/// Pages with changes. One is made for each thing that a person does, and those before serve who goes
/// back.
const MAX_CHANGED: usize = 4;
const CHANGED_BYTES: usize = 64 << 20;
/// What PDFium holds for each byte of a content that is only points, the most seen.
const READ_WEIGHT: usize = 16;

/// Longest side of the drawing that tells what the layers of a page hold.
const TRIAL: f64 = 1000.0;

/// An alpha or a tint this faint comes from rounding.
const FAINT: u32 = 2;

/// How far apart two shades may be and still be the same: each drawing rounds.
const ROUNDING: i32 = 6;

/// How many pixels of the trial may differ from the page itself: edges of what is half covered.
const STRAY_PIXELS: usize = 8;

/// The documents and pages kept for areas, and their pixels.
#[derive(Default)]
pub(crate) struct Views {
    /// The one used last is at the end.
    documents: Vec<Sheets>,
    cells: Cells,
    /// Numbers for documents and for the last use of a page.
    ticks: u64,
    drawings: u64,
}

/// A page as a person has changed it.
struct Changed {
    /// Where it was in the original document, from 0.
    page: u32,
    changes: PageChanges,
    /// To notice that the files of the new images have changed.
    images: Vec<Option<Stamp>>,
    /// Where it is now.
    in_document: u32,
    bytes: Rc<[u8]>,
    /// In bytes, by estimate.
    weight: usize,
}

impl Changed {
    fn is_same(&self, other: &Changed) -> bool {
        self.page == other.page
            && self.changes == other.changes
            && self.images == other.images
            && self.images.iter().all(Option::is_some)
    }
}

/// A document open for areas.
struct Sheets {
    /// `None` for a document as it is in its file.
    changed: Option<Changed>,
    serial: u64,
    input: InputFile,
    /// To notice that the file has changed.
    stamp: Option<Stamp>,
    library: &'static Pdfium,
    document: FPDF_DOCUMENT,
    form: FPDF_FORMHANDLE,
    loaded: Vec<Sheet>,
    /// What is known of the pages seen, which outlives their loading.
    facts: HashMap<u32, Facts>,
    /// The points in one unit of each page, which PDFium does not tell.
    units: Vec<f64>,
    /// PDFium keeps pointers to these until the document is closed.
    _form_info: Box<FPDF_FORMFILLINFO>,
    _source: Source,
}

/// What PDFium reads the document from: it only has to stay where it is.
type Source = Box<dyn Any>;

#[derive(Clone, Copy)]
struct Facts {
    /// As displayed, in points.
    width: f64,
    height: f64,
    /// Cells a side of what is drawn at once.
    block: u32,
    /// Found when first asked.
    layers: Option<PageLayers>,
}

/// A loaded page.
struct Sheet {
    index: u32,
    content: FPDF_PAGE,
    /// The same page without its content: only the annotations and fields are left.
    above: Option<FPDF_PAGE>,
    /// In bytes, by estimate.
    weight: u64,
    used: u64,
}

/// A rectangle of pixels within a page.
#[derive(Clone, Copy)]
struct Rect {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

/// How to draw: which page, on what.
struct Pass {
    page: FPDF_PAGE,
    /// The size in pixels of the whole page.
    size: (c_int, c_int),
    background: u32,
    flags: c_int,
    form: bool,
}

impl Views {
    /// A rectangle of a page, or `None` when `dropped` says so between two drawings.
    pub(crate) fn render(
        &mut self,
        input: &InputFile,
        area: Area,
        dropped: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Bitmap>, PdfError> {
        area.check()?;
        let at = self.document(input)?;
        self.render_of(at, area, dropped)
    }

    /// Like [`Views::render`], of one of the open documents, by its place.
    pub(crate) fn render_of(
        &mut self,
        at: usize,
        area: Area,
        dropped: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Bitmap>, PdfError> {
        let facts = self.facts(at, area.page)?;
        let (width, height) = (facts.width * area.scale, facts.height * area.scale);
        if !(width <= MAX_PAGE_SIDE && height <= MAX_PAGE_SIDE) {
            return Err(refused(format!("a scale of {}", area.scale)));
        }
        let size = (
            width.round().max(1.0) as c_int,
            height.round().max(1.0) as c_int,
        );
        let mut rgba = vec![0; area.width as usize * area.height as usize * 4];
        let (right, bottom) = (
            (size.0 as u32).min(area.x.saturating_add(area.width)),
            (size.1 as u32).min(area.y.saturating_add(area.height)),
        );
        if area.x < right && area.y < bottom {
            let columns = area.x / CELL..=(right - 1) / CELL;
            let rows = area.y / CELL..=(bottom - 1) / CELL;
            let document = self.documents[at].serial;
            for row in rows.clone() {
                for column in columns.clone() {
                    let key = CellKey {
                        document,
                        page: area.page,
                        layer: area.layer,
                        size,
                        column,
                        row,
                    };
                    if !self.cells.has(&key) {
                        if dropped() {
                            return Ok(None);
                        }
                        self.draw_block(at, facts.block, key, (&columns, &rows))?;
                    }
                    let cell = self.cells.get(&key).expect("kept or just drawn");
                    copy(cell, key, area, (right, bottom), &mut rgba);
                }
            }
            self.cells.trim();
        }
        Ok(Some(Bitmap {
            width: area.width,
            height: area.height,
            rgba,
        }))
    }

    /// Draws the block that holds a cell, and keeps its cells: those in `wanted` as in use, the
    /// others as spares.
    fn draw_block(
        &mut self,
        at: usize,
        block: u32,
        key: CellKey,
        wanted: (&RangeInclusive<u32>, &RangeInclusive<u32>),
    ) -> Result<(), PdfError> {
        self.drawings += 1;
        let side = block * CELL;
        let (left, top) = (key.column / block * side, key.row / block * side);
        let drawn = Rect {
            left: left.saturating_sub(MARGIN),
            top: top.saturating_sub(MARGIN),
            width: side.min(key.size.0 as u32 - left) + left.min(MARGIN),
            height: side.min(key.size.1 as u32 - top) + top.min(MARGIN),
        };
        self.ticks += 1;
        let used = self.ticks;
        let layers = self.documents[at].block(key, drawn, used)?;
        for (layer, pixels) in layers {
            let stride = drawn.width as usize * 4;
            for row in top / CELL..=(drawn.top + drawn.height - 1) / CELL {
                for column in left / CELL..=(drawn.left + drawn.width - 1) / CELL {
                    let (x, y) = (column * CELL, row * CELL);
                    let width = CELL.min(key.size.0 as u32 - x) as usize * 4;
                    let height = CELL.min(key.size.1 as u32 - y);
                    let start = (x - drawn.left) as usize * 4;
                    let cell = Cell::cut((y..y + height).map(|y| {
                        let from = (y - drawn.top) as usize * stride + start;
                        &pixels[from..from + width]
                    }));
                    let spare = !(wanted.0.contains(&column) && wanted.1.contains(&row));
                    let key = CellKey {
                        layer,
                        column,
                        row,
                        ..key
                    };
                    self.cells.insert(key, cell, spare);
                }
            }
        }
        self.trim_pages();
        Ok(())
    }

    /// Where the lines of text of a page are.
    pub(crate) fn text_lines(
        &mut self,
        input: &InputFile,
        page: u32,
    ) -> Result<PageText, PdfError> {
        let at = self.document(input)?;
        let facts = self.facts(at, page)?;
        self.ticks += 1;
        let document = &mut self.documents[at];
        let library = document.library;
        let content = document.sheet(page, self.ticks)?.content;
        let text = text::lines(library.bindings(), content, facts.width, facts.height);
        self.trim_pages();
        text
    }

    /// What the layers of a page hold, and whether they can show it exactly.
    pub(crate) fn layers(&mut self, input: &InputFile, page: u32) -> Result<PageLayers, PdfError> {
        let at = self.document(input)?;
        let facts = self.facts(at, page)?;
        if let Some(layers) = facts.layers {
            return Ok(layers);
        }
        self.ticks += 1;
        let document = &mut self.documents[at];
        let layers = document.try_layers(page, self.ticks)?;
        if let Some(facts) = document.facts.get_mut(&page) {
            facts.layers = Some(layers);
        }
        self.trim_pages();
        Ok(layers)
    }

    /// The place of the document of this file, opened unless it is open already and unchanged.
    pub(crate) fn document(&mut self, input: &InputFile) -> Result<usize, PdfError> {
        let stamp = Stamp::of(&input.path);
        let mut documents = self.documents.iter();
        let open =
            documents.position(|open| open.changed.is_none() && open.input.path == input.path);
        if let Some(at) = open {
            let open = self.documents.remove(at);
            if stamp.is_some() && open.stamp == stamp && open.input == *input {
                self.documents.push(open);
                return Ok(self.documents.len() - 1);
            }
            self.cells.forget(open.serial);
        }
        if self.documents.len() >= MAX_DOCUMENTS {
            let oldest = self.documents.remove(0);
            self.cells.forget(oldest.serial);
        }
        self.ticks += 1;
        let document = Sheets::load(input, stamp, self.ticks)?;
        self.documents.push(document);
        Ok(self.documents.len() - 1)
    }

    /// The place of the document with a page changed. It is made only when it is not kept from before,
    /// and the page may have another number in it.
    pub(crate) fn changed(
        &mut self,
        input: &InputFile,
        page: u32,
        changes: &PageChanges,
        make: impl FnOnce() -> Result<Made, PdfError>,
    ) -> Result<(usize, u32), PdfError> {
        let stamps = changes.images.iter().map(|image| Stamp::of(&image.path));
        let key = Changed {
            page,
            changes: changes.clone(),
            images: stamps.collect(),
            in_document: 0,
            bytes: Rc::default(),
            weight: 0,
        };
        let stamp = Stamp::of(&input.path);
        let open = self.documents.iter().position(|open| {
            let is_it = |changed: &Changed| changed.is_same(&key);
            let is_unchanged = stamp.is_some() && open.stamp == stamp && open.input == *input;
            is_unchanged && open.changed.as_ref().is_some_and(is_it)
        });
        let document = match open {
            Some(at) => self.documents.remove(at),
            None => {
                let made = make()?;
                self.ticks += 1;
                let changed = Changed {
                    in_document: made.page,
                    weight: made.bytes.len() + made.read * READ_WEIGHT,
                    bytes: made.bytes.into(),
                    ..key
                };
                Sheets::of_changed(input, stamp, self.ticks, changed, made.unit)?
            }
        };
        let page = document.changed.as_ref().map_or(page, |it| it.in_document);
        self.documents.push(document);
        self.trim_changed();
        Ok((self.documents.len() - 1, page))
    }

    /// The document of [`Views::changed`], as a file.
    pub(crate) fn bytes_of(&self, at: usize) -> Rc<[u8]> {
        let changed = self.documents[at].changed.as_ref();
        changed.map_or_else(Rc::default, |changed| changed.bytes.clone())
    }

    /// Lets go of the changed pages used longest ago. The last one stays whatever its size.
    fn trim_changed(&mut self) {
        let (mut count, mut size) = (0, 0);
        let mut forgotten = Vec::new();
        // From the one used last.
        for open in self.documents.iter().rev() {
            let Some(changed) = &open.changed else {
                continue;
            };
            count += 1;
            size += changed.weight;
            if count > MAX_CHANGED || (count > 1 && size > CHANGED_BYTES) {
                forgotten.push(open.serial);
            }
        }
        for serial in forgotten {
            self.cells.forget(serial);
            self.documents.retain(|open| open.serial != serial);
        }
    }

    /// The size of a page and how it is drawn, loading it when not known yet.
    fn facts(&mut self, at: usize, page: u32) -> Result<Facts, PdfError> {
        if let Some(facts) = self.documents[at].facts.get(&page) {
            return Ok(*facts);
        }
        self.ticks += 1;
        self.documents[at].sheet(page, self.ticks)?;
        self.trim_pages();
        Ok(self.documents[at].facts[&page])
    }

    /// Unloads the pages used longest ago, until the rest weigh little enough.
    fn trim_pages(&mut self) {
        loop {
            let loaded = || self.documents.iter().flat_map(|document| &document.loaded);
            if loaded().map(|sheet| sheet.weight).sum::<u64>() <= KEPT_PAGES || loaded().count() < 2
            {
                return;
            }
            let oldest = loaded().map(|sheet| sheet.used).min();
            for document in &mut self.documents {
                if let Some(at) = document
                    .loaded
                    .iter()
                    .position(|sheet| Some(sheet.used) == oldest)
                {
                    let sheet = document.loaded.remove(at);
                    // SAFETY: it is out of the list, so nothing uses its pages.
                    unsafe { document.close_sheet(&sheet) };
                    break;
                }
            }
        }
    }

    /// How many blocks have been drawn.
    pub(crate) fn drawings(&self) -> u64 {
        self.drawings
    }

    /// The bytes of the pixels kept.
    pub(crate) fn cached_bytes(&self) -> usize {
        self.cells.bytes()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    /// Lets go of every document and pixel, to free the memory and the files.
    pub(crate) fn clear(&mut self) {
        self.documents.clear();
        self.cells = Cells::default();
    }
}

/// Copies the part of a cell that is in the area, which ends at `end` on the page.
fn copy(cell: &Cell, key: CellKey, area: Area, end: (u32, u32), rgba: &mut [u8]) {
    let (cell_left, cell_top) = (key.column * CELL, key.row * CELL);
    let cell_width = CELL.min(key.size.0 as u32 - cell_left) as usize;
    let left = area.x.max(cell_left);
    let wide = (end.0.min(cell_left + CELL) - left) as usize * 4;
    for y in area.y.max(cell_top)..end.1.min(cell_top + CELL) {
        let from = ((y - cell_top) as usize * cell_width + (left - cell_left) as usize) * 4;
        let to = ((y - area.y) as usize * area.width as usize + (left - area.x) as usize) * 4;
        cell.copy(from, &mut rgba[to..to + wide]);
    }
}

impl Sheets {
    fn load(input: &InputFile, stamp: Option<Stamp>, serial: u64) -> Result<Self, PdfError> {
        let listed = Listed::read(input);
        let opened = open_document(library()?, input, listed.reading)?;
        Self::of(input, stamp, serial, opened, listed.units)
    }

    fn of_changed(
        input: &InputFile,
        stamp: Option<Stamp>,
        serial: u64,
        changed: Changed,
        unit: f64,
    ) -> Result<Self, PdfError> {
        let bytes = changed.bytes.clone();
        // SAFETY: the bytes go with the document and do not move.
        let document = unsafe { library()?.bindings().FPDF_LoadMemDocument64(&bytes, None) };
        if document.is_null() {
            return Err(refused("PDFium does not load the changed page"));
        }
        let mut units = vec![1.0; changed.in_document as usize];
        units.push(unit);
        let opened = (document, Box::new(bytes) as Source);
        let mut open = Self::of(input, stamp, serial, opened, units)?;
        open.changed = Some(changed);
        Ok(open)
    }

    fn of(
        input: &InputFile,
        stamp: Option<Stamp>,
        serial: u64,
        (document, source): (FPDF_DOCUMENT, Source),
        units: Vec<f64>,
    ) -> Result<Self, PdfError> {
        let library = library()?;
        // SAFETY: all fields are numbers, pointers and optional functions, for which zero is
        // "none". Nothing is interactive here.
        let mut form_info: Box<FPDF_FORMFILLINFO> = Box::new(unsafe { std::mem::zeroed() });
        form_info.version = 2;
        // Only for a document with a form, as for whole pages: without one, fields that are on
        // a page are not drawn.
        // SAFETY: the document is open, and the structure lives as long as the environment.
        let form = unsafe {
            let bindings = library.bindings();
            if bindings.FPDF_GetFormType(document) == 0 {
                ptr::null_mut()
            } else {
                bindings.FPDFDOC_InitFormFillEnvironment(document, &mut *form_info)
            }
        };
        Ok(Self {
            serial,
            input: input.clone(),
            stamp,
            library,
            document,
            form,
            loaded: Vec::new(),
            facts: HashMap::new(),
            units,
            changed: None,
            _form_info: form_info,
            _source: source,
        })
    }

    /// The pixels of a block: of one layer, or of both layers of annotations, which the same
    /// drawings give.
    fn block(
        &mut self,
        key: CellKey,
        rect: Rect,
        used: u64,
    ) -> Result<Vec<(Layer, Vec<u8>)>, PdfError> {
        let at = self.sheet(key.page, used)?;
        if key.layer == Layer::Page {
            let pass = Pass {
                page: at.content,
                size: key.size,
                background: WHITE,
                flags: 0,
                form: false,
            };
            return Ok(vec![(Layer::Page, self.draw(&pass, rect)?)]);
        }
        let length = rect.width as usize * rect.height as usize * 4;
        if self.annotation_count(at.content) == 0 {
            return Ok(vec![
                (Layer::Multiply, vec![255; length]),
                (Layer::Above, vec![0; length]),
            ]);
        }
        let page = self.above_page(key.page)?;
        let mut above = self.annotations_on(page, key.size, rect, BLACK)?;
        let mut multiply = self.annotations_on(page, key.size, rect, WHITE)?;
        for (black, white) in above
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(multiply.as_chunks_mut::<4>().0)
        {
            (*white, *black) = split(*black, *white);
        }
        Ok(vec![(Layer::Multiply, multiply), (Layer::Above, above)])
    }

    /// The page, loaded unless it is already.
    fn sheet(&mut self, index: u32, used: u64) -> Result<Loaded, PdfError> {
        if let Some(sheet) = self.loaded.iter_mut().find(|sheet| sheet.index == index) {
            sheet.used = used;
            return Ok(Loaded {
                content: sheet.content,
            });
        }
        let bindings = self.library.bindings();
        // SAFETY: the document is open.
        let count = unsafe { bindings.FPDF_GetPageCount(self.document) }.max(0) as u32;
        if index >= count {
            return Err(pages::out_of_range(index + 1, count));
        }
        let mut content = self.load_page(index)?;
        // SAFETY: the page is loaded, here and below.
        let (mut width, mut height) = unsafe {
            (
                bindings.FPDF_GetPageWidthF(content),
                bindings.FPDF_GetPageHeightF(content),
            )
        };
        // As for whole pages: a crop box outside the page shows the whole page.
        if width <= 0.0 || height <= 0.0 {
            unsafe {
                bindings.FPDFPage_SetCropBox(content, -1e6, -1e6, 1e6, 1e6);
                self.unload_page(content);
            }
            content = self.load_page(index)?;
            unsafe {
                width = bindings.FPDF_GetPageWidthF(content);
                height = bindings.FPDF_GetPageHeightF(content);
            }
        }
        let (objects, pictures) = self.contents(content);
        let unit = self.units.get(index as usize).copied().unwrap_or(1.0);
        self.facts.entry(index).or_insert(Facts {
            width: f64::from(width) * unit,
            height: f64::from(height) * unit,
            block: if pictures > HEAVY_PICTURES {
                HEAVY_BLOCK
            } else {
                1
            },
            layers: None,
        });
        self.loaded.push(Sheet {
            index,
            content,
            above: None,
            weight: (1 << 20) + objects * 512 + pictures * 4,
            used,
        });
        Ok(Loaded { content })
    }

    /// How many objects a page has, and the pixels of its pictures, those in groups too.
    fn contents(&self, page: FPDF_PAGE) -> (u64, u64) {
        let bindings = self.library.bindings();
        // SAFETY: the page is loaded, and objects are asked only within their counts.
        unsafe {
            let mut left: Vec<(FPDF_PAGEOBJECT, u32)> = (0..bindings.FPDFPage_CountObjects(page))
                .map(|index| (bindings.FPDFPage_GetObject(page, index), 0))
                .collect();
            let (mut objects, mut pictures) = (0, 0_u64);
            while let Some((object, depth)) = left.pop() {
                objects += 1;
                match bindings.FPDFPageObj_GetType(object) {
                    IMAGE => {
                        let (mut width, mut height) = (0, 0);
                        bindings.FPDFImageObj_GetImagePixelSize(object, &mut width, &mut height);
                        pictures = pictures.saturating_add(u64::from(width) * u64::from(height));
                    }
                    FORM if depth < 4 => {
                        let count = bindings.FPDFFormObj_CountObjects(object);
                        left.extend((0..count).map(|index| {
                            let index = index as c_ulong;
                            (bindings.FPDFFormObj_GetObject(object, index), depth + 1)
                        }));
                    }
                    _ => {}
                }
            }
            (objects, pictures)
        }
    }

    fn load_page(&self, index: u32) -> Result<FPDF_PAGE, PdfError> {
        let bindings = self.library.bindings();
        // SAFETY: the document is open and the index is within it.
        let page = unsafe { bindings.FPDF_LoadPage(self.document, index as c_int) };
        if page.is_null() {
            return Err(refused("PDFium does not load the page"));
        }
        Ok(page)
    }

    /// # Safety
    /// `page` comes from [`Sheets::load_page`] and is not used any more.
    unsafe fn unload_page(&self, page: FPDF_PAGE) {
        let bindings = self.library.bindings();
        unsafe {
            if !self.form.is_null() {
                bindings.FORM_OnBeforeClosePage(page, self.form);
            }
            bindings.FPDF_ClosePage(page);
        }
    }

    /// # Safety
    /// Nothing uses the pages of the sheet any more.
    unsafe fn close_sheet(&self, sheet: &Sheet) {
        unsafe {
            self.unload_page(sheet.content);
            if let Some(above) = sheet.above {
                self.unload_page(above);
            }
        }
    }

    fn annotation_count(&self, content: FPDF_PAGE) -> usize {
        // SAFETY: the page is loaded.
        unsafe { self.library.bindings().FPDFPage_GetAnnotCount(content) }.max(0) as usize
    }

    /// The loaded page without its content, loaded when first needed: a page without
    /// annotations, like most, never needs it.
    fn above_page(&mut self, index: u32) -> Result<FPDF_PAGE, PdfError> {
        let at = self
            .loaded
            .iter()
            .position(|sheet| sheet.index == index)
            .ok_or_else(|| refused("the page is not loaded"))?;
        if let Some(above) = self.loaded[at].above {
            return Ok(above);
        }
        let above = self.load_page(index)?;
        let bindings = self.library.bindings();
        // Switched off in memory, not removed: nothing is ever written.
        // SAFETY: the page is loaded and the objects belong to it.
        unsafe {
            for index in 0..bindings.FPDFPage_CountObjects(above) {
                let object = bindings.FPDFPage_GetObject(above, index);
                bindings.FPDFPageObj_SetIsActive(object, 0);
            }
        }
        self.loaded[at].above = Some(above);
        Ok(above)
    }

    /// The annotations and fields of a rectangle drawn over one colour.
    fn annotations_on(
        &self,
        page: FPDF_PAGE,
        size: (c_int, c_int),
        rect: Rect,
        background: u32,
    ) -> Result<Vec<u8>, PdfError> {
        let pass = Pass {
            page,
            size,
            background,
            flags: ANNOT,
            form: true,
        };
        self.draw(&pass, rect)
    }

    /// What the layers of a page hold, told by drawing the whole page small: the annotations
    /// over a few colours, and the page with and without them.
    fn try_layers(&mut self, index: u32, used: u64) -> Result<PageLayers, PdfError> {
        let content = self.sheet(index, used)?.content;
        let mut layers = PageLayers {
            multiply: false,
            above: false,
            exact: true,
        };
        if self.annotation_count(content) == 0 {
            return Ok(layers);
        }
        let facts = self.facts[&index];
        let scale = TRIAL / facts.width.max(facts.height).max(1.0);
        let size = (
            (facts.width * scale).round().max(1.0) as c_int,
            (facts.height * scale).round().max(1.0) as c_int,
        );
        let all = Rect {
            left: 0,
            top: 0,
            width: size.0 as u32,
            height: size.1 as u32,
        };
        let page = self.above_page(index)?;
        let black = self.annotations_on(page, size, all, BLACK)?;
        let white = self.annotations_on(page, size, all, WHITE)?;
        let parts: Vec<([u8; 4], [u8; 4])> = black
            .as_chunks::<4>()
            .0
            .iter()
            .zip(white.as_chunks::<4>().0)
            .map(|(black, white)| split(*black, *white))
            .collect();
        for (factor, over) in &parts {
            layers.multiply |= factor[..3] != [255; 3];
            layers.above |= over[3] != 0;
        }
        // Over colours that an added object may have.
        for background in [BLACK, GRAY, MIXED] {
            let seen = self.annotations_on(page, size, all, background)?;
            let [_, red, green, blue] = background.to_be_bytes();
            // The bytes of the fill are read back as blue, green, red.
            let under = [blue, green, red];
            let far = seen
                .as_chunks::<4>()
                .0
                .iter()
                .zip(&parts)
                .filter(|&(seen, &(factor, over))| differs(under, factor, over, *seen))
                .count();
            layers.exact &= far == 0;
        }
        // Over the content itself: what a mode does over it is seen, not deduced.
        let plain = Pass {
            page: content,
            size,
            background: WHITE,
            flags: 0,
            form: false,
        };
        let under = self.draw(&plain, all)?;
        let whole = Pass {
            flags: ANNOT,
            form: true,
            ..plain
        };
        let seen = self.draw(&whole, all)?;
        let far = under
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&parts)
            .zip(seen.as_chunks::<4>().0)
            .filter(|&((under, &(factor, over)), seen)| {
                differs([under[0], under[1], under[2]], factor, over, *seen)
            })
            .count();
        layers.exact &= far <= STRAY_PIXELS;
        Ok(layers)
    }

    /// The pixels of a rectangle within a page.
    fn draw(&self, pass: &Pass, rect: Rect) -> Result<Vec<u8>, PdfError> {
        let bindings = self.library.bindings();
        let (width, height) = (rect.width as c_int, rect.height as c_int);
        let mut rgba = vec![0; rect.width as usize * rect.height as usize * 4];
        let (left, top) = (-(rect.left as c_int), -(rect.top as c_int));
        // SAFETY: the buffer has four bytes for each pixel, and outlives the bitmap.
        let bitmap = unsafe {
            bindings.FPDFBitmap_CreateEx(
                width,
                height,
                BGRA,
                rgba.as_mut_ptr().cast::<c_void>(),
                width * 4,
            )
        };
        if bitmap.is_null() {
            return Err(refused("PDFium does not make a bitmap"));
        }
        // SAFETY: the page and the bitmap are alive until the bitmap is destroyed.
        unsafe {
            bindings.FPDFBitmap_FillRect(bitmap, 0, 0, width, height, pass.background as _);
            let flags = pass.flags | RGBA_ORDER;
            let (full_width, full_height) = pass.size;
            bindings.FPDF_RenderPageBitmap(
                bitmap,
                pass.page,
                left,
                top,
                full_width,
                full_height,
                0,
                flags,
            );
            if pass.form && !self.form.is_null() {
                bindings.FPDF_FFLDraw(
                    self.form,
                    bitmap,
                    pass.page,
                    left,
                    top,
                    full_width,
                    full_height,
                    0,
                    flags,
                );
            }
            bindings.FPDFBitmap_Destroy(bitmap);
        }
        Ok(rgba)
    }
}

impl Drop for Sheets {
    fn drop(&mut self) {
        for sheet in std::mem::take(&mut self.loaded) {
            // SAFETY: the list is empty, so nothing uses these pages.
            unsafe { self.close_sheet(&sheet) };
        }
        let bindings = self.library.bindings();
        // SAFETY: nothing of the document is used after this.
        unsafe {
            if !self.form.is_null() {
                bindings.FPDFDOC_ExitFormFillEnvironment(self.form);
            }
            bindings.FPDF_CloseDocument(self.document);
        }
    }
}

/// The page to draw.
struct Loaded {
    content: FPDF_PAGE,
}

/// Whether the two layers of annotations, over this colour, show something else than `seen`.
fn differs(under: [u8; 3], factor: [u8; 4], over: [u8; 4], seen: [u8; 4]) -> bool {
    let alpha = i32::from(over[3]);
    (0..3).any(|c| {
        let tinted = (i32::from(factor[c]) * i32::from(under[c]) + 127) / 255;
        let shown = (i32::from(over[c]) * alpha + tinted * (255 - alpha) + 127) / 255;
        (shown - i32::from(seen[c])).abs() > ROUNDING
    })
}

/// What one pixel of annotations does to any colour under it, as a factor and a picture with
/// alpha, from what it gives over `black` and over `white`. Every mix of plain and multiplying
/// annotations gives `under * through + color`: the factor tints, and the picture covers as
/// little as it can. Returns the pixel of each, the factor first.
fn split(black: [u8; 4], white: [u8; 4]) -> ([u8; 4], [u8; 4]) {
    let color = [0, 1, 2].map(|c| u32::from(black[c]));
    let through = [0, 1, 2].map(|c| u32::from(white[c].saturating_sub(black[c])));
    let most = |of: [u32; 3]| of[0].max(of[1]).max(of[2]);
    let mut alpha = (255 - most(through)).max(most(color));
    // Each drawing rounds: what is that close to nothing is nothing.
    if alpha <= FAINT {
        alpha = 0;
    }
    let open = 255 - alpha;
    let factor = through.map(|through| {
        let factor = (through * 255 + open / 2)
            .checked_div(open)
            .map_or(255, |factor| factor.min(255));
        if factor + FAINT >= 255 { 255 } else { factor }
    });
    // From what shows on white, so that it is right there also for what only comes near.
    let over = [0, 1, 2].map(|c| {
        let shown = u32::from(white[c]) * 255;
        shown
            .saturating_sub(factor[c] * open)
            .saturating_add(alpha / 2)
            .checked_div(alpha)
            .map_or(0, |over| over.min(255) as u8)
    });
    (
        [factor[0] as u8, factor[1] as u8, factor[2] as u8, 255],
        [over[0], over[1], over[2], alpha as u8],
    )
}

pub(crate) fn refused(detail: impl Into<String>) -> PdfError {
    PdfError::new(ErrorCode::RenderFailed, detail)
}

/// Opens a document as for whole pages: as [`Listed`] says, and from a copy in memory also for an
/// image and for protections that PDFium refuses.
fn open_document(
    library: &'static Pdfium,
    input: &InputFile,
    reading: Reading,
) -> Result<(FPDF_DOCUMENT, Source), PdfError> {
    let Reading::Counting { pages, .. } = reading else {
        return open_once(library, input, reading);
    };
    if let Ok((document, source)) = open_once(library, input, reading) {
        let bindings = library.bindings();
        // SAFETY: the document is open, and nobody has it after it is closed.
        unsafe {
            if bindings.FPDF_GetPageCount(document) as u32 == pages {
                return Ok((document, source));
            }
            bindings.FPDF_CloseDocument(document);
        }
    }
    // The number may be in a compressed tree, where it cannot be hidden.
    let copy = Listed::in_order(input).map_or(Reading::AsItIs, |listed| listed.reading);
    open_once(library, input, copy)
}

fn open_once(
    library: &'static Pdfium,
    input: &InputFile,
    reading: Reading,
) -> Result<(FPDF_DOCUMENT, Source), PdfError> {
    // PDFium keeps the reason of a failure in a global variable.
    static LOADING: Mutex<()> = Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(|error| error.into_inner());
    let bindings = library.bindings();

    let from_memory = |bytes: Vec<u8>, password: Option<&str>| {
        // SAFETY: the bytes go with the document and do not move.
        let document = unsafe { bindings.FPDF_LoadMemDocument64(&bytes, password) };
        (!document.is_null()).then(|| (document, Box::new(bytes) as Source))
    };
    if images::is_image(input) {
        let bytes =
            to_memory(&images::as_document(input)?).map_err(|error| open::qpdf_error(&error))?;
        return from_memory(bytes, None).ok_or_else(|| refused("PDFium does not load the image"));
    }

    let hides_count = matches!(
        reading,
        Reading::Counting {
            hides_count: true,
            ..
        }
    );
    if let Reading::Copy(copy) = reading
        && let Some(opened) = from_memory(copy, None)
    {
        return Ok(opened);
    }

    let mut file = Box::new(PdfFile::new(open::file(input)?, hides_count));
    let length = file
        .seek(SeekFrom::End(0))
        .map_err(|error| PdfError::reading(&error))?;
    let length = c_ulong::try_from(length).map_err(|_| refused("the file is too large"))?;
    let mut access = Box::new(FPDF_FILEACCESS {
        m_FileLen: length,
        m_GetBlock: Some(read_block),
        m_Param: ptr::from_mut::<PdfFile>(&mut file).cast(),
    });
    let attempt = |password: Option<&str>| {
        // SAFETY: the reader and the file it reads go with the document and do not move.
        let document =
            unsafe { bindings.FPDF_LoadCustomDocument(ptr::from_mut(&mut *access), password) };
        if document.is_null() {
            // SAFETY: only reads the reason of the failure above.
            Err(unsafe { bindings.FPDF_GetLastError() })
        } else {
            Ok(document)
        }
    };
    let reason = match open::with_password(input, |&reason| reason == PASSWORD_ERROR, attempt) {
        Ok(document) => return Ok((document, Box::new((access, file)))),
        Err(reason) => reason,
    };
    if matches!(reason, PASSWORD_ERROR | FORMAT_ERROR)
        && let Ok(pdf) = open::pdf(input)
        && let Ok(bytes) = to_memory(&pdf)
        && let Some(opened) = from_memory(bytes, None)
    {
        return Ok(opened);
    }
    // The same answer as for a whole page.
    Err(match open::pdfium(library, input) {
        Err(error) => error,
        Ok(_) if reason == SECURITY_ERROR => {
            PdfError::new(ErrorCode::UnsupportedPdf, "PDFium: security handler")
        }
        Ok(_) => PdfError::new(ErrorCode::DamagedPdf, format!("PDFium: error {reason}")),
    })
}

/// Gives PDFium a part of the file.
unsafe extern "C" fn read_block(
    file: *mut c_void,
    position: c_ulong,
    buffer: *mut c_uchar,
    size: c_ulong,
) -> c_int {
    // SAFETY: `file` is the one given with this function, and `buffer` has room for `size`.
    let (file, buffer) = unsafe {
        (
            &mut *file.cast::<PdfFile>(),
            std::slice::from_raw_parts_mut(buffer, size as usize),
        )
    };
    #[allow(clippy::unnecessary_cast)] // 32 bits on Windows.
    let position = position as u64;
    let read = file
        .seek(SeekFrom::Start(position))
        .and_then(|_| file.read_exact(buffer));
    c_int::from(read.is_ok())
}
