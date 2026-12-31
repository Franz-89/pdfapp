//! What hides a letter without having a shape that is known, or did not hide it before: only a drawing
//! tells it.

use pdfapp_core::ErrorCode;
use pdfapp_page::{Change, Surprise, To};
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

use super::line_tests::{moved, retyped, scaled, try_change};
use crate::content::pieces::Pieces;
use crate::content::tests::{HELVETICA, document, read};

/// What is told before a change of a line, and what PDFium reads after, in the order of the content.
fn outcome(others: &str, content: &str, line: &str, to: To) -> (Vec<Surprise>, String) {
    let pdf = document(RawPdf::new(), HELVETICA, others, content.as_bytes());
    let pieces = Pieces::of(&read(&pdf)).seen.pieces;
    let is_it = |text: &str| text == line;
    let piece = pieces
        .iter()
        .find(|one| one.line().is_some_and(|line| is_it(&line.text)));
    let change = Change::new(piece.expect("the line is there"), to.clone());
    let foreseen = super::foresee(&QPdf::read_from_memory(&pdf).unwrap(), 0, &[change]).unwrap();
    let told = foreseen.into_iter().map(|warning| warning.what).collect();
    (told, try_change(&pdf, &[(line, to)]).unwrap().text())
}

const LINE: &str = "BT /F1 12 Tf 1 0 0 1 50 200 Tm (Total 25) Tj ET";

/// The panel goes a little into the box of the 5: that is no reason to hide what is written after it.
#[test]
fn a_panel_that_touched_a_line_hides_no_new_letter() {
    for left in [92.0, 92.82, 94.0] {
        let content = format!(
            "{LINE} 1 1 0 rg {left} 190 60 30 re f 0 g BT /F1 12 Tf 1 0 0 1 108 200 Tm (net) Tj ET"
        );
        let (told, text) = outcome("", &content, "Total 25 net", retyped("Total 25000 net"));
        assert_eq!(text, "Total25000net", "{left}");
        assert!(!told.contains(&Surprise::Cut), "{left}");
        let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
        let after = try_change(&pdf, &[("Total 25 net", retyped("Total 25000 net"))]).unwrap();
        let (page, panel) = (&after.page, after.page.fills[0].over);
        let far = page.letters.iter().filter(|one| one.start.x > left);
        assert!(
            far.map(|one| page.show(one).painted)
                .all(|painted| painted >= panel),
            "{left}"
        );
    }
    let content = "BT /F1 12 Tf 50 200 Td (Total Sum) Tj ET 1 1 0 rg 104 190 90 30 re f";
    let (told, _) = outcome("", content, "Total Sum", moved(30.0, 0.0));
    assert_eq!(told, [Surprise::OnTop]);
}

/// The same with shapes whose box says nothing: many stripes in one path, a thick line, two boxes of one
/// crop with a gap.
#[test]
fn a_letter_is_hidden_by_nothing_whatever_its_shape() {
    let stripes: String = (0..12)
        .map(|at| format!("40 {} 300 6 re ", 100 + at * 12))
        .collect();
    let next = "0 g BT /F1 12 Tf 50 60 Td (Next) Tj ET";
    let stripes = format!("BT /F1 12 Tf 50 300 Td (First) Tj ET .8 g {stripes} f {next}");
    let thick =
        format!("BT /F1 12 Tf 50 300 Td (First) Tj ET 30 w .8 G 40 160 m 340 160 l S {next}");
    for content in [&stripes, &thick] {
        let (told, text) = outcome("", content, "First", moved(20.0, 137.0));
        assert_eq!(
            (&told[..], &text[..]),
            (&[Surprise::OnTop][..], "NextFirst"),
            "{content}"
        );
    }
    let gap = "q 40 190 60 30 re 140 190 100 30 re W n BT /F1 12 Tf 50 200 Td (Total) Tj ET Q \
               BT /F1 12 Tf 50 60 Td (Next) Tj ET";
    let (told, text) = outcome("", gap, "Total", retyped("Total amounts due"));
    assert_eq!(
        (&told[..], &text[..]),
        (&[Surprise::OnTop][..], "NextTotalamountsdue")
    );
}

/// Under what is almost opaque a trace is left, that nobody reads.
#[test]
fn a_trace_is_no_letter() {
    for (opacity, is_told) in [
        (".5", false),
        (".7", false),
        (".8", true),
        (".95", true),
        (".99", true),
    ] {
        let others = format!("/ExtGState << /Cover << /ca {opacity} >> >>");
        let content = "BT /F1 12 Tf 50 300 Td (First) Tj ET /Cover gs 1 g 40 180 300 40 re f";
        let (told, _) = outcome(&others, content, "First", moved(10.0, 105.0));
        let expected = if is_told {
            vec![Surprise::OnTop]
        } else {
            Vec::new()
        };
        assert_eq!(told, expected, "{opacity}");
    }
}

