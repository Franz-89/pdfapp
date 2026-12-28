//! Comparing rendered pages, and the little image handling the harness needs.

use pdfapp_core::Bitmap;

/// How different two renderings of a page may be. Differences are measured against what is
/// drawn on the two pages, not against their area: a page of a few lines is mostly paper, and
/// losing all of them would otherwise change almost nothing.
#[derive(Clone, Copy, Debug)]
pub struct Tolerance {
    /// A drawn block has changed when it differs by more than this share of its contrast with
    /// the paper.
    pub block: f64,
    /// The share of the drawn blocks that may have changed.
    pub changed: f64,
}

/// For operations that keep the content as it is.
pub const SAME: Tolerance = Tolerance {
    block: 0.5,
    changed: 0.01,
};

/// For pages that were turned: smoothing changes, and note icons stay upright by design.
pub const TURNED: Tolerance = Tolerance {
    block: 0.5,
    changed: 0.25,
};

/// For turned pages with hardly anything on them but such icons. A blank page scores 0.66 or
/// more.
pub const ICONS: Tolerance = Tolerance {
    block: 0.5,
    changed: 0.50,
};

/// For images made or compressed again, which lose detail but must show the same page.
pub const COMPRESSED: Tolerance = Tolerance {
    block: 0.6,
    changed: 0.20,
};

/// Side of the blocks compared, in pixels.
const BLOCK: usize = 4;

/// Less contrast than this is grain, not something drawn or changed.
const FAINT: u8 = 10;

/// The average colour of each block of a part of the page, starting at `(x0, y0)`.
fn blocks(page: &Bitmap, (x0, y0): (usize, usize), width: usize, height: usize) -> Vec<[u8; 3]> {
    let mut averages = Vec::new();
    for top in (0..height).step_by(BLOCK) {
        for left in (0..width).step_by(BLOCK) {
            let mut sum = [0u32; 3];
            let mut count = 0;
            for y in top..height.min(top + BLOCK) {
                let row = &page.rgba[(y0 + y) * page.width as usize * 4..];
                for x in left..width.min(left + BLOCK) {
                    for (channel, sum) in sum.iter_mut().enumerate() {
                        *sum += u32::from(row[(x0 + x) * 4 + channel]);
                    }
                    count += 1;
                }
            }
            averages.push(sum.map(|sum| (sum / count) as u8));
        }
    }
    averages
}

/// The commonest colour, roughly.
fn paper(blocks: &[[u8; 3]]) -> [u8; 3] {
    let mut seen = std::collections::HashMap::new();
    for block in blocks {
        *seen.entry(block.map(|c| c / 8)).or_insert(0u32) += 1;
    }
    let commonest = seen
        .into_iter()
        .max_by_key(|&(colour, count)| (count, colour));
    commonest.map_or([255; 3], |(colour, _)| colour.map(|c| c * 8 + 7))
}

fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// The share of the drawn blocks that changed, and how many they are, with the pages laid on
/// each other as well as they can: turning a page can move everything by a pixel.
fn changes(expected: &Bitmap, actual: &Bitmap, tolerance: Tolerance) -> (usize, f64) {
    let width = (expected.width.min(actual.width) as usize).saturating_sub(1);
    let height = (expected.height.min(actual.height) as usize).saturating_sub(1);
    let mut best: Option<(usize, f64)> = None;
    for (dx, dy) in [
        (0, 0),
        (0, 1),
        (1, 0),
        (1, 1),
        (2, 0),
        (0, 2),
        (2, 1),
        (1, 2),
        (2, 2),
    ] {
        // An offset of 1 is no shift: each page loses a pixel at each side at most.
        let (x, y) = ((dx + 1) % 3, (dy + 1) % 3);
        let a = blocks(
            expected,
            (usize::from(x == 0), usize::from(y == 0)),
            width,
            height,
        );
        let b = blocks(
            actual,
            (usize::from(x == 2), usize::from(y == 2)),
            width,
            height,
        );
        let paper = paper(&a);
        let (mut changed, mut drawn) = (0usize, 0usize);
        for (&a, &b) in a.iter().zip(&b) {
            let contrast = distance(a, paper).max(distance(b, paper));
            let difference = distance(a, b);
            if contrast > FAINT || difference > FAINT {
                drawn += 1;
                let allowed = f64::from(contrast) * tolerance.block;
                if difference > FAINT && f64::from(difference) > allowed {
                    changed += 1;
                }
            }
        }
        let share = changed as f64 / drawn.max(1) as f64;
        if best.is_none_or(|(_, best)| share < best) {
            best = Some((changed, share));
        }
    }
    best.expect("there are offsets")
}

