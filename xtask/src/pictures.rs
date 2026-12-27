//! Comparing rendered pages, and the little image handling the harness needs.

use pdfapp_core::Bitmap;

/// How different two renderings of a page may be.
#[derive(Clone, Copy, Debug)]
pub struct Tolerance {
    /// Mean difference of a colour channel, out of 255.
    pub mean: f64,
    /// Share of the pixels that differ visibly.
    pub changed: f64,
}

/// For operations that keep the content as it is. Turning a page changes how text is smoothed,
/// and some note icons stay upright by design, so not every block is identical.
pub const SAME: Tolerance = Tolerance {
    mean: 5.0,
    changed: 0.02,
};

/// For lossy compression: images lose detail, but the page must still be the same page.
pub const COMPRESSED: Tolerance = Tolerance {
    mean: 8.0,
    changed: 0.12,
};

/// Side of the blocks compared, in pixels.
const BLOCK: usize = 4;

/// A channel differing by more than this is visible.
const VISIBLE: u8 = 40;

/// Says how `actual` differs from `expected`, or `None` if it is within the tolerance.
pub fn difference(expected: &Bitmap, actual: &Bitmap, tolerance: Tolerance) -> Option<String> {
    // Rounding the size of a page can move a pixel.
    if expected.width.abs_diff(actual.width) > 2 || expected.height.abs_diff(actual.height) > 2 {
        return Some(format!(
            "drawn {}x{} instead of {}x{}",
            actual.width, actual.height, expected.width, expected.height
        ));
    }
    // Averages of small blocks: an edge falling on the next pixel is not a change, and a page
    // turned or written again can be drawn like that.
    let width = expected.width.min(actual.width) as usize;
    let height = expected.height.min(actual.height) as usize;
    let block = |page: &Bitmap, left: usize, top: usize| {
        let mut sum = [0u32; 3];
        let mut count = 0;
        for y in top..height.min(top + BLOCK) {
            let row = &page.rgba[y * page.width as usize * 4..];
            for x in left..width.min(left + BLOCK) {
                for (channel, sum) in sum.iter_mut().enumerate() {
                    *sum += u32::from(row[x * 4 + channel]);
                }
                count += 1;
            }
        }
        sum.map(|sum| (sum / count) as u8)
    };
    let (mut sum, mut changed, mut blocks) = (0u64, 0u64, 0u64);
    for top in (0..height).step_by(BLOCK) {
        for left in (0..width).step_by(BLOCK) {
            let (a, b) = (block(expected, left, top), block(actual, left, top));
            let mut worst = 0;
            for channel in 0..3 {
                let d = a[channel].abs_diff(b[channel]);
                sum += u64::from(d);
                worst = worst.max(d);
            }
            changed += u64::from(worst > VISIBLE);
            blocks += 1;
        }
    }
    let blocks = blocks.max(1) as f64;
    let mean = sum as f64 / (blocks * 3.0);
    let changed = changed as f64 / blocks;
    (mean > tolerance.mean || changed > tolerance.changed).then(|| {
        format!(
            "looks different: mean {mean:.1}/255, {:.1}% of the page",
            changed * 100.0
        )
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

/// Width and height of a JPEG or PNG, read from its header.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        return Some((number(16)?, number(20)?));
    }
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let segment = bytes.get(at..at + 4)?;
        let (marker, length) = (segment[1], u16::from_be_bytes([segment[2], segment[3]]));
        // The start-of-frame markers, which are not the tables sharing their range.
        if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
            let frame = bytes.get(at + 5..at + 9)?;
            let height = u16::from_be_bytes([frame[0], frame[1]]);
            let width = u16::from_be_bytes([frame[2], frame[3]]);
            return Some((width.into(), height.into()));
        }
        at += 2 + usize::from(length);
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

    #[test]
    fn small_noise_passes_and_a_missing_block_does_not() {
        let page = bitmap(100, 100, |_, _| 255);
        let noisy = bitmap(100, 100, |x, _| if x.is_multiple_of(7) { 252 } else { 255 });
        assert_eq!(difference(&page, &noisy, SAME), None);
        // Thin lines one pixel further are the same page; one line gone from six is not.
        let lines = |shift: u32| {
            bitmap(100, 96, move |_, y| {
                if (y + shift).is_multiple_of(16) {
                    0
                } else {
                    255
                }
            })
        };
        assert_eq!(difference(&lines(0), &lines(15), SAME), None);
        let lost = bitmap(100, 96, |_, y| {
            if y.is_multiple_of(16) && y != 32 {
                0
            } else {
                255
            }
        });
        assert!(difference(&lines(0), &lost, SAME).is_some());
        let holed = bitmap(100, 100, |x, y| if x < 20 && y < 20 { 0 } else { 255 });
        assert!(difference(&page, &holed, SAME).is_some());
        // A little lighter or darker everywhere is what compression may do, not rotation.
        let dull = bitmap(100, 100, |_, _| 249);
        assert!(difference(&page, &dull, SAME).is_some());
        assert_eq!(difference(&page, &dull, COMPRESSED), None);
        assert!(difference(&page, &bitmap(101, 101, |_, _| 255), SAME).is_none());
        assert!(difference(&page, &bitmap(100, 140, |_, _| 255), SAME).is_some());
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
    fn a_png_says_its_size_and_has_right_checksums() {
        let bytes = png(300, 200, &vec![7; 300 * 200 * 3]);
        assert_eq!(size(&bytes), Some((300, 200)));
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn the_size_of_a_jpeg_is_in_its_frame_header() {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0];
        jpeg.extend([0xff, 0xc4, 0, 3, 0]);
        jpeg.extend([0xff, 0xc2, 0, 11, 8, 0, 20, 0, 30, 1, 0, 0, 0]);
        assert_eq!(size(&jpeg), Some((30, 20)));
        assert_eq!(size(&jpeg[..10]), None);
        assert_eq!(size(b"not an image"), None);
    }
}
