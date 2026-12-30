use pdfapp_page::*;

use crate::object;

const PAGE: PageKey = PageKey(0);
const HANDLES: [Handle; 8] = [
    Handle::TopLeft,
    Handle::Top,
    Handle::TopRight,
    Handle::Right,
    Handle::BottomRight,
    Handle::Bottom,
    Handle::BottomLeft,
    Handle::Left,
];

fn image(id: u64, place: Rect) -> Object {
    object(id, place, Content::Image(ImageRef(0)))
}

fn shape(id: u64, place: Rect, kind: ShapeKind, fill: bool) -> Object {
    let content = Shape {
        kind,
        stroke: Some(Stroke {
            color: Color::BLACK,
            width: 2.0,
        }),
        fill: fill.then_some(Color::BLACK),
    };
    object(id, place, Content::Shape(content))
}

fn taken(objects: &[Object], x: f64, y: f64) -> Option<u64> {
    match hit(objects, PAGE, &[], Point::new(x, y), 3.0, &Fonts::new())? {
        Hit::Object(id) => Some(id.0),
        Hit::Handle(handle) => panic!("{handle:?}, with nothing selected"),
    }
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).hypot(a.y - b.y) < 1e-6
}

#[test]
fn the_object_at_the_front_is_taken() {
    let place = Rect::new(100.0, 100.0, 200.0, 150.0);
    let objects = [
        image(1, place),
        image(2, place.moved(Point::new(50.0, 0.0))),
        Object {
            page: PageKey(1),
            ..image(3, place)
        },
    ];
    assert_eq!(taken(&objects, 120.0, 120.0), Some(1));
    assert_eq!(taken(&objects, 180.0, 120.0), Some(2));
    assert_eq!(taken(&objects, 10.0, 10.0), None);
    // Within reach, but exactly on the one behind.
    assert_eq!(taken(&objects, 148.0, 120.0), Some(1));
    assert_eq!(taken(&objects, 97.5, 120.0), Some(1));
}

#[test]
fn a_turned_object_is_taken_where_it_is_seen() {
    let mut tall = image(1, Rect::new(0.0, 90.0, 200.0, 110.0));
    tall.placement.angle = 90.0;
    assert_eq!(taken(&[tall.clone()], 100.0, 10.0), Some(1));
    assert_eq!(taken(&[tall.clone()], 10.0, 100.0), None);
    tall.placement.angle = 45.0;
    assert_eq!(taken(&[tall.clone()], 160.0, 160.0), Some(1));
    assert_eq!(taken(&[tall], 160.0, 40.0), None);
}

#[test]
fn only_what_is_painted_of_a_shape_is_taken() {
    let place = Rect::new(100.0, 100.0, 200.0, 200.0);
    for kind in [ShapeKind::Rectangle, ShapeKind::Ellipse] {
        let empty = [shape(1, place, kind, false)];
        assert_eq!(taken(&empty, 150.0, 150.0), None, "{kind:?}");
        assert_eq!(taken(&empty, 150.0, 103.5), Some(1), "{kind:?}");
        let full = [shape(1, place, kind, true)];
        assert_eq!(taken(&full, 150.0, 150.0), Some(1), "{kind:?}");
    }
    let round = [shape(1, place, ShapeKind::Ellipse, true)];
    assert_eq!(taken(&round, 104.0, 104.0), None);

    let line = [shape(1, place, ShapeKind::Line, false)];
    assert_eq!(taken(&line, 130.0, 153.5), Some(1));
    assert_eq!(taken(&line, 130.0, 160.0), None);
    let arrow = [shape(1, place, ShapeKind::Arrow, false)];
    assert_eq!(taken(&arrow, 190.0, 152.0), Some(1));
}

#[test]
fn drawings_and_highlights_are_taken_on_their_lines() {
    let stroke = Stroke {
        color: Color::BLACK,
        width: 2.0,
    };
    let diagonal = vec![
        (0..=10)
            .map(|i| Point::new(f64::from(i) * 10.0, f64::from(i) * 10.0))
            .collect(),
    ];
    let ink = Object::ink(ObjectId(1), PAGE, &diagonal, stroke, 0.5).unwrap();
    assert_eq!(taken(std::slice::from_ref(&ink), 51.0, 53.0), Some(1));
    assert_eq!(taken(&[ink], 80.0, 20.0), None);
    let signature = Object::signature(ObjectId(1), PAGE, &diagonal, stroke, 0.5).unwrap();
    assert_eq!(taken(&[signature], 80.0, 20.0), Some(1));

    let lines = [
        Rect::new(50.0, 0.0, 200.0, 10.0).into(),
        Rect::new(0.0, 20.0, 80.0, 30.0).into(),
    ];
    let words = [Object::highlight(ObjectId(1), PAGE, &lines, Color::HIGHLIGHT).unwrap()];
    assert_eq!(taken(&words, 100.0, 5.0), Some(1));
    assert_eq!(taken(&words, 40.0, 25.0), Some(1));
    assert_eq!(taken(&words, 150.0, 25.0), None);
}

