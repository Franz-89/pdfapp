//! Numbers and texts that make no sense must be refused or bounded, never end the program.

use pdfapp_page::*;

use crate::object;

/// Always the same numbers: a failure can be tried again.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn number(&mut self) -> f64 {
        const STRANGE: [f64; 18] = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            f64::EPSILON,
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            0.01,
            1e6,
            -1e6,
            1e-300,
            360.0,
            1e18,
        ];
        match self.below(3) {
            0 => STRANGE[self.below(STRANGE.len())],
            1 => f64::from_bits(self.next()),
            _ => (self.next() % 2_000_000) as f64 / 1000.0 - 500.0,
        }
    }

    /// Mostly usable, so that what comes after the first check is tried too.
    fn sound(&mut self, low: f64, high: f64) -> f64 {
        if self.below(12) == 0 {
            self.number()
        } else {
            low + (high - low) * (self.next() % 10_001) as f64 / 10_000.0
        }
    }

    fn point(&mut self) -> Point {
        Point::new(self.number(), self.number())
    }

    fn text(&mut self) -> String {
        const PIECES: [&str; 20] = [
            "a", "fi", "AV", " ", "  ", "\n", "\r\n", "\t", "e\u{301}", "\u{301}", "\u{200d}",
            "日", "🙂", "\u{5e9}", "\u{0}", "-", "\u{ad}", "\u{202e}", "Ж", "ω",
        ];
        (0..self.below(40))
            .map(|_| match self.below(4) {
                0 => char::from_u32(self.next() as u32 % 0x11_0000)
                    .map_or(String::new(), String::from),
                _ => PIECES[self.below(PIECES.len())].to_owned(),
            })
            .collect()
    }

    fn parts(&mut self) -> Vec<Vec<Point>> {
        (0..self.below(4))
            .map(|_| {
                (0..self.below(8))
                    .map(|_| {
                        let sound = Point::new(self.sound(0.0, 1.0), self.sound(0.0, 1.0));
                        // Often twice in the same place.
                        if self.below(3) == 0 {
                            Point::new(0.5, 0.5)
                        } else {
                            sound
                        }
                    })
                    .collect()
            })
            .collect()
    }

    fn object(&mut self) -> Object {
        let color = Color(1, 2, 3);
        let width = self.sound(0.01, 50.0);
        let content = match self.below(7) {
            0 | 1 => Content::Text(TextBox {
                size: self.sound(0.01, 100.0),
                line_spacing: self.sound(0.5, 2.0),
                align: [Align::Left, Align::Center, Align::Right][self.below(3)],
                ..TextBox::new(self.text())
            }),
            2 => Content::Image(ImageRef(self.next() as u32)),
            3 => Content::Highlight(Highlight {
                color,
                quads: vec![Quad(
                    [(); 4].map(|()| Point::new(self.sound(0.0, 1.0), self.sound(0.0, 1.0))),
                )],
            }),
            4 => {
                let kind = [
                    ShapeKind::Rectangle,
                    ShapeKind::Ellipse,
                    ShapeKind::Line,
                    ShapeKind::Arrow,
                ][self.below(4)];
                Content::Shape(Shape {
                    kind,
                    stroke: Some(Stroke { color, width }),
                    fill: (!kind.is_line()).then_some(color),
                })
            }
            5 => Content::Ink(Ink {
                strokes: self.parts(),
                color,
                width,
            }),
            _ => Content::Signature(Signature::Drawn(DrawnSignature {
                strokes: self.parts(),
                color,
                width,
                drawn_size: (self.below(2) == 0)
                    .then(|| Size::new(self.sound(0.01, 700.0), self.sound(0.01, 700.0))),
            })),
        };
        Object {
            placement: Placement {
                center: Point::new(self.sound(-100.0, 700.0), self.sound(-100.0, 900.0)),
                size: Size::new(self.sound(0.0, 700.0), self.sound(0.0, 700.0)),
                angle: self.sound(-720.0, 720.0),
            },
            opacity: self.sound(0.0, 1.0) as f32,
            ..object(1 + self.next() % 5, Rect::default(), content)
        }
    }
}

