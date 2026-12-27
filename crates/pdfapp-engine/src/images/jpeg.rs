//! JPEG files go into the PDF as they are: only their headers are read.

use pdfapp_core::PdfError;
use qpdf::{QPdf, QPdfObjectLike};

use super::{Image, check_size, color_space, damaged, stream, unsupported};

/// What the headers of a JPEG say.
#[derive(Default)]
pub(super) struct Header {
    pub width: u32,
    pub height: u32,
    pub components: u8,
    /// The marker of Adobe programs, which store CMYK values inverted.
    pub adobe: bool,
    profile: Vec<(u8, Vec<u8>)>,
    exif: Exif,
    /// Resolution of the JFIF header.
    jfif_dpi: Option<(f64, f64)>,
}

#[derive(Default)]
pub(super) struct Exif {
    pub orientation: Option<u16>,
    pub dpi: Option<(f64, f64)>,
}

pub(super) fn load(pdf: &QPdf, bytes: &[u8]) -> Result<Image, PdfError> {
    let mut header = header(bytes)?;
    check_size(header.width, header.height)?;

    header.profile.sort_by_key(|(number, _)| *number);
    let profile: Vec<u8> = header
        .profile
        .iter()
        .flat_map(|(_, part)| part.iter().copied())
        .collect();
    let space = color_space(pdf, header.components, Some(&profile))?;
    let decode = if header.components == 4 && header.adobe {
        " /Decode [1 0 1 0 1 0 1 0]"
    } else {
        ""
    };
    let xobject = stream(
        pdf,
        &format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8 \
             /Filter /DCTDecode{decode}",
            header.width, header.height
        ),
        bytes,
    )?;
    xobject.get_dictionary().set("/ColorSpace", space);

    Ok(Image {
        xobject: xobject.as_object().clone(),
        width: header.width,
        height: header.height,
        orientation: header.exif.orientation.unwrap_or(1),
        dpi: header.jfif_dpi.or(header.exif.dpi),
    })
}

/// Reads the segments up to the pixels, and checks that the file is not cut short.
pub(super) fn header(bytes: &[u8]) -> Result<Header, PdfError> {
    let cut = || damaged("the JPEG is cut short");
    let mut header = Header::default();
    let mut at = 2;
    loop {
        // Markers may be preceded by any number of 0xff, and by stray bytes in bad files.
        while *bytes.get(at).ok_or_else(cut)? != 0xff {
            at += 1;
        }
        while *bytes.get(at).ok_or_else(cut)? == 0xff {
            at += 1;
        }
        let marker = bytes[at];
        at += 1;
        match marker {
            0x00 | 0x01 | 0xd0..=0xd8 => continue,
            0xd9 => return Err(damaged("the JPEG has no pixels")),
            _ => {}
        }
        let length = bytes.get(at..at + 2).ok_or_else(cut)?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        let data = bytes.get(at + 2..at + length.max(2)).ok_or_else(cut)?;
        at += length.max(2);
        match marker {
            // Baseline, extended and progressive: what PDF readers decode.
            0xc0..=0xc2 => {
                let &[precision, h1, h0, w1, w0, components, ..] = data else {
                    return Err(cut());
                };
                if precision != 8 {
                    return Err(unsupported(format!("a JPEG with {precision} bits")));
                }
                if !matches!(components, 1 | 3 | 4) {
                    return Err(unsupported(format!("a JPEG with {components} channels")));
                }
                header.width = u32::from(u16::from_be_bytes([w1, w0]));
                header.height = u32::from(u16::from_be_bytes([h1, h0]));
                header.components = components;
            }
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Err(unsupported("a lossless or arithmetic JPEG"));
            }
            0xe0 => {
                if let Some([_, _, unit, x1, x0, y1, y0, ..]) = data.strip_prefix(b"JFIF\0") {
                    // Unit 0 only tells the shape of the pixels.
                    let per_inch = match unit {
                        1 => 1.0,
                        2 => 2.54,
                        _ => continue,
                    };
                    let dpi = |high, low| f64::from(u16::from_be_bytes([high, low])) * per_inch;
                    header.jfif_dpi = Some((dpi(*x1, *x0), dpi(*y1, *y0)));
                }
            }
            0xe1 => {
                if let Some(tiff) = data.strip_prefix(b"Exif\0\0") {
                    header.exif = exif(tiff);
                }
            }
            0xe2 => {
                if let Some([number, _count, part @ ..]) = data.strip_prefix(b"ICC_PROFILE\0") {
                    header.profile.push((*number, part.to_vec()));
                }
            }
            0xee => header.adobe |= data.starts_with(b"Adobe"),
            0xda => break,
            _ => {}
        }
    }
    if header.components == 0 {
        return Err(damaged("the JPEG does not tell its size"));
    }
    // Inside the pixels 0xff is always escaped, so this is the end marker. Some cameras write
    // more after it.
    let ends = bytes[at..].windows(2).any(|pair| pair == [0xff, 0xd9]);
    if ends { Ok(header) } else { Err(cut()) }
}

/// Orientation and resolution from the TIFF structure of EXIF. What is wrong is ignored.
pub(super) fn exif(tiff: &[u8]) -> Exif {
    let little = tiff.starts_with(b"II");
    let short = |at: usize| -> Option<u16> {
        let bytes = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |at: usize| -> Option<u32> {
        let bytes = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let mut found = Exif::default();
    let Some(start) = long(4).map(|start| start as usize) else {
        return found;
    };
    let (mut x, mut y, mut unit) = (None, None, 2);
    for index in 0..short(start).unwrap_or(0) {
        let entry = start.saturating_add(2 + usize::from(index) * 12);
        let value = entry.saturating_add(8);
        let ratio = || {
            let at = long(value)? as usize;
            let (top, bottom) = (long(at)?, long(at.checked_add(4)?)?);
            (bottom != 0).then(|| f64::from(top) / f64::from(bottom))
        };
        match short(entry) {
            Some(0x0112) => {
                found.orientation = short(value).filter(|o| (1..=8).contains(o));
            }
            Some(0x011a) => x = ratio(),
            Some(0x011b) => y = ratio(),
            Some(0x0128) => unit = short(value).unwrap_or(2),
            _ => {}
        }
    }
    let per_inch = if unit == 3 { 2.54 } else { 1.0 };
    found.dpi = x.zip(y).map(|(x, y)| (x * per_inch, y * per_inch));
    found
}
