//! The pages on the graphics card, and how a sheet of paper is drawn.

use std::collections::HashMap;
use std::sync::Arc;

use pdfapp_core::Bitmap;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, ID2D1Bitmap,
    ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use super::canvas::Canvas;
use super::edges;
use crate::ui::palette::rgb;
use crate::ui::{Color, Rect, Shared, Sheet, rect};

/// How many bytes the pages can take on the graphics card. A window full of the largest ones
/// needs less than half.
const LIMIT: usize = 96 << 20;

/// Copies of the pages drawn lately. They are lost with the graphics card and made again from
/// what the app has.
#[derive(Default)]
pub struct Pictures {
    all: HashMap<usize, Kept>,
    bytes: usize,
    /// Of this drawing.
    now: u64,
}

struct Kept {
    /// Keeps the place in memory, which is the key, from being used by another page.
    _page: Arc<Bitmap>,
    copy: ID2D1Bitmap,
    bytes: usize,
    used: u64,
}

impl Pictures {
    fn copy(&mut self, target: &ID2D1HwndRenderTarget, page: &Shared) -> Result<ID2D1Bitmap> {
        let key = Arc::as_ptr(&page.0) as usize;
        if let Some(kept) = self.all.get_mut(&key) {
            kept.used = self.now;
            return Ok(kept.copy.clone());
        }
        let Bitmap {
            width,
            height,
            rgba,
        } = &*page.0;
        if *width == 0 || *height == 0 || rgba.len() != (width * height * 4) as usize {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        // The order that every graphics card takes.
        let mut pixels = rgba.clone();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: *width,
            height: *height,
        };
        // SAFETY: the pixels are as many as the size says, checked above.
        let copy = unsafe {
            target.CreateBitmap(size, Some(pixels.as_ptr().cast()), width * 4, &properties)?
        };
        self.bytes += pixels.len();
        self.all.insert(
            key,
            Kept {
                _page: Arc::clone(&page.0),
                copy: copy.clone(),
                bytes: pixels.len(),
                used: self.now,
            },
        );
        Ok(copy)
    }

    /// At the end of a drawing: what was not in it for longest goes, when there is too much.
    pub fn forget_old(&mut self) {
        if self.bytes > LIMIT {
            let mut old: Vec<(u64, usize)> = self
                .all
                .iter()
                .filter(|(_, kept)| kept.used < self.now)
                .map(|(key, kept)| (kept.used, *key))
                .collect();
            old.sort_unstable();
            for (_, key) in old {
                if self.bytes <= LIMIT * 3 / 4 {
                    break;
                }
                self.bytes -= self.all.remove(&key).map_or(0, |kept| kept.bytes);
            }
        }
        self.now += 1;
    }
}

impl Canvas<'_> {
    /// A sheet of paper with its page, turned as it will be.
    pub(super) fn sheet(&mut self, sheet: &Sheet, place: Rect) -> Result<()> {
        let palette = *self.palette;
        let place = place.snapped(self.scale);
        self.shadow(place, 1.0);
        let blank = match sheet.symbol {
            Some(_) if palette.is_dark => rgb(0xE4E4E4),
            Some(_) => rgb(0xFAFAFA),
            None => rgb(0xFFFFFF),
        };
        self.fill(place, 0.0, blank);
        if let Some(page) = &sheet.picture {
            self.page(page, sheet.angle, place)?;
        }
        if palette.is_high_contrast {
            self.outline(place.inset(-1.0), 0.0, 1.0, palette.edge);
        } else if !palette.is_dark {
            self.with_opacity(0.12, |canvas| {
                canvas.outline(place, 0.0, 1.0, rgb(0x000000));
            });
        }
        if let Some(symbol) = sheet.symbol {
            let side = (place.width.min(place.height) * 0.28).clamp(20.0, 44.0);
            self.icon(symbol, place, side, rgb(0x6E6E6E))?;
        }
        Ok(())
    }

    fn page(&mut self, page: &Shared, angle: u16, place: Rect) -> Result<()> {
        let device = self.painter.device.as_mut().expect("it is drawing");
        // A page that cannot be copied leaves a white sheet; a lost device is told at the end.
        let Ok(copy) = device.pictures.copy(&self.target, page) else {
            return Ok(());
        };
        let center = place.center();
        let (width, height) = if angle % 180 == 90 {
            (place.height, place.width)
        } else {
            (place.width, place.height)
        };
        let upright = rect(-width / 2.0, -height / 2.0, width, height);
        // SAFETY: calls to Direct2D while drawing; the transform is put back.
        unsafe {
            let turned =
                Matrix3x2::rotation(f32::from(angle)) * Matrix3x2::translation(center.x, center.y);
            self.target.SetTransform(&turned);
            self.target.DrawBitmap(
                &copy,
                Some(&edges(upright)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            self.target.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }

    /// Soft, a little lower than what makes it.
    pub(super) fn shadow(&self, place: Rect, strength: f32) {
        if self.palette.is_high_contrast {
            return;
        }
        const BLACK: Color = rgb(0x000000);
        let opacity = if self.palette.is_dark { 0.05 } else { 0.009 };
        self.with_opacity(opacity * strength, |canvas| {
            for grow in 1..=7 {
                let around = place.inset(-(grow as f32));
                let around = rect(around.x, around.y + 1.5, around.width, around.height);
                canvas.fill(around, 1.0 + grow as f32, BLACK);
            }
        });
    }
}
