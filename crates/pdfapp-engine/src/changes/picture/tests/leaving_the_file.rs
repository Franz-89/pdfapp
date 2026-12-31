use qpdf::{QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel};

use super::*;
use crate::document::{array, dict};

const PICTURE: &[u8] = b"q 40 0 0 20 30 30 cm /I Do Q";
const FORM: &[u8] = b"/F Do";
const NOTHING: &[u8] = b"0 0 9 9 re f";

/// How many objects are the image that was there.
fn old_images(pdf: &QPdf) -> usize {
    let _alone = bytes::alone();
    let objects = (1..500).filter_map(|number| pdf.get_object_by_id(number, 0));
    let streams = objects.filter(|object| object.get_type() == QPdfObjectType::Stream);
    let is_it = |stream: &QPdfStream| {
        let data = stream.get_data(StreamDecodeLevel::All);
        data.is_ok_and(|data| *data.as_ref() == *COLORS.concat())
    };
    streams.map(QPdfStream::from).filter(is_it).count()
}

fn image(raw: &mut RawPdf) -> usize {
    let entries = format!("{IMAGE} /ColorSpace /DeviceRGB");
    raw.add_stream(&entries, &COLORS.concat())
}

/// Deletes and replaces the first picture of a page. The image leaves the file or stays there, and
/// what is said before and after is that; the other pages look as they did.
#[track_caller]
fn check_gone(pdf: &[u8], page: u32, is_gone: bool) {
    let count = open(pdf).get_num_pages().unwrap();
    for what in [Do::Delete, Do::Replace] {
        let (result, staying) = told(pdf, &[(page, 0, what)]);
        let found = (old_images(&result), staying);
        let expected = if is_gone { (0, 0) } else { (1, 1) };
        assert_eq!(found, expected, "images left, images told, {what:?}");
        let warnings = foreseen(pdf, page, 0, what);
        let is_told = warnings.contains(&Surprise::StaysElsewhere);
        assert_eq!(is_told, !is_gone, "{what:?}");
        let result = to_memory(&result).unwrap();
        for other in (0..count).filter(|other| *other != page) {
            let is_same = drawn(&result, other) == drawn(pdf, other);
            assert!(is_same, "{what:?} changes page {other}");
        }
    }
    let (result, staying) = told(pdf, &[(page, 0, Do::Move(9.0, 9.0))]);
    assert_eq!((old_images(&result), staying), (1, 0));
}

/// Every page lists the image, as what is above them does, and the form that draws it if one of them
/// does. The form lists it twice. The accessibility tags refer to it, too.
fn listed(pages: &[&[u8]]) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/I {image} 0 R /Other {image} 0 R");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 60 60] /Resources << /XObject << {list} >> >>"),
        b"q 30 0 0 30 15 15 cm /I Do Q 0 0 9 9 re f",
    );
    let tags = raw.add(format!(
        "<< /Type /StructTreeRoot /K << /S /Figure /Alt (words) \
         /K [<< /Type /OBJR /Obj {image} 0 R >>] >> >>"
    ));
    let form = if pages.contains(&FORM) {
        format!("/F {form} 0 R")
    } else {
        String::new()
    };
    let above = format!("/Resources << /XObject << {list} >> >>");
    let entries = format!("/Resources << /XObject << {list} {form} >> >>");
    let catalog = format!("/StructTreeRoot {tags} 0 R");
    with_pages(raw, pages, &entries, [&above, &catalog])
}

#[test]
fn a_picture_that_nothing_draws_leaves_the_file() {
    check_gone(&listed(&[PICTURE]), 0, true);
    check_gone(&listed(&[PICTURE, NOTHING]), 0, true);
    check_gone(&listed(&[FORM]), 0, true);
    // The other page lists the form, and does not draw it.
    check_gone(&listed(&[FORM, NOTHING]), 0, true);
    check_gone(&listed(&[PICTURE, PICTURE]), 0, false);
    check_gone(&listed(&[PICTURE, FORM]), 0, false);
    check_gone(&listed(&[FORM, FORM]), 0, false);
}

/// The form has the image twice: only one of the two goes.
#[test]
fn an_image_that_its_form_draws_again_stays() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 200 200] {list}"),
        &[PICTURE, b" ", BIG].concat(),
    );
    let entries = format!("/Resources << /XObject << /F {form} 0 R >> >>");
    check_gone(
        &with_pages(raw, &[FORM, NOTHING], &entries, ["", ""]),
        0,
        false,
    );
}

