//! Rectangles of pages in two layers, and the lines of their text.
//!
//! It talks to PDFium directly: its handles are needed to draw the annotations and form fields
//! without the content, which the safe library cannot do. The document and the page drawn last
//! stay loaded, so that the next rectangle does not read them again.
//!
//! PDFium rounds by where it draws: the same line or letter, drawn from another corner, differs
//! by some shades. So a page at a size is a grid of cells, each always drawn the same way, and
//! every rectangle is cut out of them.

use std::any::Any;
use std::ffi::{c_int, c_uchar, c_ulong, c_void};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ptr;
use std::sync::Mutex;

use pdfapp_core::area::MAX_AREA_PIXELS;
use pdfapp_core::{
    Area, Bitmap, ErrorCode, InputFile, Layer, PdfError, Point, Quad, TextLine, pages,
};
use pdfium_render::prelude::*;

use crate::render::{MAX_SIDE, library, to_memory};
use crate::{document, images, open};

// Values of PDFium's headers.
const ANNOT: c_int = 0x01;
const RGBA_ORDER: c_int = 0x10;
const BGRA: c_int = 4;
const HIDDEN: c_int = 1 << 1;
const POPUP: c_int = 16;
const WIDGET: c_int = 20;
const WHITE: u32 = 0xffff_ffff;
const BLACK: u32 = 0xff00_0000;
const GRAY: u32 = 0xff80_8080;
const PASSWORD_ERROR: c_ulong = 4;
const SECURITY_ERROR: c_ulong = 5;

/// Beyond this a coordinate loses precision, and no screen asks for it.
const MAX_PAGE_SIDE: f64 = (1 << 24) as f64;

/// The side of a cell, in pixels.
const CELL: u32 = 512;

/// Drawn around a cell, above and on the left, and thrown away. PDFium cuts toward zero where
/// a letter goes, so one that starts before the picture would move by a pixel and break at the
/// edge of the cell. Larger letters are drawn as paths, which do not move.
const MARGIN: u32 = 64;

/// How many drawn cells of the loaded page are kept: one megabyte each.
const KEPT_CELLS: usize = 48;

/// Past these a document is not one that a person edits.
const MAX_CHARS: c_int = 200_000;
const MAX_ANNOTATIONS_TRIED: usize = 200;

/// Longest side of the drawing that tells which annotations blend.
const TRIAL: f64 = 1000.0;

/// What an annotation draws around its rectangle, in pixels of the trial: borders and note
/// icons.
const AROUND: f64 = 32.0;

/// How far apart two shades may be and still be the same: each drawing rounds.
const ROUNDING: i32 = 6;

/// A document open for areas.
pub(crate) struct Sheets {
    library: &'static Pdfium,
    document: FPDF_DOCUMENT,
    form: FPDF_FORMHANDLE,
    page: Option<Sheet>,
    /// The points in one unit of each page, which PDFium does not tell.
    units: Vec<f64>,
    /// PDFium keeps pointers to these until the document is closed.
    _form_info: Box<FPDF_FORMFILLINFO>,
    _source: Source,
}

/// What PDFium reads the document from: it only has to stay where it is.
type Source = Box<dyn Any>;

/// The page asked for last.
struct Sheet {
    index: u32,
    content: FPDF_PAGE,
    /// The same page without its content: only the annotations and fields are left.
    above: Option<FPDF_PAGE>,
    /// The annotations that belong to [`Layer::Page`], found when first needed.
    under: Option<Vec<usize>>,
    /// The cells drawn last, the most recently used at the end.
    cells: Vec<(CellKey, Vec<u8>)>,
    /// As displayed, in points.
    width: f64,
    height: f64,
}

/// A cell of a layer of the page at a size in pixels.
#[derive(Clone, Copy, PartialEq, Eq)]
struct CellKey {
    layer: Layer,
    size: (c_int, c_int),
    column: u32,
    row: u32,
}

