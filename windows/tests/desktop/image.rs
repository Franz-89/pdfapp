//! Pictures of the window, to compare and to look at.

use std::path::PathBuf;

use pdfapp_windows::ui::palette::Color;
use windows::Win32::Graphics::Gdi::*;

use crate::harness::PICTURES;

#[derive(Clone, PartialEq)]
pub struct Image {
    pub width: i32,
    pub height: i32,
    /// Red, green, blue.
    pixels: Vec<u8>,
}

impl Image {
    pub fn draw(width: i32, height: i32, draw: impl FnOnce(HDC, HDC)) -> Image {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(context, bitmap.into());
            draw(context, screen);
            SelectObject(context, old);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // From the top.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            GetDIBits(
                context,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(context);
            ReleaseDC(None, screen);
        }
        let pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect();
        Image {
            width,
            height,
            pixels,
        }
    }

    /// The colour this far from the bottom, on the left or on the right.
    pub fn near_corner(&self, x: i32, y: i32, on_right: bool) -> Color {
        let x = if on_right { self.width - 1 - x } else { x };
        let at = (((self.height - 1 - y) * self.width + x) * 3) as usize;
        Color {
            red: self.pixels[at],
            green: self.pixels[at + 1],
            blue: self.pixels[at + 2],
        }
    }

    pub fn at(&self, x: i32, y: i32) -> Color {
        self.near_corner(x, self.height - 1 - y, false)
    }

    pub fn is_plain(&self) -> bool {
        let first = &self.pixels[..3];
        self.pixels.chunks(3).all(|pixel| pixel == first)
    }

    pub fn save(&self, name: &str) {
        let path = PathBuf::from(PICTURES).join(format!("{name}.png"));
        let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.pixels).unwrap();
    }
}
