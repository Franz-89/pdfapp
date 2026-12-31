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

/// How different two pictures of the same thing can be, in levels of 256: beside each other a black and a
/// white can be so far, and paler ones less.
#[derive(Clone, Copy)]
pub struct Limits {
    pub flat: i32,
    pub edge: i32,
    pub around: i32,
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

    /// How many levels of 256 a pixel is away from the same one of another picture.
    pub fn how_far(&self, other: &Image, (x, y): (i32, i32)) -> i32 {
        far(self.at(x, y), other.at(x, y))
    }

    /// How many pixels are not the same. A small picture of a page, of which only a part is drawn, can be one
    /// level of 256 away.
    pub fn count_unlike(&self, other: &Image) -> usize {
        assert_eq!((self.width, self.height), (other.width, other.height));
        let (ours, theirs) = (
            self.pixels.as_chunks::<3>().0,
            other.pixels.as_chunks::<3>().0,
        );
        let is_unlike = |(one, other): &(&[u8; 3], &[u8; 3])| {
            let mut levels = one.iter().zip(other.iter());
            levels.any(|(one, other)| one.abs_diff(*other) > 2)
        };
        ours.iter().zip(theirs).filter(is_unlike).count()
    }

    /// Around all the pixels that are not the same: left, top, right and bottom.
    pub fn place_unlike(&self, other: &Image) -> Option<[i32; 4]> {
        let all = (0..self.height).flat_map(|y| (0..self.width).map(move |x| (x, y)));
        all.filter(|&(x, y)| far(self.at(x, y), other.at(x, y)) > 2)
            .fold(None, |place, (x, y)| {
                let [left, top, right, bottom] = place.unwrap_or([x, y, x, y]);
                Some([left.min(x), top.min(y), right.max(x), bottom.max(y)])
            })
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

    /// The colours of a pixel and of those that touch it.
    fn near(&self, x: i32, y: i32) -> Vec<[i32; 3]> {
        let all = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
        let near = all.filter(|(x, y)| (0..self.width).contains(x) && (0..self.height).contains(y));
        let colors = near.map(|(x, y)| self.at(x, y));
        colors
            .map(|color| [color.red, color.green, color.blue].map(i32::from))
            .collect()
    }

    /// How different two pictures are, when one of them is so many pixels away.
    fn distance(&self, other: &Image, (across, down): (i32, i32)) -> i64 {
        // Without the edge, so that all the shifts look at as many pixels.
        let rows = 1..self.height - 1;
        let all = rows.flat_map(|y| (1..self.width - 1).map(move |x| (x, y)));
        all.map(|(x, y)| i64::from(far(self.at(x, y), other.at(x + across, y + down))))
            .sum()
    }

    /// The whole picture is one pixel away from the other. An edge can be, and so nothing else would say
    /// it.
    fn is_shifted_from(&self, other: &Image) -> bool {
        let here = self.distance(other, (0, 0));
        let around = (-1..=1).flat_map(|down| (-1..=1).map(move |across| (across, down)));
        around.into_iter().any(|by| self.distance(other, by) < here)
    }

    /// The pixels that are not the same in two pictures of a page.
    ///
    /// Where both have only one colour around, it can be `flat` levels away. At an edge, which each
    /// program makes soft in its own way, a colour can be so far, `edge`, from those that the other
    /// picture has beside it: an edge can be one pixel away, and not two. The lines of small letters are
    /// thinner than a pixel, and one program spreads on two what the other has on one: then it is all that
    /// is around that must be the same, on average, within `around` levels.
    pub fn different_from(&self, other: &Image, limits: Limits) -> Vec<(i32, i32)> {
        assert_eq!((self.width, self.height), (other.width, other.height));
        let is_shifted = self.is_shifted_from(other);
        // What is faint differs by less, also when it is in another place.
        let share = |limit: i32, near: &[[i32; 3]], others: &[[i32; 3]]| {
            const LEAST: i32 = 8;
            let contrast = (0..3).map(|part| {
                let values = near.iter().chain(others).map(|color| color[part]);
                values.clone().max().unwrap_or(0) - values.min().unwrap_or(0)
            });
            (limit * contrast.max().unwrap_or(0) / 255).max(LEAST)
        };
        let is_in_range = |color: [i32; 3], near: &[[i32; 3]], edge: i32| {
            (0..3).all(|part| {
                let values = near.iter().map(|color| color[part]);
                let (least, most) = (values.clone().min(), values.max());
                least.is_some_and(|least| color[part] >= least - edge)
                    && most.is_some_and(|most| color[part] <= most + edge)
            })
        };
        let average = |near: &[[i32; 3]], part: usize| {
            near.iter().map(|color| color[part]).sum::<i32>() / near.len() as i32
        };
        let all = (0..self.height).flat_map(|y| (0..self.width).map(move |x| (x, y)));
        all.filter(|&(x, y)| {
            if far(self.at(x, y), other.at(x, y)) <= limits.flat {
                return false;
            }
            if is_shifted {
                return true;
            }
            if self.is_flat(x, y) && other.is_flat(x, y) {
                return true;
            }
            let (ours, theirs) = (self.near(x, y), other.near(x, y));
            let parts = |color: Color| [color.red, color.green, color.blue].map(i32::from);
            let edge = share(limits.edge, &ours, &theirs);
            let around = share(limits.around, &ours, &theirs);
            let is_alike = is_in_range(parts(self.at(x, y)), &theirs, edge)
                && is_in_range(parts(other.at(x, y)), &ours, edge);
            let is_as_much =
                (0..3).all(|part| (average(&ours, part) - average(&theirs, part)).abs() <= around);
            !is_alike && !is_as_much
        })
        .collect()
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