/// One letter was already under the panel. It does not take the new ones with it.
#[test]
fn a_new_letter_is_not_hidden_because_another_one_was() {
    let content = "BT /F1 12 Tf 50 200 Td (Total 25) Tj ET 1 1 0 rg 86.5 190 60 30 re f";
    let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
    let after = try_change(&pdf, &[("Total 25", retyped("Total 2589"))]).unwrap();
    let (page, panel) = (&after.page, after.page.fills[0].over);
    let far = page.letters.iter().filter(|one| one.start.x > 92.0);
    assert_eq!(
        far.map(|one| page.show(one).painted >= panel)
            .collect::<Vec<_>>(),
        [true; 2]
    );
}

/// What a mask makes faint is so for what is new too.
#[test]
fn a_new_letter_is_as_faint_as_its_line() {
    let mut raw = RawPdf::new();
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let entries = format!("/Subtype /Form /BBox [0 0 400 600] {group}");
    let mask = raw.add_stream(&entries, b".15 g 0 0 400 600 re f");
    let mask = format!("/SMask << /Type /Mask /S /Luminosity /G {mask} 0 R >>");
    let others = format!("/ExtGState << /Faint << {mask} >> >>");
    let content = b"/Faint gs BT /F1 12 Tf 50 200 Td (Total) Tj ET";
    let pdf = document(raw, HELVETICA, &others, content);
    let after = try_change(&pdf, &[("Total", retyped("Total 25"))]).unwrap();
    assert_eq!(after.text(), "Total25");
}

/// Ink of another shade is there all the same, and so is what was hidden before and nobody asked about.
#[test]
fn what_is_seen_in_another_way_stays_where_it_is() {
    let others = "/ExtGState << /Mix << /BM /Multiply >> /Half << /ca .5 >> /Pale << /ca .04 >> >>";
    for look in ["Mix", "Half", "Pale"] {
        let content = format!(
            "1 .9 .2 rg 40 100 300 160 re f q /{look} gs 0 g BT /F1 12 Tf 50 240 Td (First) Tj ET Q \
             q /Half gs 0 0 1 rg 40 100 300 60 re f Q 0 g BT /F1 12 Tf 50 60 Td (Next) Tj ET"
        );
        let (told, text) = outcome(others, &content, "First", moved(10.0, 110.0));
        assert_eq!((told, &text[..]), (Vec::new(), "FirstNext"), "{look}");
    }
    // Half of the a was out of the crop, and goes with the line.
    let content = "q 40 190 31 30 re W n BT /F1 12 Tf 50 200 Td (Total) Tj ET Q \
                   BT /F1 12 Tf 50 60 Td (Next) Tj ET";
    let (told, text) = outcome("", content, "Tota", moved(0.0, 4.0));
    assert_eq!((told, &text[..]), (Vec::new(), "TotalNext"));
}

/// A crop that cuts the top of a line cuts that of its new letters too.
#[test]
fn a_new_letter_is_cut_as_much_as_the_line_was() {
    let content = "q 40 190 300 14.5 re W n BT /F1 12 Tf 50 200 Td (Total) Tj ET Q \
                   BT /F1 12 Tf 50 60 Td (Next) Tj ET";
    let (told, text) = outcome("", content, "Total", retyped("Total 25"));
    assert_eq!((told, &text[..]), (Vec::new(), "Total25Next"));
}

/// The document of [`document`] has a layer that is not shown.
#[test]
fn what_is_not_shown_hides_nothing() {
    let raw = || {
        let mut raw = RawPdf::new();
        raw.add("<< /Type /OCG /Name (Hidden) >>");
        raw
    };
    let content =
        "BT /F1 12 Tf 50 300 Td (First) Tj ET /OC /Off BDC 30 w .8 G 40 160 m 340 160 l S EMC";
    let others = "/Properties << /Off 1 0 R >>";
    let pdf = document(raw(), HELVETICA, others, content.as_bytes());
    let pieces = Pieces::of(&read(&pdf)).seen.pieces;
    let change = Change::new(&pieces[0], moved(20.0, 137.0));
    let told = super::foresee(&QPdf::read_from_memory(&pdf).unwrap(), 0, &[change]).unwrap();
    assert_eq!(told, []);
}