#[test]
fn the_words_of_a_tag_about_the_image_go_with_it() {
    let has_words = |pdf: &QPdf| {
        let whole = to_memory(pdf).unwrap();
        whole.windows(7).any(|some| some == b"(words)")
    };
    let gone = changed(&listed(&[PICTURE]), &[(0, 0, Do::Delete)]);
    assert!(!has_words(&gone));
    let stays = changed(&listed(&[PICTURE, PICTURE]), &[(0, 0, Do::Delete)]);
    assert!(has_words(&stays));
}

/// All the pages have one list, written above them.
#[test]
fn pages_that_inherit_a_list_change_one_at_a_time() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 60 60] {list}"),
        b"q 30 0 0 30 15 15 cm /I Do Q",
    );
    let pdf = |more: &str, pages: &[&[u8]]| {
        let above = format!("/Resources << /XObject << /I {image} 0 R {more} >> >>");
        with_pages(raw.clone(), pages, "", [&above, ""])
    };
    let form = format!("/F {form} 0 R");
    check_gone(&pdf(&form, &[FORM, FORM]), 0, false);
    check_gone(&pdf("", &[PICTURE, PICTURE]), 1, false);
    check_gone(&pdf("", &[PICTURE, NOTHING]), 0, true);
    // Nothing draws the form, but it was not asked to let it go.
    check_gone(&pdf(&form, &[PICTURE, NOTHING]), 0, false);
}

/// Something that draws the image by its name and has no list where to look for it, or one without
/// it: readers look in that of the page.
struct Borrower {
    /// How the page draws it.
    content: &'static [u8],
    /// More entries of the page.
    entries: String,
    /// More names after the image in its list, and more lists after that one is closed.
    resources: String,
}

/// The image is on page 0, and page 1 has the borrower; or page 0 has both.
fn borrowed(make: impl Fn(&mut RawPdf) -> Borrower) -> [Vec<u8>; 2] {
    [false, true].map(|is_together| {
        let mut raw = RawPdf::new();
        let image = image(&mut raw);
        let Borrower {
            content,
            entries,
            resources,
        } = make(&mut raw);
        let entries =
            format!("/Resources << /XObject << /I {image} 0 R {resources} >> >> {entries}");
        let both = [PICTURE, b" ", content].concat();
        let pages: &[&[u8]] = if is_together {
            &[&both]
        } else {
            &[PICTURE, content]
        };
        with_pages(raw, pages, &entries, ["", ""])
    })
}

#[track_caller]
fn check_borrowed(make: impl Fn(&mut RawPdf) -> Borrower) {
    for pdf in borrowed(make) {
        check_gone(&pdf, 0, false);
        // On its own page too, it is as before without the picture that was deleted.
        let result = to_memory(&changed(&pdf, &[(0, 0, Do::Delete)])).unwrap();
        let gone = pdf
            .windows(PICTURE.len())
            .position(|some| some == PICTURE)
            .unwrap();
        let mut by_hand = pdf.clone();
        by_hand[gone..gone + PICTURE.len()].fill(b' ');
        assert_eq!(different(&drawn(&result, 0), &drawn(&by_hand, 0)), 0);
        assert_ne!(different(&drawn(&pdf, 0), &drawn(&by_hand, 0)), 0);
    }
}

const BIG: &[u8] = b"q 60 0 0 60 100 100 cm /I Do Q";

#[test]
fn a_form_can_borrow_the_image() {
    for own in [
        "",
        "/Resources << /Font << >> >>",
        "/Resources << /XObject << /O 1 0 R >> >>",
    ] {
        check_borrowed(|raw| {
            let entries = format!("/Subtype /Form /BBox [0 0 200 200] {own}");
            let form = raw.add_stream(&entries, BIG);
            Borrower {
                content: b"/F Do",
                entries: String::new(),
                resources: format!("/F {form} 0 R"),
            }
        });
    }
}

#[test]
fn a_letter_can_borrow_the_image() {
    check_borrowed(|raw| {
        let letter = raw.add_stream("", b"1 0 d0 /I Do");
        let font = raw.add(format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
             /CharProcs << /a {letter} 0 R >> /Encoding << /Differences [97 /a] >> \
             /FirstChar 97 /LastChar 97 /Widths [1] >>"
        ));
        Borrower {
            content: b"BT /L 60 Tf 100 100 Td (a) Tj ET",
            entries: String::new(),
            resources: format!(">> /Font << /L {font} 0 R"),
        }
    });
}

