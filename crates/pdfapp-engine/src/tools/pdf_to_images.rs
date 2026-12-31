//! Turns pages into images, or extracts the images in a document.

use std::collections::HashSet;
use std::io::{Cursor, Read};

use flate2::read::ZlibDecoder;
use pdfapp_core::{ErrorCode, InputFile, Notice, PdfError, Suffix};
use pdfium_render::prelude::{PdfColor, PdfRenderConfig};
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use crate::document;
use crate::images::{self, Raster};
use crate::open::qpdf_error;
use crate::render::{self, Renderer};
use crate::run::{Produced, RunCx, Tool};

/// A page larger than this at the chosen resolution is drawn less sharp: each pixel takes 8
/// bytes while drawing. A1 at 300 dpi still fits.
const MAX_PAGE_PIXELS: u64 = 72_000_000;

const PAGE_QUALITY: u8 = 90;
/// For images that have to be encoded again: little is lost.
const EXTRACTED_QUALITY: u8 = 92;

pub struct PdfToImages;

impl Tool for PdfToImages {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        if cx.options().text("mode") == "embedded" {
            extract(cx)
        } else {
            draw_pages(cx)
        }
    }
}

fn draw_pages(cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
    let jpeg = cx.options().text("format") == "jpg";
    let dpi: u32 = cx
        .options()
        .text("dpi")
        .parse()
        .expect("the catalogue has only numbers");

    // The renderer repairs a damaged document without a word; this tells the person. Its own
    // errors are those that count.
    let _ = cx.open(0);
    let input = cx.input();
    let mut renderer = Renderer::new();
    // Also with a span: opens the document before the time of the first page starts.
    let count = renderer.page_count(input)?;
    let pages = cx.page_span().unwrap_or(0..count);
    if pages.is_empty() {
        return Err(PdfError::new(ErrorCode::EmptyPdf, "no pages"));
    }
    let total = pages.len() as u32;
    let mut produced = Vec::new();
    let mut reduced = 0;
    // From here on each page has a limited time: see `ToolSpec::draws_pages`.
    cx.progress(0, total);
    for (done, page) in (1..).zip(pages) {
        let (bitmap, used) = renderer.render_within(input, page, dpi, MAX_PAGE_PIXELS)?;
        if used < f64::from(dpi) - 0.01 {
            reduced += 1;
        }
        // The page is on white: the fourth channel says nothing.
        let mut rgb = bitmap.rgba;
        drop_alpha(&mut rgb);
        let raster = Raster {
            width: bitmap.width,
            height: bitmap.height,
            channels: 3,
            depth: 8,
            data: &rgb,
            profile: None,
        };
        let ext = if jpeg { "jpg" } else { "png" };
        let temp = cx.temp_out(ext);
        if jpeg {
            images::write_jpeg(&temp, &raster, PAGE_QUALITY, Some(used))?;
        } else {
            images::write_png(&temp, &raster, Some(used))?;
        }
        produced.push(Produced {
            temp,
            suffix: Suffix::Page(page + 1),
            ext,
            pages: None,
        });
        cx.progress(done, total);
    }
    if reduced > 0 {
        cx.notice(Notice::ResolutionReduced(reduced));
    }
    Ok(produced)
}

/// Turns RGBA into RGB in place, so that a large page is not held twice.
fn drop_alpha(pixels: &mut Vec<u8>) {
    let count = pixels.len() / 4;
    for index in 1..count {
        pixels.copy_within(index * 4..index * 4 + 3, index * 3);
    }
    pixels.truncate(count * 3);
}

fn extract(cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
    let input = cx.input();
    let pdf = cx.open(0)?;
    let found = embedded_images(&pdf)?;
    if found.images.is_empty() && found.omitted == 0 {
        return Err(PdfError::new(ErrorCode::NoImages, "no image"));
    }

    let total = found.images.len() as u32;
    let mut produced = Vec::new();
    let mut reasons = Vec::new();
    for (done, image) in (1..).zip(&found.images) {
        match Extracted::from(image, input)? {
            Ok(extracted) => {
                let ext = extracted.ext();
                let temp = cx.temp_out(ext);
                extracted.write(&temp)?;
                produced.push(Produced {
                    temp,
                    suffix: Suffix::Image(produced.len() as u32 + 1),
                    ext,
                    pages: None,
                });
            }
            Err(reason) => reasons.push(reason),
        }
        cx.progress(done, total);
    }
    let skipped = reasons.len() as u32 + found.omitted;
    if produced.is_empty() {
        let too_large = found.omitted == 0 && reasons.iter().all(|r| *r == Skip::TooLarge);
        let code = if reasons.contains(&Skip::Damaged) {
            ErrorCode::DamagedImage
        } else if too_large {
            ErrorCode::OutOfMemory
        } else {
            ErrorCode::UnsupportedPdf
        };
        let detail = format!("none of the {skipped} images can be extracted");
        return Err(PdfError::new(code, detail));
    }
    if skipped > 0 {
        cx.notice(Notice::ImagesSkipped(skipped));
    }
    Ok(produced)
}