fn is_sound(p: Point) -> bool {
    p.is_finite() && p.x.abs() < 1e10 && p.y.abs() < 1e10
}

fn check_path(path: &Path) {
    for segment in &path.segments {
        match *segment {
            Segment::Move(p) | Segment::Line(p) => assert!(is_sound(p)),
            Segment::Curve(a, b, p) => assert!(is_sound(a) && is_sound(b) && is_sound(p)),
            Segment::Close => {}
        }
    }
}

fn check(draw: &Draw) {
    match draw {
        Draw::Fill { path, .. } => check_path(path),
        Draw::Stroke { path, width, .. } => {
            check_path(path);
            assert!(width.is_finite() && *width > 0.0);
        }
        Draw::Glyphs {
            glyphs,
            text,
            to_page,
            ..
        } => {
            for glyph in glyphs {
                assert!(is_sound(to_page.apply(glyph.at)));
                assert_ne!(glyph.glyph, 0);
                let _ = &text[glyph.text.clone()];
            }
        }
        Draw::Image { to_page, .. } => assert!(is_sound(to_page.apply(Point::new(1.0, 1.0)))),
        Draw::Group { draws, .. } => draws.iter().for_each(check),
    }
}

#[test]
fn strange_objects_are_refused_or_drawn_with_real_numbers() {
    let fonts = Fonts::new();
    let mut chance = Chance(0x5eed);
    let mut drawn = 0;
    for _ in 0..20_000 {
        let object = chance.object();
        let draws = draw(&object, &fonts);
        draws.iter().for_each(check);
        if object.validate().is_err() {
            assert_eq!(draws, []);
        } else {
            drawn += 1;
            if let Some(bounds) = drawn_bounds(&draws, &fonts) {
                assert!(bounds.left <= bounds.right && bounds.top <= bounds.bottom);
            }
        }
    }
    assert!(drawn > 3_000, "only {drawn} made sense");
}

#[test]
fn strange_pointers_are_harmless() {
    let fonts = Fonts::new();
    let mut chance = Chance(0xface);
    const ALL: [Handle; 11] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
        Handle::Rotate,
        Handle::Start,
        Handle::End,
    ];
    for _ in 0..20_000 {
        let objects = [chance.object(), chance.object(), chance.object()];
        let (at, reach) = (chance.point(), chance.number());
        let selected = [ObjectId(1), ObjectId(2)];
        let _ = hit(
            &objects,
            PageKey(0),
            &selected[..chance.below(3)],
            at,
            reach,
            &fonts,
        );
        let by = chance.point();
        for after in [
            resize_objects(&objects, ALL[chance.below(11)], at),
            rotate_objects(&objects, at, Turning::Pulled),
            move_objects(&objects, by),
        ] {
            assert_eq!(after.len(), objects.len());
            for (before, after) in objects.iter().zip(&after) {
                if before.validate().is_ok() {
                    assert_eq!(after.validate(), Ok(()));
                }
            }
        }
        let _ = handles(&objects[0], reach);
        for handle in [ALL[chance.below(11)], ALL[chance.below(11)]] {
            let object = &objects[0];
            let placement = resize(object, handle, at, chance.below(2) == 0);
            if object.validate().is_ok() {
                let after = Object {
                    placement,
                    ..object.clone()
                };
                assert_eq!(after.validate(), Ok(()), "{handle:?} {at:?} {object:?}");
            }
        }
        let turned = rotate(&objects[1].placement, at, Turning::Pulled);
        if objects[1].validate().is_ok() {
            assert!((0.0..360.0).contains(&turned.angle) || turned == objects[1].placement);
        }
        let page = Size::new(chance.number(), chance.number());
        let boxes = [
            chance.object().placement.bounds(),
            chance.object().placement.bounds(),
        ];
        let aligned = align(boxes[0], page, &boxes[1..], reach);
        assert!(aligned.by.is_finite());
        assert!(keep_on_page(&objects, page, reach, &fonts).is_finite());
    }
}

