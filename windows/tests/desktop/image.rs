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

    pub fn part(&self, place: windows::Win32::Foundation::RECT) -> Image {
        let rows = (place.top..place.bottom).flat_map(|y| {
            let row = |x: i32| ((y * self.width + x) * 3) as usize;
            self.pixels[row(place.left)..row(place.right)].iter()
        });
        Image {
            width: place.right - place.left,
            height: place.bottom - place.top,
            pixels: rows.copied().collect(),
        }
    }

    /// What the engine has drawn, on white.
    pub fn of(bitmap: &pdfapp_core::Bitmap) -> Image {
        let pixels = bitmap.rgba.as_chunks::<4>().0.iter();
        let pixels = pixels.flat_map(|&[red, green, blue, alpha]| {
            let on_white = |part: u8| {
                let (part, alpha) = (u32::from(part), u32::from(alpha));
                ((part * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            [on_white(red), on_white(green), on_white(blue)]
        });
        Image {
            width: bitmap.width as i32,
            height: bitmap.height as i32,
            pixels: pixels.collect(),
        }
    }

    /// All that is around a pixel has its colour.
    fn is_flat(&self, x: i32, y: i32) -> bool {
        let all = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
        let mut near =
            all.filter(|(x, y)| (0..self.width).contains(x) && (0..self.height).contains(y));
        near.all(|(near_x, near_y)| far(self.at(near_x, near_y), self.at(x, y)) == 0)
    }

    /// The pixels that are not the same in two pictures of a page. Where both have only one colour
    /// around, it can be `flat` levels away. At an edge, which each program makes soft in its own way, a
    /// colour can be so far, `tolerance`, from those that the other picture has beside it: an edge can be
    /// one pixel away, and not two.
    pub fn different_from(&self, other: &Image, flat: i32, tolerance: i32) -> Vec<(i32, i32)> {
        assert_eq!((self.width, self.height), (other.width, other.height));
        let is_alike = |one: &Image, two: &Image, x: i32, y: i32| {
            let parts = |color: Color| [color.red, color.green, color.blue].map(i32::from);
            let near = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
            let near =
                near.filter(|(x, y)| (0..one.width).contains(x) && (0..one.height).contains(y));
            let near: Vec<[i32; 3]> = near.map(|(x, y)| parts(two.at(x, y))).collect();
            let color = parts(one.at(x, y));
            (0..3).all(|part| {
                let values = near.iter().map(|color| color[part]);
                let (least, most) = (values.clone().min(), values.max());
                least.is_some_and(|least| color[part] >= least - tolerance)
                    && most.is_some_and(|most| color[part] <= most + tolerance)
            })
        };
        let all = (0..self.height).flat_map(|y| (0..self.width).map(move |x| (x, y)));
        all.filter(|&(x, y)| {
            let distance = far(self.at(x, y), other.at(x, y));
            if distance <= flat {
                false
            } else if self.is_flat(x, y) && other.is_flat(x, y) {
                true
            } else {
                !(is_alike(self, other, x, y) && is_alike(other, self, x, y))
            }
        })
        .collect()
    }

    pub fn count_different(&self, other: &Image) -> usize {
        if (self.width, self.height) != (other.width, other.height) {
            return usize::MAX;
        }
        let pairs = self.pixels.chunks(3).zip(other.pixels.chunks(3));
        pairs.filter(|(one, two)| one != two).count()
    }

    /// Around the pixels of the red of a new shape, but for the panel on the right and the small
    /// pages on the left.
    pub fn red_box(&self, left: i32, right: i32) -> Option<(i32, i32, i32, i32)> {
        let mut found: Option<(i32, i32, i32, i32)> = None;
        for y in 0..self.height {
            for x in left.max(0)..right.min(self.width) {
                let color = self.at(x, y);
                if color.red > 190 && color.green < 90 && color.blue < 90 {
                    let (a, b, c, d) = found.unwrap_or((x, y, x, y));
                    found = Some((a.min(x), b.min(y), c.max(x + 1), d.max(y + 1)));
                }
            }
        }
        found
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

/// How many levels apart two colours are, in the part where they are farthest.
fn far(one: Color, other: Color) -> i32 {
    let parts = |color: Color| [color.red, color.green, color.blue].map(i32::from);
    let (one, other) = (parts(one), parts(other));
    (0..3)
        .map(|part| (one[part] - other[part]).abs())
        .max()
        .unwrap_or(0)
}