/// The images drawn by the pages and their annotations, each once, in the order of the pages.
/// Masks of other images are not listed: they are not images of their own.
fn embedded_images(pdf: &QPdf) -> Result<Search, PdfError> {
    let mut search = Search::default();
    for page in document::pages(pdf)? {
        if let Some(contents) = page.get("/Contents") {
            match document::array(contents.clone()) {
                // The streams of a page are one text, cut anywhere between two words.
                Some(parts) => {
                    let text: Vec<u8> = parts.iter().flat_map(decoded).collect();
                    search.omitted += inline_images(&text);
                }
                None => search.omitted += inline_images(&decoded(contents)),
            }
        }
        if let Some(resources) = document::inherited(&page, "/Resources") {
            search.resources(resources, 0);
        }
        let annotations = page.get("/Annots").and_then(document::array);
        for annotation in annotations.iter().flat_map(|list| list.iter()) {
            let appearance = document::dict(annotation)
                .and_then(|a| a.get("/AP"))
                .and_then(document::dict)
                .and_then(|a| a.get("/N"));
            match appearance {
                // One appearance, or one for each state of a button.
                Some(states) if states.get_type() == QPdfObjectType::Dictionary => {
                    let states = QPdfDictionary::from(states);
                    for state in states.keys() {
                        if let Some(state) = states.get(&state) {
                            search.xobject(state, 0);
                        }
                    }
                }
                Some(appearance) => search.xobject(appearance, 0),
                None => {}
            }
        }
    }
    // Also in a resource list, a mask of another image is only a mask.
    let masks: HashSet<_> = search
        .images
        .iter()
        .flat_map(|image| {
            let dictionary = image.get_dictionary();
            ["/SMask", "/Mask"].map(|key| dictionary.get(key).filter(is_stream).map(identity))
        })
        .flatten()
        .collect();
    let is_mask = |image: &QPdfStream| masks.contains(&identity(image.as_object().clone()));
    search.images.retain(|image| !is_mask(image));
    // A stencil that masks nothing is painted on the page, but has no colors of its own.
    search.omitted += search.stencils.iter().filter(|s| !is_mask(s)).count() as u32;
    Ok(search)
}

#[derive(Default)]
struct Search {
    seen: HashSet<(u32, u32)>,
    images: Vec<QPdfStream>,
    stencils: Vec<QPdfStream>,
    /// Images that are not extracted: those written inside the drawing instructions, and
    /// stencils painted on a page.
    omitted: u32,
}

impl Search {
    fn resources(&mut self, resources: QPdfObject, depth: u32) {
        let xobjects = document::dict(resources)
            .and_then(|r| r.get("/XObject"))
            .and_then(document::dict);
        let Some(xobjects) = xobjects else {
            return;
        };
        for name in xobjects.keys() {
            if let Some(xobject) = xobjects.get(&name) {
                self.xobject(xobject, depth);
            }
        }
    }

    fn xobject(&mut self, object: QPdfObject, depth: u32) {
        /// Forms inside forms; a damaged document can make them endless.
        const DEEPEST: u32 = 32;
        if !is_stream(&object) || !self.seen.insert(identity(object.clone())) {
            return;
        }
        let stream = QPdfStream::from(object);
        let dictionary = stream.get_dictionary();
        match name(dictionary.get("/Subtype")).as_deref() {
            Some("/Image") => {
                let stencil = flag(&dictionary, "/ImageMask");
                drop(dictionary);
                if stencil {
                    self.stencils.push(stream);
                } else {
                    self.images.push(stream);
                }
            }
            Some("/Form") if depth < DEEPEST => {
                self.omitted += inline_images(&decoded(stream.as_object().clone()));
                if let Some(resources) = dictionary.get("/Resources") {
                    self.resources(resources, depth + 1);
                }
            }
            _ => {}
        }
    }
}

/// The text of a content stream, empty when it cannot be read.
fn decoded(stream: QPdfObject) -> Vec<u8> {
    if !is_stream(&stream) {
        return Vec::new();
    }
    let data = QPdfStream::from(stream).get_data(StreamDecodeLevel::Generalized);
    let mut text = data.map(|data| data.as_ref().to_vec()).unwrap_or_default();
    text.push(b'\n');
    text
}

