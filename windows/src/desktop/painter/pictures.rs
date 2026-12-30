//! The pages on the graphics card, and how a sheet of paper is drawn.

use std::collections::HashMap;
use std::sync::Arc;

use pdfapp_core::Bitmap;
use pdfapp_desk::editor::Picture;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_BITMAP_PROPERTIES, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, ID2D1Bitmap,
    ID2D1HwndRenderTarget, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use super::canvas::Canvas;
use super::{color, edges, rounded};
use crate::ui::palette::rgb;
use crate::ui::{Palette, Rect, Shared, Sheet, rect};

/// How many bytes the pages can take on the graphics card. A window full of the largest ones
/// needs less than half.
const LIMIT: usize = 96 << 20;

/// Copies of the pages drawn lately. They are lost with the graphics card and made again from
/// what the app has.
#[derive(Default)]
pub struct Pictures {
    all: HashMap<Key, Kept>,
    bytes: usize,
    /// Of this drawing.
    now: u64,
    /// The last drawing had the large pages of a document.
    had_board: bool,
}

/// Which picture it is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key {
    /// A small page, by its place in memory.
    Page(usize),
    /// A part of a large one, or an image, by its number.
    Piece(u64),
}

struct Kept {
    /// Keeps the place in memory, which is the key, from being used by another page.
    _page: Option<Arc<Bitmap>>,
    copy: ID2D1Bitmap,
    bytes: usize,
    used: u64,
}

impl Pictures {
    fn copy(&mut self, target: &ID2D1HwndRenderTarget, page: &Shared) -> Result<ID2D1Bitmap> {
        let key = Key::Page(Arc::as_ptr(&page.0) as usize);
        self.copy_of(target, key, &page.0, Some(&page.0))
    }

    /// Also what can be seen through.
    pub fn piece(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        picture: &Picture,
    ) -> Result<ID2D1Bitmap> {
        self.copy_of(target, Key::Piece(picture.id), &picture.bitmap, None)
    }

    /// It is in the window, also when it is not drawn this time.
    pub fn keep(&mut self, picture: &Picture) {
        if let Some(kept) = self.all.get_mut(&Key::Piece(picture.id)) {
            kept.used = self.now;
        }
    }

