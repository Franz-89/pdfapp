//! Image files as PDF pages, and pixels as image files.
//!
//! The compressed pixels of a JPEG go into the PDF as they are and a PNG keeps its samples, so nothing
//! of the picture is lost. What the file says besides it, such as where a photo was taken, stays out.

mod jpeg;
mod plane;
mod png_source;

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use pdfapp_core::{ErrorCode, InputFile, Options, PageSize, PdfError, ToolId};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfStream};

use plane::Effort;

use crate::document;
use crate::open::{self, qpdf_error};

/// Larger images are refused: a few bytes of a hostile file can ask for gigabytes of memory.
pub(crate) const MAX_PIXELS: u64 = 200_000_000;

/// Larger files are refused before they are read. The pixels allowed above take less, also when they
/// are not compressed at all.
const MAX_FILE: u64 = 1 << 30;

/// The resolution of an image that does not tell its own, or tells a silly one.
const DEFAULT_DPI: f64 = 96.0;
const SANE_DPI: std::ops::RangeInclusive<f64> = 30.0..=4800.0;

/// The largest side of a page that PDF readers must accept, in points.
const MAX_PAGE: f64 = 14_400.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageFormat {
    #[default]
    A4,
    Letter,
    /// As large as the image at its resolution, plus the margins.
    Image,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Margin {
    #[default]
    None,
    /// 20 points, 7 mm.
    Small,
    /// 54 points, 19 mm.
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    /// As the image.
    #[default]
    Auto,
    Portrait,
    Landscape,
}

/// How an image sits on its page. The default is that of the "images to PDF" tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub format: PageFormat,
    pub margin: Margin,
    pub orientation: Orientation,
}

impl Layout {
    /// From the options `page-size`, `margin` and `orientation`, already checked.
    pub fn from_options(options: &Options) -> Self {
        Self {
            format: match options.text("page-size") {
                "letter" => PageFormat::Letter,
                "image" => PageFormat::Image,
                _ => PageFormat::A4,
            },
            margin: match options.text("margin") {
                "small" => Margin::Small,
                "large" => Margin::Large,
                _ => Margin::None,
            },
            orientation: match options.text("orientation") {
                "portrait" => Orientation::Portrait,
                "landscape" => Orientation::Landscape,
                _ => Orientation::Auto,
            },
        }
    }
}

/// What the headers of a JPEG say.
pub(crate) struct JpegInfo {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    /// The ICC profile it carries.
    pub profile: Vec<u8>,
}

/// `None` when the bytes are not a whole JPEG that can be read.
pub(crate) fn jpeg_info(bytes: &[u8]) -> Option<JpegInfo> {
    let header = jpeg::header(bytes).ok()?;
    bytes.starts_with(&[0xff, 0xd8]).then(|| JpegInfo {
        width: header.width,
        height: header.height,
        channels: header.components,
        profile: header.profile(),
    })
}

/// Width and height of a JPEG that has its pixels but not the end marker: it may be whole,
/// or cut short.
pub(crate) fn jpeg_without_end(bytes: &[u8]) -> Option<(u32, u32)> {
    let (header, ends) = jpeg::segments(bytes).ok()?;
    (!ends && bytes.starts_with(&[0xff, 0xd8])).then_some((header.width, header.height))
}

/// Whether a JPEG has lost its start, a part of its headers or its end.
pub(crate) fn jpeg_is_cut(bytes: &[u8]) -> bool {
    !bytes.starts_with(&[0xff, 0xd8])
        || match jpeg::segments(bytes) {
            Ok((_, ends)) => !ends,
            // A kind that is not handled here may be whole all the same.
            Err(error) => error.code == ErrorCode::DamagedImage,
        }
}

/// The same JPEG, carrying this ICC profile instead of its own. The pixels are not touched.
/// `None` when the profile is too large for a JPEG.
pub(crate) fn jpeg_with_profile(bytes: &[u8], profile: &[u8]) -> Option<Vec<u8>> {
    jpeg::with_profile(bytes, profile)
}

/// Whether an ICC profile is one for images with so many channels.
pub(crate) fn profile_fits(profile: &[u8], channels: u8) -> bool {
    let signature: &[u8] = match channels {
        1 => b"GRAY",
        3 => b"RGB ",
        _ => b"CMYK",
    };
    profile.len() >= 128 && &profile[16..20] == signature
}

