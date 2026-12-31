//! Image files made in code, and reading back pixels.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use jpeg_encoder::{ColorType, Encoder, PixelDensity, PixelDensityUnit};

pub type Rgb = [u8; 3];

pub const RED: Rgb = [220, 30, 30];
pub const GREEN: Rgb = [30, 180, 30];
pub const BLUE: Rgb = [30, 30, 220];
pub const WHITE: Rgb = [255, 255, 255];

/// The color of each quarter as seen: top left, top right, bottom left, bottom right.
pub const QUARTERS: [Rgb; 4] = [RED, GREEN, BLUE, WHITE];

/// Which quarter a pixel is in.
pub fn quarter(x: u32, y: u32, width: u32, height: u32) -> usize {
    usize::from(x * 2 >= width) + 2 * usize::from(y * 2 >= height)
}

pub fn quarters(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| QUARTERS[quarter(x, y, width, height)]))
        .collect()
}

pub fn jpeg(width: u16, height: u16, color: ColorType, data: &[u8]) -> Vec<u8> {
    jpeg_with(width, height, color, data, |_| {})
}

pub fn jpeg_with(
    width: u16,
    height: u16,
    color: ColorType,
    data: &[u8],
    configure: impl FnOnce(&mut Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 100);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    configure(&mut encoder);
    encoder.encode(data, width, height, color).unwrap();
    bytes
}

pub fn jpeg_at(width: u16, height: u16, dpi: u16) -> Vec<u8> {
    let data = quarters(width.into(), height.into());
    jpeg_with(width, height, ColorType::Rgb, &data, |encoder| {
        encoder.set_density(PixelDensity {
            density: (dpi, dpi),
            unit: PixelDensityUnit::Inches,
        });
    })
}

/// Adds an EXIF segment with an orientation and a resolution, right after the start.
pub fn with_exif(jpeg: &[u8], orientation: u16, dpi: Option<u32>) -> Vec<u8> {
    let entries: u16 = if dpi.is_some() { 4 } else { 1 };
    let after = 8 + 2 + u32::from(entries) * 12 + 4;
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    tiff.extend(entries.to_be_bytes());
    let mut entry = |tag: u16, kind: u16, value: [u8; 4]| {
        tiff.extend(tag.to_be_bytes());
        tiff.extend(kind.to_be_bytes());
        tiff.extend(1u32.to_be_bytes());
        tiff.extend(value);
    };
    let short = |n: u16| [(n >> 8) as u8, n as u8, 0, 0];
    entry(0x0112, 3, short(orientation));
    if dpi.is_some() {
        entry(0x011a, 5, after.to_be_bytes());
        entry(0x011b, 5, after.to_be_bytes());
        entry(0x0128, 3, short(2));
    }
    tiff.extend(0u32.to_be_bytes());
    if let Some(dpi) = dpi {
        tiff.extend(dpi.to_be_bytes());
        tiff.extend(1u32.to_be_bytes());
    }
    let mut segment = vec![0xff, 0xe1];
    segment.extend((tiff.len() as u16 + 8).to_be_bytes());
    segment.extend(b"Exif\0\0");
    segment.extend(tiff);
    let mut all = jpeg[..2].to_vec();
    all.extend(segment);
    all.extend(&jpeg[2..]);
    all
}

/// The photo of a phone: the picture with this orientation, a color profile, and what it says of
/// whoever took it. Then the same without what is private.
pub fn with_private_notes(plain: &[u8], orientation: u16) -> (Vec<u8>, Vec<u8>) {
    let segment = |marker: u8, data: &[u8]| {
        let length = (data.len() as u16 + 2).to_be_bytes();
        [&[0xff, marker], &length[..], data].concat()
    };
    let icc = [&b"ICC_PROFILE\0\x01\x01"[..], &profile(b"RGB ")].concat();
    let icc = segment(0xe2, &icc);
    let notes = [
        segment(0xe0, b"JFXX\0\x10secret"),
        segment(0xe1, b"http://ns.adobe.com/xap/1.0/\0secret"),
        segment(0xe2, b"MPF\0secret"),
        icc.clone(),
        segment(0xed, b"Photoshop 3.0\0secret"),
        segment(0xfe, b"secret"),
    ];
    // After the JFIF header, which must stay the first. Other pictures come after the end.
    let (start, rest) = plain.split_at(2 + 18);
    assert_eq!(&start[2..11], b"\xff\xe0\0\x10JFIF\0");
    let photo = [start, &notes.concat(), rest, b"\xff\xd8secret"].concat();
    let photo = with_exif(&photo, orientation, None);
    (photo, [start, &icc, rest].concat())
}

/// A profile that is only good enough to be told apart.
pub fn profile(signature: &[u8; 4]) -> Vec<u8> {
    let mut bytes = vec![7; 200];
    bytes[16..20].copy_from_slice(signature);
    bytes
}

pub struct Png {
    pub width: u32,
    pub height: u32,
    pub color: png::ColorType,
    pub depth: u8,
    /// Packed rows, as PNG stores them.
    pub data: Vec<u8>,
    pub palette: Option<Vec<u8>>,
    pub transparency: Option<Vec<u8>>,
}