/// Says how `actual` differs from `expected`, or `None` if it is within the tolerance.
pub fn difference(expected: &Bitmap, actual: &Bitmap, tolerance: Tolerance) -> Option<String> {
    // Rounding the size of a page can move a pixel.
    if expected.width.abs_diff(actual.width) > 2 || expected.height.abs_diff(actual.height) > 2 {
        return Some(format!(
            "drawn {}x{} instead of {}x{}",
            actual.width, actual.height, expected.width, expected.height
        ));
    }
    let (changed, share) = changes(expected, actual, tolerance);
    (changed > 1 && share > tolerance.changed).then(|| {
        format!(
            "looks different: {:.0}% of what is drawn changed",
            share * 100.0
        )
    })
}

/// The page brought to another size, averaging the pixels that fall together.
pub fn resized(page: &Bitmap, width: u32, height: u32) -> Bitmap {
    let span = |at: u32, from: u32, to: u32| {
        let start = u64::from(at) * u64::from(from) / u64::from(to);
        let end = (u64::from(at + 1) * u64::from(from)).div_ceil(u64::from(to));
        start as usize..(end as usize).max(start as usize + 1)
    };
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u64; 4];
            let mut count = 0;
            for from_y in span(y, page.height, height) {
                for from_x in span(x, page.width, width) {
                    let at = (from_y * page.width as usize + from_x) * 4;
                    for (channel, sum) in sum.iter_mut().enumerate() {
                        *sum += u64::from(page.rgba[at + channel]);
                    }
                    count += 1;
                }
            }
            rgba.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    Bitmap {
        width,
        height,
        rgba,
    }
}

/// The smallest rectangle holding everything that is not white. `None` for a white page.
pub fn drawn_part(page: &Bitmap) -> Option<Bitmap> {
    let (mut left, mut top, mut right, mut bottom) = (page.width, page.height, 0, 0);
    for (index, pixel) in page.rgba.as_chunks::<4>().0.iter().enumerate() {
        if pixel[..3].iter().any(|&c| c < 245) {
            let (x, y) = (index as u32 % page.width, index as u32 / page.width);
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
        }
    }
    (right > left).then(|| {
        let rgba = (top..bottom)
            .flat_map(|y| {
                let start = ((y * page.width + left) * 4) as usize;
                &page.rgba[start..start + ((right - left) * 4) as usize]
            })
            .copied()
            .collect();
        Bitmap {
            width: right - left,
            height: bottom - top,
            rgba,
        }
    })
}

