//! JPEG files go into the PDF without being compressed again: only their headers are read.

use pdfapp_core::PdfError;
use qpdf::{QPdf, QPdfObjectLike};

use super::{Image, Shape, check_size, color_space, damaged, stream, unsupported};

/// What the headers of a JPEG say.
#[derive(Default)]
pub(super) struct Header {
    pub width: u32,
    pub height: u32,
    pub components: u8,
    /// The marker of Adobe programs, which store CMYK values inverted.
    pub adobe: bool,
    /// The ICC profile, in numbered pieces.
    pieces: Vec<(u8, Vec<u8>)>,
    exif: Exif,
    /// Resolution of the JFIF header.
    jfif_dpi: Option<(f64, f64)>,
}

impl Header {
    pub fn shape(&self) -> Shape {
        Shape {
            width: self.width,
            height: self.height,
            orientation: self.exif.orientation.unwrap_or(1),
            dpi: self.jfif_dpi.or(self.exif.dpi),
        }
    }

    pub fn profile(&self) -> Vec<u8> {
        let mut pieces: Vec<_> = self.pieces.iter().collect();
        pieces.sort_by_key(|(number, _)| *number);
        pieces
            .iter()
            .flat_map(|(_, piece)| piece.iter().copied())
            .collect()
    }
}

#[derive(Default)]
pub(super) struct Exif {
    pub orientation: Option<u16>,
    pub dpi: Option<(f64, f64)>,
}

/// Puts in a document the picture of the file, without its private notes.
pub(super) fn load(pdf: &QPdf, bytes: &[u8]) -> Result<Image, PdfError> {
    // The orientation is in what is removed.
    let header = header(bytes)?;
    check_size(header.width, header.height)?;

    let profile = header.profile();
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
        &without_private_data(bytes).ok_or_else(|| damaged("the JPEG is cut short"))?,
    )?;
    xobject.get_dictionary().set("/ColorSpace", space);

    Ok(Image {
        xobject: xobject.as_object().clone(),
        shape: header.shape(),
    })
}

/// Reads the segments up to the pixels, and checks that the file is not cut short.
pub(super) fn header(bytes: &[u8]) -> Result<Header, PdfError> {
    match segments(bytes)? {
        (header, true) => Ok(header),
        (_, false) => Err(damaged("the JPEG is cut short")),
    }
}