#[test]
fn the_handles_of_the_selected_object_come_first() {
    let mut one = image(1, Rect::new(100.0, 100.0, 200.0, 200.0));
    one.placement.angle = 30.0;
    let above = image(2, Rect::new(0.0, 0.0, 400.0, 400.0));
    let objects = [one.clone(), above];
    let shown = handles(&one, 3.0);
    assert_eq!(shown.len(), 9);
    for (handle, at) in shown {
        let found = hit(&objects, PAGE, &[ObjectId(1)], at, 3.0, &Fonts::new());
        assert_eq!(found, Some(Hit::Handle(handle)));
        assert_eq!(taken(&objects, at.x, at.y), Some(2));
    }
}

#[test]
fn a_tiny_object_can_still_be_moved() {
    let place = Rect::new(100.0, 100.0, 104.0, 103.0);
    for object in [
        image(1, place),
        object(1, place, Content::Text(TextBox::new("i"))),
        shape(
            1,
            Rect::new(100.0, 100.0, 106.0, 100.0),
            ShapeKind::Line,
            false,
        ),
    ] {
        let middle = object.placement.center;
        let found = hit(&[object], PAGE, &[ObjectId(1)], middle, 5.0, &Fonts::new());
        assert_eq!(found, Some(Hit::Object(ObjectId(1))));
    }
}

#[test]
fn text_and_lines_have_only_the_handles_that_make_sense() {
    let place = Rect::new(100.0, 100.0, 200.0, 200.0);
    let of = |object: &Object| {
        handles(object, 3.0)
            .into_iter()
            .map(|(h, _)| h)
            .collect::<Vec<_>>()
    };
    let text = object(1, place, Content::Text(TextBox::new("a")));
    assert_eq!(of(&text), [Handle::Left, Handle::Right, Handle::Rotate]);
    let arrow = shape(1, place, ShapeKind::Arrow, false);
    assert_eq!(of(&arrow), [Handle::Start, Handle::End]);
    assert_eq!(handles(&arrow, 3.0)[1].1, Point::new(200.0, 150.0));
}

fn place_of(object: &Object, handle: Handle) -> Point {
    // With almost no reach, so that also a small box has them all.
    let all = handles(object, 0.001);
    all.into_iter()
        .find(|&(found, _)| found == handle)
        .unwrap()
        .1
}

fn opposite(handle: Handle) -> Handle {
    let at = HANDLES.iter().position(|&other| other == handle).unwrap();
    HANDLES[(at + 4) % 8]
}

#[test]
fn what_is_opposite_to_the_handle_does_not_move() {
    for angle in [0.0, 90.0, 37.0, 200.5] {
        for handle in HANDLES {
            for keep in [false, true] {
                let mut start = image(1, Rect::new(100.0, 100.0, 180.0, 140.0));
                start.placement.angle = angle;
                let from = place_of(&start, handle);
                let fixed = place_of(&start, opposite(handle));
                for by in [(13.0, 7.0), (-9.0, 21.0), (-300.0, -200.0), (300.0, 200.0)] {
                    let to = Point::new(from.x + by.0, from.y + by.1);
                    let after = Object {
                        placement: resize(&start, handle, to, keep),
                        ..start.clone()
                    };
                    assert_eq!(after.validate(), Ok(()));
                    let still = place_of(&after, opposite(handle));
                    assert!(near(still, fixed), "{handle:?} {angle} {keep} {by:?}");
                    let size = after.placement.size;
                    assert!(size.width >= 1.0 && size.height >= 1.0);
                    if keep {
                        assert!((size.width / size.height - 2.0).abs() < 1e-9);
                    }
                }
            }
        }
    }
}

#[test]
fn a_corner_follows_the_pointer() {
    let mut start = image(1, Rect::new(100.0, 100.0, 180.0, 140.0));
    for angle in [0.0, 37.0] {
        start.placement.angle = angle;
        let from = place_of(&start, Handle::BottomRight);
        // Not moving changes nothing.
        let same = resize(&start, Handle::BottomRight, from, true);
        assert!((same.size.width - 80.0).abs() < 1e-9);
        let to = Point::new(from.x + 11.0, from.y + 5.0);
        let after = Object {
            placement: resize(&start, Handle::BottomRight, to, false),
            ..start.clone()
        };
        assert!(near(place_of(&after, Handle::BottomRight), to));
    }
}

