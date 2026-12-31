//! Drawing pages with PDFium.

use std::env;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use pdfapp_core::{
    Area, Bitmap, ErrorCode, InputFile, MOST_COPIED, PageChanges, PageLayers, PageText, PdfError,
    Stamp, pages,
};
use pdfapp_page::{Change, Letters, PieceId, Pieces, Warning};
use pdfium_render::prelude::{
    PdfBitmapFormat, PdfColor, PdfDocument, PdfPage, PdfRect, PdfRenderConfig, Pdfium,
};
use qpdf::{ObjectStreamMode, QPdf, QPdfError, StreamDataMode};

use crate::changed::Originals;
use crate::damage::{self, Report};
use crate::open::{self, qpdf_error};
use crate::sheet::Views;
use crate::{document, images};

/// Images larger than this are refused: 16384 x 16384 already takes 1 GB.
pub(crate) const MAX_SIDE: u32 = pdfapp_core::area::MAX_AREA_SIDE;

/// Folder of the PDFium library, before every other place.
const FOLDER_VARIABLE: &str = "PDFAPP_PDFIUM_DIR";

/// Draws pages and keeps the last document open: people look at many pages of the same one.
#[derive(Default)]
pub struct Renderer {
    open: Option<OpenDocument>,
    /// For areas and lines of text.
    views: Views,
    /// For what a person changes.
    originals: Originals,
}

struct OpenDocument {
    input: InputFile,
    /// To notice that the file has changed.
    stamp: Option<Stamp>,
    document: PdfDocument<'static>,
    /// How many points one unit of each page is, which PDFium does not tell.
    units: Vec<f64>,
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws a page, 0-based, on white, with its annotations and form fields. The longest side
    /// has `max_px` pixels. The only page of an image, by its name, is the image.
    pub fn render(
        &mut self,
        input: &InputFile,
        page: u32,
        max_px: u32,
    ) -> Result<Bitmap, PdfError> {
        self.draw(input, page, 1.0, |width, height| {
            f64::from(max_px) / width.max(height)
        })
    }

    /// Like [`Renderer::render`], with some of the pieces of the page changed.
    pub fn render_with(
        &mut self,
        input: &InputFile,
        page: u32,
        max_px: u32,
        changes: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        if changes.list.is_empty() {
            return self.render(input, page, max_px);
        }
        let (at, page) = self.changed(input, page, changes)?;
        let bytes = self.views.bytes_of(at).to_vec();
        draw_page(&from_bytes(bytes)?, page, 1.0, |width, height| {
            f64::from(max_px) / width.max(height)
        })
    }

    /// Draws a page, 0-based, at this resolution.
    pub fn render_at_dpi(
        &mut self,
        input: &InputFile,
        page: u32,
        dpi: u32,
    ) -> Result<Bitmap, PdfError> {
        let unit = self.unit(input, page)?;
        self.draw(input, page, unit, |_, _| f64::from(dpi) / 72.0)
    }

    /// Draws a page, 0-based, at `dpi`, or as sharp as `max_pixels` allow when the page is
    /// too large for that. Also tells the resolution used.
    pub fn render_within(
        &mut self,
        input: &InputFile,
        page: u32,
        dpi: u32,
        max_pixels: u64,
    ) -> Result<(Bitmap, f64), PdfError> {
        let mut used = f64::from(dpi);
        let unit = self.unit(input, page)?;
        let bitmap = self.draw(input, page, unit, |width, height| {
            let scale = (f64::from(dpi) / 72.0)
                .min((max_pixels as f64 / (width * height)).sqrt())
                .min(f64::from(MAX_SIDE) / width.max(height));
            used = scale * 72.0;
            scale
        })?;
        Ok((bitmap, used))
    }

    pub fn page_count(&mut self, input: &InputFile) -> Result<u32, PdfError> {
        Ok(self.document(input)?.pages().len() as u32)
    }

    /// The points in one unit of a page. When qpdf cannot read the document, one.
    fn unit(&mut self, input: &InputFile, page: u32) -> Result<f64, PdfError> {
        self.document(input)?;
        let open = self.open.as_ref().expect("just opened");
        Ok(open.units.get(page as usize).copied().unwrap_or(1.0))
    }

    /// `scale` gives the pixels for each point from the size of the page, which has `unit` points for
    /// each of its units.
    fn draw(
        &mut self,
        input: &InputFile,
        page: u32,
        unit: f64,
        scale: impl FnOnce(f64, f64) -> f64,
    ) -> Result<Bitmap, PdfError> {
        draw_page(self.document(input)?, page, unit, scale)
    }

