//! The two ways of writing a JPEG: one for speed, one for the smallest file.

use jpeg_encoder::{ChromaSubsamplingMethod, ColorType, Encoder};

/// Writes 8-bit gray (1 channel) or RGB (3 channels) pixels as a JPEG.
pub trait JpegWriter: Sync {
    fn write(&self, pixels: &[u8], width: u32, height: u32, channels: u8) -> Option<Vec<u8>>;

    /// Roughly how much memory writing takes, in times the size of the pixels. It limits how
    /// many images are written at once.
    fn memory_factor(&self) -> usize;
}

/// `jpeg-encoder`, with the quality of its own scale: fast, and light on memory and on the
/// readers that draw the result.
pub struct Fast(pub u8);

impl JpegWriter for Fast {
    fn write(&self, pixels: &[u8], width: u32, height: u32, channels: u8) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        let mut encoder = Encoder::new(&mut data, self.0);
        // Progressive scans make the files of this library larger at the same quality.
        encoder.set_optimized_huffman_tables(true);
        // As libjpeg does, instead of keeping one colour sample out of four.
        encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
        let colors = match channels {
            1 => ColorType::Luma,
            _ => ColorType::Rgb,
        };
        let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
        encoder.encode(pixels, width, height, colors).ok()?;
        Some(data)
    }

    fn memory_factor(&self) -> usize {
        1
    }
}

/// `mozjpeg-rs`, with the quality of its own scale: progressive scans and trellis
/// quantization make files about an eighth smaller at the same quality, for several times the
/// time and memory, and pages that take longer to draw.
pub struct Smallest(pub u8);

impl JpegWriter for Smallest {
    fn write(&self, pixels: &[u8], width: u32, height: u32, channels: u8) -> Option<Vec<u8>> {
        let encoder = mozjpeg_rs::Encoder::progressive_balanced()
            .quality(self.0)
            .subsampling(mozjpeg_rs::Subsampling::S420);
        match channels {
            1 => encoder.encode_gray(pixels, width, height),
            _ => encoder.encode_rgb(pixels, width, height),
        }
        .ok()
    }

    fn memory_factor(&self) -> usize {
        5
    }
}