/// How many images are written inside the drawing instructions, between `BI` and `EI`. Those
/// words in a text or a comment do not count.
fn inline_images(content: &[u8]) -> u32 {
    let space = |byte: u8| b"\0\t\n\x0c\r ".contains(&byte);
    let regular = |byte: u8| !space(byte) && !b"()<>[]{}/%".contains(&byte);
    let mut count = 0;
    let mut at = 0;
    while let Some(&byte) = content.get(at) {
        at += 1;
        match byte {
            b'%' => {
                while content.get(at).is_some_and(|&b| b != b'\n' && b != b'\r') {
                    at += 1;
                }
            }
            b'(' => {
                let mut open = 1;
                while open > 0 && at < content.len() {
                    match content[at] {
                        b'\\' => at += 1,
                        b'(' => open += 1,
                        b')' => open -= 1,
                        _ => {}
                    }
                    at += 1;
                }
            }
            // A name may be called BI.
            b'/' => {
                while content.get(at).is_some_and(|&b| regular(b)) {
                    at += 1;
                }
            }
            byte if regular(byte) => {
                let start = at - 1;
                while content.get(at).is_some_and(|&b| regular(b)) {
                    at += 1;
                }
                if &content[start..at] == b"BI" {
                    count += 1;
                    // The pixels can be any bytes: skip to the closing word.
                    let end = content[at..]
                        .windows(3)
                        .position(|w| space(w[0]) && &w[1..] == b"EI");
                    at = end.map_or(content.len(), |end| at + end + 3);
                }
            }
            _ => {}
        }
    }
    count
}

fn is_stream(object: &QPdfObject) -> bool {
    object.get_type() == QPdfObjectType::Stream
}

fn identity(object: QPdfObject) -> (u32, u32) {
    (object.get_id(), object.get_generation())
}

fn name(object: Option<QPdfObject>) -> Option<String> {
    object
        .filter(|o| o.get_type() == QPdfObjectType::Name)
        .map(|o| o.as_name())
}

fn flag(dictionary: &QPdfDictionary, key: &str) -> bool {
    dictionary.get(key).is_some_and(|value| {
        value.get_type() == QPdfObjectType::Boolean && value.to_string() == "true"
    })
}

/// Why an image is not extracted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skip {
    Damaged,
    TooLarge,
    /// A compression or color space that nothing here reads.
    Unsupported,
}

/// An image of the document, ready to be written.
enum Extracted {
    /// A large image, already a PNG file.
    Png(Vec<u8>),
    /// The very bytes in the document, at most with its color profile added.
    Jpeg(Vec<u8>),
    Pixels {
        width: u32,
        height: u32,
        channels: u8,
        depth: u8,
        data: Vec<u8>,
        profile: Option<Vec<u8>>,
        /// The document had it compressed with losses.
        lossy: bool,
    },
}

impl Extracted {
    /// The inner error tells why the image is left out.
    fn from(image: &QPdfStream, input: &InputFile) -> Result<Result<Self, Skip>, PdfError> {
        let dictionary = image.get_dictionary();
        let side = |key| {
            let value = dictionary.get(key).and_then(document::number)?;
            (value >= 1.0 && value <= f64::from(u32::MAX)).then_some(value as u32)
        };
        let (Some(width), Some(height)) = (side("/Width"), side("/Height")) else {
            return Ok(Err(Skip::Damaged));
        };
        // Copying a JPEG takes no memory for its pixels, so the limits come after.
        if let Ok(data) = image.get_data(StreamDecodeLevel::None)
            && let Some(jpeg) = plain_jpeg(&dictionary, data.as_ref(), width, height)
        {
            return Ok(Ok(Extracted::Jpeg(jpeg)));
        }
        let soft = dictionary
            .get("/SMask")
            .filter(is_stream)
            .map(QPdfStream::from);
        let stencil = dictionary
            .get("/Mask")
            .filter(is_stream)
            .map(QPdfStream::from);
        let fits = width.max(height) <= render::MAX_SIDE
            && u64::from(width) * u64::from(height) <= MAX_PAGE_PIXELS;
        if !fits {
            return large_png(image, width, height);
        }
        for checked in [Some(image), soft.as_ref(), stencil.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Err(reason) = complete(checked) {
                return Ok(Err(reason));
            }
        }
        let lossy = filters(&dictionary)
            .iter()
            .any(|f| f == "/DCTDecode" || f == "/JPXDecode");
        drop(dictionary);

        if let Some(deep) = deep(input, image, soft.as_ref(), width, height)? {
            return Ok(Ok(deep));
        }
        let Some(mut pixels) = draw(input, image, width, height)? else {
            return Ok(Err(Skip::Unsupported));
        };
        if let Some(mask) = soft {
            // Drawn as an image of its own: its gray levels are the transparency. Its size
            // may differ; it covers the same square.
            let Some(levels) = draw(input, &mask, width, height)? else {
                return Ok(Err(Skip::Unsupported));
            };
            for (pixel, level) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(levels.as_chunks::<4>().0)
            {
                pixel[3] = level[0];
            }
        }
        let (channels, data) = narrowest(&pixels);
        Ok(Ok(Extracted::Pixels {
            width,
            height,
            channels,
            depth: 8,
            data,
            profile: None,
            lossy,
        }))
    }