/// A document with one page that shows the image file. Its page can be added to another
/// document with `add_page`; that document should be written as PDF 1.5 or later.
pub fn image_to_page(input: &InputFile, layout: &Layout) -> Result<QPdf, PdfError> {
    let pdf = QPdf::empty();
    add_image_page(&pdf, input, layout)?;
    Ok(pdf)
}

/// Whether a file is an image, judging by its name as everything before the worker does. For
/// looking at a file: a tool looks at the content.
pub(crate) fn is_image(input: &InputFile) -> bool {
    ToolId::ImagesToPdf.spec().accepts.path(&input.path)
}

/// The image alone on a page of its size, to look at it.
const ALONE: Layout = Layout {
    format: PageFormat::Image,
    margin: Margin::None,
    orientation: Orientation::Auto,
};

pub(crate) fn as_document(input: &InputFile) -> Result<QPdf, PdfError> {
    let pdf = QPdf::empty();
    let image = load(&pdf, &read(open::file(input)?)?, Effort::ToLook)?;
    add_page(&pdf, &image, &ALONE)?;
    Ok(pdf)
}

/// Like [`as_document`], to draw it once with the longest side of so many pixels.
pub(crate) fn as_small_document(input: &InputFile, longest: u32) -> Result<QPdf, PdfError> {
    let pdf = QPdf::empty();
    let bytes = read(open::file(input)?)?;
    let image = match Kind::of(&bytes)? {
        Kind::Png => png_source::reduced(&pdf, &bytes, longest)?,
        // PDFium reads them by itself.
        Kind::Jpeg => load(&pdf, &bytes, Effort::ToLook)?,
    };
    add_page(&pdf, &image, &ALONE)?;
    Ok(pdf)
}

/// The size of the page of [`as_document`]. Only the headers are read: unpacking the pixels of
/// a large PNG takes seconds.
pub(crate) fn size_as_document(input: &InputFile) -> Result<PageSize, PdfError> {
    let (width, height) = place(&shape(input)?, &ALONE).page;
    Ok(PageSize {
        width: width as f32,
        height: height as f32,
    })
}

/// Width and height in pixels, as seen.
pub(crate) fn pixels(input: &InputFile) -> Result<(u32, u32), PdfError> {
    let shape = shape(input)?;
    Ok(if shape.orientation >= 5 {
        (shape.height, shape.width)
    } else {
        (shape.width, shape.height)
    })
}

fn shape(input: &InputFile) -> Result<Shape, PdfError> {
    let file = open::file(input)?;
    check_file(&file)?;
    let mut file = BufReader::new(file);
    let start = file.fill_buf().map_err(|error| PdfError::reading(&error))?;
    let shape = match Kind::of(start)? {
        Kind::Png => png_source::shape(file)?,
        Kind::Jpeg => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| PdfError::reading(&error))?;
            jpeg::header(&bytes)?.shape()
        }
    };
    check_size(shape.width, shape.height)?;
    Ok(shape)
}

/// Adds at the end of `pdf` a page that shows the image file.
pub fn add_image_page(pdf: &QPdf, input: &InputFile, layout: &Layout) -> Result<(), PdfError> {
    add_opened_image_page(pdf, open::file(input)?, layout)
}

/// Like [`add_image_page`], for a file a tool has opened with [`RunCx::file`].
///
/// [`RunCx::file`]: crate::RunCx::file
pub fn add_opened_image_page(pdf: &QPdf, file: File, layout: &Layout) -> Result<(), PdfError> {
    add_page(pdf, &load(pdf, &read(file)?, Effort::ToKeep)?, layout)
}

