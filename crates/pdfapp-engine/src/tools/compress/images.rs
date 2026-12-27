//! Encoding images again, smaller.
//!
//! qpdf objects stay on this thread: the bytes of a group of images are read, the group is
//! worked on in parallel, the results are written back. The groups are small, so that the
//! decoded pixels of a long scan are never all in memory.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use jpeg_encoder::{ColorType, Encoder};
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};
use rayon::prelude::*;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::Level;
use super::graph::{self, DRAWN_ELSEWHERE, Id, MASK};
use crate::document;

/// Smaller images are left alone: there is nothing to gain.
const SMALLEST: usize = 4 * 1024;
/// An image with more decoded bytes than this is left alone.
const LARGEST: usize = 400 * 1024 * 1024;
/// Decoded bytes of the images worked on at the same time.
const AT_ONCE: usize = 256 * 1024 * 1024;

/// An image that can be encoded again, without its bytes.
struct Candidate {
    id: Id,
    width: u32,
    height: u32,
    channels: u8,
    /// The stored bytes are a JPEG. Otherwise the pixels are stored without loss.
    jpeg: bool,
    stored: usize,
    /// The size in pixels to resample to.
    target: Option<(u32, u32)>,
}

impl Candidate {
    fn decoded(&self) -> usize {
        self.width as usize * self.height as usize * usize::from(self.channels)
    }
}

/// The new bytes of an image.
struct Encoded {
    data: Vec<u8>,
    filter: &'static str,
    width: u32,
    height: u32,
}

/// Encodes again the images for which this makes the file smaller, and says which they are.
pub fn recompress(
    pdf: &QPdf,
    streams: &BTreeMap<Id, u8>,
    drawn: &HashMap<Id, (f64, f64)>,
    level: Level,
    progress: &mut dyn FnMut(u32, u32),
) -> HashSet<Id> {
    let candidates: Vec<Candidate> = streams
        .iter()
        .filter(|&(_, &flags)| flags & MASK == 0)
        .filter_map(|(&id, &flags)| {
            let size = drawn
                .get(&id)
                .filter(|_| flags & DRAWN_ELSEWHERE == 0)
                .copied();
            candidate(pdf, id, size, level)
        })
        .collect();

    let total = candidates.len() as u32;
    let most = rayon::current_num_threads() * 2;
    let mut replaced = HashSet::new();
    let mut done = 0;
    let mut waiting = candidates.as_slice();
    while !waiting.is_empty() {
        let mut bytes = 0;
        let count = waiting
            .iter()
            .take(most)
            .take_while(|image| {
                bytes += image.decoded();
                bytes <= AT_ONCE
            })
            .count()
            .max(1);
        let (group, rest) = waiting.split_at(count);
        waiting = rest;

        let loaded: Vec<(&Candidate, Vec<u8>)> = group
            .iter()
            .filter_map(|image| Some((image, load(pdf, image)?)))
            .collect();
        let encoded: Vec<(&Candidate, Option<Encoded>)> = loaded
            .into_par_iter()
            .map(|(image, bytes)| {
                // A broken image must not take the others with it.
                let work = AssertUnwindSafe(|| encode(image, bytes, level));
                (image, catch_unwind(work).ok().flatten())
            })
            .collect();
        for (image, result) in encoded {
            if let Some(result) = result
                && store(pdf, image.id, &result)
            {
                replaced.insert(image.id);
            }
        }
        done += group.len() as u32;
        progress(done, total);
    }
    replaced
}

