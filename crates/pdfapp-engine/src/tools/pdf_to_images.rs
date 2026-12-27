//! Turns pages into images, or extracts the images in a document.

use std::collections::HashSet;

use pdfapp_core::{ErrorCode, InputFile, Notice, PdfError, Suffix};
use pdfium_render::prelude::{PdfColor, PdfRenderConfig};
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use crate::images::{self, Raster};
use crate::open::qpdf_error;
use crate::render::{self, Renderer};
use crate::run::{Produced, RunCx, Tool};
use crate::{document, open};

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
    for (done, page) in (1..).zip(pages) {
        let (bitmap, used) = renderer.render_within(input, page, dpi, MAX_PAGE_PIXELS)?;
        // The page is on white: the fourth channel says nothing.
        let mut rgb = bitmap.rgba;
        drop_alpha(&mut rgb);
        let raster = Raster {
            width: bitmap.width,
            height: bitmap.height,
            channels: 3,
            data: &rgb,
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
    let pdf = open::pdf(input)?;
    let found = embedded_images(&pdf)?;
    if found.is_empty() {
        return Err(PdfError::new(ErrorCode::NoImages, "no image XObject"));
    }

    let total = found.len() as u32;
    let mut produced = Vec::new();
    let mut skipped = 0;
    for (done, image) in (1..).zip(&found) {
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
            None => skipped += 1,
        }
        cx.progress(done, total);
    }
    if skipped > 0 {
        cx.notice(Notice::ImagesSkipped(skipped));
    }
    Ok(produced)
}

/// The images drawn by the pages and their annotations, each once, in the order of the pages.
/// Masks are not listed: they are not images of their own.
fn embedded_images(pdf: &QPdf) -> Result<Vec<QPdfStream>, PdfError> {
    let mut search = Search {
        seen: HashSet::new(),
        images: Vec::new(),
    };
    for page in document::pages(pdf)? {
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
    search
        .images
        .retain(|image| !masks.contains(&identity(image.as_object().clone())));
    Ok(search.images)
}

struct Search {
    seen: HashSet<(u32, u32)>,
    images: Vec<QPdfStream>,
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
            Some("/Image") if !flag(&dictionary, "/ImageMask") => {
                drop(dictionary);
                self.images.push(stream);
            }
            Some("/Form") if depth < DEEPEST => {
                if let Some(resources) = dictionary.get("/Resources") {
                    self.resources(resources, depth + 1);
                }
            }
            _ => {}
        }
    }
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
    /// The very bytes in the document.
    Jpeg(Vec<u8>),
    Pixels {
        width: u32,
        height: u32,
        channels: u8,
        data: Vec<u8>,
        /// The document had it compressed with losses.
        lossy: bool,
    },
}

impl Extracted {
    /// `None` when the image is of a kind that cannot be read.
    fn from(image: &QPdfStream, input: &InputFile) -> Result<Option<Self>, PdfError> {
        let dictionary = image.get_dictionary();
        let side = |key| {
            let value = dictionary.get(key).and_then(document::number)?;
            (value >= 1.0 && value <= f64::from(render::MAX_SIDE)).then_some(value as u32)
        };
        let (Some(width), Some(height)) = (side("/Width"), side("/Height")) else {
            return Ok(None);
        };
        if u64::from(width) * u64::from(height) > MAX_PAGE_PIXELS {
            return Ok(None);
        }
        // Data that does not decode, or a filter that nothing here knows.
        let Ok(data) = image.get_data(StreamDecodeLevel::None) else {
            return Ok(None);
        };
        if let Some(jpeg) = plain_jpeg(&dictionary, data.as_ref(), width, height) {
            return Ok(Some(Extracted::Jpeg(jpeg)));
        }
        let lossy = filters(&dictionary)
            .iter()
            .any(|f| f == "/DCTDecode" || f == "/JPXDecode");
        let soft = dictionary.get("/SMask").filter(is_stream);
        drop(dictionary);

        let Some(mut pixels) = draw(input, image, width, height)? else {
            return Ok(None);
        };
        if let Some(mask) = soft {
            // Drawn as an image of its own: its gray levels are the transparency. Its size
            // may differ; it covers the same square.
            let Some(levels) = draw(input, &QPdfStream::from(mask), width, height)? else {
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
            data,
            lossy,
        }))
    }

    fn ext(&self) -> &'static str {
        match self {
            Extracted::Jpeg(_) => "jpg",
            // JPEG has no transparency.
            Extracted::Pixels {
                lossy, channels, ..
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
                data,
                ..
            } => {
                let raster = Raster {
                    width: *width,
                    height: *height,
                    channels: *channels,
                    data,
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
/// does: gray or RGB, without masks or changes of its values.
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
    let header = images::jpeg_header(data)?;
    let space = dictionary.get("/ColorSpace")?;
    let channels = match name(Some(space.clone())).as_deref() {
        Some("/DeviceGray") => 1,
        Some("/DeviceRGB") => 3,
        _ => {
            let space = document::array(space)?;
            match name(space.get(0)).as_deref() {
                Some("/CalGray") => 1,
                Some("/CalRGB") => 3,
                Some("/ICCBased") => {
                    let profile = space.get(1).filter(is_stream)?;
                    let profile = QPdfStream::from(profile).get_dictionary();
                    profile.get("/N").and_then(document::number)? as u8
                }
                _ => return None,
            }
        }
    };
    (matches!(channels, 1 | 3) && header == (width, height, channels)).then(|| data.to_vec())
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
