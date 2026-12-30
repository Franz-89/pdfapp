//! The documents the benchmarks work on. They are made here, the same on every run and system,
//! and look like the real thing: pages of text with photos, and colour scans with grain.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use jpeg_encoder::{ColorType, Encoder};
use pdfapp_testkit::RawPdf;

/// Change it when the documents change: old ones are then made again.
const VERSION: &str = "v2";

/// A4 at 300 dpi.
const SCAN: (u16, u16) = (2480, 3508);

pub const SCAN_PAGES: usize = 100;
pub const MERGE_FILES: usize = 10;

pub struct Inputs {
    /// 100 pages of text, one in five with a photo.
    pub text: PathBuf,
    /// The same kind of pages, ten times as many.
    pub long: PathBuf,
    /// 100 pages scanned at 300 dpi.
    pub scans: PathBuf,
    /// The same pages in ten files.
    pub parts: Vec<PathBuf>,
}

/// Makes the documents under `folder`, unless they are there already.
pub fn prepare(folder: &Path) -> Result<Inputs, String> {
    let folder = folder.join(VERSION);
    let inputs = Inputs {
        text: folder.join("text-100.pdf"),
        long: folder.join("text-1000.pdf"),
        scans: folder.join("scans-100.pdf"),
        parts: (0..MERGE_FILES)
            .map(|n| folder.join(format!("scans-part-{n}.pdf")))
            .collect(),
    };
    let done = folder.join("complete");
    if done.is_file() {
        return Ok(inputs);
    }
    fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let write = |path: &Path, bytes: Vec<u8>| {
        fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    println!("Making the input documents, once...");
    write(&inputs.text, text_document(100))?;
    write(&inputs.long, text_document(1000))?;
    let pages = in_parallel(SCAN_PAGES, |n| {
        let (width, height) = SCAN;
        jpeg(&scan(width.into(), height.into(), n as u64), SCAN, 76)
    });
    write(&inputs.scans, image_document(&pages))?;
    for (part, pages) in inputs
        .parts
        .iter()
        .zip(pages.chunks(SCAN_PAGES / MERGE_FILES))
    {
        write(part, image_document(pages))?;
    }
    write(&done, Vec::new())?;
    Ok(inputs)
}

fn in_parallel<T: Send + Sync>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let made: Vec<OnceLock<T>> = (0..count).map(|_| OnceLock::new()).collect();
    let threads = thread::available_parallelism().map_or(1, |n| n.get().min(8));
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(slot) = made.get(n) else {
                        break;
                    };
                    let _ = slot.set(make(n));
                }
            });
        }
    });
    made.into_iter()
        .map(|slot| slot.into_inner().expect("every one was made"))
        .collect()
}

/// Pseudo-random numbers that are the same everywhere (xorshift).
struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Noise {
        Noise(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
}

/// RGB pixels of a printed page as a scanner gives it: grainy off-white paper, lines of words,
/// now and then a coloured picture.
fn scan(width: usize, height: usize, seed: u64) -> Vec<u8> {
    let mut noise = Noise::new(seed + 1);
    let mut page = vec![0u8; width * height * 3];
    for pixel in page.as_chunks_mut::<3>().0 {
        let grain = (noise.next() % 5) as u8;
        pixel.copy_from_slice(&[238 + grain, 236 + grain, 230 + grain]);
    }
    let mut ink = |left: usize, top: usize, across: usize, down: usize, colour: [u8; 3]| {
        for y in top..(top + down).min(height) {
            for x in left..(left + across).min(width) {
                let at = (y * width + x) * 3;
                let grain = page[at] & 15;
                for (channel, value) in colour.iter().enumerate() {
                    page[at + channel] = value.saturating_add(grain);
                }
            }
        }
    };
    let margin = width / 10;
    let line = (height / 62).max(4);
    let mut words = Noise::new(seed + 1_000_003);
    let mut top = margin;
    while top + line < height - margin {
        let mut left = margin;
        while left < width - margin {
            let letters = 2 + words.below(9) as usize;
            for _ in 0..letters {
                // A letter is a stem and a few strokes off it.
                let stem = line / 12 + 1;
                ink(left, top, stem, line / 2, [20, 20, 28]);
                for _ in 0..2 {
                    let at = words.below(line as u64 / 2) as usize;
                    ink(left, top + at, line / 4 + 1, stem, [35, 35, 45]);
                }
                left += line / 3 + 2;
            }
            left += line / 2 + 2;
        }
        top += line;
    }
    if seed.is_multiple_of(4) {
        let (left, top) = (width / 4, height / 3);
        for y in 0..height / 5 {
            for x in 0..width / 2 {
                let at = ((top + y) * width + left + x) * 3;
                let grain = page[at] & 15;
                page[at] = (x * 255 / (width / 2)) as u8;
                page[at + 1] = (y * 255 / (height / 5)) as u8;
                page[at + 2] = 120 + grain;
            }
        }
    }
    page
}

fn jpeg(rgb: &[u8], (width, height): (u16, u16), quality: u8) -> (Vec<u8>, (u16, u16)) {
    let mut out = Vec::new();
    Encoder::new(&mut out, quality)
        .encode(rgb, width, height, ColorType::Rgb)
        .expect("the pixels match the size");
    (out, (width, height))
}

fn image_object(pdf: &mut RawPdf, (data, (width, height)): &(Vec<u8>, (u16, u16))) -> usize {
    pdf.add_stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"
        ),
        data,
    )
}