impl Png {
    pub fn new(width: u32, height: u32, color: png::ColorType, depth: u8) -> Png {
        Png {
            width,
            height,
            color,
            depth,
            data: Vec::new(),
            palette: None,
            transparency: None,
        }
    }

    /// Fills the image from one list of samples per pixel.
    pub fn pixels(mut self, pixel: impl Fn(u32, u32) -> Vec<u16>) -> Png {
        for y in 0..self.height {
            let samples: Vec<u16> = (0..self.width).flat_map(|x| pixel(x, y)).collect();
            self.data.extend(pack(&samples, self.depth));
        }
        self
    }

    pub fn build(&self) -> Vec<u8> {
        self.written(png::Compression::default())
    }

    pub fn written(&self, compression: png::Compression) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_compression(compression);
        encoder.set_color(self.color);
        encoder.set_depth(png::BitDepth::from_u8(self.depth).unwrap());
        if let Some(palette) = &self.palette {
            encoder.set_palette(palette.clone());
        }
        if let Some(transparency) = &self.transparency {
            encoder.set_trns(transparency.clone());
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.data).unwrap();
        writer.finish().unwrap();
        bytes
    }
}

fn pack(samples: &[u16], depth: u8) -> Vec<u8> {
    match depth {
        16 => samples.iter().flat_map(|s| s.to_be_bytes()).collect(),
        8 => samples.iter().map(|&s| s as u8).collect(),
        _ => samples
            .chunks(usize::from(8 / depth))
            .map(|group| {
                group.iter().enumerate().fold(0, |byte, (index, &s)| {
                    byte | (s as u8) << (8 - depth - depth * index as u8)
                })
            })
            .collect(),
    }
}

/// An interlaced RGB PNG, which the encoder cannot write.
pub fn interlaced(width: u32, height: u32) -> Vec<u8> {
    let pixels = quarters(width, height);
    let passes = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let mut raw = Vec::new();
    for (left, top, step_x, step_y) in passes {
        if left >= width {
            continue;
        }
        for y in (top..height).step_by(step_y) {
            raw.push(0);
            for x in (left..width).step_by(step_x) {
                let at = ((y * width + x) * 3) as usize;
                raw.extend(&pixels[at..at + 3]);
            }
        }
    }
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
    zlib.write_all(&raw).unwrap();
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([8, 2, 0, 0, 1]);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend(chunk(b"IHDR", &header));
    bytes.extend(chunk(b"IDAT", &zlib.finish().unwrap()));
    bytes.extend(chunk(b"IEND", &[]));
    bytes
}

pub fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = (data.len() as u32).to_be_bytes().to_vec();
    let body = [name.as_slice(), data].concat();
    let crc = !body.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1))
        })
    });
    bytes.extend(body);
    bytes.extend(crc.to_be_bytes());
    bytes
}

/// Adds a chunk after the header.
pub fn with_chunk(png: &[u8], name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    // Signature and IHDR take 33 bytes.
    [&png[..33], &chunk(name, data), &png[33..]].concat()
}

/// A decoded image file, as RGBA.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// The color type written in a PNG.
    pub color: Option<png::ColorType>,
    pub rgba: Vec<u8>,
    /// Pixels per inch, when the file tells.
    pub dpi: Option<f64>,
}

impl Picture {
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.width + x) * 4) as usize;
        self.rgba[at..at + 4].try_into().unwrap()
    }

    /// The colors at the middle of each quarter.
    pub fn quarters(&self) -> [[u8; 4]; 4] {
        let (w, h) = (self.width, self.height);
        [
            (w / 4, h / 4),
            (w * 3 / 4, h / 4),
            (w / 4, h * 3 / 4),
            (w * 3 / 4, h * 3 / 4),
        ]
        .map(|(x, y)| self.at(x, y))
    }
}

pub fn read_png(path: &Path) -> Picture {
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut data).unwrap();
    let info = reader.info();
    let dpi = info.pixel_dims.map(|d| f64::from(d.xppu) * 0.0254);
    let color = Some(info.color_type);
    let rgba = match frame.color_type {
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => data
            .chunks(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Rgb => data
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        _ => data,
    };
    Picture {
        width: frame.width,
        height: frame.height,
        color,
        rgba,
        dpi,
    }
}

/// Width, height and resolution from the headers of a JPEG.
pub fn jpeg_facts(path: &Path) -> (u32, u32, Option<u16>) {
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(&[0xff, 0xd8]) && bytes.ends_with(&[0xff, 0xd9]));
    let mut at = 2;
    let (mut size, mut dpi) = (None, None);
    while bytes[at + 1] != 0xda {
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let data = &bytes[at + 4..at + 2 + length];
        let word = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
        match bytes[at + 1] {
            0xc0..=0xc2 => size = Some((u32::from(word(3)), u32::from(word(1)))),
            0xe0 if data[7] == 1 => dpi = Some(word(8)),
            _ => {}
        }
        at += 2 + length;
    }
    let (width, height) = size.unwrap();
    (width, height, dpi)
}

#[track_caller]
pub fn assert_close(actual: &[u8], expected: Rgb) {
    let close = actual[..3]
        .iter()
        .zip(expected)
        .all(|(&a, e)| a.abs_diff(e) <= 12);
    assert!(close, "{actual:?} is not {expected:?}");
}
