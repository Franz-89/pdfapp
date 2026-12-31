//! PNG files. Their compressed pixels are what PDF calls Flate with a PNG predictor, so most
//! go in as they are; the others are unpacked to separate the transparency.

use std::io::{BufRead, Cursor, Seek};

use pdfapp_core::{ErrorCode, PdfError};
use png::{BitDepth, ColorType, Transformations};
use qpdf::{QPdf, QPdfObject, QPdfObjectLike, QPdfStream};

use super::plane::{Effort, Plane, Samples};
use super::{Image, Shape, check_size, color_space, damaged, jpeg, object, stream};

/// How much smaller the samples of a file have to become, to be compressed again. It takes a second for
/// a photo of 30 million pixels.
const WORTH_IT: f64 = 0.95;

/// The unpacked pixels of an interlaced image may take this much. The others are read row by
/// row, and only the limit on their number applies.
const MAX_INTERLACED: usize = 800_000_000;

/// Reads only what comes before the pixels.
pub(super) fn shape(file: impl BufRead + Seek) -> Result<Shape, PdfError> {
    let reader = png::Decoder::new(file).read_info();
    let reader = reader.map_err(|error| damaged(format!("PNG: {error}")))?;
    Ok(shape_of(reader.info()))
}

fn shape_of(info: &png::Info) -> Shape {
    let dpi = |per_meter: u32| f64::from(per_meter) * 0.0254;
    let meters = |size: &png::PixelDimensions| matches!(size.unit, png::Unit::Meter);
    let exif = info.exif_metadata.as_ref();
    Shape {
        width: info.width,
        height: info.height,
        orientation: exif
            .and_then(|data| jpeg::exif(data).orientation)
            .unwrap_or(1),
        dpi: info
            .pixel_dims
            .filter(meters)
            .map(|size| (dpi(size.xppu), dpi(size.yppu))),
    }
}

