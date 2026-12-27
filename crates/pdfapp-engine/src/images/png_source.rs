//! PNG files. Their compressed pixels are what PDF calls Flate with a PNG predictor, so most
//! go in as they are; the others are unpacked to separate the transparency.

use std::io::Cursor;

use pdfapp_core::{ErrorCode, PdfError};
use png::{BitDepth, ColorType, Transformations};
use qpdf::{QPdf, QPdfObjectLike, QPdfStream};

use super::{Image, check_size, color_space, damaged, deflate, jpeg, object, stream};

/// The unpacked pixels may take this much.
const MAX_BYTES: usize = 800_000_000;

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
    let dpi = info.pixel_dims.and_then(|size| {
        let dpi = |per_meter: u32| f64::from(per_meter) * 0.0254;
        matches!(size.unit, png::Unit::Meter).then(|| (dpi(size.xppu), dpi(size.yppu)))
    });
    let orientation = info
        .exif_metadata
        .as_ref()
        .and_then(|data| jpeg::exif(data).orientation)
        .unwrap_or(1);

    // Unpacked even when the compressed bytes are used, so that a damaged file is refused.
    let size = reader
        .output_buffer_size()
        .filter(|&size| size <= MAX_BYTES)
        .ok_or_else(|| PdfError::new(ErrorCode::OutOfMemory, "the pixels are too many"))?;
    let mut pixels = vec![0; size];
    reader.next_frame(&mut pixels).map_err(failed)?;
    reader.finish().map_err(failed)?;

    let channels: u8 = match color {
        ColorType::Grayscale | ColorType::Indexed => 1,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
    };
    let has_alpha = matches!(color, ColorType::GrayscaleAlpha | ColorType::Rgba);
    let color_channels = channels - u8::from(has_alpha);

    let space = match color {
        ColorType::Indexed => {
            let palette = palette.ok_or_else(|| damaged("the PNG has no palette"))?;
            let colors = (palette.len() / 3).min(1 << depth);
            if colors == 0 {
                return Err(damaged("the palette of the PNG is empty"));
            }
            let indexed = pdf.new_array();
            indexed.push(object(pdf, "/Indexed")?);
            indexed.push(color_space(pdf, 3, profile.as_deref())?);
            indexed.push(pdf.new_integer(colors as i64 - 1));
            indexed.push(pdf.new_binary_string(&palette[..colors * 3]));
            indexed.into()
        }
        _ => color_space(pdf, color_channels, profile.as_deref())?,
    };

    let mut alpha = None;
    let (data, colors) = if has_alpha {
        let sample = usize::from(depth / 8);
        let pixel = sample * usize::from(channels);
        let kept = pixel - sample;
        let count = width as usize * height as usize;
        let mut colors = Vec::with_capacity(count * kept);
        let mut mask = Vec::with_capacity(count * sample);
        for pixel in pixels.chunks_exact(pixel) {
            colors.extend_from_slice(&pixel[..kept]);
            mask.extend_from_slice(&pixel[kept..]);
        }
        alpha = Some(soft_mask(pdf, &mask, width, height, depth)?);
        (colors, color_channels)
    } else {
        if let (ColorType::Indexed, Some(levels)) = (color, &transparency) {
            alpha = Some(palette_mask(pdf, &pixels, levels, width, height, depth)?);
        }
        (pixels, color_channels)
    };

    let data = if has_alpha || interlaced {
        predict(&data, width, colors, depth)?
    } else {
        compressed(bytes)
    };
    let xobject = image_stream(pdf, &data, width, height, colors, depth)?;
    let dictionary = xobject.get_dictionary();
    dictionary.set("/ColorSpace", space);
    if let Some(alpha) = alpha {
        dictionary.set("/SMask", alpha);
    } else if let Some(key) = transparency.filter(|_| color != ColorType::Indexed) {
        // One transparent color. The decoder gives a byte per sample below 16 bits.
        let samples: Vec<u16> = if depth == 16 {
            let pairs = key.as_chunks::<2>().0.iter();
            pairs.map(|sample| u16::from_be_bytes(*sample)).collect()
        } else {
            key.iter().map(|&sample| u16::from(sample)).collect()
        };
        let ranges: Vec<String> = samples.iter().map(|v| format!("{v} {v}")).collect();
        dictionary.set("/Mask", object(pdf, &format!("[{}]", ranges.join(" ")))?);
    }
    drop(dictionary);

    Ok(Image {
        xobject: xobject.as_object().clone(),
        width,
        height,
        orientation,
        dpi,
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

fn soft_mask(
    pdf: &QPdf,
    samples: &[u8],
    width: u32,
    height: u32,
    depth: u8,
) -> Result<QPdfStream, PdfError> {
    let data = predict(samples, width, 1, depth)?;
    let mask = image_stream(pdf, &data, width, height, 1, depth)?;
    mask.get_dictionary()
        .set("/ColorSpace", object(pdf, "/DeviceGray")?);
    Ok(mask)
}

/// The transparency of a palette image: one level per color, opaque for those not listed.
fn palette_mask(
    pdf: &QPdf,
    pixels: &[u8],
    levels: &[u8],
    width: u32,
    height: u32,
    depth: u8,
) -> Result<QPdfStream, PdfError> {
    debug_assert!(depth <= BitDepth::Eight as u8);
    let row = (width as usize * usize::from(depth)).div_ceil(8);
    let mut mask = Vec::with_capacity(width as usize * height as usize);
    for packed in pixels.chunks_exact(row) {
        for x in 0..width as usize {
            let bit = x * usize::from(depth);
            let shift = 8 - usize::from(depth) - bit % 8;
            let index = (u16::from(packed[bit / 8]) >> shift) & ((1 << depth) - 1);
            mask.push(levels.get(usize::from(index)).copied().unwrap_or(255));
        }
    }
    soft_mask(pdf, &mask, width, height, 8)
}

/// Compresses rows of samples with the "up" filter of PNG, which suits most images.
fn predict(samples: &[u8], width: u32, colors: u8, depth: u8) -> Result<Vec<u8>, PdfError> {
    const UP: u8 = 2;
    let row = (width as usize * usize::from(colors) * usize::from(depth)).div_ceil(8);
    let mut filtered = Vec::with_capacity(samples.len() + samples.len() / row);
    let mut above: Option<&[u8]> = None;
    for current in samples.chunks_exact(row) {
        filtered.push(UP);
        match above {
            Some(above) => {
                filtered.extend(current.iter().zip(above).map(|(a, b)| a.wrapping_sub(*b)))
            }
            None => filtered.extend_from_slice(current),
        }
        above = Some(current);
    }
    deflate(&filtered)
}

/// The zlib data of a PNG, which is split among its `IDAT` chunks.
fn compressed(bytes: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut at = 8;
    while let Some(head) = bytes.get(at..at + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let start = at + 8;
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