#[test]
fn an_end_of_a_line_goes_where_it_is_dragged() {
    let mut line = shape(
        1,
        Rect::new(100.0, 100.0, 200.0, 100.0),
        ShapeKind::Arrow,
        false,
    );
    line.placement.angle = 20.0;
    for (handle, other) in [(Handle::Start, Handle::End), (Handle::End, Handle::Start)] {
        let fixed = place_of(&line, other);
        let to = Point::new(37.0, 260.0);
        let after = Object {
            placement: resize(&line, handle, to, false),
            ..line.clone()
        };
        assert!(near(place_of(&after, handle), to));
        assert!(near(place_of(&after, other), fixed));
        assert_eq!(after.validate(), Ok(()));

        let steps = resize(&line, handle, to, true);
        assert!((steps.angle / 15.0 - (steps.angle / 15.0).round()).abs() < 1e-9);
        // Both ends in the same place: there is no direction any more.
        assert_eq!(resize(&line, handle, fixed, false), line.placement);
    }
}

#[test]
fn turning_follows_the_pointer_and_stops_at_right_angles() {
    let start = image(1, Rect::new(100.0, 100.0, 200.0, 200.0)).placement;
    let to = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Point::new(150.0 + 80.0 * sin, 150.0 - 80.0 * cos)
    };
    let angle = |degrees, turning| rotate(&start, to(degrees), turning).angle;
    assert!((angle(40.0, Turning::Free) - 40.0).abs() < 1e-9);
    assert!((angle(-40.0, Turning::Free) - 320.0).abs() < 1e-9);
    assert_eq!(angle(88.0, Turning::Pulled), 90.0);
    assert_eq!(angle(-2.0, Turning::Pulled), 0.0);
    assert!((angle(86.0, Turning::Pulled) - 86.0).abs() < 1e-9);
    assert_eq!(angle(40.0, Turning::Steps), 45.0);
    assert_eq!(angle(-5.0, Turning::Steps), 0.0);
    assert_eq!(rotate(&start, start.center, Turning::Free), start);
    assert_eq!(rotate(&start, to(40.0), Turning::Free).center, start.center);
}

const A4: Size = Size::new(595.0, 842.0);

#[test]
fn things_are_aligned_with_the_page_and_with_each_other() {
    let moving = Rect::new(250.0, 300.0, 350.0, 340.0);
    // The center of the page is at 297.5.
    let page = align(moving, A4, &[], 4.0);
    assert_eq!(page.by, Point::new(-2.5, 0.0));
    assert_eq!(
        page.guides,
        [Guide {
            from: Point::new(297.5, 0.0),
            to: Point::new(297.5, 842.0)
        }]
    );
    // Another object is nearer than the page, and both of its sides match.
    let other = Rect::new(251.0, 500.0, 351.0, 520.0);
    let found = align(moving, A4, &[other], 4.0);
    assert_eq!(found.by.x, 1.0);
    let across: Vec<f64> = found.guides.iter().map(|guide| guide.from.x).collect();
    assert_eq!(across, [251.0, 301.0, 351.0]);
    assert_eq!(found.guides[0].from.y, 300.0);
    assert_eq!(found.guides[0].to.y, 520.0);
    assert_eq!(align(moving, A4, &[other], 0.5), Aligned::default());
}

#[test]
fn a_dragged_corner_is_aligned_as_a_point() {
    let corner = Rect::new(202.0, 97.0, 202.0, 97.0);
    let found = align(corner, A4, &[Rect::new(50.0, 100.0, 200.0, 180.0)], 5.0);
    assert_eq!(found.by, Point::new(-2.0, 3.0));
    assert_eq!(found.guides.len(), 2);
}

fn kept(object: &Object, page: Size, margin: f64) -> Object {
    let one = std::slice::from_ref(object);
    let by = keep_on_page(one, page, margin, &Fonts::new());
    move_objects(one, by).remove(0)
}