#[test]
fn a_stamp_can_borrow_the_image() {
    // The last one does not say at all that it is a drawing.
    for kind in [
        "/Subtype /Form /BBox [0 0 200 200]",
        "/BBox [0 0 200 200]",
        "",
    ] {
        check_borrowed(|raw| {
            let look = raw.add_stream(kind, BIG);
            let stamp = "/Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /F 4";
            Borrower {
                content: b"",
                entries: format!("/Annots [<< {stamp} /AP << /N {look} 0 R >> >>]"),
                resources: String::new(),
            }
        });
    }
}

#[test]
fn a_mask_and_a_pattern_can_borrow_the_image() {
    let group = "/Group << /S /Transparency /CS /DeviceRGB >>";
    let whole = format!("/Subtype /Form /BBox [0 0 200 200] {group}");
    for kind in [&whole, ""] {
        check_borrowed(|raw| {
            let mask = raw.add_stream(kind, BIG);
            Borrower {
                content: b"q /K gs 90 90 90 90 re f Q",
                entries: String::new(),
                resources: format!(
                    ">> /ExtGState << /K << /SMask << /S /Luminosity /G {mask} 0 R >> >>"
                ),
            }
        });
    }
    check_borrowed(|raw| {
        let pattern = raw.add_stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 60 60] \
             /XStep 60 /YStep 60",
            b"q 50 0 0 50 0 0 cm /I Do Q",
        );
        Borrower {
            content: b"/Pattern cs /P scn 90 90 90 90 re f",
            entries: String::new(),
            resources: format!(">> /Pattern << /P {pattern} 0 R"),
        }
    });
}

/// With a list of their own that has it, they need nothing of the page: but the image stays.
#[test]
fn an_image_that_a_stamp_has_stays() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let look = raw.add_stream(&format!("/Subtype /Form /BBox [0 0 200 200] {list}"), BIG);
    let stamp = format!(
        "/Annots [<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /F 4 \
         /AP << /N {look} 0 R >> >>]"
    );
    let entries = format!("{list} {stamp}");
    check_gone(&with_pages(raw, &[PICTURE], &entries, ["", ""]), 0, false);
}

/// Some programs write names that are not text, such as those of Chinese fonts.
#[test]
fn an_image_under_a_name_that_is_not_text_stays() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    // Two names for it. The other page says the second one, which is not UTF-8.
    let entries = format!("/Resources << /XObject << /I {image} 0 R /#CB#CE {image} 0 R >> >>");
    let other = b"q 60 0 0 60 100 100 cm /\xcb\xce Do Q";
    let pdf = with_pages(raw, &[PICTURE, other], &entries, ["", ""]);
    let (result, staying) = told(&pdf, &[(0, 0, Do::Delete)]);
    assert_eq!((old_images(&result), staying), (1, 1));
    let result = to_memory(&result).unwrap();
    assert_eq!(drawn(&result, 1), drawn(&pdf, 1));
    assert_eq!(foreseen(&pdf, 0, 0, Do::Delete), [Surprise::StaysElsewhere]);
}

/// The page and a stamp draw the same form, and the stamp looks for it in the list of the page.
#[test]
fn a_form_that_something_borrows_does_not_change() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 200 200] {list}"),
        b"q 40 0 0 20 30 30 cm /I Do Q 0 0 9 9 re f",
    );
    let look = raw.add_stream(
        "/Subtype /Form /BBox [0 0 200 200]",
        b"q 1 0 0 1 80 80 cm /F Do Q",
    );
    let entries = format!(
        "/Resources << /XObject << /F {form} 0 R >> >> /Annots [<< /Type /Annot /Subtype /Stamp \
         /Rect [0 0 200 200] /F 4 /AP << /N {look} 0 R >> >>]"
    );
    let pdf = |content: &[u8]| with_pages(raw.clone(), &[content], &entries, ["", ""]);
    let (result, staying) = told(&pdf(FORM), &[(0, 0, Do::Delete)]);
    let result = to_memory(&result).unwrap();
    assert_eq!(drawn(&result, 0), drawn(&pdf(NOTHING), 0));
    assert_eq!(staying, 1);
}

