//! Draws lists of [`Draw`] as an app would, and looks at the pixels. With `PDFAPP_PAGE_PICTURES`
//! set to a folder, the pictures are saved there to be looked at.

use pdfapp_page::*;
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint as Colour, PathBuilder, Pixmap, PixmapPaint,
    Transform,
};

use crate::object;

struct Canvas {
    pixels: Pixmap,
    /// Pixels for each point.
    scale: f64,
    fonts: Fonts,
}

impl Canvas {
    fn new(width: f64, height: f64, scale: f64) -> Canvas {
        let mut pixels = Pixmap::new((width * scale) as u32, (height * scale) as u32).unwrap();
        pixels.fill(tiny_skia::Color::WHITE);
        Canvas {
            pixels,
            scale,
            fonts: Fonts::new(),
        }
    }

    fn show(&mut self, objects: &[Object]) {
        for object in objects {
            assert_eq!(object.validate(), Ok(()));
            let draws = draw(object, &self.fonts);
            paint(&mut self.pixels, &draws, &self.fonts, self.scale);
        }
    }

    /// The color of the page at a point.
    fn at(&self, x: f64, y: f64) -> (u8, u8, u8) {
        let at = |v: f64| (v * self.scale) as u32;
        let pixel = self.pixels.pixel(at(x), at(y)).unwrap();
        (pixel.red(), pixel.green(), pixel.blue())
    }