    /// Draws an image file upright by itself, with straight alpha where it is transparent. Its
    /// longest side has at most `max_px` pixels, and never more than its own.
    pub fn picture(&mut self, input: &InputFile, max_px: u32) -> Result<Bitmap, PdfError> {
        let failed = |error| PdfError::new(ErrorCode::RenderFailed, format!("PDFium: {error:?}"));
        let (wide, high) = images::pixels(input)?;
        let longest = wide.max(high);
        let scale = f64::from(max_px.clamp(1, MAX_SIDE).min(longest)) / f64::from(longest);
        let side = |pixels: u32| (f64::from(pixels) * scale).round().max(1.0) as u32;
        // Not kept: it is drawn once, and takes the place of the document in sight.
        let drawn = (longest as f64 * scale).ceil() as u32;
        let document = in_memory(&images::as_small_document(input, drawn)?)?;
        let page = document.pages().get(0).map_err(failed)?;
        draw_on_nothing(&page, side(wide), side(high))
    }

    /// Which layers of a page have something, 0-based.
    pub fn page_layers(&mut self, input: &InputFile, page: u32) -> Result<PageLayers, PdfError> {
        self.views.layers(input, page)
    }

    /// Opens the document for the requests about one page, unless it is open already. They do it by
    /// themselves: this is to know when it is done, because it can take longer than the page.
    pub fn open_for_areas(&mut self, input: &InputFile) -> Result<(), PdfError> {
        self.views.document(input).map(drop)
    }

    /// Draws a rectangle of a page, in one of its layers, with straight alpha. What is outside
    /// the page is transparent.
    pub fn render_area(&mut self, input: &InputFile, area: Area) -> Result<Bitmap, PdfError> {
        let drawn = self.views.render(input, area, &mut || false)?;
        Ok(drawn.expect("nobody drops it"))
    }

    /// Like [`Renderer::render_area`], but asks `dropped` before each drawing, and gives up
    /// with `None` when it says so.
    pub fn render_area_while(
        &mut self,
        input: &InputFile,
        area: Area,
        dropped: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.views.render(input, area, dropped)
    }