fn add_page(pdf: &QPdf, image: &Image, layout: &Layout) -> Result<(), PdfError> {
    let placed = place(&image.shape, layout);
    let matrix = oriented(image.shape.orientation, placed.image);
    let matrix = matrix.map(number).join(" ");
    let content = format!("q {matrix} cm /Im0 Do Q\n");

    let (width, height) = placed.page;
    let page = dictionary(
        pdf,
        &format!(
            "<< /Type /Page /MediaBox [0 0 {} {}] /Resources << /XObject << >> >> >>",
            number(width),
            number(height)
        ),
    )?;
    let xobjects = page
        .get("/Resources")
        .map(QPdfDictionary::from)
        .and_then(|resources| resources.get("/XObject"))
        .map(QPdfDictionary::from)
        .ok_or_else(|| PdfError::internal("the new page has no resources"))?;
    xobjects.set("/Im0", &image.xobject);
    page.set("/Contents", pdf.new_stream(content.as_bytes()));
    pdf.add_page(page.into_indirect(), false)
        .map_err(|error| qpdf_error(&error))
}

fn check_file(file: &File) -> Result<(), PdfError> {
    let length = file
        .metadata()
        .map_err(|error| PdfError::reading(&error))?
        .len();
    if length > MAX_FILE {
        let detail = format!("an image file of {length} bytes");
        return Err(PdfError::new(ErrorCode::OutOfMemory, detail));
    }
    Ok(())
}

/// The bytes of an image file. Of another kind of file, or of one that is too large, only the start
/// is read.
pub(crate) fn read(mut file: File) -> Result<Vec<u8>, PdfError> {
    const START: u64 = 16;
    let reading = |error: std::io::Error| PdfError::reading(&error);
    check_file(&file)?;
    let mut bytes = Vec::new();
    let mut start = Read::by_ref(&mut file).take(START);
    start.read_to_end(&mut bytes).map_err(reading)?;
    Kind::of(&bytes)?;
    // It may be growing.
    file.take(MAX_FILE)
        .read_to_end(&mut bytes)
        .map_err(reading)?;
    Ok(bytes)
}

/// Where the unit square of an image goes to fill a rectangle (left, bottom, width and height), for
/// each of the EXIF orientations.
fn oriented(orientation: u16, [x, y, w, h]: [f64; 4]) -> [f64; 6] {
    match orientation {
        2 => [-w, 0.0, 0.0, h, x + w, y],
        3 => [-w, 0.0, 0.0, -h, x + w, y + h],
        4 => [w, 0.0, 0.0, -h, x, y + h],
        5 => [0.0, -h, -w, 0.0, x + w, y + h],
        6 => [0.0, -h, w, 0.0, x, y + h],
        7 => [0.0, h, w, 0.0, x, y],
        8 => [0.0, h, -w, 0.0, x + w, y],
        _ => [w, 0.0, 0.0, h, x, y],
    }
}

/// An image in a document, to draw on its pages.
#[derive(Clone)]
pub(crate) struct Embedded {
    pub xobject: QPdfObject,
    /// From the unit square of the image to the one, with y going down, where it is seen upright.
    pub upright: [f64; 6],
    /// The first version of the format with all that it needs.
    pub version: &'static str,
}

/// Puts an image in a document, from the bytes of its file.
pub(crate) fn embed(pdf: &QPdf, bytes: &[u8]) -> Result<Embedded, PdfError> {
    let image = load(pdf, bytes, Effort::ToKeep)?;
    let entries = QPdfStream::from(image.xobject.clone()).get_dictionary();
    let is_deep = entries.get("/BitsPerComponent").and_then(document::number) == Some(16.0);
    Ok(Embedded {
        upright: oriented(image.shape.orientation, [0.0, 1.0, 1.0, -1.0]),
        version: match (is_deep, entries.has("/SMask")) {
            (true, _) => "1.5",
            (false, true) => "1.4",
            (false, false) => "1.3",
        },
        xobject: image.xobject,
    })
}

/// An image ready to be drawn.
struct Image {
    xobject: QPdfObject,
    shape: Shape,
}

/// What decides the size of the page, and is told by the headers alone.
struct Shape {
    /// As stored, before the orientation.
    width: u32,
    height: u32,
    /// EXIF orientation, 1 to 8.
    orientation: u16,
    /// Horizontal and vertical, as stored, when the file tells.
    dpi: Option<(f64, f64)>,
}

fn load(pdf: &QPdf, bytes: &[u8], effort: Effort) -> Result<Image, PdfError> {
    match Kind::of(bytes)? {
        Kind::Jpeg => jpeg::load(pdf, bytes),
        Kind::Png => png_source::load(pdf, bytes, effort),
    }
}

enum Kind {
    Jpeg,
    Png,
}

