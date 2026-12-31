//! The large pages: their pictures, what was added to them, and the signs over them.

use pdfapp_desk::editor::{Letters, Mark, Over, Piece};
use pdfapp_page::{Blend, Handle, Matrix, Paint, Point as At, Quad};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BLEND_MODE_MULTIPLY, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, ID2D1Bitmap, ID2D1DeviceContext6,
    ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_LINE_METRICS, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, GetSysColor};
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::canvas::Canvas;
use super::drawings::{Part, shape};
use super::fault::{Fault, LEVELS, PIXELS};
use super::{color, edges};
use crate::ui::board::{Images, from_page};
use crate::ui::palette::rgb;
use crate::ui::view::Along;
use crate::ui::{Color, Marks, Rect, Seen, rect};

/// How large the circle of a handle is, and its line.
const HANDLE: f32 = 8.0;
const HANDLE_LINE: f32 = 1.5;

/// Moved in the window by so much.
fn shifted(matrix: Matrix, by: (f32, f32)) -> Matrix {
    Matrix {
        e: matrix.e + f64::from(by.0),
        f: matrix.f + f64::from(by.1),
        ..matrix
    }
}

fn moved(place: Rect, by: (f32, f32)) -> Rect {
    rect(place.x + by.0, place.y + by.1, place.width, place.height)
}

/// First one and then the other.
fn then(first: Matrix, second: Matrix) -> Matrix {
    let turned = |x: f64, y: f64| (second.a * x + second.c * y, second.b * x + second.d * y);
    let (a, b) = turned(first.a, first.b);
    let (c, d) = turned(first.c, first.d);
    let origin = second.apply(At::new(first.e, first.f));
    Matrix {
        a,
        b,
        c,
        d,
        e: origin.x,
        f: origin.y,
    }
}

fn transform(matrix: Matrix) -> Matrix3x2 {
    Matrix3x2 {
        M11: matrix.a as f32,
        M12: matrix.b as f32,
        M21: matrix.c as f32,
        M22: matrix.d as f32,
        M31: matrix.e as f32,
        M32: matrix.f as f32,
    }
}

fn paint_color(paint: Paint, fault: Option<Fault>) -> D2D1_COLOR_F {
    let pdfapp_page::Color(mut red, green, blue) = paint.color;
    if fault == Some(Fault::Color) {
        red = if red < LEVELS {
            red + LEVELS
        } else {
            red - LEVELS
        };
    }
    D2D1_COLOR_F {
        a: paint.opacity,
        ..color(Color { red, green, blue })
    }
}

/// Of the texts that are selected, in the settings of Windows.
fn system_highlight() -> Color {
    // SAFETY: only reads.
    let [red, green, blue, _] = unsafe { GetSysColor(COLOR_HIGHLIGHT) }.to_le_bytes();
    Color { red, green, blue }
}

/// What a rectangle of a page covers in the window.
fn covered(bounds: pdfapp_page::Rect, to_window: Matrix) -> Rect {
    let corners = Quad::from(bounds).0.map(|at| to_window.apply(at));
    from_page(pdfapp_page::Rect::around(corners).unwrap_or_default())
}