#[test]
fn nothing_is_lost_out_of_the_page() {
    let far = image(1, Rect::new(900.0, -500.0, 1000.0, -450.0));
    let back = kept(&far, A4, 10.0).bounds();
    assert!((back.left - 585.0).abs() < 1e-6 && (back.bottom - 10.0).abs() < 1e-6);
    let partly = image(1, Rect::new(-50.0, 20.0, 50.0, 60.0));
    assert_eq!(kept(&partly, A4, 10.0), partly);
    let tiny = image(1, Rect::new(-9.0, 20.0, -7.0, 22.0));
    assert!(kept(&tiny, A4, 10.0).bounds().left.abs() < 1e-6);
    // Small, but all on the page: it can stay in the corner.
    let corner = shape(1, Rect::new(1.0, 1.0, 3.0, 3.0), ShapeKind::Ellipse, true);
    assert_eq!(kept(&corner, A4, 10.0), corner);
}

/// Whether a click somewhere on the page, away from its sides, takes the object.
fn can_be_taken(object: &Object, page: Size, inside: f64) -> bool {
    let steps = 150;
    let fonts = Fonts::new();
    let at =
        |i: i32, length: f64| inside + (length - 2.0 * inside) * f64::from(i) / f64::from(steps);
    let reach = page.width.max(page.height) / f64::from(steps);
    (0..=steps).any(|i| {
        (0..=steps).any(|j| {
            let point = Point::new(at(i, page.width), at(j, page.height));
            hit(
                std::slice::from_ref(object),
                PAGE,
                &[],
                point,
                reach,
                &fonts,
            )
            .is_some()
        })
    })
}

#[test]
fn a_turned_object_out_of_the_page_can_be_taken_again() {
    let page = Size::new(600.0, 800.0);
    let mut line = shape(1, Rect::new(0.0, 0.0, 300.0, 40.0), ShapeKind::Line, false);
    line.placement.center = Point::new(700.0, -60.0);
    line.placement.angle = 45.0;
    let mut tilted = image(1, Rect::new(0.0, 0.0, 200.0, 100.0));
    tilted.placement.angle = 75.0;
    let mut round = shape(
        1,
        Rect::new(0.0, 0.0, 200.0, 200.0),
        ShapeKind::Ellipse,
        false,
    );
    let mut text = object(
        1,
        Rect::new(0.0, 0.0, 90.0, 12.0),
        Content::Text(TextBox::new("a b")),
    );
    text.placement.angle = 200.0;
    round.placement.angle = 10.0;
    for start in [line, tilted, round, text] {
        for (x, y) in [
            (700.0, -60.0),
            (700.0, 900.0),
            (-90.0, -90.0),
            (-400.0, 300.0),
            (300.0, 2000.0),
            (-120.0, 860.0),
        ] {
            let mut away = start.clone();
            away.placement.center = Point::new(x, y);
            let back = kept(&away, page, 20.0);
            assert!(
                can_be_taken(&back, page, 5.0),
                "{x} {y} {:?}",
                start.content
            );
            // Once back, it stays.
            let again = keep_on_page(std::slice::from_ref(&back), page, 20.0, &Fonts::new());
            assert!(again.x.abs() + again.y.abs() < 1e-6);
        }
    }
}

#[test]
fn a_text_is_taken_also_below_its_box() {
    let mut text = object(
        1,
        Rect::new(100.0, 100.0, 160.0, 110.0),
        Content::Text(TextBox::new("one two three four five six")),
    );
    assert_eq!(taken(&[text.clone()], 110.0, 135.0), Some(1));
    // The last line is short: what is beside it is not the text.
    assert_eq!(taken(&[text.clone()], 158.0, 135.0), None);
    assert_eq!(taken(&[text.clone()], 110.0, 190.0), None);
    text.placement.angle = 180.0;
    assert_eq!(taken(&[text], 150.0, 75.0), Some(1));
}

fn selection() -> Vec<Object> {
    let mut turned = image(1, Rect::new(100.0, 100.0, 180.0, 140.0));
    turned.placement.angle = 30.0;
    let mut text = object(
        2,
        Rect::new(200.0, 150.0, 290.0, 160.0),
        Content::Text(TextBox::new("The quick brown fox jumps over the dog")),
    );
    text.fit_text(&Fonts::new());
    let stroke = Stroke {
        color: Color::BLACK,
        width: 3.0,
    };
    let wave = vec![vec![
        Point::new(150.0, 250.0),
        Point::new(200.0, 270.0),
        Point::new(250.0, 240.0),
    ]];
    vec![
        turned,
        text,
        shape(
            3,
            Rect::new(90.0, 200.0, 190.0, 260.0),
            ShapeKind::Line,
            false,
        ),
        Object::ink(ObjectId(4), PAGE, &wave, stroke, 0.5).unwrap(),
        Object::signature(ObjectId(5), PAGE, &wave, stroke, 0.5).unwrap(),
    ]
}