    fn save(&self, name: &str) {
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

const BLUE: Color = Color(0, 60, 220);
const ORANGE: Color = Color(255, 140, 0);

fn text(id: u64, x: f64, y: f64, width: f64, text: TextBox) -> Object {
    let mut object = object(
        id,
        Rect::new(x, y, x + width, y + 10.0),
        Content::Text(text),
    );
    object.fit_text(&Fonts::new());
    object
}

fn shape(id: u64, place: Rect, kind: ShapeKind, width: f64, fill: Option<Color>) -> Object {
    let stroke = Some(Stroke { color: BLUE, width });
    object(id, place, Content::Shape(Shape { kind, stroke, fill }))
}

#[test]
fn text_in_every_font() {
    let mut canvas = Canvas::new(600.0, 560.0, 2.0);
    let mut objects = Vec::new();
    for (i, font) in FontId::ALL.into_iter().enumerate() {
        let sample = TextBox {
            font: font.family,
            bold: font.bold,
            italic: font.italic,
            size: 15.0,
            ..TextBox::new(
                "AVATAR Tę è e\u{300} x\u{30c} ẹ\u{301} Ǚ q\u{323} Ελλάδα Привет й «fi ffl» €½",
            )
        };
        objects.push(text(
            1 + i as u64,
            10.0,
            10.0 + 24.0 * i as f64,
            580.0,
            sample,
        ));
    }
    let words = "The quick brown fox, a Donaudampfschifffahrtsgesellschaft\n\nand a tab\there.";
    for (i, align) in [Align::Left, Align::Center, Align::Right]
        .into_iter()
        .enumerate()
    {
        let sample = TextBox {
            align,
            size: 13.0,
            ..TextBox::new(words)
        };
        let id = 20 + i as u64;
        let mut boxed = text(id, 20.0 + 190.0 * i as f64, 320.0, 150.0, sample);
        if i == 2 {
            boxed.placement.angle = 12.0;
        }
        let mut frame = boxed.clone();
        frame.id = ObjectId(id + 10);
        frame.content = Content::Shape(Shape {
            kind: ShapeKind::Rectangle,
            stroke: Some(Stroke {
                color: ORANGE,
                width: 0.5,
            }),
            fill: None,
        });
        objects.extend([boxed, frame]);
    }
    canvas.show(&objects);
    canvas.save("text.png");
    // Something was written in every row, and nothing between them.
    for i in 0..12 {
        let y = 10.0 + 24.0 * f64::from(i);
        let dark = |from: f64, to: f64| {
            let rows = (from * 2.0) as u32..(to * 2.0) as u32;
            rows.flat_map(|y| (20..1100).map(move |x| (x, y)))
                .filter(|&(x, y)| canvas.pixels.pixel(x, y).unwrap().red() < 100)
                .count()
        };
        assert!(dark(y + 2.0, y + 14.0) > 1000, "row {i}");
        assert_eq!(dark(y + 21.5, y + 22.5), 0, "row {i}");
    }
}

#[test]
fn shapes_highlights_and_images() {
    let mut canvas = Canvas::new(600.0, 420.0, 2.0);
    let rect = |x: f64, y: f64| Rect::new(x, y, x + 100.0, y + 60.0);
    let mut turned = shape(
        3,
        rect(270.0, 20.0),
        ShapeKind::Rectangle,
        6.0,
        Some(ORANGE),
    );
    turned.placement.angle = 30.0;
    let mut clear = shape(
        4,
        rect(400.0, 20.0),
        ShapeKind::Rectangle,
        12.0,
        Some(ORANGE),
    );
    clear.opacity = 0.5;
    let mut arrows = Vec::new();
    for (i, width) in [0.5, 1.0, 2.0, 5.0, 10.0].into_iter().enumerate() {
        let i = i as f64;
        let place = Rect::new(20.0, 110.0 + 24.0 * i, 160.0, 110.0 + 24.0 * i);
        arrows.push(shape(10 + i as u64, place, ShapeKind::Arrow, width, None));
        let place = Rect::new(180.0, 110.0 + 24.0 * i, 192.0, 110.0 + 24.0 * i);
        arrows.push(shape(20 + i as u64, place, ShapeKind::Arrow, width, None));
    }
    let mut picture = object(30, rect(400.0, 120.0), Content::Image(ImageRef(0)));
    picture.placement.angle = 20.0;
    let words = text(
        31,
        220.0,
        120.0,
        150.0,
        TextBox::new("Words under a highlighter stay black, all of them."),
    );
    let line = |y: f64, width: f64| Rect::new(220.0, y, 220.0 + width, y + 15.0).into();
    let page = PageKey(0);
    let over = [line(120.0, 150.0), line(133.0, 90.0)];
    let over = Object::highlight(ObjectId(32), page, &over, Color::HIGHLIGHT).unwrap();

    // As a mouse draws it: whole pixels.
    let wave: Vec<Point> = (0..150)
        .map(|i| {
            let t = f64::from(i) / 10.0;
            Point::new(
                (20.0 + t * 14.0).round(),
                (300.0 + 30.0 * (t * 1.7).sin()).round(),
            )
        })
        .collect();
    let raw = Object {
        id: ObjectId(40),
        page,
        placement: Placement::new(Rect::new(0.0, 80.0, 600.0, 480.0)),
        opacity: 1.0,
        content: Content::Ink(Ink {
            strokes: vec![
                wave.iter()
                    .map(|p| Point::new(p.x / 600.0, (p.y - 80.0) / 400.0 + 0.15))
                    .collect(),
            ],
            color: ORANGE,
            width: 3.0,
        }),
    };
    let pen = Stroke {
        color: BLUE,
        width: 3.0,
    };
    let dot = vec![Point::new(245.0, 300.0)];
    let ink = Object::ink(ObjectId(41), page, &[wave, dot], pen, 1.0).unwrap();
    let mut crossing = Object::ink(
        ObjectId(42),
        page,
        &[
            vec![Point::new(300.0, 260.0), Point::new(380.0, 340.0)],
            vec![Point::new(380.0, 260.0), Point::new(300.0, 340.0)],
        ],
        Stroke {
            color: BLUE,
            width: 14.0,
        },
        0.0,
    )
    .unwrap();
    crossing.opacity = 0.4;
    let mut signature = Object::signature(
        ObjectId(43),
        page,
        &[(0..80)
            .map(|i| {
                let t = f64::from(i) / 6.0;
                Point::new(
                    420.0 + t * 9.0 + 12.0 * (t * 2.0).sin(),
                    300.0 + 22.0 * (t * 2.0).cos() - t,
                )
            })
            .collect()],
        Stroke {
            color: Color(10, 10, 90),
            width: 2.0,
        },
        0.5,
    )
    .unwrap();
    // Only wider, and much smaller.
    let mut wide = signature.clone();
    wide.placement.center = Point::new(470.0, 370.0);
    wide.placement.size.width *= 1.8;
    let mut small = signature.clone();
    small.placement.center = Point::new(350.0, 390.0);
    small.placement.size = Size::new(
        signature.placement.size.width * 0.3,
        signature.placement.size.height * 0.3,
    );
    signature.placement.angle = -8.0;

    canvas.show(&[
        shape(1, rect(20.0, 20.0), ShapeKind::Rectangle, 2.0, None),
        shape(2, rect(140.0, 20.0), ShapeKind::Ellipse, 4.0, Some(ORANGE)),
        turned,
        clear,
    ]);
    canvas.show(&arrows);
    canvas.show(&[
        picture, words, over, raw, ink, crossing, signature, wide, small,
    ]);
    canvas.save("shapes.png");

    const WHITE: (u8, u8, u8) = (255, 255, 255);
    let blue = (0, 60, 220);
    assert_eq!(canvas.at(70.0, 50.0), WHITE);
    assert_eq!(canvas.at(70.0, 20.2), blue);
    assert_eq!(canvas.at(190.0, 50.0), (255, 140, 0));
    // Turned clockwise: the right end of the top side is lower than the left one.
    assert_eq!(canvas.at(320.0, 50.0), (255, 140, 0));
    assert_eq!(canvas.at(292.0, 12.0), (255, 140, 0));
    assert_eq!(canvas.at(365.0, 25.0), WHITE);
    // Half transparent, and the fill does not show under its line.
    let close = |found: (u8, u8, u8), expected: (u8, u8, u8)| {
        let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
        near(found.0, expected.0) && near(found.1, expected.1) && near(found.2, expected.2)
    };
    assert!(close(canvas.at(450.0, 24.0), (127, 157, 237)));
    assert!(close(canvas.at(450.0, 50.0), (255, 197, 127)));
    // The arrows point to the right.
    assert_eq!(canvas.at(158.0, 182.0), blue);
    assert_eq!(canvas.at(21.0, 186.0), WHITE);
    // The yellow is there, and what was black is still black.
    assert_eq!(canvas.at(369.0, 121.0), (255, 230, 0));
    let darkest = (440..740)
        .flat_map(|x| (240..270).map(move |y| (x, y)))
        .map(|(x, y)| canvas.pixels.pixel(x, y).unwrap())
        .map(|p| p.red().max(p.green()))
        .min();
    assert!(darkest < Some(10));
    // Where two transparent lines cross, the color is the same.
    let crossed = canvas.at(340.0, 300.0);
    assert!(close(crossed, canvas.at(320.0, 280.0)), "{crossed:?}");
    assert!(close(crossed, (153, 177, 241)), "{crossed:?}");
}