pub(super) fn load(pdf: &QPdf, bytes: &[u8], effort: Effort) -> Result<Image, PdfError> {
    let failed = |error: png::DecodingError| damaged(format!("PNG: {error}"));
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::IDENTITY);
    let header = decoder.read_header_info().map_err(failed)?;
    check_size(header.width, header.height)?;
    let mut reader = decoder.read_info().map_err(failed)?;

    let info = reader.info();
    let (width, height) = (info.width, info.height);
    let (color, depth) = (info.color_type, info.bit_depth as u8);
    let interlaced = info.interlaced;
    let palette = info.palette.as_ref().map(|p| p.to_vec());
    let transparency = info.trns.as_ref().map(|t| t.to_vec());
    let profile = info.icc_profile.as_ref().map(|p| p.to_vec());
    let shape = shape_of(info);

    let channels: u8 = match color {
        ColorType::Grayscale | ColorType::Indexed => 1,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
    };
    let has_alpha = matches!(color, ColorType::GrayscaleAlpha | ColorType::Rgba);
    let colors = channels - u8::from(has_alpha);

    let space = match color {
        ColorType::Indexed => {
            let palette = palette.ok_or_else(|| damaged("the PNG has no palette"))?;
            let count = (palette.len() / 3).min(1 << depth);
            if count == 0 {
                return Err(damaged("the palette of the PNG is empty"));
            }
            let indexed = pdf.new_array();
            indexed.push(object(pdf, "/Indexed")?);
            indexed.push(color_space(pdf, 3, profile.as_deref())?);
            indexed.push(pdf.new_integer(count as i64 - 1));
            indexed.push(pdf.new_binary_string(&palette[..count * 3]));
            indexed.into()
        }
        _ => color_space(pdf, colors, profile.as_deref())?,
    };

    // Below 16 bits, one transparent color can stay a color key. With 16 bits, some readers
    // ignore it, so it becomes a mask.
    let key: Option<Vec<u16>> = transparency
        .as_ref()
        .filter(|_| color != ColorType::Indexed)
        .map(|key| {
            // The decoder gives a byte per sample below 16 bits.
            if depth == 16 {
                let pairs = key.as_chunks::<2>().0.iter();
                pairs.map(|sample| u16::from_be_bytes(*sample)).collect()
            } else {
                key.iter().map(|&sample| u16::from(sample)).collect()
            }
        });
    let levels = transparency
        .as_ref()
        .filter(|_| color == ColorType::Indexed);
    let wide_key: Option<Vec<u8>> = key
        .as_ref()
        .filter(|_| depth == 16)
        .map(|key| key.iter().flat_map(|sample| sample.to_be_bytes()).collect());

    // Row by row: the pixels of a large image would take gigabytes all at once. They are
    // unpacked even when the compressed bytes are used, so that a damaged file is refused.
    let samples = Samples {
        width,
        channels: colors,
        depth,
        are_indexes: color == ColorType::Indexed,
    };
    let is_whole = !has_alpha && !interlaced;
    let mut color_plane = match effort {
        _ if !is_whole => Some(Plane::new(samples, effort)),
        // The bytes of the file go in, unless they can be much smaller.
        Effort::ToKeep => Some(Plane::sample(samples, height)),
        Effort::ToLook => None,
    };
    let mask_depth = if has_alpha { depth } else { 8 };
    let has_mask = has_alpha || levels.is_some() || wide_key.is_some();
    let mut mask_plane = has_mask.then(|| {
        let mask = Samples {
            width,
            channels: 1,
            depth: mask_depth,
            are_indexes: false,
        };
        Plane::new(mask, effort)
    });
    let sample = usize::from(depth.max(8) / 8);
    let mut kept = Vec::new();
    let mut mask = Vec::new();
    let mut split = |row: &[u8]| -> Result<(), PdfError> {
        kept.clear();
        mask.clear();
        if has_alpha {
            let pixel = sample * usize::from(channels);
            for pixel in row.chunks_exact(pixel) {
                kept.extend_from_slice(&pixel[..pixel.len() - sample]);
                mask.extend_from_slice(&pixel[pixel.len() - sample..]);
            }
        } else if let Some(levels) = levels {
            palette_alpha(row, levels, width, depth, &mut mask);
        } else if let Some(key) = &wide_key {
            let pixels = row.chunks_exact(key.len());
            mask.extend(pixels.map(|pixel| if pixel == key { 0 } else { 255 }));
        }
        if let Some(plane) = &mut color_plane {
            plane.push(if has_alpha { &kept } else { row })?;
        }
        if let Some(plane) = &mut mask_plane {
            plane.push(&mask)?;
        }
        Ok(())
    };
    let mut rows = 0;
    if interlaced {
        // The rows arrive out of order, so the whole image is needed.
        let size = reader
            .output_buffer_size()
            .filter(|&size| size <= MAX_INTERLACED)
            .ok_or_else(|| PdfError::new(ErrorCode::OutOfMemory, "the pixels are too many"))?;
        let mut pixels = vec![0; size];
        reader.next_frame(&mut pixels).map_err(failed)?;
        for row in pixels.chunks_exact(size / height as usize) {
            split(row)?;
            rows += 1;
        }
    } else {
        while let Some(row) = reader.next_row().map_err(failed)? {
            split(row.data())?;
            rows += 1;
        }
    }
    if rows != height {
        return Err(damaged("the PNG is cut short"));
    }
    reader.finish().map_err(failed)?;

    let data = match color_plane {
        Some(plane) if is_whole => smallest(plane, compressed(bytes), bytes, samples, height)?,
        Some(plane) => plane.finish()?,
        None => compressed(bytes),
    };
    let alpha = match mask_plane {
        Some(plane) => {
            let data = plane.finish()?;
            Some(soft_mask(pdf, &data, width, height, mask_depth)?)
        }
        None => None,
    };
    let xobject = image_stream(pdf, &data, width, height, colors, depth)?;
    let dictionary = xobject.get_dictionary();
    dictionary.set("/ColorSpace", space);
    if let Some(alpha) = alpha {
        dictionary.set("/SMask", alpha);
    } else if let Some(key) = key {
        let ranges: Vec<String> = key.iter().map(|v| format!("{v} {v}")).collect();
        dictionary.set("/Mask", object(pdf, &format!("[{}]", ranges.join(" ")))?);
    }
    drop(dictionary);

    Ok(Image {
        xobject: xobject.as_object().clone(),
        shape,
    })
}

