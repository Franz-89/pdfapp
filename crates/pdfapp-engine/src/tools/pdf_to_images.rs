//! Turns pages into images, or extracts the images in a document.

use std::collections::HashSet;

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
    let pages = match cx.page_span() {
        Some(span) => span,
        None => 0..renderer.page_count(input)?,
    };
    if pages.is_empty() {
        return Err(PdfError::new(ErrorCode::EmptyPdf, "no pages"));
    }
    let total = pages.len() as u32;
    let mut produced = Vec::new();
    let mut reduced = 0;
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
    let mut unreadable = 0;
    for (done, image) in (1..).zip(&found.images) {
        match Extracted::from(image, input)? {
            Some(extracted) => {
                let ext = extracted.ext();
                let temp = cx.temp_out(ext);
                extracted.write(&temp)?;
                produced.push(Produced {
                    temp,
                    suffix: Suffix::Image(produced.len() as u32 + 1),
                    ext,
                });
            }
            None => unreadable += 1,
        }
        cx.progress(done, total);
    }
    let skipped = unreadable + found.omitted;
    if produced.is_empty() {
        let code = if unreadable > 0 {
            ErrorCode::DamagedImage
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

/// An image of the document, ready to be written.
enum Extracted {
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
    /// `None` when the image is of a kind that cannot be read, or its data is damaged.
    fn from(image: &QPdfStream, input: &InputFile) -> Result<Option<Self>, PdfError> {
        let dictionary = image.get_dictionary();
        let side = |key| {
            let value = dictionary.get(key).and_then(document::number)?;
            (value >= 1.0 && value <= f64::from(u32::MAX)).then_some(value as u32)
        };
        let (Some(width), Some(height)) = (side("/Width"), side("/Height")) else {
            return Ok(None);
        };
        // Copying a JPEG takes no memory for its pixels, so the limits come after.
        if let Ok(data) = image.get_data(StreamDecodeLevel::None)
            && let Some(jpeg) = plain_jpeg(&dictionary, data.as_ref(), width, height)
        {
            return Ok(Some(Extracted::Jpeg(jpeg)));
        }
        let fits = width.max(height) <= render::MAX_SIDE
            && u64::from(width) * u64::from(height) <= MAX_PAGE_PIXELS;
        if !fits || !complete(image) {
            return Ok(None);
        }
        let soft = dictionary
            .get("/SMask")
            .filter(is_stream)
            .map(QPdfStream::from);
        let stencil = dictionary
            .get("/Mask")
            .filter(is_stream)
            .map(QPdfStream::from);
        if [&soft, &stencil]
            .into_iter()
            .flatten()
            .any(|mask| !complete(mask))
        {
            return Ok(None);
        }
        let lossy = filters(&dictionary)
            .iter()
            .any(|f| f == "/DCTDecode" || f == "/JPXDecode");
        drop(dictionary);

        if let Some(deep) = deep(input, image, soft.as_ref(), width, height)? {
            return Ok(Some(deep));
        }
        let Some(mut pixels) = draw(input, image, width, height)? else {
            return Ok(None);
        };
        if let Some(mask) = soft {
            // Drawn as an image of its own: its gray levels are the transparency. Its size
            // may differ; it covers the same square.
            let Some(levels) = draw(input, &mask, width, height)? else {
                return Ok(None);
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
        Ok(Some(Extracted::Pixels {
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
            Extracted::Pixels { .. } => "png",
        }
    }

    fn write(&self, path: &std::path::Path) -> Result<(), PdfError> {
        match self {
            Extracted::Jpeg(bytes) => {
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
fn complete(image: &QPdfStream) -> bool {
    let dictionary = image.get_dictionary();
    let filters = filters(&dictionary);
    let unchecked = ["/CCITTFaxDecode", "/JBIG2Decode", "/JPXDecode"];
    if filters.iter().any(|f| unchecked.contains(&f.as_str())) {
        return true;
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
        return false;
    }
    let number = |key| dictionary.get(key).and_then(document::number);
    let (Some(width), Some(height)) = (number("/Width"), number("/Height")) else {
        return false;
    };
    let (width, height) = (width as u64, height as u64);
    if filters == ["/DCTDecode"] {
        // The end marker is what a truncated JPEG misses.
        return image.get_data(StreamDecodeLevel::None).is_ok_and(|data| {
            images::jpeg_info(data.as_ref()).is_some_and(|jpeg| {
                u64::from(jpeg.width) == width && u64::from(jpeg.height) == height
            })
        });
    }
    let (channels, bits) = if flag(&dictionary, "/ImageMask") {
        (1, 1)
    } else {
        let channels = dictionary.get("/ColorSpace").and_then(channels);
        let bits = number("/BitsPerComponent");
        let (Some(channels), Some(bits)) = (channels, bits) else {
            return false;
        };
        (u64::from(channels), bits as u64)
    };
    let needed = (width * channels * bits).div_ceil(8) * height;
    image
        .get_data(StreamDecodeLevel::All)
        .is_ok_and(|data| data.len() as u64 >= needed)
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
    match document::array(filter.clone()) {
        Some(list) => list.iter().filter_map(|f| name(Some(f))).collect(),
        None => name(Some(filter)).into_iter().collect(),
    }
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
