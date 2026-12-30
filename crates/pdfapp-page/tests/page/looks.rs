use pdfapp_page::*;

use crate::object;

const RED: Color = Color(0xff, 0, 0);

fn thick(width: f64) -> Option<Stroke> {
    Some(Stroke { color: RED, width })
}

fn shape(kind: ShapeKind, stroke: Option<Stroke>, fill: Option<Color>) -> Object {
    let content = Content::Shape(Shape { kind, stroke, fill });
    object(1, Rect::new(100.0, 100.0, 200.0, 150.0), content)
}

fn drawn(object: &Object) -> Vec<Draw> {
    draw(object, &Fonts::new())
}

#[test]
fn a_shape_is_filled_and_then_has_its_line() {
    let draws = drawn(&shape(ShapeKind::Rectangle, thick(3.0), Some(Color::BLACK)));
    let [
        Draw::Fill { path, paint },
        Draw::Stroke {
            path: line, width, ..
        },
    ] = &draws[..]
    else {
        panic!("{draws:?}")
    };
    assert_eq!(path, line);
    assert_eq!(paint.color, Color::BLACK);
    assert_eq!(*width, 3.0);
    assert_eq!(path.bounds(), Some(Rect::new(100.0, 100.0, 200.0, 150.0)));
}

#[test]
fn opacity_is_given_once_to_things_that_overlap() {
    let mut both = shape(ShapeKind::Ellipse, thick(3.0), Some(Color::BLACK));
    both.opacity = 0.5;
    let draws = drawn(&both);
    let [Draw::Group { draws, opacity }] = &draws[..] else {
        panic!("{draws:?}")
    };
    assert_eq!(*opacity, 0.5);
    assert_eq!(draws.len(), 2);
    for draw in draws {
        let (Draw::Fill { paint, .. } | Draw::Stroke { paint, .. }) = draw else {
            panic!()
        };
        assert_eq!(paint.opacity, 1.0);
    }
    // One thing alone has no need of a group.
    let mut one = shape(ShapeKind::Arrow, thick(3.0), None);
    one.opacity = 0.5;
    let draws = drawn(&one);
    assert!(
        matches!(&draws[..], [Draw::Fill { paint, .. }] if paint.opacity == 0.5),
        "{draws:?}"
    );
    one.opacity = 0.0;
    assert_eq!(drawn(&one), []);
}

#[test]
fn an_arrow_reaches_its_end_and_a_short_one_is_small() {
    let mut arrow = shape(ShapeKind::Arrow, thick(4.0), None);
    let bounds = |object: &Object| drawn_bounds(&drawn(object), &Fonts::new()).unwrap();
    assert_eq!(bounds(&arrow).left, 100.0);
    assert_eq!(bounds(&arrow).right, 200.0);
    let full = bounds(&arrow).size().height;
    arrow.placement.size.width = 5.0;
    assert!(bounds(&arrow).size().height < full / 2.0);
}

#[test]
fn a_highlight_multiplies_and_is_one_path() {
    let words = |x: f64, y: f64| Quad::from(Rect::new(x, y, x + 50.0, y + 12.0));
    // They overlap, and one has its corners crossed, as in a PDF.
    let [a, b, c, d] = words(30.0, 25.0).0;
    let quads = [words(10.0, 20.0), Quad([a, b, d, c])];
    let object = Object::highlight(ObjectId(1), PageKey(0), &quads, Color::HIGHLIGHT).unwrap();
    assert_eq!(object.placement.bounds(), Rect::new(10.0, 20.0, 80.0, 37.0));
    let draws = drawn(&object);
    let [Draw::Fill { path, paint }] = &draws[..] else {
        panic!("{draws:?}")
    };
    assert_eq!(paint.blend, Blend::Multiply);
    assert_eq!(path.segments.len(), 10);
    let points: Vec<Point> = path
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Move(p) | Segment::Line(p) => Some(*p),
            _ => None,
        })
        .collect();
    for corners in points.chunks(4) {
        let turn =
            |a: Point, b: Point, c: Point| (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        assert!(turn(corners[0], corners[1], corners[2]) > 0.0);
        assert!(turn(corners[1], corners[2], corners[3]) > 0.0);
    }
    for p in quads.iter().flat_map(|quad| quad.0) {
        assert!(points.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < 1e-4));
    }
}

#[test]
fn text_is_drawn_line_by_line_with_what_it_says() {
    let mut object = object(
        1,
        Rect::new(50.0, 50.0, 90.0, 60.0),
        Content::Text(TextBox::new("one two\n\nthree")),
    );
    object.placement.angle = 90.0;
    let fonts = Fonts::new();
    let draws = draw(&object, &fonts);
    let mut said = Vec::new();
    for draw in &draws {
        let Draw::Glyphs { glyphs, text, .. } = draw else {
            panic!()
        };
        let by_glyph: String = glyphs.iter().map(|g| &text[g.text.clone()]).collect();
        assert_eq!(&by_glyph, text);
        said.push(text.as_str());
    }
    assert_eq!(said, ["one ", "two ", "three "]);
    // Turned clockwise, the text goes down and its lines go to the left.
    let bounds: Vec<Rect> = draws
        .iter()
        .map(|draw| drawn_bounds(std::slice::from_ref(draw), &fonts).unwrap())
        .collect();
    assert!(bounds[0].size().height > bounds[0].size().width);
    assert!(bounds[1].left < bounds[0].left && bounds[2].left < bounds[1].left);
}