#[test]
fn strange_texts_are_laid_out_whole() {
    let fonts = Fonts::new();
    let mut chance = Chance(0x7e47);
    for _ in 0..5_000 {
        let text = TextBox::new(chance.text());
        let width = chance.number();
        let layout = fonts.layout(&text, width);
        assert!(!layout.lines.is_empty());
        // Every part of the text is in one line, or ends one.
        let mut next = 0;
        for line in &layout.lines {
            assert!(text.text[next..line.text.start].chars().count() <= 2);
            assert!(line.text.start >= next);
            next = line.text.end;
        }
        assert_eq!(next, text.text.len());
        assert_eq!(layout.missing, fonts.missing(text.font_id(), &text.text));
        let found = layout.position(Point::new(chance.number(), chance.number()));
        assert!(text.text.is_char_boundary(found.index));
        let _ = layout.character(Point::new(chance.number(), chance.number()));
        let _ = layout.caret(TextPosition {
            index: chance.below(200),
            at_line_end: true,
        });
    }
}

#[test]
fn strange_drawings_are_refused_or_made_usable() {
    let mut chance = Chance(0x1234);
    for _ in 0..5_000 {
        let strokes: Vec<Vec<Point>> = (0..chance.below(3))
            .map(|_| {
                (0..chance.below(6))
                    .map(|_| Point::new(chance.sound(0.0, 600.0), chance.sound(0.0, 800.0)))
                    .collect()
            })
            .collect();
        let stroke = Stroke {
            color: Color::BLACK,
            width: 2.0,
        };
        let is_real = strokes
            .iter()
            .flatten()
            .all(|p| p.x.abs() < 1e5 && p.y.abs() < 1e5);
        let (page, tolerance) = (PageKey(0), chance.number());
        let ink = Object::ink(ObjectId(1), page, &strokes, stroke, tolerance);
        let signature = Object::signature(ObjectId(1), page, &strokes, stroke, tolerance);
        for object in [ink, signature].into_iter().flatten() {
            if is_real {
                assert_eq!(object.validate(), Ok(()), "{object:?}");
            }
            draw(&object, &Fonts::new()).iter().for_each(check);
        }
    }
}

#[test]
fn broken_json_is_an_error() {
    let saved = include_str!("saved-1.json");
    let mut chance = Chance(0x15);
    for _ in 0..3_000 {
        let mut bytes = saved.as_bytes().to_vec();
        for _ in 0..1 + chance.below(3) {
            let at = chance.below(bytes.len());
            match chance.below(3) {
                0 => bytes[at] = b"0123456789.-e{}[],:\"x"[chance.below(21)],
                1 => bytes.truncate(at.max(1)),
                _ => {
                    bytes.remove(at);
                }
            }
        }
        if let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(file) = EditFile::from_json(text)
        {
            assert_eq!(file.edits.validate(), Ok(()));
            for object in &file.edits.objects {
                draw(object, &Fonts::new()).iter().for_each(check);
            }
        }
    }
    assert!(EditFile::from_json(&"[".repeat(100_000)).is_err());
}

#[test]
fn a_very_long_text_is_refused_and_the_longest_is_drawn() {
    let place = Rect::new(0.0, 0.0, 300.0, 300.0);
    let of = |length| {
        object(
            1,
            place,
            Content::Text(TextBox::new("ab c".repeat(length / 4))),
        )
    };
    assert_eq!(of(MAX_TEXT).validate(), Ok(()));
    assert!(!draw(&of(MAX_TEXT), &Fonts::new()).is_empty());
    assert!(of(MAX_TEXT + 4).validate().is_err());
}
