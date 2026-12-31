//! Which images are pictures, where they are seen, and what a person cannot do with them.

use pdfapp_page::{Action, Quad};
use pdfapp_testkit::RawPdf;

use super::pictures::{self, Found, Seen};
use super::pieces::Pieces;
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

/// The page is 400 by 600.
#[test]
fn the_tiles_of_a_scan_are_the_page() {
    let are_page = |content: &str| -> Vec<bool> {
        let seen = seen(content).into_iter();
        seen.map(|one| one.picture.is_page).collect()
    };
    let tile = |size: (i32, i32), at: (i32, i32)| {
        format!("q {} 0 0 {} {} {} cm /I Do Q ", size.0, size.1, at.0, at.1)
    };
    let halves = tile((400, 300), (0, 0)) + &tile((400, 300), (0, 300));
    assert_eq!(are_page(&halves), [true; 2]);
    let nine: String = (0..9)
        .map(|index| tile((134, 200), (index % 3 * 133, index / 3 * 200)))
        .collect();
    assert_eq!(are_page(&nine), [true; 9]);
    // Turned, and with a margin.
    let turned = "q 0 280 -390 0 395 10 cm /I Do Q q 0 290 -390 0 395 290 cm /I Do Q";
    assert_eq!(are_page(turned), [true; 2]);
    // What is over them covers nothing more: it is counted once.
    let half = tile((400, 300), (0, 0)) + &tile((400, 300), (0, 0));
    assert_eq!(are_page(&half), [false; 2]);
    let four = tile((190, 250), (5, 5)) + &tile((190, 250), (205, 305));
    assert_eq!(are_page(&four), [false; 2]);
    // A picture over a scan can be taken.
    let over = tile((400, 600), (0, 0)) + &tile((100, 100), (50, 50));
    assert_eq!(are_page(&over), [true, false]);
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
fn a_page_says_that_a_picture_is_too_deep() {
    let pieces = |depth: usize| {
        let crops = "0 0 300 300 re W n ".repeat(depth);
        let mut raw = RawPdf::new();
        raw.add("null");
        let image = raw.add_stream("/Subtype /Image /Width 9 /Height 9", b"x");
        let content = format!("{crops} 90 0 0 90 0 0 cm /I Do");
        let others = format!("/XObject << /I {image} 0 R >>");
        let page = read(&document(raw, HELVETICA, &others, content.as_bytes()));
        let seen = Pieces::of(&page).seen;
        (seen.pieces.len(), seen.is_complete)
    };
    assert_eq!(pieces(150), (1, true));
    assert_eq!(pieces(400), (0, false));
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

/// Images of 90 by 9 pixels, `/W`; `/G` is as large, and gray; `/H` has 5 rows.
fn strips(content: &str) -> Vec<usize> {
    let mut raw = RawPdf::new();
    raw.add("null");
    let mut image = |entries: &str| {
        let entries = format!("/Subtype /Image /Width 90 /BitsPerComponent 8 {entries}");
        raw.add_stream(&entries, b"x")
    };
    let wide = image("/Height 9 /ColorSpace /DeviceRGB");
    let gray = image("/Height 9 /ColorSpace /DeviceGray");
    let short = image("/Height 5 /ColorSpace /DeviceRGB");
    let photo = image("/Height 60 /ColorSpace /DeviceRGB");
    let others =
        format!("/XObject << /W {wide} 0 R /G {gray} 0 R /H {short} 0 R /P {photo} 0 R >>");
    let page = document(raw, HELVETICA, &others, content.as_bytes());
    let found = pictures::of(&read(&page));
    found.iter().map(|one| one.images.len()).collect()
}

#[test]
fn strips_of_one_picture_are_joined() {
    let at = |name: &str, tall: i32, y: i32| format!("q 90 0 0 {tall} 50 {y} cm /{name} Do Q ");
    let wide = |y: i32| at("W", 9, y);
    assert_eq!(
        strips(&(wide(100) + &wide(91) + &wide(82) + &at("H", 5, 77))),
        [4]
    );
    // From the bottom, and turned.
    assert_eq!(strips(&(wide(82) + &wide(91) + &wide(100))), [3]);
    let turned = |x: i32| format!("q 0 90 -9 0 {x} 50 cm /W Do Q ");
    assert_eq!(strips(&(turned(100) + &turned(109) + &turned(118))), [3]);
}

#[test]
fn what_could_be_two_pictures_is_left_apart() {
    let at = |name: &str, size: &str, place: &str| format!("q {size} {place} cm /{name} Do Q ");
    let wide = |place: &str| at("W", "90 0 0 9", place);
    let photo = |place: &str| at("P", "90 0 0 60", place);
    for apart in [
        // Two photographs, one beside the other and one over the other, and a sheet of them.
        photo("50 100") + &photo("140 100"),
        photo("50 100") + &photo("50 40"),
        photo("50 220") + &photo("50 160") + &photo("50 100") + &photo("50 40"),
        // Two banners.
        wide("50 100") + &wide("50 91"),
        // Beside each other, with a gap, moved, or as large as something else.
        wide("50 100") + &wide("140 100") + &wide("230 100"),
        wide("50 100") + &wide("50 88") + &wide("50 76"),
        wide("50 100") + &wide("55 91") + &wide("60 82"),
        wide("50 100") + &at("W", "80 0 0 9", "50 91") + &wide("50 82"),
        // Other colors, and other heights.
        wide("50 100") + &at("G", "90 0 0 9", "50 91") + &wide("50 82"),
        wide("50 100") + &at("H", "90 0 0 5", "50 95") + &at("H", "90 0 0 5", "50 90"),
        // A word between them.
        wide("50 100") + "BT /F1 9 Tf (a) Tj ET " + &wide("50 91") + &wide("50 82"),
    ] {
        let found = strips(&apart);
        assert!(found.iter().all(|images| *images == 1), "{apart} {found:?}");
    }
}

#[test]
fn thousands_of_strips_take_a_moment() {
    let one = |index: usize| {
        format!(
            "q 90 0 0 .05 50 {} cm /W Do Q ",
            550.0 - index as f64 * 0.05
        )
    };
    let start = std::time::Instant::now();
    let content: String = (0..10_000).map(one).collect();
    assert_eq!(strips(&content), [10_000]);
    let more: String = (0..10_001).map(one).collect();
    assert_eq!(strips(&more).len(), 10_001);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn what_is_hidden_by_something_else_stays_in_its_place() {
    let found = seen("BT /F1 99 Tf 7 Tr (O) Tj ET 200 0 0 200 0 0 cm /I Do 0 0 1 1 re f");
    let refused = |action| found[0].refused.iter().any(|one| one.action == action);
    assert!(refused(Action::Move) && refused(Action::Resize) && refused(Action::Turn));
    assert!(!refused(Action::Replace) && !refused(Action::Delete));
}