    fn ext(&self) -> &'static str {
        match self {
            Extracted::Jpeg(_) => "jpg",
            // JPEG has no transparency and only 8 bits.
            Extracted::Pixels {
                lossy,
                channels,
                depth: 8,
                ..
            } if *lossy && (*channels == 1 || *channels == 3) => "jpg",
            Extracted::Pixels { .. } | Extracted::Png(_) => "png",
        }
    }

    fn write(&self, path: &std::path::Path) -> Result<(), PdfError> {
        match self {
            Extracted::Jpeg(bytes) | Extracted::Png(bytes) => {
                std::fs::write(path, bytes).map_err(|error| PdfError::writing(&error))
            }
            Extracted::Pixels {
                width,
                height,
                channels,
                depth,
                data,
                profile,
                ..
            } => {
                let raster = Raster {
                    width: *width,
                    height: *height,
                    channels: *channels,
                    depth: *depth,
                    data,
                    profile: profile.as_deref(),
                };
                if self.ext() == "jpg" {
                    images::write_jpeg(path, &raster, EXTRACTED_QUALITY, None)
                } else {
                    images::write_png(path, &raster, None)
                }
            }
        }
    }
}

/// Whether all the pixels are there. PDFium draws what it finds and says nothing, so damaged
/// data would give a black or half image. The compressions of faxes and JPEG 2000 cannot be
/// checked here.
fn complete(image: &QPdfStream) -> Result<(), Skip> {
    let dictionary = image.get_dictionary();
    let filters = filters(&dictionary);
    let unchecked = ["/CCITTFaxDecode", "/JBIG2Decode", "/JPXDecode"];
    if filters.iter().any(|f| unchecked.contains(&f.as_str())) {
        return Ok(());
    }
    let known = [
        "/FlateDecode",
        "/LZWDecode",
        "/ASCII85Decode",
        "/ASCIIHexDecode",
        "/RunLengthDecode",
        "/DCTDecode",
    ];
    if !filters.iter().all(|f| known.contains(&f.as_str())) {
        return Err(Skip::Unsupported);
    }
    if filters.last().is_some_and(|f| f == "/DCTDecode") {
        // A JPEG tells its own size, which readers follow even when the document says
        // another.
        return whole_jpeg(image, filters.len() - 1);
    }
    let number = |key| dictionary.get(key).and_then(document::number);
    let (Some(width), Some(height)) = (number("/Width"), number("/Height")) else {
        return Err(Skip::Damaged);
    };
    let (channels, bits) = if flag(&dictionary, "/ImageMask") {
        (1, 1)
    } else {
        let Some(channels) = dictionary.get("/ColorSpace").and_then(channels) else {
            return Err(Skip::Unsupported);
        };
        let Some(bits) = number("/BitsPerComponent") else {
            return Err(Skip::Damaged);
        };
        (u64::from(channels), bits as u64)
    };
    let needed = (width as u64 * channels * bits).div_ceil(8) * height as u64;
    let data = image.get_data(StreamDecodeLevel::All);
    if data.is_ok_and(|data| data.len() as u64 >= needed) {
        Ok(())
    } else {
        Err(Skip::Damaged)
    }
}

/// Checks a JPEG that is behind `outer` other filters.
fn whole_jpeg(image: &QPdfStream, outer: usize) -> Result<(), Skip> {
    let scratch = QPdf::empty();
    let bytes = if outer == 0 {
        image.get_data(StreamDecodeLevel::None)
    } else {
        // Without the last filter, what is left decodes to the JPEG.
        let copy = QPdfStream::from(scratch.copy_from_foreign(image));
        let dictionary = copy.get_dictionary();
        let list = dictionary.get("/Filter").and_then(document::array);
        let kept = scratch.new_array();
        for filter in list.iter().flat_map(|list| list.iter()).take(outer) {
            kept.push(filter);
        }
        dictionary.set("/Filter", &kept);
        dictionary.remove("/DecodeParms");
        drop(dictionary);
        // Its data is read only when the document is written.
        let Ok(written) = written_alone(&scratch, &copy) else {
            return Err(Skip::Damaged);
        };
        return check_jpeg(&written);
    };
    match bytes {
        Ok(bytes) => check_jpeg(bytes.as_ref()),
        Err(_) => Err(Skip::Damaged),
    }
}