    /// Like [`Renderer::render_area_while`], with some of the pieces of the page changed.
    pub fn render_changed(
        &mut self,
        input: &InputFile,
        area: Area,
        changes: &PageChanges,
        dropped: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Bitmap>, PdfError> {
        if changes.list.is_empty() {
            return self.views.render(input, area, dropped);
        }
        area.check()?;
        let (at, page) = self.changed(input, area.page, changes)?;
        if dropped() {
            return Ok(None);
        }
        self.views.render_of(at, Area { page, ..area }, dropped)
    }

    fn changed(
        &mut self,
        input: &InputFile,
        page: u32,
        changes: &PageChanges,
    ) -> Result<(usize, u32), PdfError> {
        let originals = &mut self.originals;
        let make = || originals.changed(input, page, changes);
        self.views.changed(input, page, changes, make)
    }

    /// Opens the document for what a person changes, as [`Renderer::open_for_areas`].
    pub fn open_original(&mut self, input: &InputFile, page: u32) -> Result<(), PdfError> {
        if images::is_image(input) {
            return Ok(());
        }
        self.originals.open(input, page)
    }

    /// The lines of text and the images of a page, 0-based, that a person can change.
    pub fn pieces(&mut self, input: &InputFile, page: u32) -> Result<Pieces, PdfError> {
        self.originals.pieces(input, page)
    }

    /// How a line of a page is written, and what can be written in it.
    pub fn letters(&mut self, input: &InputFile, piece: PieceId) -> Result<Letters, PdfError> {
        self.originals.letters(input, piece)
    }

    /// What will not come out as expected of the changes of a page, 0-based.
    pub fn foresee(
        &mut self,
        input: &InputFile,
        page: u32,
        changes: &[Change],
    ) -> Result<Vec<Warning>, PdfError> {
        self.originals.foresee(input, page, changes)
    }

    /// One piece of a page alone, with straight alpha: see [`pdfapp_page::Piece::drawn_place`]. It has
    /// `scale` pixels in a point, or fewer for a large one.
    pub fn picture_of(
        &mut self,
        input: &InputFile,
        piece: PieceId,
        scale: f64,
    ) -> Result<Bitmap, PdfError> {
        const LONGEST: f64 = 2048.0;
        self.piece_alone(input, piece, |width, height| {
            scale.min(LONGEST / width.max(height))
        })
    }

    /// The same to keep it, with up to [`MOST_COPIED`] pixels.
    pub fn copy_of(
        &mut self,
        input: &InputFile,
        piece: PieceId,
        scale: f64,
    ) -> Result<Bitmap, PdfError> {
        self.piece_alone(input, piece, |width, height| {
            scale.min((f64::from(MOST_COPIED) / (width * height)).sqrt())
        })
    }

    /// `scale` gives the pixels in a point for its size in points.
    fn piece_alone(
        &mut self,
        input: &InputFile,
        piece: PieceId,
        scale: impl FnOnce(f64, f64) -> f64,
    ) -> Result<Bitmap, PdfError> {
        let failed = |error| PdfError::new(ErrorCode::RenderFailed, format!("PDFium: {error:?}"));
        let made = self.originals.alone(input, piece)?;
        let document = from_bytes(made.bytes)?;
        let page = document.pages().get(made.page as _).map_err(failed)?;
        let points = |units: f32| f64::from(units) * made.unit;
        let (width, height) = (points(page.width().value), points(page.height().value));
        let scale = scale(width, height);
        let side = |points: f64| (points * scale).round().max(1.0) as u32;
        draw_on_nothing(&page, side(width), side(height))
    }

    /// Where the lines of text of a page are, 0-based.
    pub fn text_lines(&mut self, input: &InputFile, page: u32) -> Result<PageText, PdfError> {
        self.views.text_lines(input, page)
    }

    /// How many times areas have drawn: what is kept is not drawn again.
    pub fn drawings(&self) -> u64 {
        self.views.drawings()
    }

    /// The bytes of the pixels of areas that are kept.
    pub fn cached_bytes(&self) -> usize {
        self.views.cached_bytes()
    }

    fn document(&mut self, input: &InputFile) -> Result<&PdfDocument<'static>, PdfError> {
        let stamp = Stamp::of(&input.path);
        let same =
            |open: &OpenDocument| stamp.is_some() && open.stamp == stamp && open.input == *input;
        if !self.open.as_ref().is_some_and(same) {
            // Closed first, so that there are never two in memory.
            self.open = None;
            let listed = Listed::read(input);
            self.open = Some(OpenDocument {
                document: load(input, listed.reading)?,
                input: input.clone(),
                stamp,
                units: listed.units,
            });
        }
        Ok(&self.open.as_ref().expect("just opened").document)
    }

    /// Whether a document is kept open.
    pub fn is_open(&self) -> bool {
        self.open.is_some() || !self.views.is_empty() || self.originals.is_open()
    }

    /// Closes the document, to free the memory and the file.
    pub fn close(&mut self) {
        self.open = None;
        self.views.clear();
        self.originals.close();
        damage::forget();
    }
}

/// See [`Renderer::draw`].
fn draw_page(
    document: &PdfDocument,
    page: u32,
    unit: f64,
    scale: impl FnOnce(f64, f64) -> f64,
) -> Result<Bitmap, PdfError> {
    let failed = |error| PdfError::new(ErrorCode::RenderFailed, format!("PDFium: {error:?}"));

    let count = document.pages().len() as u32;
    if page >= count {
        return Err(pages::out_of_range(page + 1, count));
    }
    let index = page as _;
    let mut page = document.pages().get(index).map_err(failed)?;
    // A crop box outside the page leaves nothing to show for PDFium. Like the other
    // readers, and as the size of the page is told, show the whole page then.
    if page.width().value <= 0.0 || page.height().value <= 0.0 {
        let everything = PdfRect::new_from_values(-1e6, -1e6, 1e6, 1e6);
        page.boundaries_mut().set_crop(everything).map_err(failed)?;
        drop(page);
        page = document.pages().get(index).map_err(failed)?;
    }

    // The size after the rotation of the page.
    let points = |units: f32| f64::from(units) * unit;
    let (width, height) = (points(page.width().value), points(page.height().value));
    let scale = scale(width, height);
    let side = |points: f64| (points * scale).round().max(1.0);
    let (width, height) = (side(width), side(height));
    if !(width <= f64::from(MAX_SIDE) && height <= f64::from(MAX_SIDE)) {
        return Err(PdfError::new(
            ErrorCode::RenderFailed,
            format!("{width} x {height} pixels are too many"),
        ));
    }
    let config = PdfRenderConfig::new().set_fixed_size(width as _, height as _);
    let bitmap = page.render_with_config(&config).map_err(failed)?;
    let (width, height) = (bitmap.width() as u32, bitmap.height() as u32);
    let mut rgba = bitmap.as_rgba_bytes();
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(PdfError::new(
            ErrorCode::RenderFailed,
            "an unexpected pixel format",
        ));
    }
    // The page is on white, so nothing is transparent. PDFium leaves the fourth byte at 0
    // in some formats.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
    })
}