/// When it cannot be drawn over the rest, a line that moves is told to be cut, and a new letter refused.
#[test]
fn a_letter_that_nothing_can_show_is_told_or_refused() {
    let others = "/ExtGState << /Mix << /BM /Multiply >> >>";
    let content = "q /Mix gs BT /F1 12 Tf 50 300 Td (First) Tj ET Q 30 w .8 G 90 304 m 340 304 l S";
    let (told, _) = outcome(others, content, "First", moved(60.0, 0.0));
    assert_eq!(told, [Surprise::Cut]);
    let pdf = document(RawPdf::new(), HELVETICA, others, content.as_bytes());
    let refused = try_change(&pdf, &[("First", retyped("First of all"))]);
    assert_eq!(refused.err().unwrap().code, ErrorCode::ChangeNotPossible);
    let (told, _) = outcome(others, content, "First", scaled(1.1));
    assert_eq!(told, []);
}

/// Black on black: over the rest of the page it would not be seen either. It is told, and not refused.
#[test]
fn a_line_with_the_color_of_what_is_there_is_told() {
    let content = "0 g 40 100 300 40 re f BT /F1 12 Tf 50 200 Td (First) Tj ET";
    let (told, _) = outcome("", content, "First", moved(10.0, 90.0));
    assert_eq!(told, [Surprise::Cut]);
    let (told, text) = outcome("", content, "First", moved(10.0, 10.0));
    assert_eq!((told, &text[..]), (Vec::new(), "First"));
    // It was so before.
    let content = "1 g BT /F1 12 Tf 50 200 Td (First) Tj ET";
    let (told, _) = outcome("", content, "First", retyped("First of all"));
    assert_eq!(told, []);
}

/// Pages turned, with units of their own, seen in a part only: the drawing is that of the letters.
#[test]
fn the_drawing_is_that_of_the_page_as_it_is_seen() {
    let content = "BT /F1 12 Tf 150 300 Td (First) Tj ET 30 w .8 G 100 204 m 340 204 l S";
    for entries in [
        "/Rotate 90",
        "/Rotate 180 /UserUnit 2",
        "/Rotate 270 /CropBox [60 40 390 580]",
        "/CropBox [60 40 390 580] /UserUnit .5",
    ] {
        let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
        let pdf = String::from_utf8_lossy(&pdf);
        let pdf = pdf.replace(
            "/MediaBox [0 0 400 600]",
            &format!("/MediaBox [0 0 400 600] {entries}"),
        );
        let document = QPdf::read_from_memory(&pdf).unwrap();
        let page = read(pdf.as_bytes());
        let pieces = Pieces::of(&page).seen.pieces;
        let origin = page.to_view.apply(pdfapp_page::Point::default());
        let by = page.to_view.apply(pdfapp_page::Point::new(10.0, -100.0)) - origin;
        let change = Change::new(&pieces[0], moved(by.x, by.y));
        let told = super::foresee(&document, 0, &[change]).unwrap();
        assert_eq!(told.len(), 1, "{entries}");
        assert_eq!(told[0].what, Surprise::OnTop, "{entries}");
    }
}

/// Over a line where a person puts it, and in the way when it was there.
#[test]
fn a_picture_hides_a_line_only_when_nobody_asked_for_it() {
    let mut raw = RawPdf::new();
    let entries =
        "/Subtype /Image /Width 20 /Height 20 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let image = raw.add_stream(entries, &[0xb0; 400]);
    let content = "BT /F1 12 Tf 50 300 Td (First) Tj ET q 200 0 0 30 40 190 cm /I Do Q";
    let others = format!("/XObject << /I {image} 0 R >>");
    let pdf = document(raw, HELVETICA, &others, content.as_bytes());
    let pieces = Pieces::of(&read(&pdf)).seen.pieces;
    let line = pieces.iter().find(|one| one.line().is_some()).unwrap();
    let picture = pieces.iter().find(|one| one.picture().is_some()).unwrap();
    let told = |changes: &[Change]| -> Vec<Surprise> {
        let pdf = QPdf::read_from_memory(&pdf).unwrap();
        let told = super::foresee(&pdf, 0, changes).unwrap();
        told.into_iter().map(|one| one.what).collect()
    };
    let under = Change::new(line, moved(10.0, 95.0));
    assert!(told(&[under]).contains(&Surprise::OnTop));
    let mut placement = picture.placement().unwrap();
    placement.center.y -= 60.0;
    let over = To::Picture(pdfapp_page::PictureChange {
        placement,
        image: None,
    });
    let line = Change::new(line, moved(10.0, 35.0));
    let told = told(&[line, Change::new(picture, over)]);
    assert!(
        !told.contains(&Surprise::OnTop) && !told.contains(&Surprise::Cut),
        "{told:?}"
    );
}