/// Reads a PNG or a JPEG, as it looks on white paper.
pub fn decode(bytes: &[u8]) -> Result<Bitmap, String> {
    if bytes.starts_with(b"\x89PNG") {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let size = reader.output_buffer_size().ok_or("too large")?;
        let mut pixels = vec![0; size];
        let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
        pixels.truncate(info.buffer_size());
        let channels = info.color_type.samples();
        let rgba = pixels
            .chunks_exact(channels)
            .flat_map(|p| {
                let (colour, alpha) = match channels {
                    1 => ([p[0]; 3], 255),
                    2 => ([p[0]; 3], p[1]),
                    3 => ([p[0], p[1], p[2]], 255),
                    _ => ([p[0], p[1], p[2]], p[3]),
                };
                let on_white = colour.map(|c| {
                    let (c, a) = (u32::from(c), u32::from(alpha));
                    ((c * a + 255 * (255 - a)) / 255) as u8
                });
                [on_white[0], on_white[1], on_white[2], 255]
            })
            .collect();
        return Ok(Bitmap {
            width: info.width,
            height: info.height,
            rgba,
        });
    }
    let mut decoder =
        zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(bytes));
    decoder.decode_headers().map_err(|e| e.to_string())?;
    let pixels = decoder.decode().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("no size")?;
    let channels = pixels.len() / (width * height).max(1);
    if channels == 0 {
        return Err("no pixels".into());
    }
    let rgba = pixels
        .chunks_exact(channels)
        .flat_map(|p| match channels {
            1 | 2 => [p[0], p[0], p[0], 255],
            _ => [p[0], p[1], p[2], 255],
        })
        .collect();
    Ok(Bitmap {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// The page turned 90 degrees clockwise.
pub fn turned(page: &Bitmap) -> Bitmap {
    let (width, height) = (page.width as usize, page.height as usize);
    let mut rgba = Vec::with_capacity(page.rgba.len());
    for y in 0..width {
        for x in 0..height {
            let from = ((height - 1 - x) * width + y) * 4;
            rgba.extend_from_slice(&page.rgba[from..from + 4]);
        }
    }
    Bitmap {
        width: page.height,
        height: page.width,
        rgba,
    }
}

/// A PNG of RGB pixels, stored without compression: enough to feed "images to PDF".
pub fn png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), (width * height * 3) as usize);
    let mut raw = Vec::new();
    for row in rgb.chunks_exact(width as usize * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        let length = block.len() as u16;
        zlib.extend(length.to_le_bytes());
        zlib.extend((!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend(adler32(&raw).to_be_bytes());

    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", header), (b"IDAT", zlib), (b"IEND", Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let mut chunk = name.to_vec();
        chunk.extend(data);
        let crc = crc32(&chunk);
        out.extend(chunk);
        out.extend(crc.to_be_bytes());
    }
    out
}

fn adler32(bytes: &[u8]) -> u32 {
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    b << 16 | a
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xedb8_8320 * (c & 1))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(width: u32, height: u32, pixel: impl Fn(u32, u32) -> u8) -> Bitmap {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let v = pixel(x, y);
                rgba.extend([v, v, v, 255]);
            }
        }
        Bitmap {
            width,
            height,
            rgba,
        }
    }

    /// Short lines of "words" on white, as a sparse page has.
    fn lines(rows: &'static [u32]) -> Bitmap {
        bitmap(400, 600, move |x, y| {
            let row = rows.iter().any(|&top| (top..top + 6).contains(&y));
            if row && (40..200).contains(&x) && x % 7 < 3 {
                0
            } else {
                255
            }
        })
    }

    #[test]
    fn a_blank_or_another_sparse_page_is_not_the_same() {
        let page = lines(&[40, 60, 80]);
        let blank = bitmap(400, 600, |_, _| 255);
        for tolerance in [SAME, TURNED, ICONS, COMPRESSED] {
            assert!(difference(&page, &blank, tolerance).is_some());
            assert!(difference(&blank, &page, tolerance).is_some());
            assert!(difference(&page, &lines(&[40]), tolerance).is_some());
            assert!(difference(&page, &lines(&[300, 320, 340]), tolerance).is_some());
            assert_eq!(difference(&page, &page, tolerance), None);
            assert_eq!(difference(&blank, &blank, tolerance), None);
        }
        let grain = bitmap(400, 600, |x, y| 255 - ((x + y) % 6) as u8);
        assert_eq!(difference(&blank, &grain, SAME), None);
        assert!(difference(&page, &bitmap(400, 640, |_, _| 255), SAME).is_some());
    }

    #[test]
    fn pages_can_be_resized_and_cropped() {
        let page = bitmap(8, 8, |x, y| if x >= 4 && y >= 2 { 0 } else { 255 });
        let small = resized(&page, 4, 4);
        assert_eq!(
            (small.width, small.rgba[0], small.rgba[4 * 4 + 8]),
            (4, 255, 0)
        );
        let part = drawn_part(&page).unwrap();
        assert_eq!((part.width, part.height), (4, 6));
        assert!(drawn_part(&bitmap(3, 3, |_, _| 255)).is_none());
    }

    #[test]
    fn a_png_is_decoded_and_a_broken_one_refused() {
        let bytes = png(2, 1, &[10, 20, 30, 40, 50, 60]);
        let page = decode(&bytes).unwrap();
        assert_eq!((page.width, page.height), (2, 1));
        assert_eq!(page.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
        assert!(decode(&bytes[..20]).is_err());
        assert!(decode(b"nothing").is_err());
    }

    #[test]
    fn turning_moves_the_left_column_to_the_top() {
        // 3 wide, 2 high: the value says where the pixel was.
        let page = bitmap(3, 2, |x, y| (y * 3 + x) as u8);
        let turned = turned(&page);
        assert_eq!((turned.width, turned.height), (2, 3));
        let values: Vec<u8> = turned
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0])
            .collect();
        assert_eq!(values, [3, 0, 4, 1, 5, 2]);
    }

    #[test]
    fn a_png_has_right_checksums() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }
}