/// Draws a whole page, with straight alpha where nothing is. What is hidden there keeps no color: a picture
/// can go to other programs, and a mask can hide something that nobody is to see.
fn draw_on_nothing(page: &PdfPage, width: u32, height: u32) -> Result<Bitmap, PdfError> {
    let failed = |error| PdfError::new(ErrorCode::RenderFailed, format!("PDFium: {error:?}"));
    let config = PdfRenderConfig::new()
        .set_fixed_size(width as _, height as _)
        .set_format(PdfBitmapFormat::BGRA)
        .set_clear_color(PdfColor::new(0, 0, 0, 0));
    let bitmap = page.render_with_config(&config).map_err(failed)?;
    let (width, height) = (bitmap.width() as u32, bitmap.height() as u32);
    let mut rgba = bitmap.as_rgba_bytes();
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        let detail = "an unexpected pixel format";
        return Err(PdfError::new(ErrorCode::RenderFailed, detail));
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            *pixel = [0; 4];
        }
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
    })
}

fn load_image(input: &InputFile) -> Result<PdfDocument<'static>, PdfError> {
    in_memory(&images::as_document(input)?)
}

fn in_memory(pdf: &QPdf) -> Result<PdfDocument<'static>, PdfError> {
    from_bytes(to_memory(pdf).map_err(|error| qpdf_error(&error))?)
}

fn from_bytes(bytes: Vec<u8>) -> Result<PdfDocument<'static>, PdfError> {
    library()?
        .load_pdf_from_byte_vec(bytes, None)
        .map_err(|error| PdfError::new(ErrorCode::RenderFailed, format!("PDFium: {error:?}")))
}

/// How PDFium has to read a document, to show the pages that the tools change.
pub(crate) enum Reading {
    AsItIs,
    /// It has as many pages as these, and PDFium must find them: it counts them by itself when the
    /// file says another number.
    Counting {
        pages: u32,
        hides_count: bool,
    },
    /// From a copy with its pages in order: PDFium would not show them all, or show them at other
    /// places.
    Copy(Vec<u8>),
}

/// What qpdf knows of the pages of a document. Nothing for an image, or when it cannot read it:
/// PDFium does by itself then.
pub(crate) struct Listed {
    /// How many points one unit of each page is, which PDFium does not tell.
    pub units: Vec<f64>,
    pub reading: Reading,
}

impl Listed {
    pub fn read(input: &InputFile) -> Listed {
        let unknown = Listed {
            units: Vec::new(),
            reading: Reading::AsItIs,
        };
        if images::is_image(input) {
            return unknown;
        }
        let report = Report::of(input, None);
        if report.is_shown_differently() {
            return Listed::in_order(input).unwrap_or(unknown);
        }
        let Some(units) = report.units.clone() else {
            return unknown;
        };
        let reading = Reading::Counting {
            pages: units.len() as u32,
            hides_count: !report.count_is_right,
        };
        Listed { units, reading }
    }

    /// With a copy. `None` when the document cannot be read.
    pub fn in_order(input: &InputFile) -> Option<Listed> {
        let pdf = open::pdf(input).ok()?;
        let units = document::pages(&pdf).ok()?;
        Some(Listed {
            units: units.iter().map(document::user_unit).collect(),
            reading: Reading::Copy(to_memory(&pdf).ok()?),
        })
    }
}