impl Kind {
    /// From the first bytes of the file.
    fn of(start: &[u8]) -> Result<Kind, PdfError> {
        if start.starts_with(&[0xff, 0xd8, 0xff]) {
            Ok(Kind::Jpeg)
        } else if start.starts_with(b"\x89PNG\r\n\x1a\n") {
            Ok(Kind::Png)
        } else if start.is_empty() {
            Err(damaged("the file is empty"))
        } else {
            Err(unsupported("neither a JPEG nor a PNG file"))
        }
    }
}

fn damaged(detail: impl Into<String>) -> PdfError {
    PdfError::new(ErrorCode::DamagedImage, detail)
}

fn unsupported(detail: impl Into<String>) -> PdfError {
    PdfError::new(ErrorCode::UnsupportedImage, detail)
}

fn check_size(width: u32, height: u32) -> Result<(), PdfError> {
    if width == 0 || height == 0 {
        return Err(damaged("the image has no size"));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(PdfError::new(
            ErrorCode::OutOfMemory,
            format!("{width} x {height} pixels are too many"),
        ));
    }
    Ok(())
}

/// In points.
struct Placed {
    page: (f64, f64),
    /// Left, bottom, width, height.
    image: [f64; 4],
}

fn place(image: &Shape, layout: &Layout) -> Placed {
    let sane = image
        .dpi
        .filter(|(x, y)| SANE_DPI.contains(x) && SANE_DPI.contains(y));
    let (mut width, mut height) = (f64::from(image.width), f64::from(image.height));
    let (mut dpi_x, mut dpi_y) = sane.unwrap_or((DEFAULT_DPI, DEFAULT_DPI));
    // From here on, as seen.
    if image.orientation >= 5 {
        std::mem::swap(&mut width, &mut height);
        std::mem::swap(&mut dpi_x, &mut dpi_y);
    }
    let margin = match layout.margin {
        Margin::None => 0.0,
        Margin::Small => 20.0,
        Margin::Large => 54.0,
    };
    let landscape = match layout.orientation {
        Orientation::Auto => width / dpi_x > height / dpi_y,
        Orientation::Portrait => false,
        Orientation::Landscape => true,
    };
    let oriented = |(a, b): (f64, f64)| {
        if (a > b) == landscape { (a, b) } else { (b, a) }
    };

    let (natural, page) = match layout.format {
        PageFormat::Image => {
            let natural = (width * 72.0 / dpi_x, height * 72.0 / dpi_y);
            let shrink = ((MAX_PAGE - 2.0 * margin) / natural.0.max(natural.1)).min(1.0);
            // PDF readers refuse pages of less than 3 points.
            let side = |points: f64| (points * shrink + 2.0 * margin).max(3.0);
            let page = (side(natural.0), side(natural.1));
            (natural, oriented(page))
        }
        format => {
            // A small image is not blown up beyond its size on a screen, whatever it says.
            let natural = (
                width * 72.0 / DEFAULT_DPI,
                height * 72.0 / DEFAULT_DPI * dpi_x / dpi_y,
            );
            let paper = match format {
                PageFormat::Letter => (612.0, 792.0),
                _ => (595.276, 841.89),
            };
            (natural, oriented(paper))
        }
    };
    let scale = ((page.0 - 2.0 * margin) / natural.0)
        .min((page.1 - 2.0 * margin) / natural.1)
        .min(1.0);
    let (w, h) = (natural.0 * scale, natural.1 * scale);
    Placed {
        page,
        image: [(page.0 - w) / 2.0, (page.1 - h) / 2.0, w, h],
    }
}

/// A number as written in a PDF.
fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

pub(crate) fn object(pdf: &QPdf, source: &str) -> Result<QPdfObject, PdfError> {
    pdf.parse_object(source).map_err(|error| qpdf_error(&error))
}

fn dictionary(pdf: &QPdf, source: &str) -> Result<QPdfDictionary, PdfError> {
    object(pdf, source).map(QPdfDictionary::from)
}

/// A stream whose data is already encoded as `entries` say.
pub(crate) fn stream(pdf: &QPdf, entries: &str, data: &[u8]) -> Result<QPdfStream, PdfError> {
    let entries = dictionary(pdf, &format!("<< {entries} >>"))?;
    let stream = pdf.new_stream(data);
    let target = stream.get_dictionary();
    for key in entries.keys() {
        if let Some(value) = entries.get(&key) {
            target.set(&key, value);
        }
    }
    drop(target);
    Ok(stream)
}