#[test]
fn an_image_fills_its_box() {
    let mut image = object(
        1,
        Rect::new(10.0, 20.0, 110.0, 70.0),
        Content::Image(ImageRef(4)),
    );
    image.placement.angle = 180.0;
    image.opacity = 0.25;
    let draws = drawn(&image);
    let [
        Draw::Image {
            image,
            to_page,
            opacity,
        },
    ] = &draws[..]
    else {
        panic!("{draws:?}")
    };
    assert_eq!((*image, *opacity), (ImageRef(4), 0.25));
    assert_eq!(to_page.apply(Point::new(0.0, 0.0)), Point::new(110.0, 70.0));
    assert_eq!(to_page.apply(Point::new(1.0, 1.0)), Point::new(10.0, 20.0));
}

fn width_when(mut object: Object, wider: f64, higher: f64) -> f64 {
    object.placement.size.width *= wider;
    object.placement.size.height *= higher;
    match &drawn(&object)[..] {
        [
            Draw::Stroke {
                width,
                cap: Cap::Round,
                join: Join::Round,
                ..
            },
        ] => *width,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_pen_of_a_drawing_stays_and_that_of_a_signature_follows_its_box() {
    let points = vec![vec![
        Point::new(100.0, 100.0),
        Point::new(150.0, 130.0),
        Point::new(200.0, 100.0),
    ]];
    let stroke = Stroke {
        color: RED,
        width: 2.0,
    };
    let page = PageKey(0);
    let ink = Object::ink(ObjectId(1), page, &points, stroke, 0.5).unwrap();
    let signature = Object::signature(ObjectId(1), page, &points, stroke, 0.5).unwrap();
    assert_eq!(width_when(ink, 3.0, 3.0), 2.0);
    assert!((width_when(signature.clone(), 3.0, 3.0) - 6.0).abs() < 1e-9);
    assert!((width_when(signature.clone(), 0.5, 0.5) - 1.0).abs() < 1e-9);
    // Only widened, it does not become a blot.
    assert!((width_when(signature, 3.0, 1.0) - 2.0).abs() < 1e-9);
    let upright = vec![vec![Point::new(100.0, 100.0), Point::new(100.0, 160.0)]];
    let upright = Object::signature(ObjectId(1), page, &upright, stroke, 0.5).unwrap();
    assert!((width_when(upright, 40.5, 1.0) - 2.0).abs() < 1e-9);
}

#[test]
fn an_outline_that_programs_draw_differently_is_a_filled_shape() {
    let mut flat = shape(ShapeKind::Ellipse, thick(30.0), None);
    flat.placement.size = Size::new(60.0, 1.0);
    flat.placement.angle = 30.0;
    let draws = drawn(&flat);
    assert!(matches!(draws[..], [Draw::Fill { .. }]), "{draws:?}");
    // Rounded at its ends: as long as the ellipse and the line.
    let size = drawn_bounds(&draws, &Fonts::new()).unwrap().size();
    assert!(size.width < 90.0 && size.height < 65.0, "{size:?}");

    let stroke = Stroke {
        color: RED,
        width: 14.0,
    };
    let back = vec![vec![
        Point::new(100.0, 100.0),
        Point::new(160.0, 100.0),
        Point::new(100.0, 103.0),
    ]];
    let mut ink = Object::ink(ObjectId(1), PageKey(0), &back, stroke, 0.0).unwrap();
    assert!(matches!(drawn(&ink)[..], [Draw::Fill { .. }]));
    ink.opacity = 0.5;
    assert!(matches!(drawn(&ink)[..], [Draw::Fill { paint, .. }] if paint.opacity == 0.5));
}

#[test]
fn a_dot_is_a_small_disc() {
    let dot = vec![vec![Point::new(40.0, 40.0)]];
    let stroke = Stroke {
        color: RED,
        width: 6.0,
    };
    for object in [
        Object::ink(ObjectId(1), PageKey(0), &dot, stroke, 0.5).unwrap(),
        Object::signature(ObjectId(1), PageKey(0), &dot, stroke, 0.5).unwrap(),
    ] {
        assert_eq!(object.validate(), Ok(()));
        let bounds = drawn_bounds(&drawn(&object), &Fonts::new()).unwrap();
        assert!((bounds.left - 37.0).abs() < 1e-6 && (bounds.bottom - 43.0).abs() < 1e-6);
    }
}

#[test]
fn an_object_on_a_tiny_or_a_huge_page_is_where_it_was_put() {
    for scale in [0.03, 1.0, 50.0] {
        let line = vec![vec![
            Point::new(10.0 * scale, 10.0 * scale),
            Point::new(90.0 * scale, 70.0 * scale),
        ]];
        let stroke = Stroke {
            color: RED,
            width: scale,
        };
        let ink = Object::ink(ObjectId(1), PageKey(0), &line, stroke, 0.0).unwrap();
        let bounds = drawn_bounds(&drawn(&ink), &Fonts::new()).unwrap();
        assert!(
            (bounds.left - 9.5 * scale).abs() < 1e-3 * scale,
            "{bounds:?}"
        );
        assert!(
            (bounds.bottom - 70.5 * scale).abs() < 1e-3 * scale,
            "{bounds:?}"
        );
    }
}