/// The compressed samples of a file, or the same ones compressed again when whoever wrote them was in a
/// hurry, as an app is with what a person has just pasted. Never larger than they came.
fn smallest(
    mut sample: Plane,
    came: Vec<u8>,
    bytes: &[u8],
    samples: Samples,
    height: u32,
) -> Result<Vec<u8>, PdfError> {
    let again = if !sample.is_sample() {
        sample.finish()?
    } else if sample.expected(height)? as f64 > came.len() as f64 * WORTH_IT {
        return Ok(came);
    } else {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(Transformations::IDENTITY);
        let failed = |error: png::DecodingError| damaged(format!("PNG: {error}"));
        let mut reader = decoder.read_info().map_err(failed)?;
        let mut plane = Plane::new(samples, Effort::ToKeep);
        while let Some(row) = reader.next_row().map_err(failed)? {
            plane.push(row.data())?;
        }
        plane.finish()?
    };
    Ok(if again.len() < came.len() {
        again
    } else {
        came
    })
}

/// A PNG to be drawn once with the longest side of so many pixels: 8 bits for each sample, not
/// compressed, and with about twice as many pixels in each direction, or as many as it has. Nearly all
/// the time would otherwise go in compressing and unpacking what is thrown away.
pub(super) fn reduced(pdf: &QPdf, bytes: &[u8], longest: u32) -> Result<Image, PdfError> {
    let failed = |error: png::DecodingError| damaged(format!("PNG: {error}"));
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Palettes become colors, with their transparency.
    decoder.set_transformations(Transformations::normalize_to_color8());
    let header = decoder.read_header_info().map_err(failed)?;
    check_size(header.width, header.height)?;
    let mut reader = decoder.read_info().map_err(failed)?;
    let info = reader.info();
    if info.trns.is_some() && info.color_type != ColorType::Indexed {
        // One color stands for "nothing". It must not be mixed with the others, and PDFium takes care of
        // that when it knows which one it is, as the readers of the saved document do.
        return load(pdf, bytes, Effort::ToLook);
    }
    let (width, height, interlaced) = (info.width, info.height, info.interlaced);
    let profile = info.icc_profile.as_ref().map(|p| p.to_vec());
    let shape = shape_of(info);
    let (color, _) = reader.output_color_type();
    let channels = color.samples();
    let has_alpha = matches!(color, ColorType::GrayscaleAlpha | ColorType::Rgba);

    let factor = (width.max(height) / longest.max(1) / 2).max(1);
    let mut cells = Cells::new(width, height, channels, factor);
    if interlaced {
        let size = reader
            .output_buffer_size()
            .filter(|&size| size <= MAX_INTERLACED)
            .ok_or_else(|| PdfError::new(ErrorCode::OutOfMemory, "the pixels are too many"))?;
        let mut pixels = vec![0; size];
        reader.next_frame(&mut pixels).map_err(failed)?;
        for row in pixels.chunks_exact(size / height as usize) {
            cells.push(row);
        }
    } else {
        while let Some(row) = reader.next_row().map_err(failed)? {
            cells.push(row.data());
        }
    }
    if cells.rows != height {
        return Err(damaged("the PNG is cut short"));
    }
    reader.finish().map_err(failed)?;

    let (wide, high) = (cells.across.len() as u32 - 1, cells.down.len() as u32 - 1);
    let colors = channels - usize::from(has_alpha);
    let plain = |space: QPdfObject, channels: u8, data: &[u8]| -> Result<QPdfStream, PdfError> {
        let entries = format!(
            "/Type /XObject /Subtype /Image /Width {wide} /Height {high} /BitsPerComponent 8"
        );
        debug_assert_eq!(
            data.len(),
            wide as usize * high as usize * usize::from(channels)
        );
        let stream = stream(pdf, &entries, data)?;
        stream.get_dictionary().set("/ColorSpace", space);
        Ok(stream)
    };
    let space = color_space(pdf, colors as u8, profile.as_deref())?;
    let xobject = if has_alpha {
        let pixels = cells.done.chunks_exact(channels);
        let kept: Vec<u8> = pixels.clone().flat_map(|p| &p[..colors]).copied().collect();
        let mask: Vec<u8> = pixels.map(|pixel| pixel[colors]).collect();
        let xobject = plain(space, colors as u8, &kept)?;
        let mask = plain(object(pdf, "/DeviceGray")?, 1, &mask)?;
        xobject.get_dictionary().set("/SMask", mask);
        xobject
    } else {
        plain(space, colors as u8, &cells.done)?
    };
    Ok(Image {
        xobject: xobject.as_object().clone(),
        shape,
    })
}