/// The color space of an image with `components` channels: its profile when it has one that
/// fits, else the device space.
fn color_space(pdf: &QPdf, components: u8, profile: Option<&[u8]>) -> Result<QPdfObject, PdfError> {
    let device = match components {
        1 => "/DeviceGray",
        3 => "/DeviceRGB",
        _ => "/DeviceCMYK",
    };
    let device_space = object(pdf, device)?;
    // A profile of another kind would make readers refuse the image.
    let Some(profile) = profile.filter(|p| profile_fits(p, components)) else {
        return Ok(device_space);
    };
    let icc = stream(
        pdf,
        &format!("/N {components} /Alternate {device} /Filter /FlateDecode"),
        &deflate(profile)?,
    )?;
    let space = pdf.new_array();
    space.push(object(pdf, "/ICCBased")?);
    space.push(&icc);
    Ok(space.into())
}

pub(crate) fn deflate(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .and_then(|()| encoder.finish())
        .map_err(|error| PdfError::internal(format!("zlib: {error}")))
}

/// Pixels to be written as an image file.
pub(crate) struct Raster<'a> {
    pub width: u32,
    pub height: u32,
    /// 1 gray, 2 gray and alpha, 3 RGB, 4 RGBA.
    pub channels: u8,
    /// Bits of each sample: 8, or 16 (big-endian, only for PNG).
    pub depth: u8,
    pub data: &'a [u8],
    /// The ICC profile of the samples, only written in a PNG.
    pub profile: Option<&'a [u8]>,
}

/// Writes a JPEG, which has no alpha: `channels` is 1 or 3.
pub(crate) fn write_jpeg(
    path: &Path,
    raster: &Raster,
    quality: u8,
    dpi: Option<f64>,
) -> Result<(), PdfError> {
    use jpeg_encoder::{ColorType, Encoder, PixelDensity, PixelDensityUnit};

    let color = if raster.channels == 1 {
        ColorType::Luma
    } else {
        ColorType::Rgb
    };
    let side = |pixels: u32| {
        u16::try_from(pixels)
            .map_err(|_| PdfError::new(ErrorCode::WriteFailed, "too large for a JPEG: choose PNG"))
    };
    let (width, height) = (side(raster.width)?, side(raster.height)?);
    // Encoded in memory, so that a full disk is told apart from the other failures.
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, quality);
    if let Some(dpi) = dpi {
        let dpi = dpi.round().clamp(1.0, f64::from(u16::MAX)) as u16;
        encoder.set_density(PixelDensity {
            density: (dpi, dpi),
            unit: PixelDensityUnit::Inches,
        });
    }
    encoder
        .encode(raster.data, width, height, color)
        .map_err(|error| PdfError::new(ErrorCode::WriteFailed, format!("JPEG: {error}")))?;
    std::fs::write(path, bytes).map_err(|error| PdfError::writing(&error))
}

pub(crate) fn write_png(path: &Path, raster: &Raster, dpi: Option<f64>) -> Result<(), PdfError> {
    let failed =
        |error: png::EncodingError| PdfError::new(ErrorCode::WriteFailed, format!("PNG: {error}"));
    let mut bytes = Vec::new();
    let mut info = png::Info::with_size(raster.width, raster.height);
    info.icc_profile = raster.profile.map(Into::into);
    let mut encoder = png::Encoder::with_info(&mut bytes, info).map_err(failed)?;
    encoder.set_color(match raster.channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    });
    encoder.set_depth(if raster.depth == 16 {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    });
    encoder.set_compression(png::Compression::Balanced);
    if let Some(dpi) = dpi {
        let per_meter = ((dpi / 0.0254).round() as u32).max(1);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: per_meter,
            yppu: per_meter,
            unit: png::Unit::Meter,
        }));
    }
    let mut writer = encoder.write_header().map_err(failed)?;
    writer.write_image_data(raster.data).map_err(failed)?;
    writer.finish().map_err(failed)?;
    std::fs::write(path, bytes).map_err(|error| PdfError::writing(&error))
}