/// The data of a stream copied from another document, without its outer filters.
fn written_alone(scratch: &QPdf, copy: &QPdfStream) -> Result<Vec<u8>, PdfError> {
    let page = scratch
        .parse_object("<< /Type /Page /MediaBox [0 0 3 3] >>")
        .map_err(|error| qpdf_error(&error))?;
    let page = QPdfDictionary::from(page);
    page.set("/Held", copy);
    scratch
        .add_page(page.into_indirect(), false)
        .map_err(|error| qpdf_error(&error))?;
    let bytes = scratch
        .writer()
        .write_to_memory()
        .map_err(|error| qpdf_error(&error))?;
    let written = QPdf::read_from_memory(bytes).map_err(|error| qpdf_error(&error))?;
    let held = written
        .get_page(0)
        .and_then(|page| page.get("/Held"))
        .ok_or_else(|| PdfError::internal("the stream was lost"))?;
    let data = QPdfStream::from(held)
        .get_data(StreamDecodeLevel::Generalized)
        .map_err(|error| qpdf_error(&error))?;
    Ok(data.as_ref().to_vec())
}

/// Some programs forget the end marker of a JPEG. Such a file is accepted when, with the
/// marker added, the decoder finds all its pixels: it refuses a JPEG that is cut short.
fn check_jpeg(bytes: &[u8]) -> Result<(), Skip> {
    let fits = |width: u32, height: u32| u64::from(width) * u64::from(height) <= MAX_PAGE_PIXELS;
    if let Some(jpeg) = images::jpeg_info(bytes) {
        return if fits(jpeg.width, jpeg.height) {
            Ok(())
        } else {
            Err(Skip::TooLarge)
        };
    }
    let (width, height) = images::jpeg_without_end(bytes).ok_or(Skip::Damaged)?;
    if !fits(width, height) {
        return Err(Skip::TooLarge);
    }
    let pdf = QPdf::empty();
    let ended = [bytes, &[0xff, 0xd9]].concat();
    let stream = pdf.new_stream(&ended);
    stream
        .get_dictionary()
        .set("/Filter", pdf.new_name("/DCTDecode"));
    match stream.get_data(StreamDecodeLevel::All) {
        Ok(_) => Ok(()),
        Err(_) => Err(Skip::Damaged),
    }
}

/// An image too large to be drawn. The plain ones, 8-bit gray or RGB compressed with Flate,
/// such as those made from a PNG, are turned into a PNG a row at a time.
fn large_png(
    image: &QPdfStream,
    width: u32,
    height: u32,
) -> Result<Result<Extracted, Skip>, PdfError> {
    if u64::from(width) * u64::from(height) > images::MAX_PIXELS {
        return Ok(Err(Skip::TooLarge));
    }
    let dictionary = image.get_dictionary();
    let Some(space) = dictionary.get("/ColorSpace") else {
        return Ok(Err(Skip::TooLarge));
    };
    let device = matches!(
        name(Some(space.clone())).as_deref(),
        Some("/DeviceGray" | "/DeviceRGB")
    );
    let profile = icc_profile(&space);
    let colors = channels(space);
    let soft = dictionary
        .get("/SMask")
        .filter(is_stream)
        .map(QPdfStream::from);
    let (Some(colors @ (1 | 3)), true, None) =
        (colors, device || profile.is_some(), dictionary.get("/Mask"))
    else {
        return Ok(Err(Skip::TooLarge));
    };
    let Some(mut color) = Rows::new(image, width, height, colors) else {
        return Ok(Err(Skip::TooLarge));
    };
    let mut mask = match &soft {
        Some(soft) => match Rows::new(soft, width, height, 1) {
            Some(rows) => Some(rows),
            None => return Ok(Err(Skip::TooLarge)),
        },
        None => None,
    };

    let failed =
        |error: png::EncodingError| PdfError::new(ErrorCode::WriteFailed, format!("PNG: {error}"));
    let mut bytes = Vec::new();
    let mut info = png::Info::with_size(width, height);
    info.icc_profile = profile
        .filter(|p| images::profile_fits(p, colors))
        .map(Into::into);
    let mut encoder = png::Encoder::with_info(&mut bytes, info).map_err(failed)?;
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_color(match (colors, mask.is_some()) {
        (1, false) => png::ColorType::Grayscale,
        (1, true) => png::ColorType::GrayscaleAlpha,
        (_, false) => png::ColorType::Rgb,
        (_, true) => png::ColorType::Rgba,
    });
    let mut writer = encoder.write_header().map_err(failed)?;
    let mut stream = writer.stream_writer().map_err(failed)?;
    let mut joined = Vec::new();
    for _ in 0..height {
        let Some(row) = color.next() else {
            return Ok(Err(Skip::Damaged));
        };
        let row = match &mut mask {
            Some(mask) => {
                let Some(levels) = mask.next() else {
                    return Ok(Err(Skip::Damaged));
                };
                joined.clear();
                for (pixel, level) in row.chunks_exact(colors.into()).zip(levels) {
                    joined.extend_from_slice(pixel);
                    joined.push(*level);
                }
                &joined
            }
            None => row,
        };
        std::io::Write::write_all(&mut stream, row)
            .map_err(|error| PdfError::new(ErrorCode::WriteFailed, format!("PNG: {error}")))?;
    }
    stream.finish().map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(Ok(Extracted::Png(bytes)))
}