/// Makes an image smaller while its rows arrive: each cell is the average of its pixels.
struct Cells {
    channels: usize,
    /// Where each cell starts, and where the last one ends. They differ by a pixel at most, so that the
    /// picture is not stretched.
    across: Vec<usize>,
    down: Vec<usize>,
    rows: u32,
    sums: Vec<u32>,
    done: Vec<u8>,
}

impl Cells {
    fn new(width: u32, height: u32, channels: usize, factor: u32) -> Cells {
        let starts = |pixels: u32| {
            let cells = u64::from(pixels.div_ceil(factor));
            let start = |cell| (cell * u64::from(pixels) / cells) as usize;
            (0..=cells).map(start).collect::<Vec<_>>()
        };
        let (across, down) = (starts(width), starts(height));
        let row = (across.len() - 1) * channels;
        Cells {
            channels,
            rows: 0,
            sums: vec![0; row],
            done: Vec::with_capacity(row * (down.len() - 1)),
            across,
            down,
        }
    }

    fn push(&mut self, row: &[u8]) {
        self.rows += 1;
        let place = self.done.len() / self.sums.len();
        let Some(&[start, end]) = self.down.get(place..place + 2) else {
            return;
        };
        if self.across.len() - 1 == row.len() / self.channels && end - start == 1 {
            self.done.extend_from_slice(row);
            return;
        }
        let cells = self.sums.chunks_exact_mut(self.channels);
        for (sums, sides) in cells.zip(self.across.windows(2)) {
            let pixels = &row[sides[0] * self.channels..sides[1] * self.channels];
            for pixel in pixels.chunks_exact(self.channels) {
                for (sum, sample) in sums.iter_mut().zip(pixel) {
                    *sum += u32::from(*sample);
                }
            }
        }
        if self.rows as usize == end {
            let cells = self.sums.chunks_exact_mut(self.channels);
            for (sums, sides) in cells.zip(self.across.windows(2)) {
                let count = ((sides[1] - sides[0]) * (end - start)) as u32;
                for sum in sums {
                    self.done.push(((*sum + count / 2) / count) as u8);
                    *sum = 0;
                }
            }
        }
    }
}

/// A Flate stream of samples with the PNG row filters.
fn image_stream(
    pdf: &QPdf,
    data: &[u8],
    width: u32,
    height: u32,
    colors: u8,
    depth: u8,
) -> Result<QPdfStream, PdfError> {
    stream(
        pdf,
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /BitsPerComponent {depth} /Filter /FlateDecode /DecodeParms << /Predictor 15 \
             /Colors {colors} /BitsPerComponent {depth} /Columns {width} >>"
        ),
        data,
    )
}

/// `data` comes from a [`Plane`] with one channel.
fn soft_mask(
    pdf: &QPdf,
    data: &[u8],
    width: u32,
    height: u32,
    depth: u8,
) -> Result<QPdfStream, PdfError> {
    let mask = image_stream(pdf, data, width, height, 1, depth)?;
    mask.get_dictionary()
        .set("/ColorSpace", object(pdf, "/DeviceGray")?);
    Ok(mask)
}

/// The transparency of a row of a palette image: one level per color, opaque for those not
/// listed.
fn palette_alpha(row: &[u8], levels: &[u8], width: u32, depth: u8, mask: &mut Vec<u8>) {
    debug_assert!(depth <= BitDepth::Eight as u8);
    for x in 0..width as usize {
        let bit = x * usize::from(depth);
        let shift = 8 - usize::from(depth) - bit % 8;
        let index = (u16::from(row[bit / 8]) >> shift) & ((1 << depth) - 1);
        mask.push(levels.get(usize::from(index)).copied().unwrap_or(255));
    }
}

/// The zlib data of a PNG, which is split among its `IDAT` chunks. What follows the end of the
/// picture is not a part of it.
fn compressed(bytes: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut at = 8;
    while let Some(head) = bytes.get(at..at + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let start = at + 8;
        if &head[4..] == b"IEND" {
            break;
        }
        if &head[4..] == b"IDAT"
            && let Some(chunk) = bytes.get(start..start.saturating_add(length))
        {
            data.extend_from_slice(chunk);
        }
        // Length, name, data and checksum.
        at = start.saturating_add(length).saturating_add(4);
    }
    data
}