    fn copy_of(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        key: Key,
        bitmap: &Bitmap,
        page: Option<&Arc<Bitmap>>,
    ) -> Result<ID2D1Bitmap> {
        if let Some(kept) = self.all.get_mut(&key) {
            kept.used = self.now;
            return Ok(kept.copy.clone());
        }
        let Bitmap {
            width,
            height,
            rgba,
        } = bitmap;
        if *width == 0 || *height == 0 || rgba.len() != (width * height * 4) as usize {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        // The order that every graphics card takes.
        let mut pixels = rgba.clone();
        let is_opaque = page.is_some();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            let alpha = pixel[3];
            if !is_opaque && alpha != 255 {
                for part in &mut pixel[..3] {
                    *part = ((u16::from(*part) * u16::from(alpha) + 127) / 255) as u8;
                }
            }
        }
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: if is_opaque {
                    D2D1_ALPHA_MODE_IGNORE
                } else {
                    D2D1_ALPHA_MODE_PREMULTIPLIED
                },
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
                _page: page.cloned(),
                copy: copy.clone(),
                bytes: pixels.len(),
                used: self.now,
            },
        );
        Ok(copy)
    }

    /// At the end of a drawing: what was not in it for longest goes, when there is too much. All of it
    /// goes with the document that was being edited, unless it is in this drawing.
    pub fn forget_old(&mut self, is_editing: bool) {
        if !is_editing && self.had_board {
            let now = self.now;
            self.all.retain(|_, kept| kept.used == now);
            self.bytes = self.all.values().map(|kept| kept.bytes).sum();
        }
        self.had_board = is_editing;
        if self.bytes > LIMIT {
            let mut old: Vec<(u64, Key)> = self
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
        self.sheet_shadow(place)?;
        let blank = match sheet.symbol {
            Some(_) if palette.is_dark => rgb(0xE4E4E4),
            Some(_) => rgb(0xFAFAFA),
            None => rgb(0xFFFFFF),
        };
        self.fill(place, 0.0, blank);
        if let Some(page) = &sheet.picture {
            self.page(page, sheet.angle, place)?;
        }
        if let Some(marks) = &sheet.marks {
            self.marks_on_sheet(marks, place)?;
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

    /// The same as [`shadow`](Self::shadow), from a picture of it: there can be a hundred sheets,
    /// and without a graphics card seven large rectangles for each are most of the time of a
    /// drawing. Only what the sheet does not cover is drawn.
    fn sheet_shadow(&mut self, place: Rect) -> Result<()> {
        if self.palette.is_high_contrast {
            return Ok(());
        }
        let device = self.painter.device.as_ref().expect("it is drawing");
        let key = (self.scale.to_bits(), self.palette.is_dark);
        let kept = device.shadow.as_ref().filter(|shadow| shadow.key == key);
        let shadow = match kept {
            Some(shadow) => shadow.clone(),
            None => {
                let shadow = self.shadow_picture(key)?;
                let device = self.painter.device.as_mut().expect("it is drawing");
                device.shadow.insert(shadow).clone()
            }
        };
        let Shadow { corner, side, .. } = shadow;
        let around = place.inset(-(corner - SHADOW_INSIDE));
        // Three lines and three columns: the corners as they are, the sides as long as needed.
        let parts = |start: f32, end: f32| {
            [
                (start, corner, 0.0, corner),
                (start + corner, end - start - 2.0 * corner, corner, side),
                (end - corner, corner, corner + side, corner),
            ]
        };
        let columns = parts(around.x, around.right());
        let rows = parts(around.y, around.bottom());
        for (row, (y, height, from_y, from_height)) in rows.into_iter().enumerate() {
            for (column, (x, width, from_x, from_width)) in columns.into_iter().enumerate() {
                if (row, column) == (1, 1) || width <= 0.0 || height <= 0.0 {
                    continue;
                }
                let from = rect(from_x, from_y, from_width, from_height);
                // SAFETY: a call to Direct2D while drawing.
                unsafe {
                    self.target.DrawBitmap(
                        &shadow.picture,
                        Some(&edges(rect(x, y, width, height))),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                        Some(&edges(from)),
                    );
                }
            }
        }
        Ok(())
    }

    /// The shadow of a small sheet, whose sides can be made longer.
    fn shadow_picture(&self, key: (u32, bool)) -> Result<Shadow> {
        let whole = |length: f32| (length * self.scale).ceil() / self.scale;
        let corner = whole(SHADOW_INSIDE + 10.0);
        let side = whole(2.0);
        let length = 2.0 * corner + side;
        let size = D2D_SIZE_F {
            width: length,
            height: length,
        };
        // Not that of a window, where nothing can be seen through.
        let format = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        let sheet = rect(0.0, 0.0, length, length).inset(corner - SHADOW_INSIDE);
        // SAFETY: calls to Direct2D, on a target of its own between its BeginDraw and EndDraw.
        let picture = unsafe {
            let target = self.target.CreateCompatibleRenderTarget(
                Some(&size),
                None,
                Some(&format),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let brush = target.CreateSolidColorBrush(&color(rgb(0x000000)), None)?;
            target.BeginDraw();
            target.Clear(None);
            draw_shadow(&target, &brush, sheet, shadow_opacity(self.palette));
            target.EndDraw(None, None)?;
            target.GetBitmap()?
        };
        Ok(Shadow {
            key,
            picture,
            corner,
            side,
        })
    }

    /// Soft, a little lower than what makes it.
    pub(super) fn shadow(&self, place: Rect, strength: f32) {
        if self.palette.is_high_contrast {
            return;
        }
        // SAFETY: calls to Direct2D while drawing; the opacity is put back.
        unsafe {
            self.brush.SetColor(&color(rgb(0x000000)));
            let opacity = shadow_opacity(self.palette) * strength;
            draw_shadow(&self.target, &self.brush, place, opacity);
        }
    }
}

/// How much of a corner of the shadow is under the sheet, where it is round.
const SHADOW_INSIDE: f32 = 4.0;

/// The shadow of a sheet as a picture, for one scale and one theme.
#[derive(Clone)]
pub struct Shadow {
    key: (u32, bool),
    picture: ID2D1Bitmap,
    corner: f32,
    /// Between two corners.
    side: f32,
}

fn shadow_opacity(palette: &Palette) -> f32 {
    if palette.is_dark { 0.05 } else { 0.009 }
}

/// # Safety
/// The target is between its `BeginDraw` and its `EndDraw`, and the brush is its own.
unsafe fn draw_shadow(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    place: Rect,
    opacity: f32,
) {
    // SAFETY: as the caller says.
    unsafe {
        brush.SetOpacity(opacity);
        for grow in 1..=7 {
            let around = place.inset(-(grow as f32));
            let around = rect(around.x, around.y + 1.5, around.width, around.height);
            target.FillRoundedRectangle(&rounded(around, 1.0 + grow as f32), brush);
        }
        brush.SetOpacity(1.0);
    }
}