/// The rows of a Flate image of 8 bits, decompressed one at a time.
struct Rows {
    data: ZlibDecoder<Cursor<Vec<u8>>>,
    /// Whether each row starts with the number of a PNG filter.
    filtered: bool,
    pixel: usize,
    above: Vec<u8>,
    row: Vec<u8>,
}

impl Rows {
    /// `None` when the image is not of this kind.
    fn new(image: &QPdfStream, width: u32, height: u32, colors: u8) -> Option<Rows> {
        let dictionary = image.get_dictionary();
        let number = |key| dictionary.get(key).and_then(document::number);
        let plain = number("/Width") == Some(width.into())
            && number("/Height") == Some(height.into())
            && number("/BitsPerComponent") == Some(8.0)
            && dictionary.get("/Decode").is_none()
            && filters(&dictionary) == ["/FlateDecode"];
        if !plain {
            return None;
        }
        let predictor = dictionary
            .get("/DecodeParms")
            .and_then(document::dict)
            .and_then(|parms| parms.get("/Predictor"))
            .and_then(document::number)
            .unwrap_or(1.0);
        // The other predictor, of TIFF, is not worth it.
        if predictor != 1.0 && predictor < 10.0 {
            return None;
        }
        let data = image.get_data(StreamDecodeLevel::None).ok()?;
        let length = width as usize * usize::from(colors);
        Some(Rows {
            data: ZlibDecoder::new(Cursor::new(data.as_ref().to_vec())),
            filtered: predictor >= 10.0,
            pixel: colors.into(),
            above: vec![0; length],
            row: vec![0; length],
        })
    }

    /// `None` when the data ends or is damaged.
    fn next(&mut self) -> Option<&[u8]> {
        std::mem::swap(&mut self.above, &mut self.row);
        let mut filter = [0];
        if self.filtered {
            self.data.read_exact(&mut filter).ok()?;
        }
        self.data.read_exact(&mut self.row).ok()?;
        unfilter(filter[0], self.pixel, &self.above, &mut self.row)?;
        Some(&self.row)
    }
}

/// Undoes a PNG row filter in place.
fn unfilter(filter: u8, pixel: usize, above: &[u8], row: &mut [u8]) -> Option<()> {
    for at in 0..row.len() {
        let left = if at >= pixel { row[at - pixel] } else { 0 };
        let up = above[at];
        let corner = if at >= pixel { above[at - pixel] } else { 0 };
        let predicted = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => {
                let guess = i16::from(left) + i16::from(up) - i16::from(corner);
                let off = |value: u8| (guess - i16::from(value)).abs();
                if off(left) <= off(up) && off(left) <= off(corner) {
                    left
                } else if off(up) <= off(corner) {
                    up
                } else {
                    corner
                }
            }
            _ => return None,
        };
        row[at] = row[at].wrapping_add(predicted);
    }
    Some(())
}

/// The samples of each pixel in a color space.
fn channels(space: QPdfObject) -> Option<u8> {
    if let Some(device) = name(Some(space.clone())) {
        return match device.as_str() {
            "/DeviceGray" => Some(1),
            "/DeviceRGB" => Some(3),
            "/DeviceCMYK" => Some(4),
            _ => None,
        };
    }
    let space = document::array(space)?;
    match name(space.get(0)).as_deref()? {
        "/CalGray" | "/Indexed" | "/Separation" => Some(1),
        "/CalRGB" | "/Lab" => Some(3),
        "/ICCBased" => {
            let profile = space.get(1).filter(is_stream)?;
            let profile = QPdfStream::from(profile).get_dictionary();
            Some(profile.get("/N").and_then(document::number)? as u8)
        }
        "/DeviceN" => {
            let names = space.get(1).and_then(document::array)?;
            u8::try_from(names.len()).ok()
        }
        _ => channels(space.get(0)?),
    }
}

/// The ICC profile of a color space that has one.
fn icc_profile(space: &QPdfObject) -> Option<Vec<u8>> {
    let space = document::array(space.clone())?;
    if name(space.get(0)).as_deref() != Some("/ICCBased") {
        return None;
    }
    let profile = QPdfStream::from(space.get(1).filter(is_stream)?);
    let data = profile.get_data(StreamDecodeLevel::Generalized).ok()?;
    Some(data.as_ref().to_vec())
}