/// What to do with a stream, if it is an image of a kind that is understood completely.
fn candidate(pdf: &QPdf, id: Id, drawn: Option<(f64, f64)>, level: Level) -> Option<Candidate> {
    let stream = graph::stream(pdf, id)?;
    let dictionary = stream.get_dictionary();
    if graph::name(dictionary.get("/Subtype")) != "/Image" {
        return None;
    }
    let integer = |key| {
        dictionary
            .get(key)
            .and_then(document::number)
            .filter(|value| value.fract() == 0.0 && (1.0..=65_535.0).contains(value))
            .map(|value| value as u32)
    };
    let (width, height) = (integer("/Width")?, integer("/Height")?);
    let special = integer("/BitsPerComponent") != Some(8)
        || dictionary
            .get("/ImageMask")
            .is_some_and(|v| v.get_type() != QPdfObjectType::Boolean || v.as_bool())
        || dictionary.has("/Alternates")
        || dictionary.has("/OPI")
        || dictionary.has("/SMaskInData");
    if special {
        return None;
    }
    let channels = channels(dictionary.get("/ColorSpace")?)?;
    if !has_default_decode(&dictionary, channels) || !masks_allow_resampling(&dictionary) {
        return None;
    }

    let filters = filters(&dictionary)?;
    let jpeg = filters == ["/DCTDecode"];
    if jpeg {
        // Parameters can change how the colors are read.
        if dictionary.has("/DecodeParms") {
            return None;
        }
    } else if !filters.iter().all(|filter| is_lossless(filter)) {
        return None;
    }

    let stored = stream.get_data(StreamDecodeLevel::None).ok()?.len();
    if stored < SMALLEST {
        return None;
    }
    let target = drawn.and_then(|(across, up)| target_size(width, height, across, up, level.dpi));
    let image = Candidate {
        id,
        width,
        height,
        channels,
        jpeg,
        stored,
        target,
    };
    (image.decoded() <= LARGEST).then_some(image)
}

/// The size that gives the resolution of the level where the image is drawn largest, or
/// nothing when the image is not much larger than that.
fn target_size(width: u32, height: u32, across: f64, up: f64, dpi: f64) -> Option<(u32, u32)> {
    let needed = |points: f64, pixels: u32| points / 72.0 * dpi / f64::from(pixels);
    // One factor for both sides, so that neither goes below the resolution asked.
    let scale = needed(across, width).max(needed(up, height));
    // A small reduction would blur the image for almost nothing.
    if scale > 0.9 {
        return None;
    }
    let side = |pixels: u32| (f64::from(pixels) * scale).round().max(1.0) as u32;
    Some((side(width), side(height)))
}