/// A rectangle of pixels within a page.
#[derive(Clone, Copy)]
struct Rect {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

/// How to draw: which page, on what, with which annotations.
struct Pass<'a> {
    page: FPDF_PAGE,
    /// The size in pixels of the whole page.
    size: (c_int, c_int),
    background: u32,
    flags: c_int,
    form: bool,
    /// Tells whether to leave out the annotation with this number.
    hide: &'a dyn Fn(usize) -> bool,
}

impl Sheets {
    pub(crate) fn load(input: &InputFile) -> Result<Self, PdfError> {
        let library = library()?;
        let (document, source) = open_document(library, input)?;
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
            library,
            document,
            form,
            page: None,
            units: user_units(input),
            _form_info: form_info,
            _source: source,
        })
    }

    pub(crate) fn render(&mut self, area: Area) -> Result<Bitmap, PdfError> {
        let pixels = u64::from(area.width) * u64::from(area.height);
        if pixels == 0
            || area.width > MAX_SIDE
            || area.height > MAX_SIDE
            || pixels > MAX_AREA_PIXELS
        {
            return Err(refused(format!(
                "an area of {} x {} pixels",
                area.width, area.height
            )));
        }
        let sheet = self.sheet(area.page)?;
        let (width, height) = (sheet.width * area.scale, sheet.height * area.scale);
        if !(area.scale > 0.0 && width <= MAX_PAGE_SIDE && height <= MAX_PAGE_SIDE) {
            return Err(refused(format!("a scale of {}", area.scale)));
        }
        let size = (
            width.round().max(1.0) as c_int,
            height.round().max(1.0) as c_int,
        );
        let mut rgba = vec![0; pixels as usize * 4];
        let (right, bottom) = (
            (size.0 as u32).min(area.x.saturating_add(area.width)),
            (size.1 as u32).min(area.y.saturating_add(area.height)),
        );
        if area.x < right && area.y < bottom {
            for row in area.y / CELL..=(bottom - 1) / CELL {
                for column in area.x / CELL..=(right - 1) / CELL {
                    let key = CellKey {
                        layer: area.layer,
                        size,
                        column,
                        row,
                    };
                    let cell = self.cell(key)?;
                    let (cell_left, cell_top) = (column * CELL, row * CELL);
                    let cell_width = CELL.min(size.0 as u32 - cell_left) as usize;
                    let left = area.x.max(cell_left);
                    let wide = (right.min(cell_left + CELL) - left) as usize * 4;
                    for y in area.y.max(cell_top)..bottom.min(cell_top + CELL) {
                        let from = ((y - cell_top) as usize * cell_width
                            + (left - cell_left) as usize)
                            * 4;
                        let to = ((y - area.y) as usize * area.width as usize
                            + (left - area.x) as usize)
                            * 4;
                        rgba[to..to + wide].copy_from_slice(&cell[from..from + wide]);
                    }
                }
            }
        }
        Ok(Bitmap {
            width: area.width,
            height: area.height,
            rgba,
        })
    }

    /// The pixels of a cell, drawn unless kept.
    fn cell(&mut self, key: CellKey) -> Result<&[u8], PdfError> {
        let sheet = self.page.as_mut().expect("a page is loaded");
        if let Some(at) = sheet.cells.iter().position(|(kept, _)| *kept == key) {
            let used = sheet.cells.remove(at);
            sheet.cells.push(used);
        } else {
            let pixels = self.draw_cell(key)?;
            let cells = &mut self.page.as_mut().expect("a page is loaded").cells;
            if cells.len() >= KEPT_CELLS {
                cells.remove(0);
            }
            cells.push((key, pixels));
        }
        let sheet = self.page.as_ref().expect("a page is loaded");
        Ok(&sheet.cells.last().expect("just added").1)
    }

    fn draw_cell(&mut self, key: CellKey) -> Result<Vec<u8>, PdfError> {
        let (left, top) = (key.column * CELL, key.row * CELL);
        let width = CELL.min(key.size.0 as u32 - left);
        let height = CELL.min(key.size.1 as u32 - top);
        let drawn = Rect {
            left: left.saturating_sub(MARGIN),
            top: top.saturating_sub(MARGIN),
            width: width + left.min(MARGIN),
            height: height + top.min(MARGIN),
        };
        let under = self.under()?;
        let pixels = match key.layer {
            Layer::Page => {
                let content = self.page.as_ref().expect("a page is loaded").content;
                self.draw(
                    &Pass {
                        page: content,
                        size: key.size,
                        background: WHITE,
                        flags: if under.is_empty() { 0 } else { ANNOT },
                        form: false,
                        hide: &|index| !under.contains(&index),
                    },
                    drawn,
                )?
            }
            Layer::Above => self.above_pixels(key.size, drawn, &|index| under.contains(&index))?,
        };
        let (stride, skip) = (drawn.width as usize * 4, (left - drawn.left) as usize * 4);
        Ok(pixels
            .chunks_exact(stride)
            .skip((top - drawn.top) as usize)
            .flat_map(|row| &row[skip..])
            .copied()
            .collect())
    }

    /// Loads the page, unless it is the one loaded already.
    fn sheet(&mut self, index: u32) -> Result<&mut Sheet, PdfError> {
        if self.page.as_ref().is_none_or(|sheet| sheet.index != index) {
            // Closed first, so that there are never two in memory.
            self.close_page();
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
            let unit = self.units.get(index as usize).copied().unwrap_or(1.0);
            self.page = Some(Sheet {
                index,
                content,
                above: None,
                under: None,
                cells: Vec::new(),
                width: f64::from(width) * unit,
                height: f64::from(height) * unit,
            });
        }
        Ok(self.page.as_mut().expect("just loaded"))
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

    fn close_page(&mut self) {
        if let Some(sheet) = self.page.take() {
            // SAFETY: the sheet is gone, so nothing uses its pages.
            unsafe {
                self.unload_page(sheet.content);
                if let Some(above) = sheet.above {
                    self.unload_page(above);
                }
            }
        }
    }

    fn annotation_count(&self) -> usize {
        let content = self.page.as_ref().expect("a page is loaded").content;
        // SAFETY: the page is loaded.
        unsafe { self.library.bindings().FPDFPage_GetAnnotCount(content) }.max(0) as usize
    }

    /// The page without its content, loaded when first needed: a page without annotations,
    /// like most, never needs it.
    fn above_page(&mut self) -> Result<FPDF_PAGE, PdfError> {
        let sheet = self.page.as_ref().expect("a page is loaded");
        if let Some(above) = sheet.above {
            return Ok(above);
        }
        let above = self.load_page(sheet.index)?;
        let bindings = self.library.bindings();
        // Switched off in memory, not removed: nothing is ever written.
        // SAFETY: the page is loaded and the objects belong to it.
        unsafe {
            for index in 0..bindings.FPDFPage_CountObjects(above) {
                let object = bindings.FPDFPage_GetObject(above, index);
                bindings.FPDFPageObj_SetIsActive(object, 0);
            }
        }
        self.page.as_mut().expect("a page is loaded").above = Some(above);
        Ok(above)
    }

    /// The annotations and fields of a rectangle, with the alpha that gives, over the content,
    /// what the whole page shows. It comes from drawing them over black and over white: PDFium
    /// mixes them with nothing on a transparent background, which hides what they should tint.
    fn above_pixels(
        &mut self,
        size: (c_int, c_int),
        rect: Rect,
        hide: &dyn Fn(usize) -> bool,
    ) -> Result<Vec<u8>, PdfError> {
        if self.annotation_count() == 0 {
            return Ok(vec![0; rect.width as usize * rect.height as usize * 4]);
        }
        let page = self.above_page()?;
        let pass = |background| Pass {
            page,
            size,
            background,
            flags: ANNOT,
            form: true,
            hide,
        };
        let mut black = self.draw(&pass(BLACK), rect)?;
        let white = self.draw(&pass(WHITE), rect)?;
        for (pixel, white) in black
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(white.as_chunks::<4>().0)
        {
            let through: i32 = (0..3)
                .map(|c| i32::from(white[c]) - i32::from(pixel[c]))
                .sum::<i32>()
                / 3;
            let alpha = (255 - through).clamp(0, 255) as u32;
            // Where it changes nothing there is no colour to take out.
            let restored = pixel.map(|shade| {
                (u32::from(shade) * 255 + alpha / 2)
                    .checked_div(alpha)
                    .map_or(0, |shade| shade.min(255) as u8)
            });
            *pixel = [restored[0], restored[1], restored[2], alpha as u8];
        }
        Ok(black)
    }

    /// The annotations that go into [`Layer::Page`]: those that one picture with alpha cannot
    /// reproduce, and those below them that they cover, which must stay below.
    fn under(&mut self) -> Result<Vec<usize>, PdfError> {
        let sheet = self.page.as_ref().expect("a page is loaded");
        if let Some(under) = &sheet.under {
            return Ok(under.clone());
        }
        let under = self.find_under()?;
        self.page.as_mut().expect("a page is loaded").under = Some(under.clone());
        Ok(under)
    }

    fn find_under(&mut self) -> Result<Vec<usize>, PdfError> {
        let count = self.annotation_count();
        if count == 0 {
            return Ok(Vec::new());
        }
        let sheet = self.page.as_ref().expect("a page is loaded");
        let (width, height, content) = (sheet.width, sheet.height, sheet.content);
        let scale = TRIAL / width.max(height).max(1.0);
        let size = (
            (width * scale).round().max(1.0) as c_int,
            (height * scale).round().max(1.0) as c_int,
        );
        let whole = Rect {
            left: 0,
            top: 0,
            width: size.0 as u32,
            height: size.1 as u32,
        };
        if self.mixes_plainly(size, whole, &|_| false)? {
            return Ok(Vec::new());
        }
        let bindings = self.library.bindings();
        // SAFETY: the page is loaded, and the annotation is closed after use.
        let kind = |index: usize| unsafe {
            let annotation = bindings.FPDFPage_GetAnnot(content, index as c_int);
            let kind = bindings.FPDFAnnot_GetSubtype(annotation) as c_int;
            bindings.FPDFPage_CloseAnnot(annotation);
            kind
        };
        // Fields are drawn after everything else, by the form, so they always stay above.
        // Too many annotations to try one at a time: all the others in the page looks right.
        if count > MAX_ANNOTATIONS_TRIED {
            return Ok((0..count).filter(|&index| kind(index) != WIDGET).collect());
        }
        let mut places = Vec::with_capacity(count);
        let mut blending = vec![false; count];
        for (index, blends) in blending.iter_mut().enumerate() {
            let mut rect = FS_RECTF {
                left: 0.0,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            };
            // SAFETY: the page is loaded, and the annotation is closed after use.
            unsafe {
                let annotation = bindings.FPDFPage_GetAnnot(content, index as c_int);
                bindings.FPDFAnnot_GetRect(annotation, &mut rect);
                bindings.FPDFPage_CloseAnnot(annotation);
            }
            places.push((
                rect.left.min(rect.right),
                rect.bottom.min(rect.top),
                rect.left.max(rect.right),
                rect.bottom.max(rect.top),
            ));
            if ![POPUP, WIDGET].contains(&kind(index)) {
                // Only where it is: the whole page for each would take seconds.
                let around = self.around(places[index], scale, size);
                *blends = !self.mixes_plainly(size, around, &|other| other != index)?;
            }
        }
        let mut under: Vec<usize> = Vec::new();
        for index in (0..count).rev() {
            let covered = || {
                let a = places[index];
                under.iter().any(|&other| {
                    let b = places[other];
                    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
                })
            };
            if blending[index] || (kind(index) != WIDGET && covered()) {
                under.push(index);
            }
        }
        Ok(under)
    }

    /// The part of the trial drawing where an annotation with this rectangle shows.
    fn around(&self, place: (f32, f32, f32, f32), scale: f64, size: (c_int, c_int)) -> Rect {
        let sheet = self.page.as_ref().expect("a page is loaded");
        let display = Display::new(self.library.bindings(), sheet);
        let (left, bottom, right, top) = place;
        let a = display.point(left.into(), bottom.into());
        let b = display.point(right.into(), top.into());
        let span = |from: f64, to: f64, length: c_int| {
            let length = length as u32;
            let start = (from.min(to) * scale - AROUND).max(0.0) as u32;
            let start = start.min(length - 1);
            let end = (from.max(to) * scale + AROUND).max(0.0).ceil() as u32;
            (start, end.clamp(start + 1, length) - start)
        };
        let (left, width) = span(a.x, b.x, size.0);
        let (top, height) = span(a.y, b.y, size.1);
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// Whether the annotations shown change what is under them as a picture with alpha does:
    /// by the same amount for every colour, in a straight line.
    fn mixes_plainly(
        &mut self,
        size: (c_int, c_int),
        rect: Rect,
        hide: &dyn Fn(usize) -> bool,
    ) -> Result<bool, PdfError> {
        let page = self.above_page()?;
        let pass = |background| Pass {
            page,
            size,
            background,
            flags: ANNOT,
            form: true,
            hide,
        };
        let black = self.draw(&pass(BLACK), rect)?;
        let gray = self.draw(&pass(GRAY), rect)?;
        let white = self.draw(&pass(WHITE), rect)?;
        let pixels = black
            .as_chunks::<4>()
            .0
            .iter()
            .zip(gray.as_chunks::<4>().0)
            .zip(white.as_chunks::<4>().0);
        Ok(pixels.into_iter().all(|((black, gray), white)| {
            let through = |c: usize| i32::from(white[c]) - i32::from(black[c]);
            (0..3).all(|c| {
                let straight = i32::from(black[c]) + through(c) * 128 / 255;
                (through(c) - through(1)).abs() <= ROUNDING
                    && (i32::from(gray[c]) - straight).abs() <= ROUNDING
            })
        }))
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
        // SAFETY: the page and the bitmap are alive until the bitmap is destroyed; the
        // annotations get their flags back.
        unsafe {
            // White and black read the same in both byte orders, and so does gray.
            bindings.FPDFBitmap_FillRect(bitmap, 0, 0, width, height, pass.background.into());
            let flags = pass.flags | RGBA_ORDER;
            let hidden = if pass.flags & ANNOT != 0 {
                self.hide(pass.page, pass.hide)
            } else {
                Vec::new()
            };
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
            self.restore(pass.page, &hidden);
            bindings.FPDFBitmap_Destroy(bitmap);
        }
        Ok(rgba)
    }

    /// Marks annotations as hidden in memory, and returns the flags they had.
    ///
    /// # Safety
    /// The page is loaded.
    unsafe fn hide(&self, page: FPDF_PAGE, hide: &dyn Fn(usize) -> bool) -> Vec<(c_int, c_int)> {
        let bindings = self.library.bindings();
        let mut before = Vec::new();
        unsafe {
            for index in 0..bindings.FPDFPage_GetAnnotCount(page) {
                if !hide(index as usize) {
                    continue;
                }
                let annotation = bindings.FPDFPage_GetAnnot(page, index);
                let flags = bindings.FPDFAnnot_GetFlags(annotation);
                bindings.FPDFAnnot_SetFlags(annotation, flags | HIDDEN);
                bindings.FPDFPage_CloseAnnot(annotation);
                before.push((index, flags));
            }
        }
        before
    }

    /// # Safety
    /// `hidden` comes from [`Sheets::hide`] on the same page.
    unsafe fn restore(&self, page: FPDF_PAGE, hidden: &[(c_int, c_int)]) {
        let bindings = self.library.bindings();
        unsafe {
            for &(index, flags) in hidden {
                let annotation = bindings.FPDFPage_GetAnnot(page, index);
                bindings.FPDFAnnot_SetFlags(annotation, flags);
                bindings.FPDFPage_CloseAnnot(annotation);
            }
        }
    }

    pub(crate) fn text_lines(&mut self, page: u32) -> Result<Vec<TextLine>, PdfError> {
        let sheet = self.sheet(page)?;
        let content = sheet.content;
        let bindings = self.library.bindings();
        // SAFETY: the page is loaded, and the text page is closed below.
        let text = unsafe { bindings.FPDFText_LoadPage(content) };
        if text.is_null() {
            return Err(refused("PDFium does not read the text"));
        }
        let display = Display::new(bindings, self.page.as_ref().expect("a page is loaded"));
        let mut lines = Vec::new();
        let mut line = Line::default();
        // SAFETY: the text page is open and the indexes are within it.
        unsafe {
            let count = bindings.FPDFText_CountChars(text).min(MAX_CHARS);
            for index in 0..count {
                let code = bindings.FPDFText_GetUnicode(text, index);
                match code {
                    0x0a | 0x0d => line.end(&mut lines),
                    // PDFium's mark for a hyphen at the end of a line.
                    0x02 => line.push('-', display.char_quad(text, index)),
                    _ => {
                        let c = char::from_u32(code)
                            .filter(|c| !c.is_control() || *c == '\t')
                            .unwrap_or(char::REPLACEMENT_CHARACTER);
                        let quad = display.char_quad(text, index);
                        if line.turns(quad) {
                            line.end(&mut lines);
                        }
                        line.push(c, quad);
                    }
                }
            }
            bindings.FPDFText_ClosePage(text);
        }
        line.end(&mut lines);
        Ok(lines)
    }
}

impl Drop for Sheets {
    fn drop(&mut self) {
        self.close_page();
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

/// From the coordinates of a page to those of the page as displayed.
struct Display<'a> {
    bindings: &'a dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    width: f64,
    height: f64,
}

impl<'a> Display<'a> {
    fn new(bindings: &'a dyn PdfiumLibraryBindings, sheet: &Sheet) -> Self {
        Self {
            bindings,
            page: sheet.content,
            width: sheet.width,
            height: sheet.height,
        }
    }

    fn point(&self, x: f64, y: f64) -> Point {
        // PDFium answers in whole pixels, so ask for a fine grid: a thousandth of a point, or
        // less fine for a page so large that its pixels would not fit in a number.
        let fine = (f64::from(c_int::MAX) / self.width.max(self.height)).min(1000.0);
        let (mut device_x, mut device_y) = (0, 0);
        // SAFETY: the page is loaded.
        unsafe {
            self.bindings.FPDF_PageToDevice(
                self.page,
                0,
                0,
                (self.width * fine).round() as c_int,
                (self.height * fine).round() as c_int,
                0,
                x,
                y,
                &mut device_x,
                &mut device_y,
            );
        }
        Point {
            x: f64::from(device_x) / fine,
            y: f64::from(device_y) / fine,
        }
    }

    /// The box of a character as displayed. `None` when it has none, like the spaces that
    /// PDFium adds between words, or lies outside what is shown of the page.
    ///
    /// # Safety
    /// The text page is open, belongs to this page, and `index` is within it.
    unsafe fn char_quad(&self, text: FPDF_TEXTPAGE, index: c_int) -> Option<Quad> {
        let mut bounds = FS_RECTF {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        let mut matrix = FS_MATRIX {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        };
        unsafe {
            if self
                .bindings
                .FPDFText_GetLooseCharBox(text, index, &mut bounds)
                == 0
            {
                return None;
            }
            self.bindings.FPDFText_GetMatrix(text, index, &mut matrix);
        }
        let (box_width, box_height) = (
            f64::from(bounds.right - bounds.left).abs(),
            f64::from(bounds.top - bounds.bottom).abs(),
        );
        if box_width <= 0.0 || box_height <= 0.0 {
            return None;
        }
        // Along the text and up from it, in page coordinates.
        let unit = |x: f32, y: f32| {
            let (x, y) = (f64::from(x), f64::from(y));
            let length = x.hypot(y);
            (length > 0.0).then(|| (x / length, y / length, length))
        };
        let along = unit(matrix.a, matrix.b).unwrap_or((1.0, 0.0, 1.0));
        let up = unit(matrix.c, matrix.d).unwrap_or((-along.1, along.0, 1.0));
        let square = |v: f64| v.abs() < 0.001 || v.abs() > 0.999;
        let upright =
            square(along.0) && square(up.0) && (along.0 * up.0 + along.1 * up.1).abs() < 0.001;
        let corners = if upright {
            let (cx, cy) = (
                f64::from(bounds.left + bounds.right) / 2.0,
                f64::from(bounds.top + bounds.bottom) / 2.0,
            );
            let (half_long, half_high) = if along.0.abs() > 0.5 {
                (box_width / 2.0, box_height / 2.0)
            } else {
                (box_height / 2.0, box_width / 2.0)
            };
            [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(a, u)| {
                (
                    cx + along.0 * half_long * a + up.0 * half_high * u,
                    cy + along.1 * half_long * a + up.1 * half_high * u,
                )
            })
        } else {
            // The box of PDFium is upright around the turned character: its height comes from
            // the font, and then its length from the box.
            let (mut x, mut y) = (0.0, 0.0);
            let (mut ascent, mut descent) = (0.0, 0.0);
            unsafe {
                self.bindings
                    .FPDFText_GetCharOrigin(text, index, &mut x, &mut y);
                let size = self.bindings.FPDFText_GetFontSize(text, index) as f32;
                let object = self.bindings.FPDFText_GetTextObject(text, index);
                if !object.is_null() {
                    let font = self.bindings.FPDFTextObj_GetFont(object);
                    self.bindings.FPDFFont_GetAscent(font, size, &mut ascent);
                    self.bindings.FPDFFont_GetDescent(font, size, &mut descent);
                }
                if ascent <= descent {
                    (ascent, descent) = (size * 0.8, size * -0.2);
                }
            }
            let (ascent, descent) = (f64::from(ascent) * up.2, f64::from(descent) * up.2);
            let high = ascent - descent;
            let long = if along.0.abs() >= along.1.abs() {
                (box_width - high * along.1.abs()) / along.0.abs()
            } else {
                (box_height - high * along.0.abs()) / along.1.abs()
            }
            .max(0.0);
            [
                (0.0, ascent),
                (long, ascent),
                (long, descent),
                (0.0, descent),
            ]
            .map(|(a, u)| (x + along.0 * a + up.0 * u, y + along.1 * a + up.1 * u))
        };
        let quad = corners.map(|(x, y)| self.point(x, y));
        let middle = |of: fn(&Point) -> f64| quad.iter().map(of).sum::<f64>() / 4.0;
        let (x, y) = (middle(|p| p.x), middle(|p| p.y));
        (x >= 0.0 && x <= self.width && y >= 0.0 && y <= self.height).then_some(Quad(quad))
    }
}

/// The line being read.
#[derive(Default)]
struct Line {
    chars: Vec<(char, Option<Quad>)>,
    /// Which way the last character with a box goes.
    way: Option<(f64, f64)>,
}

impl Line {
    /// Whether a character goes another way than the line.
    fn turns(&self, quad: Option<Quad>) -> bool {
        match (self.way, quad.and_then(|quad| way(&quad))) {
            (Some(old), Some(new)) => old.0 * new.0 + old.1 * new.1 < 0.99,
            _ => false,
        }
    }

    fn push(&mut self, c: char, quad: Option<Quad>) {
        self.way = quad.and_then(|quad| way(&quad)).or(self.way);
        self.chars.push((c, quad));
    }

    /// Adds what was read as a line, without spaces at its ends, and starts again.
    fn end(&mut self, lines: &mut Vec<TextLine>) {
        let chars = std::mem::take(self).chars;
        let shows = |(c, quad): &(char, Option<Quad>)| !c.is_whitespace() && quad.is_some();
        let (Some(first), Some(last)) =
            (chars.iter().position(shows), chars.iter().rposition(shows))
        else {
            return;
        };
        let chars = &chars[first..=last];
        // What has no box takes the gap between its neighbours.
        let mut quads = Vec::with_capacity(chars.len());
        for (index, &(_, quad)) in chars.iter().enumerate() {
            let quad = quad.unwrap_or_else(|| {
                let Quad(before): Quad = quads[index - 1];
                let after = chars[index..].iter().find_map(|&(_, quad)| quad);
                let Quad(after) = after.expect("the last character has a box");
                Quad([before[1], after[0], after[3], before[2]])
            });
            quads.push(quad);
        }
        let text: String = chars.iter().map(|&(c, _)| c).collect();
        lines.push(TextLine {
            quad: around(&quads),
            text,
            chars: quads,
        });
    }
}

/// The direction in which a box is read.
fn way(quad: &Quad) -> Option<(f64, f64)> {
    let [start, end, ..] = quad.0;
    let (x, y) = (end.x - start.x, end.y - start.y);
    let length = x.hypot(y);
    (length > 0.0).then(|| (x / length, y / length))
}

/// The smallest box, turned like the first of these, that holds them all.
fn around(quads: &[Quad]) -> Quad {
    let (x, y) = quads.iter().find_map(way).unwrap_or((1.0, 0.0));
    // Down is at a right angle clockwise, as y grows downwards.
    let (down_x, down_y) = (-y, x);
    let mut reach = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
    for point in quads.iter().flat_map(|quad| quad.0) {
        let (a, d) = (
            point.x * x + point.y * y,
            point.x * down_x + point.y * down_y,
        );
        reach = [
            reach[0].min(a),
            reach[1].max(a),
            reach[2].min(d),
            reach[3].max(d),
        ];
    }
    let [left, right, top, bottom] = reach;
    Quad(
        [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(a, d)| Point {
            x: a * x + d * down_x,
            y: a * y + d * down_y,
        }),
    )
}

/// Read with qpdf, once for each document. None when qpdf cannot read it: points then.
fn user_units(input: &InputFile) -> Vec<f64> {
    if images::is_image(input) {
        return Vec::new();
    }
    open::pdf(input)
        .and_then(|pdf| document::pages(&pdf))
        .map(|pages| pages.iter().map(document::user_unit).collect())
        .unwrap_or_default()
}

fn refused(detail: impl Into<String>) -> PdfError {
    PdfError::new(ErrorCode::RenderFailed, detail)
}

/// Opens a document as for whole pages: from the file, or, for an image and for protections that
/// PDFium refuses, from a copy in memory.
fn open_document(
    library: &'static Pdfium,
    input: &InputFile,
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

    let mut file = Box::new(open::file(input)?);
    let length = file
        .seek(SeekFrom::End(0))
        .map_err(|error| PdfError::reading(&error))?;
    let length = c_ulong::try_from(length).map_err(|_| refused("the file is too large"))?;
    let mut access = Box::new(FPDF_FILEACCESS {
        m_FileLen: length,
        m_GetBlock: Some(read_block),
        m_Param: ptr::from_mut::<File>(&mut file).cast(),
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
    if reason == PASSWORD_ERROR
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
            &mut *file.cast::<File>(),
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