/// The segments up to the pixels, and whether the end marker follows them.
pub(super) fn segments(bytes: &[u8]) -> Result<(Header, bool), PdfError> {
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
                    header.pieces.push((*number, part.to_vec()));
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
    Ok((header, ends))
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

/// The same picture without what its file says besides it: where and when it was taken, with which
/// camera, by whom, the small copies, the comments, and all that follows its end. The compressed
/// pixels are the same bytes, and the color profile stays. `None` when it is cut before them.
pub(super) fn without_private_data(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes.get(..2)?.to_vec();
    let mut at = 2;
    let mut has_pixels = false;
    while let Some((marker, segment, next)) = segment(bytes, at) {
        at = next;
        let data = segment.get(2..).unwrap_or_default();
        match marker {
            // Phones put other pictures after the end, with all their notes.
            0xd9 => break,
            // The header may have a small copy of the picture after its 12 fixed bytes.
            0xe0 if data.starts_with(b"JFIF\0") && data.len() >= 14 => {
                out.extend([0xff, 0xe0, 0, 16]);
                out.extend(&data[..12]);
                out.extend([0, 0]);
                continue;
            }
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => {}
            // How the colors are stored.
            0xee if data.starts_with(b"Adobe") => {}
            // The other notes of programs, and comments.
            0xe0..=0xef | 0xfe => continue,
            _ => {}
        }
        out.extend([0xff, marker]);
        out.extend(segment);
        if marker == 0xda {
            has_pixels = true;
            let length = pixels(&bytes[at..]);
            out.extend(&bytes[at..at + length]);
            at += length;
        }
    }
    // Where a mistake in the file stops this, it stops the readers too: they show what comes before.
    has_pixels.then(|| {
        out.extend([0xff, 0xd9]);
        out
    })
}

/// The next segment: its marker, its bytes from the length on, and where it ends.
fn segment(bytes: &[u8], mut at: usize) -> Option<(u8, &[u8], usize)> {
    loop {
        // What is not a marker here is a mistake of whoever wrote the file.
        at += bytes.get(at..)?.iter().position(|&byte| byte == 0xff)?;
        while *bytes.get(at)? == 0xff {
            at += 1;
        }
        let marker = bytes[at];
        at += 1;
        match marker {
            0xd9 => return Some((marker, &[], at)),
            0x00 | 0x01 | 0xd0..=0xd8 => {}
            _ => {
                let length = bytes.get(at..at + 2)?;
                let length = usize::from(u16::from_be_bytes([length[0], length[1]])).max(2);
                return Some((marker, bytes.get(at..at + length)?, at + length));
            }
        }
    }
}

/// How many bytes of compressed pixels there are, up to a marker that can follow them: a progressive
/// picture has more than one part. Other markers are mistakes, which the readers go over.
fn pixels(bytes: &[u8]) -> usize {
    let follows = |pair: &[u8]| {
        pair[0] == 0xff && matches!(pair[1], 0xc4 | 0xcc | 0xd9..=0xdd | 0xe0..=0xef | 0xfe)
    };
    bytes.windows(2).position(follows).unwrap_or(bytes.len())
}

/// Rewrites the segments before the pixels: the profile goes after the JFIF and EXIF ones,
/// which must come first, and any other profile is left out.
pub(super) fn with_profile(bytes: &[u8], profile: &[u8]) -> Option<Vec<u8>> {
    const NAME: &[u8] = b"ICC_PROFILE\0";
    // A segment holds 65535 bytes: its length, the name, two counters and a piece.
    const PIECE: usize = 65_535 - 2 - 12 - 2;
    let count = u8::try_from(profile.len().div_ceil(PIECE)).ok()?;
    let mut own = Vec::new();
    for (number, piece) in (1..=count).zip(profile.chunks(PIECE)) {
        own.extend([0xff, 0xe2]);
        own.extend(((piece.len() + 16) as u16).to_be_bytes());
        own.extend(NAME);
        own.extend([number, count]);
        own.extend(piece);
    }

    let mut out = bytes.get(..2)?.to_vec();
    let mut at = 2;
    loop {
        let start = at;
        while *bytes.get(at)? != 0xff {
            at += 1;
        }
        while *bytes.get(at)? == 0xff {
            at += 1;
        }
        let marker = bytes[at];
        at += 1;
        let alone = matches!(marker, 0x00 | 0x01 | 0xd0..=0xd9);
        if !alone {
            let length = bytes.get(at..at + 2)?;
            at += usize::from(u16::from_be_bytes([length[0], length[1]])).max(2);
        }
        let segment = bytes.get(start..at)?;
        if !matches!(marker, 0xe0 | 0xe1) {
            out.append(&mut own);
        }
        let profile = marker == 0xe2
            && segment
                .windows(NAME.len())
                .take(8)
                .any(|window| window == NAME);
        if !profile {
            out.extend(segment);
        }
        if marker == 0xda {
            out.extend(&bytes[at..]);
            return Some(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_in_the_pixels_or_after_them_keeps_the_picture() {
        // A table, the start of the pixels, and pixels with an escaped 0xff and a stray marker.
        let picture = b"\xff\xd8\xff\xdb\0\x03\x01\xff\xda\0\x03\x01\x10\xff\0\x20\xff\x05\x30";
        let whole = [&picture[..], b"\xff\xd9"].concat();
        assert_eq!(without_private_data(&whole).as_ref(), Some(&whole));
        for rest in [
            &b"\xff\xfe\0\x08secret\xff\xd9"[..],
            // A comment that says it is longer than the file.
            b"\xff\xfe\x70\0secret\xff\xd9",
            b"\xff\xd9\xff\xd8secret",
            b"",
        ] {
            let file = [&picture[..], rest].concat();
            assert_eq!(
                without_private_data(&file).as_ref(),
                Some(&whole),
                "{rest:?}"
            );
        }
        assert_eq!(without_private_data(b"\xff\xd8\xff\xe1\0\x08Exif"), None);
    }
}
