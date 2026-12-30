//! PNG files. Their compressed pixels are what PDF calls Flate with a PNG predictor, so most
//! go in as they are; the others are unpacked to separate the transparency.

use std::io::{BufRead, Cursor, Seek, Write};

use flate2::Compression;
use flate2::write::ZlibEncoder;

use pdfapp_core::{ErrorCode, PdfError};
use png::{BitDepth, ColorType, Transformations};
use qpdf::{QPdf, QPdfObjectLike, QPdfStream};

use super::{Image, Shape, check_size, color_space, damaged, jpeg, object, stream};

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

pub(super) fn load(pdf: &QPdf, bytes: &[u8]) -> Result<Image, PdfError> {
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
    let mut color_plane = (has_alpha || interlaced).then(|| Plane::new(width, colors, depth));
    let mut mask_plane = if has_alpha {
        Some(Plane::new(width, 1, depth))
    } else if levels.is_some() || wide_key.is_some() {
        Some(Plane::new(width, 1, 8))
    } else {
        None
    };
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
        Some(plane) => plane.finish()?,
        None => compressed(bytes),
    };
    let alpha = match mask_plane {
        Some(plane) => {
            let depth = plane.depth;
            Some(soft_mask(pdf, &plane.finish()?, width, height, depth)?)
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

/// Rows of samples, compressed as they come with the "up" filter of PNG, which suits most
/// images.
struct Plane {
    depth: u8,
    above: Vec<u8>,
    filtered: Vec<u8>,
    encoder: ZlibEncoder<Vec<u8>>,
}

impl Plane {
    fn new(width: u32, colors: u8, depth: u8) -> Plane {
        let row = (width as usize * usize::from(colors) * usize::from(depth)).div_ceil(8);
        Plane {
            depth,
            above: vec![0; row],
            filtered: Vec::with_capacity(row + 1),
            encoder: ZlibEncoder::new(Vec::new(), Compression::default()),
        }
    }

    fn push(&mut self, row: &[u8]) -> Result<(), PdfError> {
        const UP: u8 = 2;
        self.filtered.clear();
        self.filtered.push(UP);
        let differences = row.iter().zip(&self.above).map(|(a, b)| a.wrapping_sub(*b));
        self.filtered.extend(differences);
        self.above.copy_from_slice(row);
        self.encoder.write_all(&self.filtered).map_err(zlib)
    }

    fn finish(self) -> Result<Vec<u8>, PdfError> {
        self.encoder.finish().map_err(zlib)
    }
}

fn zlib(error: std::io::Error) -> PdfError {
    PdfError::internal(format!("zlib: {error}"))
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