/// Opens a document for drawing. PDFium refuses some protections that are valid, such as one that
/// encrypts the pictures but not the texts, and says that the password is wrong, or needed, and
/// some files that are cut. qpdf then decides: when it opens the document, PDFium gets it whole and
/// without protection, in memory.
pub(crate) fn load(input: &InputFile, reading: Reading) -> Result<PdfDocument<'static>, PdfError> {
    let library = library()?;
    if images::is_image(input) {
        return load_image(input);
    }
    let from_copy = |copy| library.load_pdf_from_byte_vec(copy, None);
    match reading {
        Reading::AsItIs => {}
        Reading::Counting { pages, hides_count } => {
            if let Ok(document) = open::pdfium_reading(library, input, hides_count)
                && document.pages().len() as u32 == pages
            {
                return Ok(document);
            }
            // The number may be in a compressed tree, where it cannot be hidden.
            if let Some(Reading::Copy(copy)) = Listed::in_order(input).map(|listed| listed.reading)
                && let Ok(document) = from_copy(copy)
            {
                return Ok(document);
            }
        }
        Reading::Copy(copy) => {
            if let Ok(document) = from_copy(copy) {
                return Ok(document);
            }
        }
    }
    let refused = match open::pdfium(library, input) {
        Err(error)
            if matches!(
                error.code,
                ErrorCode::WrongPassword | ErrorCode::PasswordRequired | ErrorCode::DamagedPdf
            ) =>
        {
            error
        }
        other => return other,
    };
    let Ok(pdf) = open::pdf(input) else {
        return Err(refused);
    };
    let bytes = to_memory(&pdf).map_err(|_| refused.clone())?;
    // Freed before the document is read again, which takes memory too.
    drop(pdf);
    library
        .load_pdf_from_byte_vec(bytes, None)
        .map_err(|_| refused)
}

/// The document without protection.
pub(crate) fn to_memory(pdf: &QPdf) -> Result<Vec<u8>, QPdfError> {
    let mut writer = pdf.writer();
    // Streams are copied as they are: compressing them again would take seconds and several
    // times the size of a large file.
    writer
        .preserve_encryption(false)
        .compress_streams(false)
        .stream_data_mode(StreamDataMode::Preserve)
        .object_stream_mode(ObjectStreamMode::Disable);
    writer.write_to_memory()
}

/// The library, loaded the first time it is needed: most tools do without it. A process can load it only
/// once, so who draws beside the engine takes it from here.
pub fn library() -> Result<&'static Pdfium, PdfError> {
    static LIBRARY: OnceLock<Pdfium> = OnceLock::new();
    // The library can be bound only once, and the tests draw from several threads.
    static BINDING: Mutex<()> = Mutex::new(());
    let _guard = BINDING.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(library) = LIBRARY.get() {
        return Ok(library);
    }
    let unavailable = |detail| PdfError::new(ErrorCode::RendererUnavailable, detail);
    let name = Pdfium::pdfium_platform_library_name();
    let folders = library_folders();
    let path = folders
        .iter()
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            unavailable(format!(
                "no {} in {folders:?}. While developing, run: cargo xtask fetch-pdfium",
                name.display()
            ))
        })?;
    let bindings = Pdfium::bind_to_library(&path)
        .map_err(|error| unavailable(format!("{}: {error:?}", path.display())))?;
    Ok(LIBRARY.get_or_init(|| Pdfium::new(bindings)))
}

fn library_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = env::var_os(FOLDER_VARIABLE)
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let program = env::current_exe().and_then(|program| program.canonicalize());
    let Ok(program) = program else {
        return folders;
    };
    if let Some(folder) = program.parent() {
        folders.push(folder.to_owned());
        // Inside a Mac app.
        folders.push(folder.join("../Frameworks"));
    }
    // While developing, the program is somewhere inside `target`, beside `vendor`. An
    // installed program is not, so it does not go looking around the disk.
    let target = program
        .ancestors()
        .find(|folder| folder.file_name().is_some_and(|name| name == "target"));
    if let Some(repository) = target.and_then(|target| target.parent()) {
        folders.push(repository.join("vendor/pdfium"));
    }
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the whole document stays in memory while it is open: only when it is needed.
    #[test]
    fn a_copy_is_drawn_only_when_the_file_would_show_something_else() {
        let folder = tempfile::tempdir().unwrap();
        let input = InputFile::new(folder.path().join("a.pdf"));
        let good = String::from_utf8_lossy(&pdfapp_testkit::numbered(3)).into_owned();
        for (text, pages, is_wrong) in [
            (good.clone(), 3, false),
            (good.replace("/Count 3", "/Count 2"), 3, true),
            (good.replace("/Count 3", "/Count 8"), 3, true),
        ] {
            std::fs::write(&input.path, text).unwrap();
            let Reading::Counting {
                pages: found,
                hides_count,
            } = Listed::read(&input).reading
            else {
                panic!("a copy");
            };
            assert_eq!((found, hides_count), (pages, is_wrong));
            let document = open::pdfium_reading(library().unwrap(), &input, hides_count);
            assert_eq!(document.unwrap().pages().len() as u32, pages);
        }
        let missing = good.replace("/Kids [", "/Kids [null ");
        std::fs::write(&input.path, missing).unwrap();
        assert!(matches!(Listed::read(&input).reading, Reading::Copy(_)));
    }
}
