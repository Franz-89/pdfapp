//! Which images are pictures, where they are seen, and what a person cannot do with them.

use pdfapp_page::{Action, Quad};
use pdfapp_testkit::RawPdf;

use super::pictures::{self, Found, Seen};
use super::tests::{HELVETICA, document, read};

/// The page is 400 by 600. `/I` has 9 by 9 pixels, `/T` as many and a mask, `/D` two by two. `form`
/// and its entries are those of `/F`, which can draw them too.
fn found(content: &str, form: (&str, &str)) -> Vec<Found> {
    let mut raw = RawPdf::new();
    raw.add("null");
    let image = |raw: &mut RawPdf, side: u32, entries: &str| {
        let entries = format!("/Subtype /Image /Width {side} /Height {side} {entries}");
        raw.add_stream(&entries, b"x")
    };
    let plain = image(&mut raw, 9, "");
    let masked = image(&mut raw, 9, &format!("/SMask {plain} 0 R"));
    let dots = image(&mut raw, 2, "");
    let images = format!("/I {plain} 0 R /T {masked} 0 R /D {dots} 0 R");
    let form = raw.add_stream(
        &format!(
            "/Subtype /Form {} /Resources << /XObject << {images} >> >>",
            form.0
        ),
        form.1.as_bytes(),
    );
    let others = format!("/XObject << {images} /F {form} 0 R >>");
    let page = document(raw, HELVETICA, &others, content.as_bytes());
    pictures::of(&read(&page))
}

fn seen(content: &str) -> Vec<Seen> {
    let found = found(content, ("", ""));
    found.into_iter().filter_map(|one| one.seen).collect()
}

/// Left, top, right and bottom on the page as it is seen.
fn sides(quad: Quad) -> [f64; 4] {
    let [a, _, c, _] = quad.0;
    [a.x, a.y, c.x, c.y].map(|side| (side * 100.0).round() / 100.0)
}

#[test]
fn a_picture_is_where_it_is_seen() {
    let found = seen("q 50 50 100 40 re W n 200 0 0 200 0 0 cm /I Do Q");
    let [picture] = &found[..] else { panic!() };
    assert_eq!(sides(picture.quad), [50.0, 510.0, 150.0, 550.0]);
    assert_eq!(sides(picture.picture.whole), [0.0, 400.0, 200.0, 600.0]);
    assert_eq!(picture.picture.pixels, (9, 9));
    assert!(!picture.picture.is_shaped && !picture.picture.is_page);
    // Over the edge of the page.
    let found = seen("200 0 0 200 300 -100 cm /I Do");
    assert_eq!(sides(found[0].quad), [300.0, 500.0, 400.0, 600.0]);
}

#[test]
fn what_is_not_a_picture_is_not_offered() {
    for content in [
        "200 0 0 3 50 50 cm /I Do",
        "0 200 -3 0 50 50 cm /I Do",
        "200 0 0 200 50 50 cm /D Do",
        "200 0 0 200 500 50 cm /I Do",
        "200 0 0 0 50 50 cm /I Do",
        "0 0 40 40 re W n 200 0 0 200 50 50 cm /I Do",
        "W n 200 0 0 200 50 50 cm /I Do",
    ] {
        assert!(seen(content).is_empty(), "{content}");
        // It still has its number.
        assert_eq!(found(content, ("", "")).len(), 1);
    }
}

#[test]
fn what_covers_the_page_is_told() {
    assert!(seen("400 0 0 580 0 0 cm /I Do")[0].picture.is_page);
    assert!(!seen("400 0 0 500 0 0 cm /I Do")[0].picture.is_page);
}

#[test]
fn a_crop_in_a_shape_is_told() {
    let is_shaped = |crop: &str, place: &str| {
        let found = seen(&format!("{crop} W n {place} cm /I Do"));
        found[0].picture.is_shaped
    };
    let place = "200 0 0 200 50 50";
    let circle = "250 150 m 250 205 205 250 150 250 c 95 250 50 205 50 150 c \
                  50 95 95 50 150 50 c 205 50 250 95 250 150 c h";
    assert!(is_shaped(circle, place));
    assert!(is_shaped("60 60 30 30 re 100 100 90 90 re", place));
    // In the middle of the circle nothing cuts it.
    assert!(!is_shaped(circle, "120 0 0 120 90 90"));
    for a_box in [
        "60 60 100 100 re",
        "60 60 m 160 60 l 160 160 l 60 160 l h",
        // As Cairo ends it.
        "60 60 m 160 60 l 160 160 l 60 160 l h 60 60 m",
        "60 60 m 160 70 l 150 170 l 50 160 l 60 60 l h",
    ] {
        assert!(!is_shaped(a_box, place), "{a_box}");
    }
}

#[test]
fn the_shades_of_a_drawing_are_not_pictures() {
    // Its small images are under so many shapes.
    let bars = "0 0 9 9 re f ".repeat(25);
    let drawing = |image: &str| format!("{bars} q 30 0 0 20 9 9 cm {image} Do Q");
    let count = |form: (&str, &str)| {
        let found = found("/F Do", form);
        found.iter().filter(|one| one.seen.is_some()).count()
    };
    let small = "/BBox [0 0 200 200]";
    assert_eq!(count((small, &drawing("/T"))), 0);
    // One without holes, or a large one, can be a photograph.
    assert_eq!(count((small, &drawing("/I"))), 1);
    let large = drawing("/T").replace("30 0 0 20", "150 0 0 100");
    assert_eq!(count((small, &large)), 1);
    // A form with the whole page, and one with few shapes: a browser writes pages so.
    assert_eq!(count(("/BBox [0 0 400 600]", &drawing("/T"))), 1);
    let few = "0 0 9 9 re f q 30 0 0 20 9 9 cm /T Do Q";
    assert_eq!(count((small, few)), 1);
}

#[test]
fn only_pieces_that_touch_are_one_picture() {
    let at = |x: i32, y: i32| format!("q 90 0 0 20 {x} {y} cm /I Do Q ");
    let count = |content: String| found(&content, ("", "")).len();
    assert_eq!(
        count(at(50, 100) + &at(50, 80) + &at(140, 100) + &at(140, 80)),
        1
    );
    assert_eq!(count(at(50, 100) + &at(50, 74)), 2);
    // A word between them, and another resolution.
    let word = "BT /F1 9 Tf (a) Tj ET ";
    assert_eq!(count(at(50, 100) + word + &at(50, 80)), 2);
    assert_eq!(count(at(50, 100) + "90 0 0 60 50 40 cm /I Do"), 2);
}

#[test]
fn what_is_hidden_by_something_else_stays_in_its_place() {
    let found = seen("BT /F1 99 Tf 7 Tr (O) Tj ET 200 0 0 200 0 0 cm /I Do 0 0 1 1 re f");
    let refused = |action| found[0].refused.iter().any(|one| one.action == action);
    assert!(refused(Action::Move) && refused(Action::Resize) && refused(Action::Turn));
    assert!(!refused(Action::Replace) && !refused(Action::Delete));
}