/// Gray and RGB images of 16 bits, with all their bits: drawing them would leave 8. `None`
/// for the others, and for the rare ones that change their values.
fn deep(
    input: &InputFile,
    image: &QPdfStream,
    soft: Option<&QPdfStream>,
    width: u32,
    height: u32,
) -> Result<Option<Extracted>, PdfError> {
    let dictionary = image.get_dictionary();
    let number = |key| dictionary.get(key).and_then(document::number);
    if number("/BitsPerComponent") != Some(16.0) || dictionary.get("/Decode").is_some() {
        return Ok(None);
    }
    let Some(space) = dictionary.get("/ColorSpace") else {
        return Ok(None);
    };
    let device = matches!(
        name(Some(space.clone())).as_deref(),
        Some("/DeviceGray" | "/DeviceRGB")
    );
    let profile = icc_profile(&space);
    let Some(colors @ (1 | 3)) = channels(space) else {
        return Ok(None);
    };
    let profile = profile.filter(|p| images::profile_fits(p, colors));
    let key: Option<Vec<u16>> = match dictionary.get("/Mask") {
        Some(mask) => {
            let Some(ranges) = document::array(mask) else {
                return Ok(None);
            };
            let ranges = ranges.iter().filter_map(document::number);
            Some(ranges.map(|value| value as u16).collect())
        }
        None => None,
    };
    if !device && profile.is_none() {
        return Ok(None);
    }
    let Ok(samples) = image.get_data(StreamDecodeLevel::All) else {
        return Ok(None);
    };
    let count = width as usize * height as usize;
    let stride = usize::from(colors) * 2;
    let Some(samples) = samples.as_ref().get(..count * stride) else {
        return Ok(None);
    };

    // Two bytes of transparency for each pixel.
    let alpha: Option<Vec<u8>> = if let Some(mask) = soft {
        let levels = mask.get_dictionary();
        let number = |key| levels.get(key).and_then(document::number);
        let same = number("/Width") == Some(width.into())
            && number("/Height") == Some(height.into())
            && number("/BitsPerComponent") == Some(16.0)
            && levels.get("/Decode").is_none();
        if same {
            let Ok(data) = mask.get_data(StreamDecodeLevel::All) else {
                return Ok(None);
            };
            data.as_ref().get(..count * 2).map(<[u8]>::to_vec)
        } else {
            let Some(drawn) = draw(input, mask, width, height)? else {
                return Ok(None);
            };
            let pixels = drawn.as_chunks::<4>().0;
            Some(pixels.iter().flat_map(|p| [p[0], p[0]]).collect())
        }
    } else {
        key.map(|ranges| {
            let keyed = |pixel: &[u8]| {
                pixel
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(ranges.as_chunks::<2>().0)
                    .all(|(sample, [low, high])| {
                        (*low..=*high).contains(&u16::from_be_bytes(*sample))
                    })
            };
            samples
                .chunks_exact(stride)
                .flat_map(|pixel| if keyed(pixel) { [0; 2] } else { [255; 2] })
                .collect()
        })
    };
    let (channels, data) = match alpha {
        Some(alpha) => {
            let pixels = samples.chunks_exact(stride).zip(alpha.as_chunks::<2>().0);
            let data = pixels.flat_map(|(color, alpha)| color.iter().chain(alpha).copied());
            (colors + 1, data.collect())
        }
        None => (colors, samples.to_vec()),
    };
    Ok(Some(Extracted::Pixels {
        width,
        height,
        channels,
        depth: 16,
        data,
        profile,
        lossy: false,
    }))
}

fn filters(dictionary: &QPdfDictionary) -> Vec<String> {
    let Some(filter) = dictionary.get("/Filter") else {
        return Vec::new();
    };
    let names: Vec<String> = match document::array(filter.clone()) {
        Some(list) => list.iter().filter_map(|f| name(Some(f))).collect(),
        None => name(Some(filter)).into_iter().collect(),
    };
    // Some programs use the short names meant for images inside the drawing instructions.
    let full = |name: String| match name.as_str() {
        "/Fl" => "/FlateDecode".to_owned(),
        "/LZW" => "/LZWDecode".to_owned(),
        "/A85" => "/ASCII85Decode".to_owned(),
        "/AHx" => "/ASCIIHexDecode".to_owned(),
        "/RL" => "/RunLengthDecode".to_owned(),
        "/DCT" => "/DCTDecode".to_owned(),
        "/CCF" => "/CCITTFaxDecode".to_owned(),
        _ => name,
    };
    names.into_iter().map(full).collect()
}