/// Some forms keep pages that are not in the document until someone asks for one more.
#[test]
fn a_hidden_page_keeps_its_image() {
    for is_shared in [true, false] {
        let mut raw = RawPdf::new();
        let image = image(&mut raw);
        let list = format!("<< /XObject << /I {image} 0 R >> >>");
        let shared = raw.add(list.clone());
        let list = if is_shared {
            format!("{shared} 0 R")
        } else {
            list
        };
        let content = raw.add_stream("", PICTURE);
        let hidden = raw.add(format!(
            "<< /Type /Template /MediaBox [0 0 200 200] /Resources {list} \
             /Contents {content} 0 R >>"
        ));
        let entries = format!("/Resources {list}");
        let catalog = format!("/Names << /Templates << /Names [(t) {hidden} 0 R] >> >>");
        let pdf = with_pages(raw, &[PICTURE], &entries, ["", &catalog]);
        check_gone(&pdf, 0, false);
        let result = changed(&pdf, &[(0, 0, Do::Delete)]);
        let templates = result
            .get_root()
            .unwrap()
            .get("/Names")
            .and_then(dict)
            .unwrap();
        let templates = templates.get("/Templates").and_then(dict).unwrap();
        let hidden = array(templates.get("/Names").unwrap()).unwrap().get(1);
        let list = hidden
            .and_then(dict)
            .unwrap()
            .get("/Resources")
            .and_then(dict);
        let list = list.unwrap().get("/XObject").and_then(dict).unwrap();
        assert!(
            list.has("/I"),
            "its list has the image, shared: {is_shared}"
        );
    }
}

/// The same pixels in two objects are one picture for who looks.
#[test]
fn a_copy_of_the_image_is_not_forgotten() {
    let pdf = |pages: &[&[u8]]| {
        let mut raw = RawPdf::new();
        let (first, second) = (image(&mut raw), image(&mut raw));
        let entries = format!("/Resources << /XObject << /I {first} 0 R /J {second} 0 R >> >>");
        with_pages(raw, pages, &entries, ["", ""])
    };
    // Listed, and never drawn: it goes too.
    let unused = pdf(&[PICTURE, NOTHING]);
    let (result, staying) = told(&unused, &[(0, 0, Do::Delete)]);
    assert_eq!((old_images(&result), staying), (0, 0));
    assert!(foreseen(&unused, 0, 0, Do::Delete).is_empty());
    let used = pdf(&[PICTURE, b"q 40 0 0 20 30 30 cm /J Do Q"]);
    let (result, staying) = told(&used, &[(0, 0, Do::Delete)]);
    assert_eq!((old_images(&result), staying), (1, 1));
    assert_eq!(
        foreseen(&used, 0, 0, Do::Delete),
        [Surprise::StaysElsewhere]
    );
    let result = to_memory(&result).unwrap();
    assert_eq!(drawn(&result, 1), drawn(&used, 1));
}

/// Another page has a content that is broken.
#[test]
fn a_picture_stays_for_a_page_that_cannot_be_read() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let broken = raw.add_stream("/Filter /FlateDecode", b"this is not compressed");
    let entries = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let pdf = open(&with_pages(raw, &[PICTURE, NOTHING], &entries, ["", ""]));
    let broken = pdf.get_object_by_id(broken as u32, 0).unwrap();
    pdf.get_page(1).unwrap().set("/Contents", broken);
    let pdf = to_memory(&pdf).unwrap();
    // Not saved: qpdf cannot check a content like this.
    let changing = open(&pdf);
    let deleted = change(&pictures(&changing, 0)[0], Do::Delete);
    assert_eq!(write(&changing, vec![deleted]).unwrap(), 1);
    assert_eq!(old_images(&open(&to_memory(&changing).unwrap())), 1);
    assert_eq!(foreseen(&pdf, 0, 0, Do::Delete), [Surprise::StaysElsewhere]);
}

/// Nobody can tell what a broken content draws: it could be the image.
#[test]
fn a_picture_stays_for_a_content_that_cannot_be_read() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let broken = "/Subtype /Form /BBox [0 0 9 9] /Filter /FlateDecode";
    let broken = raw.add_stream(broken, b"this is not compressed");
    let entries = format!("/Resources << /XObject << /I {image} 0 R /F {broken} 0 R >> >>");
    let pdf = with_pages(raw, &[PICTURE, NOTHING], &entries, ["", ""]);
    let (result, staying) = told(&pdf, &[(0, 0, Do::Delete)]);
    assert_eq!((old_images(&result), staying), (1, 1));
    assert_eq!(foreseen(&pdf, 0, 0, Do::Delete), [Surprise::StaysElsewhere]);
}