/// Components per pixel of the color spaces that are kept as they are. The samples of an
/// indexed image are positions in a table, which cannot be averaged or approximated.
fn channels(space: QPdfObject) -> Option<u8> {
    match space.get_type() {
        QPdfObjectType::Name => match space.as_name().as_str() {
            "/DeviceRGB" => Some(3),
            "/DeviceGray" => Some(1),
            _ => None,
        },
        QPdfObjectType::Array => {
            let array = document::array(space)?;
            match graph::name(array.get(0)).as_str() {
                "/CalRGB" => Some(3),
                "/CalGray" => Some(1),
                "/ICCBased" => {
                    let profile = array.get(1)?;
                    if profile.get_type() != QPdfObjectType::Stream {
                        return None;
                    }
                    let dictionary = QPdfStream::from(profile).get_dictionary();
                    match dictionary.get("/N").and_then(document::number)? {
                        1.0 => Some(1),
                        3.0 => Some(3),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn has_default_decode(dictionary: &QPdfDictionary, channels: u8) -> bool {
    let Some(decode) = dictionary.get("/Decode") else {
        return true;
    };
    document::array(decode).is_some_and(|decode| {
        decode.len() == 2 * usize::from(channels)
            && decode
                .iter()
                .enumerate()
                .all(|(index, value)| document::number(value) == Some((index % 2) as f64))
    })
}

/// A colour key names exact sample values, which a lossy encoding changes. A soft mask with a
/// matte needs the image to keep its size. A stencil mask or a plain soft mask has a size of
/// its own.
fn masks_allow_resampling(dictionary: &QPdfDictionary) -> bool {
    let colour_key = dictionary
        .get("/Mask")
        .is_some_and(|mask| mask.get_type() != QPdfObjectType::Stream);
    let matte = dictionary.get("/SMask").is_some_and(|mask| {
        mask.get_type() != QPdfObjectType::Stream
            || QPdfStream::from(mask).get_dictionary().has("/Matte")
    });
    !colour_key && !matte
}

/// The names of the filters of a stream, in the order in which they are applied to read it.
fn filters(dictionary: &QPdfDictionary) -> Option<Vec<String>> {
    let Some(filter) = dictionary.get("/Filter") else {
        return Some(Vec::new());
    };
    let name =
        |object: QPdfObject| (object.get_type() == QPdfObjectType::Name).then(|| object.as_name());
    match document::array(filter.clone()) {
        Some(array) => array.iter().map(name).collect(),
        None => Some(vec![name(filter)?]),
    }
}

fn is_lossless(filter: &str) -> bool {
    matches!(
        filter,
        "/FlateDecode" | "/LZWDecode" | "/ASCII85Decode" | "/ASCIIHexDecode" | "/RunLengthDecode"
    )
}

/// Whether qpdf can give back the data of a stream as it was before any filter.
pub fn only_lossless_filters(dictionary: &QPdfDictionary) -> bool {
    filters(dictionary).is_some_and(|filters| filters.iter().all(|f| is_lossless(f)))
}

/// The JPEG as it is, or the pixels of an image stored without loss.
fn load(pdf: &QPdf, image: &Candidate) -> Option<Vec<u8>> {
    let level = if image.jpeg {
        StreamDecodeLevel::None
    } else {
        StreamDecodeLevel::Specialized
    };
    let data = graph::stream(pdf, image.id)?.get_data(level).ok()?;
    // Data that is too short or too long is damaged: leave the image as it is.
    (image.jpeg || data.len() == image.decoded()).then(|| data.to_vec())
}

fn encode(image: &Candidate, bytes: Vec<u8>, level: Level) -> Option<Encoded> {
    let pixels = if image.jpeg {
        decode_jpeg(image, &bytes)?
    } else {
        bytes
    };
    // Drawings and screenshots have large areas of one colour: JPEG would blur their edges,
    // and often make them larger.
    let drawing = !image.jpeg && is_drawing(&pixels, usize::from(image.channels));
    if drawing && image.target.is_none() {
        return None;
    }
    let (width, height) = image.target.unwrap_or((image.width, image.height));
    let pixels = match image.target {
        Some(target) => resample(image, &pixels, target)?,
        None => pixels,
    };

    let (data, filter) = if drawing {
        (deflate(&pixels)?, "/FlateDecode")
    } else {
        (
            encode_jpeg(&pixels, width, height, image.channels, level)?,
            "/DCTDecode",
        )
    };
    // Encoding a JPEG again, or losing quality at all, needs a real gain when the image keeps
    // its size.
    let limit = match image.target {
        Some(_) => image.stored,
        None => image.stored / 10 * 9,
    };
    (data.len() < limit).then_some(Encoded {
        data,
        filter,
        width,
        height,
    })
}

fn decode_jpeg(image: &Candidate, bytes: &[u8]) -> Option<Vec<u8>> {
    // Without its end the decoder would invent the missing part. Some programs write a few
    // bytes after it.
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    if !tail.windows(2).any(|pair| pair == [0xff, 0xd9]) {
        return None;
    }
    let colors = match image.channels {
        1 => ColorSpace::Luma,
        _ => ColorSpace::RGB,
    };
    let options = DecoderOptions::default()
        .set_max_width(image.width as usize)
        .set_max_height(image.height as usize)
        .set_strict_mode(true)
        .jpeg_set_out_colorspace(colors);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let info = decoder.info()?;
    // A CMYK JPEG, or one that does not match its dictionary, is not what it seems.
    let matches = info.components == image.channels
        && u32::from(info.width) == image.width
        && u32::from(info.height) == image.height;
    if !matches {
        return None;
    }
    let pixels = decoder.decode().ok()?;
    (pixels.len() == image.decoded()).then_some(pixels)
}

/// Half of the pixels are exactly like the one before them. Photographs and scans have noise.
fn is_drawing(pixels: &[u8], channels: usize) -> bool {
    let equal = pixels
        .chunks_exact(channels)
        .zip(pixels.chunks_exact(channels).skip(1))
        .filter(|(a, b)| a == b)
        .count();
    equal * 2 >= pixels.len() / channels
}

fn resample(image: &Candidate, pixels: &[u8], (width, height): (u32, u32)) -> Option<Vec<u8>> {
    let kind = match image.channels {
        1 => PixelType::U8,
        _ => PixelType::U8x3,
    };
    let source = ImageRef::new(image.width, image.height, pixels, kind).ok()?;
    let mut target = Image::new(width, height, kind);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    Resizer::new().resize(&source, &mut target, &options).ok()?;
    Some(target.into_vec())
}

fn encode_jpeg(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: u8,
    level: Level,
) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut encoder = Encoder::new(&mut data, level.jpeg_quality);
    encoder.set_optimized_huffman_tables(true);
    let colors = match channels {
        1 => ColorType::Luma,
        _ => ColorType::Rgb,
    };
    let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    encoder.encode(pixels, width, height, colors).ok()?;
    Some(data)
}

fn store(pdf: &QPdf, id: Id, encoded: &Encoded) -> bool {
    let Some(stream) = graph::stream(pdf, id) else {
        return false;
    };
    stream.replace_data(&encoded.data, pdf.new_name(encoded.filter), pdf.new_null());
    let dictionary = stream.get_dictionary();
    dictionary.set("/Width", pdf.new_integer(encoded.width.into()));
    dictionary.set("/Height", pdf.new_integer(encoded.height.into()));
    true
}

/// Compresses again the streams that some programs write with little effort. The writer of
/// qpdf does not touch what is already compressed.
pub fn deflate_again(pdf: &QPdf, streams: &BTreeMap<Id, u8>, skip: &HashSet<Id>) {
    let ids: Vec<Id> = streams
        .keys()
        .filter(|id| !skip.contains(id))
        .copied()
        .collect();
    let most = rayon::current_num_threads() * 4;
    let mut waiting = ids.into_iter().peekable();
    while waiting.peek().is_some() {
        let mut bytes = 0;
        let mut group = Vec::new();
        while group.len() < most && bytes < AT_ONCE / 4 {
            let Some(id) = waiting.next() else { break };
            if let Some((stored, data)) = deflated(pdf, id) {
                bytes += data.len();
                group.push((id, stored, data));
            }
        }
        let smaller: Vec<(Id, Vec<u8>)> = group
            .into_par_iter()
            .filter_map(|(id, stored, data)| {
                let again = deflate(&data)?;
                (again.len() < stored).then_some((id, again))
            })
            .collect();
        for (id, data) in smaller {
            if let Some(stream) = graph::stream(pdf, id) {
                stream.replace_data(data, pdf.new_name("/FlateDecode"), pdf.new_null());
            }
        }
    }
}

fn deflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(8));
    encoder.write_all(data).ok()?;
    encoder.finish().ok()
}

/// The stored size and the content of a stream compressed with Flate only.
fn deflated(pdf: &QPdf, id: Id) -> Option<(usize, Vec<u8>)> {
    let stream = graph::stream(pdf, id)?;
    let dictionary = stream.get_dictionary();
    if filters(&dictionary)? != ["/FlateDecode"]
        || graph::name(dictionary.get("/Type")) == "/Metadata"
    {
        return None;
    }
    let stored = stream.get_data(StreamDecodeLevel::None).ok()?.len();
    let data = stream.get_data(StreamDecodeLevel::Generalized).ok()?;
    Some((stored, data.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_follows_the_largest_side_that_is_needed() {
        // A4 at 300 dpi.
        let a4 = (595.0, 842.0);
        assert_eq!(
            target_size(2480, 3508, a4.0, a4.1, 150.0),
            Some((1240, 1754))
        );
        assert_eq!(target_size(2480, 3508, a4.0, a4.1, 300.0), None);
        // Stretched: one side needs more pixels, and decides for both.
        assert_eq!(
            target_size(1000, 1000, 72.0, 360.0, 100.0),
            Some((500, 500))
        );
        assert_eq!(target_size(10, 10, 0.001, 0.001, 100.0), Some((1, 1)));
    }
}