#[test]
fn several_selected_objects_have_the_handles_of_their_box() {
    let objects = selection();
    let ids: Vec<ObjectId> = objects.iter().map(|object| object.id).collect();
    let bounds = bounds_of(&objects).unwrap();
    // The line counts for its ends, not for the height of its box.
    let line = bounds_of(&objects[2..3]).unwrap();
    assert_eq!((line.top, line.bottom), (230.0, 230.0));
    for (handle, at) in handles_around(bounds, 3.0) {
        let found = hit(&objects, PAGE, &ids, at, 3.0, &Fonts::new());
        assert_eq!(found, Some(Hit::Handle(handle)));
    }
    let on_text = hit(
        &objects,
        PAGE,
        &ids,
        Point::new(210.0, 157.0),
        3.0,
        &Fonts::new(),
    );
    assert_eq!(on_text, Some(Hit::Object(ObjectId(2))));
}

#[test]
fn a_selection_grows_as_a_picture_of_itself() {
    let fonts = Fonts::new();
    let objects = selection();
    let bounds = bounds_of(&objects).unwrap();
    for scale in [2.0, 0.4, 1.37] {
        let fixed = Point::new(bounds.right, bounds.bottom);
        let to = Point::new(
            fixed.x + (bounds.left - fixed.x) * scale,
            fixed.y + (bounds.top - fixed.y) * scale,
        );
        let after = resize_objects(&objects, Handle::TopLeft, to);
        let now = bounds_of(&after).unwrap();
        assert!(near(Point::new(now.left, now.top), to));
        assert!(near(Point::new(now.right, now.bottom), fixed));
        for (before, after) in objects.iter().zip(&after) {
            assert_eq!(after.validate(), Ok(()));
            let place = |object: &Object| drawn_bounds(&draw(object, &fonts), &fonts).unwrap();
            let (before, after) = (place(before), place(after));
            let grown = |x: f64, y: f64| {
                Point::new(
                    fixed.x + (x - fixed.x) * scale,
                    fixed.y + (y - fixed.y) * scale,
                )
            };
            assert!(near(
                grown(before.left, before.top),
                Point::new(after.left, after.top)
            ));
            let last = Point::new(after.right, after.bottom);
            assert!(near(grown(before.right, before.bottom), last));
        }
    }
    // The sides are not for several objects, and crossing the opposite corner stops first.
    assert_eq!(
        resize_objects(&objects, Handle::Left, Point::new(0.0, 0.0)),
        objects
    );
    let crossed = resize_objects(&objects, Handle::TopLeft, Point::new(900.0, 900.0));
    assert!(bounds_of(&crossed).unwrap().size().width >= 1.0 - 1e-9);
    assert!(crossed.iter().all(|object| object.validate().is_ok()));
}

#[test]
fn a_selection_turns_around_its_center() {
    let objects = selection();
    let bounds = bounds_of(&objects).unwrap();
    let center = bounds.center();
    let right = Point::new(center.x + 50.0, center.y);
    let after = rotate_objects(&objects, right, Turning::Steps);
    for (before, after) in objects.iter().zip(&after) {
        let arm = Point::new(
            before.placement.center.x - center.x,
            before.placement.center.y - center.y,
        );
        assert!(near(
            after.placement.center,
            Point::new(center.x - arm.y, center.y + arm.x)
        ));
        let turned = (after.placement.angle - before.placement.angle).rem_euclid(360.0);
        assert!((turned - 90.0).abs() < 1e-9);
    }
    assert_eq!(rotate_objects(&objects, center, Turning::Free), objects);
}

#[test]
fn a_selection_moves_together_and_stops_together() {
    let objects = selection();
    let moved = move_objects(&objects, Point::new(5.0, -7.0));
    for (before, after) in objects.iter().zip(&moved) {
        let expected = before.placement.center;
        let expected = Point::new(expected.x + 5.0, expected.y - 7.0);
        assert!(near(after.placement.center, expected));
    }
    let far = move_objects(&objects, Point::new(1e9, 0.0));
    let between = |list: &[Object]| list[1].placement.center.x - list[0].placement.center.x;
    assert!((between(&far) - between(&objects)).abs() < 1e-6);
    assert!(far.iter().all(|object| object.validate().is_ok()));
    // Both come back, though only one of them was near.
    let page = Size::new(600.0, 800.0);
    let by = keep_on_page(&far, page, 10.0, &Fonts::new());
    for object in move_objects(&far, by) {
        assert!(can_be_taken(&object, page, 2.0));
    }
}