/// The reader stops at so many letters, and does not find the second drawing of the form.
#[test]
fn a_form_after_what_is_not_read_does_not_change() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let list = format!("/I {image} 0 R");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 60 60] /Resources << /XObject << {list} >> >>"),
        b"q 30 0 0 30 15 15 cm /I Do Q 0 0 9 9 re f",
    );
    let font = "/T << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let entries =
        format!("/Resources << /XObject << {list} /F {form} 0 R >> /Font << {font} >> >>");
    let letters = format!("BT /T .1 Tf 5 5 Td ({}) Tj ET", "a".repeat(200_100));
    // The form is in the list only where it is drawn: it has the image too.
    let pdf = |first: &str, last: &str| {
        let page = format!("q 1 0 0 1 100 0 cm {first} Q {letters} {last}");
        let entries = if first.contains("/I") {
            entries.replace(&format!("/F {form} 0 R"), "")
        } else {
            entries.clone()
        };
        with_pages(raw.clone(), &[page.as_bytes()], &entries, ["", ""])
    };
    let whole = open(&pdf("/F Do", "/F Do"));
    let page = ContentReader::new(&whole).unwrap().page(0).unwrap();
    assert!(!Pieces::of(&page).seen.is_complete);
    let picture = "q 40 0 0 20 30 30 cm /I Do Q";
    for (first, last, without) in [
        ("/F Do", "/F Do", "0 0 9 9 re f"),
        ("/F Do", "", "0 0 9 9 re f"),
        // The rest says nothing of the image, but nothing is proved of a page that is not read.
        (picture, "", ""),
    ] {
        let before = pdf(first, last);
        let (result, staying) = told(&before, &[(0, 0, Do::Delete)]);
        let result = to_memory(&result).unwrap();
        let by_hand = pdf(without, last);
        assert_eq!(different(&drawn(&result, 0), &drawn(&by_hand, 0)), 0);
        assert_eq!((old_images(&open(&result)), staying), (1, 1));
        let warnings = foreseen(&before, 0, 0, Do::Delete);
        assert_eq!(warnings, [Surprise::StaysElsewhere]);
    }
}

/// They show the page as it was.
#[test]
fn what_programs_keep_of_a_changed_page_goes() {
    let mut raw = RawPdf::new();
    let image = image(&mut raw);
    let small = raw.add_stream(&format!("{IMAGE} /ColorSpace /DeviceGray"), b"SMALLPAGE");
    let kept = raw.add_stream("", b"what the program that drew the page keeps");
    let entries = format!(
        "/Resources << /XObject << /I {image} 0 R >> >> /Thumb {small} 0 R /Metadata {kept} 0 R \
         /PieceInfo << /Draw << /Private << /All {kept} 0 R /Same {image} 0 R >> >> >>"
    );
    let catalog = format!("/PieceInfo << /Draw << /Private {kept} 0 R >> >>");
    let pdf = with_pages(raw, &[PICTURE, NOTHING], &entries, ["", &catalog]);
    let result = changed(&pdf, &[(0, 0, Do::Move(9.0, 9.0))]);
    let has = |page: u32, key: &str| result.get_page(page).unwrap().has(key);
    for key in ["/Thumb", "/PieceInfo", "/Metadata"] {
        assert_eq!((has(0, key), has(1, key)), (false, true), "{key}");
    }
    assert!(!result.get_root().unwrap().has("/PieceInfo"));
    // The other page still keeps the image, and the person is told.
    check_gone(&pdf, 0, false);
}

#[test]
fn other_pages_stay_as_they_are() {
    let pages: [&[u8]; 3] = [
        b"/F Do q 40 0 0 20 90 90 cm /I Do Q",
        b"/F Do q 1 0 0 1 90 90 cm /F Do Q",
        b"/N Do",
    ];
    let original = document(&pages, "");
    for what in [Do::Delete, Do::Replace, Do::Move(90.0, -70.0)] {
        let result = changed(&original, &[(0, 0, what), (0, 1, what)]);
        let result = to_memory(&result).unwrap();
        assert_ne!(different(&drawn(&result, 0), &drawn(&original, 0)), 0);
        for page in [1, 2] {
            let is_same = drawn(&result, page) == drawn(&original, page);
            assert!(is_same, "{what:?} changes page {page}");
        }
    }
}