/// The bytes of the stream, when they are a JPEG that every program shows as the document
/// does: gray or RGB, without masks or changes of its values. When the document has a color
/// profile that the JPEG lacks, it is added to the JPEG.
fn plain_jpeg(
    dictionary: &QPdfDictionary,
    data: &[u8],
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let changed = ["/SMask", "/Mask", "/Decode", "/DecodeParms"]
        .iter()
        .any(|key| dictionary.get(key).is_some());
    if changed || filters(dictionary) != ["/DCTDecode"] {
        return None;
    }
    let jpeg = images::jpeg_info(data)?;
    if (jpeg.width, jpeg.height) != (width, height) || !matches!(jpeg.channels, 1 | 3) {
        return None;
    }
    let space = dictionary.get("/ColorSpace")?;
    let profile = match name(Some(space.clone())).as_deref() {
        Some("/DeviceGray") if jpeg.channels == 1 => None,
        Some("/DeviceRGB") if jpeg.channels == 3 => None,
        // The calibrated spaces have no place in a JPEG: they are converted.
        _ if channels(space.clone()) == Some(jpeg.channels) => Some(icc_profile(&space)?),
        _ => return None,
    };
    match profile {
        // A profile that does not fit is ignored by PDF readers too.
        Some(profile)
            if images::profile_fits(&profile, jpeg.channels) && profile != jpeg.profile =>
        {
            images::jpeg_with_profile(data, &profile)
        }
        _ => Some(data.to_vec()),
    }
}

/// Lets PDFium, which knows every filter and color space of PDF, draw the image alone on a
/// page of its size. Returns RGBA, or `None` when it cannot be drawn.
fn draw(
    input: &InputFile,
    image: &QPdfStream,
    width: u32,
    height: u32,
) -> Result<Option<Vec<u8>>, PdfError> {
    let pdf = QPdf::empty();
    let copy = pdf.copy_from_foreign(image);
    if !is_stream(&copy) {
        return Ok(None);
    }
    let dictionary = QPdfStream::from(copy.clone()).get_dictionary();
    // The soft mask is applied by the caller; optional content could hide the image.
    dictionary.remove("/SMask");
    dictionary.remove("/SMaskInData");
    dictionary.remove("/OC");
    drop(dictionary);

    // A page may not be larger than this; it is drawn at the size of the image anyway.
    let shrink = (14_400.0 / f64::from(width.max(height))).min(1.0);
    let (w, h) = (f64::from(width) * shrink, f64::from(height) * shrink);
    let parse = |text: String| pdf.parse_object(&text).map_err(|error| qpdf_error(&error));
    let page = QPdfDictionary::from(parse(format!("<< /Type /Page /MediaBox [0 0 {w} {h}] >>"))?);
    let xobjects = pdf.new_dictionary();
    xobjects.set("/Im0", &copy);
    let resources = pdf.new_dictionary();
    resources.set("/XObject", &xobjects);
    page.set("/Resources", &resources);
    let content = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
    page.set("/Contents", pdf.new_stream(content.as_bytes()));
    pdf.add_page(page.into_indirect(), false)
        .map_err(|error| qpdf_error(&error))?;
    // Reading the data of the original happens here.
    let Ok(bytes) = pdf.writer().write_to_memory() else {
        return Ok(None);
    };

    let failed = |_| PdfError::new(ErrorCode::RenderFailed, format!("{}", input.path.display()));
    let Ok(document) = render::library()?.load_pdf_from_byte_vec(bytes, None) else {
        return Ok(None);
    };
    let page = document.pages().get(0).map_err(failed)?;
    let config = PdfRenderConfig::new()
        .set_fixed_size(width as _, height as _)
        .set_clear_color(PdfColor::new(0, 0, 0, 0))
        .set_image_smoothing(false);
    let Ok(bitmap) = page.render_with_config(&config) else {
        return Ok(None);
    };
    let pixels = bitmap.as_rgba_bytes();
    let expected = width as usize * height as usize * 4;
    // An image that PDFium cannot decode leaves the page empty.
    let empty = || pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    Ok((pixels.len() == expected && !empty()).then_some(pixels))
}

/// Drops the channels that say nothing: alpha when all is opaque, color when all is gray.
fn narrowest(rgba: &[u8]) -> (u8, Vec<u8>) {
    let pixels = rgba.as_chunks::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 255);
    let gray = pixels.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
    let channels = match (gray, opaque) {
        (true, true) => 1,
        (true, false) => 2,
        (false, true) => 3,
        (false, false) => 4,
    };
    let data = match channels {
        1 => pixels.iter().map(|p| p[0]).collect(),
        2 => pixels.iter().flat_map(|p| [p[0], p[3]]).collect(),
        3 => pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
        _ => rgba.to_vec(),
    };
    (channels, data)
}