impl Canvas<'_> {
    /// All of the board, or what is in the part of the window being drawn.
    pub(super) fn board(&mut self, place: Rect) -> Result<()> {
        self.inside(place, |canvas| canvas.draw_board(place))
    }

    fn draw_board(&mut self, place: Rect) -> Result<()> {
        let palette = *self.palette;
        self.fill(place, 0.0, palette.board);
        let view = self.scene.view;
        let Some(seen) = view.seen() else {
            return Ok(());
        };
        let corner = (place.x, place.y);
        for page in &seen.frame.pages {
            let sheet = moved(from_page(page.place), corner);
            if palette.is_high_contrast {
                self.outline(sheet.inset(-1.0), 0.0, 1.0, palette.edge);
            }
            if sheet.intersect(&place).intersect(&self.part).is_empty() {
                continue;
            }
            self.inside(sheet, |canvas| {
                canvas.fill(sheet, 0.0, rgb(0xFFFFFF));
                let corner = match canvas.painter.fault {
                    Some(Fault::Page) => (corner.0 + 1.0 / canvas.scale, corner.1),
                    _ => corner,
                };
                let mut marks: Vec<&Mark> = page.marks.iter().collect();
                let fault = canvas.painter.fault;
                if let Some(fault) = fault {
                    fault.on(&mut marks);
                }
                let is_object = |mark: &&Mark| matches!(mark, Mark::Object { .. });
                let last = marks.iter().rposition(is_object);
                for (index, mark) in marks.into_iter().enumerate() {
                    let mut to_window = shifted(page.to_window, corner);
                    if fault == Some(Fault::Moved) && Some(index) == last {
                        to_window = shifted(to_window, (PIXELS / canvas.scale, 0.0));
                    }
                    canvas.mark_on_page(mark, seen, to_window, corner)?;
                }
                Ok(())
            })?;
        }
        for over in &seen.frame.over {
            self.over_pages(over, corner);
        }
        for (along, bar, is_active) in view.board_bars() {
            let width = if is_active { 6.0 } else { 3.0 };
            let thumb = bar.thumb;
            let thumb = match along {
                Along::Down => rect(thumb.right() - width - 3.0, thumb.y, width, thumb.height),
                Along::Across => rect(thumb.x, thumb.bottom() - width - 3.0, thumb.width, width),
            };
            self.fill(thumb, width / 2.0, palette.scroll_bar);
        }
        Ok(())
    }

    /// What is on the board stays ready, also when it is not in the part being drawn.
    pub(super) fn keep_board(&mut self) {
        let Some(seen) = self.scene.view.seen() else {
            return;
        };
        let painter = &mut *self.painter;
        for mark in seen.frame.pages.iter().flat_map(|page| &page.marks) {
            match mark {
                Mark::Piece(piece) | Mark::Multiply(piece) => {
                    if let Some(device) = &mut painter.device {
                        device.pictures.keep(&piece.picture);
                    }
                }
                Mark::Object { look, .. } => painter.drawings.keep(look),
                _ => {}
            }
        }
    }

    fn mark_on_page(
        &mut self,
        mark: &Mark,
        seen: &Seen,
        to_window: Matrix,
        corner: (f32, f32),
    ) -> Result<()> {
        match mark {
            Mark::Piece(piece) => self.piece(piece, corner, false),
            Mark::Multiply(piece) => self.piece(piece, corner, true),
            Mark::Object { look, by, .. } => {
                let to_window = to_window.after(1.0, 1.0, *by);
                let is_seen = look.bounds.is_some_and(|bounds| {
                    let place = covered(bounds, to_window).inset(-2.0);
                    !place.intersect(&self.part).is_empty()
                });
                if !is_seen {
                    return Ok(());
                }
                let painter = &mut *self.painter;
                let parts = painter.drawings.of(&painter.factory, look)?;
                self.parts(&parts, &seen.images, to_window)
            }
            Mark::SelectedText(quads) => {
                // Behind the letters, which keep their colour: as strong as in the other programs it
                // would hide them.
                self.with_opacity(0.4, |canvas| {
                    let color = system_highlight();
                    quads
                        .iter()
                        .for_each(|quad| canvas.fill_quad(quad, corner, color));
                });
                Ok(())
            }
            Mark::Letters(letters) => self.letters(letters, corner),
            Mark::Underline(lines) => {
                for (from, to) in lines {
                    self.stroke(*from, *to, corner, seen.ink);
                }
                Ok(())
            }
            Mark::Caret { from, to } => {
                if self.scene.is_caret_seen {
                    self.caret(*from, *to, corner, seen.ink);
                }
                Ok(())
            }
        }
    }

    fn fill_quad(&self, quad: &Quad, corner: (f32, f32), with: Color) {
        let Quad([a, b, c, d]) = *quad;
        let path = pdfapp_page::Path::polygon([a, b, c, d]);
        let to_window = shifted(Matrix::IDENTITY, corner);
        let Ok(shape) = shape(&self.painter.factory, [(&path, to_window)]) else {
            return;
        };
        // SAFETY: calls to Direct2D while drawing.
        unsafe {
            self.brush.SetColor(&color(with));
            self.target.FillGeometry(&shape, &self.brush, None);
        }
    }

    /// Letters that the fonts of the documents do not have, while an input method is composing them:
    /// with those of Windows, on the line of the others and no wider than their room.
    fn letters(&mut self, letters: &Letters, corner: (f32, f32)) -> Result<()> {
        let units: Vec<u16> = letters.text.encode_utf16().collect();
        let painter = &*self.painter;
        // SAFETY: calls to DirectWrite with valid arguments, and to Direct2D while drawing.
        unsafe {
            let format = painter.texts.CreateTextFormat(
                painter.fonts.field(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                letters.size as f32,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let layout = painter
                .texts
                .CreateTextLayout(&units, &format, 100_000.0, 100_000.0)?;
            let mut lines = [DWRITE_LINE_METRICS::default()];
            let mut count = 0;
            layout.GetLineMetrics(Some(&mut lines), &mut count)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let wide = f64::from(metrics.widthIncludingTrailingWhitespace);
            let narrower = if wide > letters.width && wide > 0.0 {
                letters.width / wide
            } else {
                1.0
            };
            let to_window = shifted(letters.to_window, corner).after(narrower, 1.0, letters.at);
            let pdfapp_page::Color(red, green, blue) = letters.color;
            self.with(to_window, |canvas| {
                canvas.brush.SetColor(&color(Color { red, green, blue }));
                canvas.target.DrawTextLayout(
                    Vector2 {
                        X: 0.0,
                        Y: -lines[0].baseline,
                    },
                    &layout,
                    &canvas.brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            });
        }
        Ok(())
    }

    /// A part of the picture of a page. One that cannot be copied leaves a white sheet; a lost
    /// device is told at the end.
    fn piece(&mut self, piece: &Piece, corner: (f32, f32), multiplies: bool) -> Result<()> {
        let to = moved(from_page(piece.to), corner);
        if to.intersect(&self.part).is_empty() {
            return Ok(());
        }
        let device = self.painter.device.as_mut().expect("it is drawing");
        let Ok(copy) = device.pictures.piece(&self.target, &piece.picture) else {
            return Ok(());
        };
        let from = from_page(piece.from);
        if multiplies {
            self.multiply(&copy, from, to);
            return Ok(());
        }
        // SAFETY: calls to Direct2D while drawing; the way to draw edges is put back. With soft
        // edges there would be a line between two pieces beside each other.
        unsafe {
            self.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.picture(&copy, from, to);
            self.target
                .SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        Ok(())
    }

    fn picture(&self, picture: &ID2D1Bitmap, from: Rect, to: Rect) {
        // SAFETY: a call to Direct2D while drawing.
        unsafe {
            self.target.DrawBitmap(
                picture,
                Some(&edges(to)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&edges(from)),
            );
        }
    }

    /// Draws a picture so that nothing under it becomes lighter.
    fn multiply(&self, picture: &ID2D1Bitmap, from: Rect, to: Rect) {
        if self.painter.fault == Some(Fault::Covers) {
            return self.picture(picture, from, to);
        }
        let Ok(context) = self.target.cast::<ID2D1DeviceContext6>() else {
            // The first versions of Windows 10: it covers a little of what is under it.
            return self.picture(picture, from, to);
        };
        let (wide, high) = (to.width / from.width, to.height / from.height);
        // SAFETY: calls to Direct2D while drawing; the transform is put back.
        unsafe {
            let place = Matrix3x2::scale(wide, high) * Matrix3x2::translation(to.x, to.y);
            context.SetTransform(&place);
            context.BlendImage(
                picture,
                D2D1_BLEND_MODE_MULTIPLY,
                None,
                Some(&edges(from)),
                D2D1_INTERPOLATION_MODE_LINEAR,
            );
            context.SetTransform(&Matrix3x2::identity());
        }
    }

    // What was added.

    fn parts(&mut self, parts: &[Part], images: &Images, to_window: Matrix) -> Result<()> {
        for part in parts {
            match part {
                Part::Fill {
                    shape,
                    paint,
                    bounds,
                } if paint.blend == Blend::Multiply => {
                    let place = covered(*bounds, to_window).inset(-1.0);
                    let place = place.intersect(&self.part).outward(self.scale);
                    if place.is_empty() {
                        continue;
                    }
                    let picture = self.apart(place, |target| {
                        let there = shifted(to_window, (-place.x, -place.y));
                        // SAFETY: calls to Direct2D while drawing.
                        unsafe {
                            target.SetTransform(&transform(there));
                            self.brush
                                .SetColor(&paint_color(*paint, self.painter.fault));
                            target.FillGeometry(shape, &self.brush, None);
                        }
                    })?;
                    let whole = rect(0.0, 0.0, place.width, place.height);
                    self.multiply(&picture, whole, place);
                }
                Part::Fill { shape, paint, .. } => self.with(to_window, |canvas| {
                    // SAFETY: calls to Direct2D while drawing.
                    unsafe {
                        canvas
                            .brush
                            .SetColor(&paint_color(*paint, canvas.painter.fault));
                        canvas.target.FillGeometry(shape, &canvas.brush, None);
                    }
                }),
                Part::Stroke {
                    shape,
                    paint,
                    width,
                    style,
                } => self.with(to_window, |canvas| {
                    // SAFETY: as above.
                    unsafe {
                        canvas
                            .brush
                            .SetColor(&paint_color(*paint, canvas.painter.fault));
                        let brush = &canvas.brush;
                        canvas.target.DrawGeometry(shape, brush, *width, style);
                    }
                }),
                Part::Image {
                    image,
                    to_page,
                    opacity,
                } => {
                    let Some(picture) = images.get(*image) else {
                        continue;
                    };
                    let device = self.painter.device.as_mut().expect("it is drawing");
                    let Ok(copy) = device.pictures.piece(&self.target, picture) else {
                        continue;
                    };
                    self.with(then(*to_page, to_window), |canvas| {
                        // SAFETY: as above.
                        unsafe {
                            canvas.target.DrawBitmap(
                                &copy,
                                Some(&edges(rect(0.0, 0.0, 1.0, 1.0))),
                                *opacity,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    });
                }
                Part::Group { parts, opacity } => {
                    let layer = D2D1_LAYER_PARAMETERS {
                        contentBounds: edges(self.part),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: Matrix3x2::identity(),
                        opacity: *opacity,
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                        ..Default::default()
                    };
                    // SAFETY: calls to Direct2D while drawing; the push has its pop.
                    unsafe { self.target.PushLayer(&layer, None) };
                    let drawn = parts.iter().try_for_each(|later| {
                        let place = covered(later.bounds, to_window).inset(-2.0);
                        if place.intersect(&self.part).is_empty() {
                            return Ok(());
                        }
                        let part = later.part(&self.painter.factory)?;
                        self.parts(std::slice::from_ref(part), images, to_window)
                    });
                    // SAFETY: as above.
                    unsafe { self.target.PopLayer() };
                    drawn?;
                }
            }
        }
        Ok(())
    }

    fn with(&self, matrix: Matrix, draw: impl FnOnce(&Self)) {
        // SAFETY: calls to Direct2D while drawing; the transform is put back.
        unsafe { self.target.SetTransform(&transform(matrix)) };
        draw(self);
        // SAFETY: as above.
        unsafe { self.target.SetTransform(&Matrix3x2::identity()) };
    }

    /// Something drawn by itself, on nothing, as a picture for this place.
    fn apart(&self, place: Rect, draw: impl FnOnce(&ID2D1RenderTarget)) -> Result<ID2D1Bitmap> {
        let size = D2D_SIZE_F {
            width: place.width,
            height: place.height,
        };
        let format = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        // SAFETY: calls to Direct2D, on a target of its own between its BeginDraw and EndDraw.
        unsafe {
            let target = self.target.CreateCompatibleRenderTarget(
                Some(&size),
                None,
                Some(&format),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            target.BeginDraw();
            target.Clear(None);
            draw(&target);
            target.EndDraw(None, None)?;
            target.GetBitmap()
        }
    }

    /// The same, small, over the picture of a page.
    pub(super) fn marks_on_sheet(&mut self, marks: &Marks, place: Rect) -> Result<()> {
        let scale = f64::from(place.width / marks.width.max(1.0));
        let to_window = Matrix {
            a: scale,
            d: scale,
            e: f64::from(place.x),
            f: f64::from(place.y),
            ..Matrix::IDENTITY
        };
        self.inside(place, |canvas| {
            for mark in marks.marks.iter() {
                let Mark::Object { look, by, .. } = mark else {
                    continue;
                };
                let painter = &mut *canvas.painter;
                let parts = painter.drawings.of(&painter.factory, look)?;
                canvas.parts(&parts, &marks.images, to_window.after(1.0, 1.0, *by))?;
            }
            Ok(())
        })
    }

    // Over the pages.

    /// The green of the app, or what can be seen on a white sheet.
    fn sign_color(&self) -> Color {
        const LEAST: f32 = 3.0;
        let ink = self.palette.accent.normal;
        if ink.contrast(rgb(0xFFFFFF)) < LEAST {
            rgb(0x000000)
        } else {
            ink
        }
    }

    fn over_pages(&self, over: &Over, corner: (f32, f32)) {
        let ink = self.sign_color();
        let placed = |place: pdfapp_page::Rect| moved(from_page(place), corner);
        let around = |a: At, b: At| placed(pdfapp_page::Rect::around([a, b]).unwrap_or_default());
        match *over {
            Over::Outline(Quad([a, b, c, d])) => {
                let is_straight = (a.y == b.y && b.x == c.x) || (a.x == b.x && b.y == c.y);
                if is_straight {
                    self.outline(around(a, c).inset(-0.5), 0.0, 1.0, ink);
                } else {
                    for (from, to) in [(a, b), (b, c), (c, d), (d, a)] {
                        self.stroke(from, to, corner, ink);
                    }
                }
            }
            Over::Around(place) => self.outline(placed(place), 0.0, 1.0, ink),
            Over::Sweep(place) => {
                let place = placed(place);
                self.with_opacity(0.15, |canvas| canvas.fill(place, 0.0, ink));
                self.outline(place, 0.0, 1.0, ink);
            }
            Over::Guide { from, to } => {
                // One pixel of the screen, all of it on the same line.
                let place = around(from, to);
                let pixel = 1.0 / self.scale;
                let snap = |at: f32| (at * self.scale).floor() / self.scale;
                let place = rect(
                    snap(place.x),
                    snap(place.y),
                    place.width.max(pixel),
                    place.height.max(pixel),
                );
                self.fill(place, 0.0, ink);
            }
            Over::Handle { handle, at } => {
                let circle = D2D1_ELLIPSE {
                    point: Vector2 {
                        X: at.x as f32 + corner.0,
                        Y: at.y as f32 + corner.1,
                    },
                    radiusX: HANDLE / 2.0,
                    radiusY: HANDLE / 2.0,
                };
                let inside = if handle == Handle::Rotate {
                    ink
                } else {
                    rgb(0xFFFFFF)
                };
                // SAFETY: calls to Direct2D while drawing.
                unsafe {
                    self.brush.SetColor(&color(inside));
                    self.target.FillEllipse(&circle, &self.brush);
                    self.brush.SetColor(&color(ink));
                    self.target
                        .DrawEllipse(&circle, &self.brush, HANDLE_LINE, None);
                }
            }
        }
    }

    fn stroke(&self, from: At, to: At, corner: (f32, f32), with: Color) {
        let at = |point: At| (point.x as f32 + corner.0, point.y as f32 + corner.1);
        self.stroke_between(at(from), at(to), with);
    }

    /// From where the next letter comes on, so that a wide one is not over the letter before.
    fn caret(&self, from: At, to: At, corner: (f32, f32), with: Color) {
        let wide = self.scene.caret;
        let (along, down) = (to.x - from.x, to.y - from.y);
        let long = along.hypot(down).max(1e-6);
        // Across the caret, towards the end of the line.
        let by = f64::from(wide - 1.0) / 2.0;
        let (x, y) = (down / long * by, -along / long * by);
        let at = |point: At| Vector2 {
            X: (point.x + x) as f32 + corner.0,
            Y: (point.y + y) as f32 + corner.1,
        };
        // SAFETY: calls to Direct2D while drawing.
        unsafe {
            self.brush.SetColor(&color(with));
            self.target
                .DrawLine(at(from), at(to), &self.brush, wide, None);
        }
    }

    pub(super) fn stroke_between(&self, from: (f32, f32), to: (f32, f32), with: Color) {
        let at = |(x, y)| Vector2 { X: x, Y: y };
        // SAFETY: calls to Direct2D while drawing.
        unsafe {
            self.brush.SetColor(&color(with));
            self.target
                .DrawLine(at(from), at(to), &self.brush, 1.0, None);
        }
    }
}