/// Objects 1 and 2 are the catalog and the page tree.
fn finish(mut pdf: RawPdf, kids: &[usize]) -> Vec<u8> {
    let kids: Vec<String> = kids.iter().map(|n| format!("{n} 0 R")).collect();
    pdf.set(1, "<< /Type /Catalog /Pages 2 0 R >>");
    pdf.set(
        2,
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 595 842] >>",
            kids.len(),
            kids.join(" ")
        ),
    );
    pdf.finish(1)
}

/// One image on each page, covering it.
fn image_document(pages: &[(Vec<u8>, (u16, u16))]) -> Vec<u8> {
    let mut pdf = RawPdf::new();
    pdf.reserve();
    pdf.reserve();
    let kids: Vec<usize> = pages
        .iter()
        .map(|page| {
            let image = image_object(&mut pdf, page);
            let content = pdf.add_stream("", b"q 595 0 0 842 0 0 cm /I Do Q");
            pdf.add(format!(
                "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R \
                 /Resources << /XObject << /I {image} 0 R >> >> >>"
            ))
        })
        .collect();
    finish(pdf, &kids)
}

/// One A4 page scanned at 300 dpi, which compression must be able to make smaller.
pub fn scanned_page() -> Vec<u8> {
    let (width, height) = SCAN;
    let page = jpeg(&scan(width.into(), height.into(), 4), SCAN, 92);
    image_document(&[page])
}

fn text_document(pages: usize) -> Vec<u8> {
    const WORDS: &str = "the report of year shows that each office must keep a copy and send \
                         it before the end month with all figures checked by another person";
    let words: Vec<&str> = WORDS.split(' ').collect();
    let mut noise = Noise::new(7);
    let mut pdf = RawPdf::new();
    pdf.reserve();
    pdf.reserve();
    let font = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let kids: Vec<usize> = (0..pages)
        .map(|n| {
            let photo = n.is_multiple_of(5).then(|| {
                let size = (1200u16, 800u16);
                let rgb = scan(1200, 800, n as u64 * 4);
                let photo = jpeg(&rgb, size, 85);
                image_object(&mut pdf, &photo)
            });
            let lines = if photo.is_some() { 30 } else { 52 };
            let mut content = format!("BT /F1 10 Tf 14 TL 56 800 Td (Page {}) Tj\n", n + 1);
            for _ in 0..lines {
                let line: Vec<&str> = (0..14)
                    .map(|_| words[noise.below(words.len() as u64) as usize])
                    .collect();
                content.push_str(&format!("T* ({}) Tj\n", line.join(" ")));
            }
            content.push_str("ET\n");
            if photo.is_some() {
                content.push_str("q 480 0 0 320 56 40 cm /I Do Q\n");
            }
            let content = pdf.add_stream("", content.as_bytes());
            let image = photo
                .map(|image| format!("/XObject << /I {image} 0 R >>"))
                .unwrap_or_default();
            pdf.add(format!(
                "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R \
                 /Resources << /Font << /F1 {font} 0 R >> {image} >> >>"
            ))
        })
        .collect();
    finish(pdf, &kids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: Vec<u8>) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("made.pdf");
        fs::write(&path, bytes).unwrap();
        (folder, path)
    }

    #[test]
    fn the_documents_are_sound_and_the_same_every_time() {
        let text = text_document(6);
        assert_eq!(text, text_document(6));
        let (_keep, path) = read(text);
        pdfapp_testkit::check(&path, None);
        assert_eq!(pdfapp_testkit::labels(&path, None).len(), 6);

        let page = jpeg(&scan(248, 350, 3), (248, 350), 82);
        assert_eq!(page, jpeg(&scan(248, 350, 3), (248, 350), 82));
        assert_ne!(page, jpeg(&scan(248, 350, 5), (248, 350), 82));
        let (_keep, path) = read(image_document(&[page.clone(), page]));
        pdfapp_testkit::check(&path, None);
    }

    #[test]
    fn work_is_handed_out_in_order() {
        assert_eq!(
            in_parallel(20, |n| n * 2),
            (0..40).step_by(2).collect::<Vec<_>>()
        );
    }
}
