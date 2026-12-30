//! Draws lists of [`Draw`] as an app would. The engine is tested with it too: what it saves must look
//! the same. With `PDFAPP_PAGE_PICTURES` set to a folder, the pictures are saved there to be looked
//! at.
#![allow(dead_code, reason = "each test uses a part of it")]

use pdfapp_page::*;
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint as Colour, PathBuilder, Pixmap, PixmapPaint,
    Transform,
};

pub struct Canvas {
    pub pixels: Pixmap,
    /// Pixels for each point.
    pub scale: f64,
    pub fonts: Fonts,
}

impl Canvas {
    pub fn new(width: f64, height: f64, scale: f64) -> Canvas {
        let mut pixels = Pixmap::new((width * scale) as u32, (height * scale) as u32).unwrap();
        pixels.fill(tiny_skia::Color::WHITE);
        Canvas {
            pixels,
            scale,
            fonts: Fonts::new(),
        }
    }

    pub fn show(&mut self, objects: &[Object]) {
        for object in objects {
            assert_eq!(object.validate(), Ok(()));
            let draws = draw(object, &self.fonts);
            paint(&mut self.pixels, &draws, &self.fonts, self.scale);
        }
    }

    /// The color of the page at a point.
    pub fn at(&self, x: f64, y: f64) -> (u8, u8, u8) {
        let at = |v: f64| (v * self.scale) as u32;
        let pixel = self.pixels.pixel(at(x), at(y)).unwrap();
        (pixel.red(), pixel.green(), pixel.blue())
    }

    pub fn save(&self, name: &str) {
        let Some(folder) = std::env::var_os("PDFAPP_PAGE_PICTURES") else {
            return;
        };
        let file = std::fs::File::create(std::path::Path::new(&folder).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, self.pixels.width(), self.pixels.height());
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(self.pixels.data()).unwrap();
    }
}

fn trace(path: &Path, by: Matrix) -> Option<tiny_skia::Path> {
    let mut built = PathBuilder::new();
    let at = |p: Point| {
        let p = by.apply(p);
        (p.x as f32, p.y as f32)
    };
    for segment in &path.segments {
        match *segment {
            Segment::Move(p) => built.move_to(at(p).0, at(p).1),
            Segment::Line(p) => built.line_to(at(p).0, at(p).1),
            Segment::Curve(a, b, p) => {
                let (a, b, p) = (at(a), at(b), at(p));
                built.cubic_to(a.0, a.1, b.0, b.1, p.0, p.1);
            }
            Segment::Close => built.close(),
        }
    }
    built.finish()
}

fn colour(paint: &Paint) -> Colour<'static> {
    let mut colour = Colour::default();
    let Color(r, g, b) = paint.color;
    colour.set_color_rgba8(r, g, b, (paint.opacity * 255.0).round() as u8);
    colour.blend_mode = match paint.blend {
        Blend::Normal => BlendMode::SourceOver,
        Blend::Multiply => BlendMode::Multiply,
    };
    colour
}

fn paint(on: &mut Pixmap, draws: &[Draw], fonts: &Fonts, scale: f64) {
    let zoom = Matrix::IDENTITY.after(scale, scale, Point::default());
    let same = Transform::identity();
    for draw in draws {
        match draw {
            Draw::Fill { path, paint } => {
                if let Some(path) = trace(path, zoom) {
                    on.fill_path(&path, &colour(paint), FillRule::Winding, same, None);
                }
            }
            Draw::Stroke {
                path,
                paint,
                width,
                cap,
                join,
            } => {
                let stroke = tiny_skia::Stroke {
                    width: (width * scale) as f32,
                    line_cap: match cap {
                        Cap::Butt => LineCap::Butt,
                        Cap::Round => LineCap::Round,
                    },
                    line_join: match join {
                        Join::Miter => LineJoin::Miter,
                        Join::Round => LineJoin::Round,
                    },
                    miter_limit: 10.0,
                    dash: None,
                };
                if let Some(path) = trace(path, zoom) {
                    on.stroke_path(&path, &colour(paint), &stroke, same, None);
                }
            }
            Draw::Glyphs {
                font,
                size,
                glyphs,
                to_page,
                paint,
                ..
            } => {
                for glyph in glyphs {
                    let to_page = glyph_to_page(*to_page, *size, glyph);
                    let shape = fonts.outline(*font, glyph.glyph).transformed(to_page);
                    if let Some(path) = trace(&shape, zoom) {
                        on.fill_path(&path, &colour(paint), FillRule::Winding, same, None);
                    }
                }
            }
            Draw::Image {
                to_page, opacity, ..
            } => {
                // Red, green, blue and grey, from the top left corner by rows.
                let mut image = Pixmap::new(2, 2).unwrap();
                let colors = [[255, 0, 0], [0, 200, 0], [0, 0, 255], [128, 128, 128]];
                for (pixel, [r, g, b]) in image.data_mut().chunks_mut(4).zip(colors) {
                    pixel.copy_from_slice(&[r, g, b, 255]);
                }
                let m = zoom_then(*to_page, scale).after(0.5, 0.5, Point::default());
                let m = [m.a, m.b, m.c, m.d, m.e, m.f].map(|v| v as f32);
                let paint = PixmapPaint {
                    opacity: *opacity,
                    ..PixmapPaint::default()
                };
                let to_page = Transform::from_row(m[0], m[1], m[2], m[3], m[4], m[5]);
                on.draw_pixmap(0, 0, image.as_ref(), &paint, to_page, None);
            }
            Draw::Group { draws, opacity } => {
                let mut alone = Pixmap::new(on.width(), on.height()).unwrap();
                self::paint(&mut alone, draws, fonts, scale);
                let paint = PixmapPaint {
                    opacity: *opacity,
                    ..PixmapPaint::default()
                };
                on.draw_pixmap(0, 0, alone.as_ref(), &paint, same, None);
            }
        }
    }
}

fn zoom_then(m: Matrix, scale: f64) -> Matrix {
    Matrix {
        a: m.a * scale,
        b: m.b * scale,
        c: m.c * scale,
        d: m.d * scale,
        e: m.e * scale,
        f: m.f * scale,
    }
}
