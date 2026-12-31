//! Lines that change on small pages, as PDFium reads them after.

use std::collections::BTreeMap;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfapp_page::{Change, Color, Fonts, LineChange, Point, Surprise, To};
use pdfapp_testkit::RawPdf;
use pdfium_render::prelude::PdfDocument;
use qpdf::QPdf;

use super::way::layers_of;
use crate::content::pieces::Pieces;
use crate::content::tests::{HELVETICA, composite, document, plain};
use crate::content::{self, ContentReader, Letter, PageContent};
use crate::edits::Shared;
use crate::{open, render, save};

/// A letter that PDFium finds: what it is, where it starts, how large and of which color.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    c: char,
    x: f64,
    y: f64,
    size: f64,
    color: Color,
}

fn round(value: f64) -> f64 {
    (value * 20.0).round() / 20.0
}

/// The letters of the first page of a file, without spaces.
fn seen(path: &std::path::Path) -> Vec<Seen> {
    let library = render::library().unwrap();
    let document: PdfDocument = open::pdfium(library, &InputFile::new(path)).unwrap();
    let page = document.pages().get(0).unwrap();
    let text = page.text().unwrap();
    let chars = text.chars();
    let real = chars.iter().filter(|one| !one.is_generated().unwrap());
    let letters = real.map(|one| {
        let (x, y) = one.origin().unwrap();
        let color = one.fill_color().unwrap();
        Seen {
            c: one.unicode_char().unwrap_or('?'),
            x: round(x.value.into()),
            y: round(y.value.into()),
            size: round(one.scaled_font_size().value.into()),
            color: Color(color.red(), color.green(), color.blue()),
        }
    });
    letters.filter(|one| !one.c.is_whitespace()).collect()
}

/// A document before and after some changes, each found by the text of its line.
pub struct Changed {
    before: Vec<Seen>,
    after: Vec<Seen>,
    pub page: PageContent,
}

impl Changed {
    /// What PDFium reads, in the order of the content.
    pub fn text(&self) -> String {
        self.after.iter().map(|one| one.c).collect()
    }

    /// The letters that are as they were.
    fn same(&self) -> String {
        let same = self.after.iter().filter(|one| self.before.contains(one));
        same.map(|one| one.c).collect()
    }

    /// The lines that the engine reads after.
    fn lines(&self) -> Vec<String> {
        self.page
            .lines()
            .into_iter()
            .map(|line| line.text)
            .collect()
    }
}

pub fn try_change(pdf: &[u8], changes: &[(&str, To)]) -> Result<Changed, PdfError> {
    let folder = tempfile::tempdir().unwrap();
    let (first, second) = (folder.path().join("a.pdf"), folder.path().join("b.pdf"));
    std::fs::write(&first, pdf).unwrap();
    let document = QPdf::read_from_memory(pdf).unwrap();
    let content = ContentReader::new(&document).unwrap().page(0).unwrap();
    let pieces = Pieces::of(&content).seen.pieces;
    let find = |text: &str| {
        let mut all = pieces.iter();
        let found = all.find(|piece| piece.line().is_some_and(|line| line.text == text));
        found.unwrap_or_else(|| {
            panic!(
                "no line says {text}: {:?} {:?}",
                pieces
                    .iter()
                    .filter_map(|one| Some(&one.line()?.text))
                    .collect::<Vec<_>>(),
                content.streams[0].bytes.escape_ascii().to_string()
            )
        })
    };
    let changes: Vec<Change> = changes
        .iter()
        .map(|(text, to)| Change::new(find(text), to.clone()))
        .collect();
    let (fonts, files) = (Fonts::new(), BTreeMap::new());
    let mut shared = Shared::new(&document, &fonts, &files);
    super::apply(&mut shared, &changes, &mut |_| {})?;
    shared.finish()?;
    save::save(&document, &second).unwrap();
    pdfapp_testkit::check(&second, None);
    let result = QPdf::read(&second).unwrap();
    Ok(Changed {
        before: seen(&first),
        after: seen(&second),
        page: ContentReader::new(&result).unwrap().page(0).unwrap(),
    })
}

/// Helvetica only, or with other fonts and resources.
pub fn change(content: &str, changes: &[(&str, To)]) -> Changed {
    let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
    try_change(&pdf, changes).unwrap()
}

pub fn retyped(text: &str) -> To {
    To::Line(LineChange {
        text: Some(text.into()),
        ..LineChange::default()
    })
}

pub fn moved(x: f64, y: f64) -> To {
    To::Line(LineChange {
        moved: Point::new(x, y),
        ..LineChange::default()
    })
}

pub fn scaled(scale: f64) -> To {
    To::Line(LineChange {
        scale,
        ..LineChange::default()
    })
}

fn colored(red: u8, green: u8, blue: u8) -> To {
    To::Line(LineChange {
        color: Some(Color(red, green, blue)),
        ..LineChange::default()
    })
}

/// Two lines, the second written in every way that depends on the one before.
const TWO: &str = "BT /F1 10 Tf 14 TL 1 Tc 2 Tw 20 300 Td [(One) -500 (two)] TJ (x) Tj \
                   T* (Next line) Tj (and) ' 3 1 (more) \" 90 Tz (end) Tj ET";

#[test]
fn a_line_that_goes_leaves_the_others_where_they_were() {
    let after = change(TWO, &[("One twox", To::Gone)]);
    assert_eq!(after.text(), "Nextlineandmoreend");
    assert_eq!(after.same(), after.text());
    let after = change(TWO, &[("Next line", To::Gone), ("moreend", To::Gone)]);
    assert_eq!(
        (after.same(), after.text()),
        ("Onetwoxand".into(), "Onetwoxand".into())
    );
}

#[test]
fn a_line_moves_alone() {
    let after = change(
        TWO,
        &[
            ("Next line", moved(30.0, -100.0)),
            ("One twox", moved(-5.5, 7.0)),
        ],
    );
    assert_eq!(after.same(), "andmoreend");
    for (before, now) in after.before.iter().zip(&after.after) {
        assert_eq!(before.c, now.c);
        let by = match before.y {
            300.0 => (-5.5, -7.0),
            286.0 => (30.0, 100.0),
            _ => (0.0, 0.0),
        };
        let place = (round(before.x + by.0), round(before.y + by.1));
        assert_eq!((now.x, now.y, now.size), (place.0, place.1, before.size));
    }
}

#[test]
fn a_line_changes_its_size_from_its_start() {
    for scale in [0.5, 2.0] {
        let after = change(TWO, &[("One twox", scaled(scale))]);
        assert_eq!(
            after.same().replace('O', ""),
            "Nextlineandmoreend".replace('O', "")
        );
        for (before, now) in after.before.iter().zip(&after.after).take(7) {
            let x = round(20.0 + (before.x - 20.0) * scale);
            assert!((now.x - x).abs() < 0.11, "{} {} {x}", now.c, now.x);
            assert_eq!((now.y, now.size), (300.0, 10.0 * scale));
        }
    }
}

#[test]
fn a_color_changes_nothing_else() {
    let content = format!("0 0 1 rg {TWO} BT 20 20 Td (after) Tj ET");
    let after = change(
        &content,
        &[
            ("Next line", colored(9, 200, 30)),
            ("and", colored(7, 7, 7)),
        ],
    );
    for (before, now) in after.before.iter().zip(&after.after) {
        let color = match before.y {
            286.0 => Color(9, 200, 30),
            272.0 => Color(7, 7, 7),
            _ => Color(0, 0, 255),
        };
        assert_eq!(
            *now,
            Seen {
                color,
                ..before.clone()
            }
        );
    }
}

#[test]
fn a_text_is_written_again() {
    let after = change(TWO, &[("Next line", retyped("Next longer line"))]);
    assert_eq!(
        after.lines(),
        ["One twox", "Next longer line", "and", "moreend"]
    );
    assert_eq!(after.same(), "OnetwoxNextlandmoreend");
    // All of it, with a color, larger and elsewhere.
    let all = To::Line(LineChange {
        text: Some("On 3 roads".into()),
        moved: Point::new(100.0, -200.0),
        scale: 1.5,
        color: Some(Color(200, 0, 0)),
    });
    let after = change(TWO, &[("One twox", all)]);
    assert_eq!(after.lines(), ["On 3 roads", "Next line", "and", "moreend"]);
    let new: Vec<&Seen> = after.after.iter().filter(|one| one.y == 500.0).collect();
    assert_eq!(new.len(), 8);
    assert_eq!(
        (new[0].x, new[0].size, new[0].color),
        (120.0, 15.0, Color(200, 0, 0))
    );
    assert!(
        after
            .after
            .iter()
            .filter(|one| one.y < 299.0)
            .all(|one| after.before.contains(one))
    );
}

#[test]
fn a_letter_that_the_font_does_not_have_comes_from_another() {
    let after = change(
        TWO,
        &[("and", retyped("añд")), ("moreend", retyped("mořend"))],
    );
    assert_eq!(after.lines(), ["One twox", "Next line", "añд", "mořend"]);
    let content = document(RawPdf::new(), HELVETICA, "", TWO.as_bytes());
    let refused = try_change(&content, &[("and", retyped("and 漢"))])
        .err()
        .unwrap();
    assert_eq!(refused.code, ErrorCode::MissingCharacters);
    assert_eq!(refused.args[0], "漢");
}

#[test]
fn what_a_mark_says_goes_with_the_letters() {
    let content = "/P <</MCID 0>> BDC /Span <</ActualText (secret) /Lang (en)>> BDC BT /F1 9 Tf \
                   9 9 Td (one) Tj ET EMC /T /M BDC BT 9 50 Td (two) Tj ET EMC EMC \
                   /Span <</ActualText (kept)>> BDC BT 9 90 Td (three) Tj ET EMC";
    let others = "/Properties << /M << /ActualText (hidden) /MCID 3 >> >>";
    let pdf = document(RawPdf::new(), HELVETICA, others, content.as_bytes());
    let after = try_change(&pdf, &[("one", To::Gone), ("two", retyped("too"))]).unwrap();
    let said: Vec<Option<&str>> = after
        .page
        .marks
        .iter()
        .map(|mark| mark.actual_text.as_deref())
        .collect();
    assert_eq!(said, [None, None, None, Some("kept")]);
    let bytes = &after.page.streams[0].bytes;
    let bytes = String::from_utf8_lossy(bytes);
    assert!(
        bytes.contains("/Lang <656E>") && bytes.contains("/MCID 0"),
        "{bytes}"
    );
}

/// The color comes from the page, and is of a kind that has a name there.
#[test]
fn a_form_drawn_twice_changes_once_and_keeps_the_color_from_outside() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 99 99] /Resources << /Font << {HELVETICA} >> >>"),
        b"BT /F1 9 Tf 5 5 Td (form) Tj ( more) Tj ET",
    );
    let others = format!(
        "/XObject << /X {form} 0 R >> /ColorSpace << /S [/Separation /Gold /DeviceRGB << \
         /FunctionType 2 /Domain [0 1] /N 1 /C0 [1 1 1] /C1 [1 0 0] >>] >>"
    );
    let content = b"/S cs 1 scn /X Do 1 0 0 1 0 200 cm /X Do";
    let pdf = document(raw, HELVETICA, &others, content);
    let after = try_change(&pdf, &[("form more", retyped("form or more"))]).unwrap();
    let mut lines = after.lines();
    lines.sort();
    assert_eq!(lines, ["form more", "form or more"]);
    assert!(after.after.iter().all(|one| one.color == Color(255, 0, 0)));
}

#[test]
fn turned_slanted_stretched_and_raised_text_follows_its_line() {
    let content = "q .5 .2 -.2 .5 100 100 cm BT /F1 20 Tf 0 1 -1 .2 50 50 Tm 80 Tz 3 Ts (Turned) Tj \
                   0 Ts /F1 10 Tf (2) Tj ET Q BT /F1 -9 Tf -1 0 0 -1 90 300 Tm (mirror) Tj ET";
    let line = |text: &str, to: To| change(content, &[(text, to)]);
    for (text, count) in [("Turned2", 7), ("mirror", 6)] {
        let after = line(text, moved(12.0, 34.0));
        let moved = after.before.iter().zip(&after.after);
        let moved = moved.filter(|(before, now)| {
            let away = (now.x - before.x - 12.0)
                .abs()
                .max((now.y - before.y + 34.0).abs());
            before.c == now.c && away < 0.11
        });
        assert_eq!(moved.count(), count, "{text}");
        assert_eq!(after.same().len(), 13 - count, "{text}");
        // Twice as large, each letter twice as far from the start.
        let after = line(text, scaled(2.0));
        let of_line = |all: &[Seen]| -> Vec<Seen> {
            let start = if text == "mirror" { 7 } else { 0 };
            all[start..start + count].to_vec()
        };
        let (before, now) = (of_line(&after.before), of_line(&after.after));
        for (a, b) in before.iter().zip(&now) {
            let (dx, dy) = (a.x - before[0].x, a.y - before[0].y);
            let (ex, ey) = (b.x - now[0].x, b.y - now[0].y);
            assert!(
                (ex - 2.0 * dx).abs() < 0.16 && (ey - 2.0 * dy).abs() < 0.16,
                "{a:?} {b:?}"
            );
        }
    }
}

#[test]
fn vertical_text_moves_and_goes_back() {
    let mut raw = RawPdf::new();
    let two = "1 begincodespacerange <0000> <ffff> endcodespacerange \
               1 beginbfrange <0001> <0009> <0041> endbfrange";
    let fonts = composite(&mut raw, "/Identity-V", "", two);
    let content = b"BT /F2 10 Tf 50 500 Td <0001> Tj <00020003> Tj <0004> Tj 100 0 Td <0005> Tj ET";
    let pdf = document(raw, &fonts, "", content);
    let after = try_change(&pdf, &[("ABCD", moved(30.0, 40.0))]).unwrap();
    let places: Vec<(f64, f64)> = after
        .page
        .letters
        .iter()
        .map(|one| (round(one.start.x), round(one.start.y)))
        .collect();
    let expected = [
        (80.0, 460.0),
        (80.0, 450.0),
        (80.0, 440.0),
        (80.0, 430.0),
        (150.0, 500.0),
    ];
    assert_eq!(places, expected);
}

/// PDFium leaves one of the two out: this is what the engine reads.
#[test]
fn a_shadow_goes_with_its_line_and_keeps_its_color() {
    let content = "BT /F1 20 Tf .8 g 21.5 98 Td (shadow) Tj 0 g -1.5 2 Td (shadow) Tj ET";
    let read = |to: To| -> Vec<(f64, f64, Option<content::Color>)> {
        let page = change(content, &[("shadow", to)]).page;
        let letters = page.letters.iter().step_by(6);
        let look = |one| (one, page.show(one).state.fill.color);
        letters
            .map(look)
            .map(|(one, color)| (round(one.start.x), round(one.start.y), color))
            .collect()
    };
    let (light, black) = (
        Some(content::Color::Gray(0.8)),
        Some(content::Color::Gray(0.0)),
    );
    let red = Some(content::Color::Rgb([1.0, 0.0, 0.0]));
    assert_eq!(
        read(colored(255, 0, 0)),
        [(21.5, 98.0, light), (20.0, 100.0, red)]
    );
    assert_eq!(
        read(moved(10.0, 10.0)),
        [(31.5, 88.0, light), (30.0, 90.0, black)]
    );
    assert_eq!(read(To::Gone), []);
}

/// Written a word at a time, the last where nobody sees it.
#[test]
fn what_a_crop_hides_goes_with_the_line() {
    let content = "q 72 500 30 20 re W n BT /F1 12 Tf 72 510 Td (A secret) Tj ( text) Tj ET Q \
                   BT /F1 9 Tf 9 9 Td (last) Tj ET";
    assert_eq!(change(content, &[("A sec", To::Gone)]).text(), "last");
    let after = change(content, &[("A sec", retyped("A b"))]);
    assert_eq!(after.text(), "Ablast");
    // It goes along, still hidden.
    let after = change(content, &[("A sec", moved(0.0, 3.0))]);
    assert_eq!(
        (after.text(), after.same()),
        ("Asecrettextlast".into(), "last".into())
    );
    // Where nothing would hide it, it is not shown.
    let after = change(content, &[("A sec", moved(100.0, 100.0))]);
    assert_eq!(after.text(), "lastAsec");
}

/// Each paragraph in a box of its own, as LibreOffice writes them, and a form as large as its text.
#[test]
fn a_line_that_a_crop_would_cut_is_drawn_whole_over_the_rest() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 40 12] /Matrix [2 0 0 2 0 0] /Resources << /Font << \
             /F9 << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >>",
        b"BT /F9 9 Tf 80 Tz 2 2 Td (form) Tj ET",
    );
    let others = format!("/XObject << /X {form} 0 R >>");
    let content = b"0 .5 0 rg q 10 295 60 14 re W n BT /F1 10 Tf 1 Tc 12 300 Td (Words) Tj ET Q \
                    q 1 0 0 1 100 100 cm /X Do Q 1 0 0 rg BT /F1 10 Tf 9 9 Td (last) Tj ET";
    let pdf = document(raw, HELVETICA, &others, content);
    // Inside its box it stays in its place in the content.
    let after = try_change(&pdf, &[("Words", moved(5.0, 0.0))]).unwrap();
    assert_eq!(after.text(), "Wordsformlast");
    let far = LineChange {
        text: Some("Words, ř".into()),
        moved: Point::new(100.0, 50.0),
        scale: 2.0,
        color: None,
    };
    let to_blue = To::Line(LineChange {
        moved: Point::new(0.0, -30.0),
        color: Some(Color(0, 0, 255)),
        ..LineChange::default()
    });
    let after = try_change(&pdf, &[("Words", To::Line(far)), ("form", to_blue)]).unwrap();
    assert_eq!(
        (after.text(), after.same()),
        ("lastWords,řform".into(), "last".into())
    );
    let find = |c: char| after.after.iter().find(|one| one.c == c).unwrap();
    let words = find('W');
    assert_eq!((words.x, words.y, words.size), (112.0, 250.0, 20.0));
    assert_eq!(words.color, Color(0, 128, 0));
    let form = find('f');
    assert_eq!((form.x, form.y, form.size), (104.0, 134.0, 18.0));
    assert_eq!(form.color, Color(0, 0, 255));
    // As far from each other as they were.
    let (before, now) = (&after.before[5..9], &after.after[11..15]);
    for (a, b) in before.iter().zip(now) {
        assert!(
            (a.x - before[0].x - b.x + now[0].x).abs() < 0.11,
            "{a:?} {b:?}"
        );
    }
    // What mixes with the page under it stays where it is.
    let others = "/ExtGState << /M << /BM /Multiply >> >>";
    let content = b"/M gs q 10 295 60 14 re W n BT /F1 10 Tf 12 300 Td (Words) Tj ET Q \
                    BT /F1 9 Tf (last) Tj ET";
    let pdf = document(RawPdf::new(), HELVETICA, others, content);
    let after = try_change(&pdf, &[("Words", moved(100.0, 0.0))]).unwrap();
    assert_eq!(after.text(), "Wordslast");
}

/// Each paragraph on a ground of its own, painted before it and after the one above.
#[test]
fn a_line_that_a_later_shape_would_hide_is_drawn_over_the_rest() {
    let content = "1 g 10 295 200 14 re f 0 g BT /F1 10 Tf 12 300 Td (First) Tj ET \
                   1 g 10 281 200 14 re f 0 g BT /F1 10 Tf 12 286 Td (Second) Tj ET";
    let text = |line: &str, to: To| change(content, &[(line, to)]).text();
    assert_eq!(text("First", moved(3.0, 14.0)), "SecondFirst");
    // Away from it, and on what is painted before, it stays in its place.
    assert_eq!(text("First", moved(3.0, 60.0)), "FirstSecond");
    assert_eq!(text("Second", moved(3.0, -14.0)), "FirstSecond");
    // What only makes a shade hides nothing.
    let others = "/ExtGState << /A << /ca .5 >> >>";
    let content = b"BT /F1 10 Tf 12 300 Td (First) Tj ET /A gs 10 281 200 14 re f";
    let pdf = document(RawPdf::new(), HELVETICA, others, content);
    let after = try_change(&pdf, &[("First", moved(3.0, 14.0))]).unwrap();
    let bytes = String::from_utf8_lossy(&after.page.streams[0].bytes);
    assert!(bytes.rfind("TJ") < bytes.find("/A gs"), "{bytes}");
}

/// Over the rest of the page it has the opacity that it had, for its inside and for its edge. When what
/// it looks like depends on what is around it, it stays where it is.
#[test]
fn a_line_drawn_over_the_rest_looks_as_before_or_stays() {
    let others = "/ExtGState << /Pale << /ca .5 /CA .5 >> /Two << /ca .5 /CA .25 >> \
                  /Mix << /BM /Multiply >> /Mask << /SMask << /S /Alpha >> >> >>";
    let is_lifted = |look: &str, mode: u8| {
        let content = format!(
            "q /{look} gs BT {mode} Tr /F1 10 Tf 12 300 Td (First) Tj ET Q 1 g 10 281 200 14 re f"
        );
        let pdf = document(RawPdf::new(), HELVETICA, others, content.as_bytes());
        let document = QPdf::read_from_memory(&pdf).unwrap();
        let page = ContentReader::new(&document).unwrap().page(0).unwrap();
        let foreseen = {
            let pieces = Pieces::of(&page).seen.pieces;
            let change = Change::new(&pieces[0], moved(3.0, 14.0));
            super::foresee(&document, 0, &[change]).unwrap()
        };
        let after = try_change(&pdf, &[("First", moved(3.0, 14.0))])
            .unwrap()
            .page;
        let state = |page: &PageContent| {
            let state = &page.shows.last().unwrap().state;
            let fill = state.fills().then_some(state.fill_alpha);
            let stroke = state.strokes().then_some(state.stroke_alpha);
            (fill, stroke, state.is_blended, state.is_masked)
        };
        assert_eq!(state(&after), state(&page), "{look} {mode}");
        let is_lifted = after.fills[0].over == 0;
        let what = if is_lifted {
            Surprise::OnTop
        } else {
            Surprise::Cut
        };
        assert_eq!(foreseen[0].what, what, "{look} {mode}");
        is_lifted
    };
    assert!(is_lifted("Pale", 0) && is_lifted("Pale", 2));
    assert!(is_lifted("Two", 0) && is_lifted("Two", 1));
    assert!(!is_lifted("Two", 2));
    assert!(!is_lifted("Mix", 0) && !is_lifted("Mask", 0));
}

#[test]
fn what_will_not_come_out_as_expected_is_foreseen() {
    let mut raw = RawPdf::new();
    raw.add("null");
    let image = raw.add_stream(
        "/Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray",
        b"x",
    );
    let others = format!(
        "/XObject << /I {image} 0 R >> /ExtGState << /A << /ca .5 >> /B << /BM /Multiply >> >>"
    );
    let content = b"BT /F1 10 Tf 12 300 Td (First) Tj 0 -12 Td (Second) Tj ET \
                    q 10 195 60 14 re W n BT /F1 10 Tf 12 200 Td (Boxed) Tj ET Q \
                    q 30 0 0 30 200 100 cm /I Do Q BT /F1 9 Tf 202 104 Td (On it) Tj ET /A gs BT /F1 10 Tf 12 90 Td (Pale) Tj ET \
                    /B gs q 10 45 60 14 re W n BT /F1 10 Tf 12 50 Td (Mixed) Tj ET Q";
    let pdf = document(raw, HELVETICA, &others, content);
    let pdf = QPdf::read_from_memory(pdf).unwrap();
    let page = ContentReader::new(&pdf).unwrap().page(0).unwrap();
    let pieces = Pieces::of(&page).seen.pieces;
    let surprises = |text: &str, to: To| -> Vec<Surprise> {
        let mut lines = pieces.iter();
        let is_it = |one: &&pdfapp_page::Piece| one.line().is_some_and(|line| line.text == text);
        let piece = lines.find(is_it).unwrap();
        let warnings = super::foresee(&pdf, 0, &[Change::new(piece, to)]).unwrap();
        assert!(warnings.iter().all(|one| one.piece == piece.id));
        warnings.into_iter().map(|one| one.what).collect()
    };
    let red = || colored(255, 0, 0);
    // Lines one under the other do not touch, though their boxes do.
    for to in [
        To::Gone,
        red(),
        moved(40.0, 0.0),
        scaled(0.8),
        retyped("First of all"),
    ] {
        assert_eq!(surprises("First", to), []);
    }
    assert_eq!(
        surprises("First", moved(0.0, 7.0)),
        [Surprise::OverNeighbor]
    );
    assert_eq!(surprises("First", scaled(4.0)), [Surprise::OverNeighbor]);
    assert_eq!(
        surprises("First", moved(195.0, 180.0)),
        [Surprise::OverNeighbor, Surprise::OnTop]
    );
    assert_eq!(surprises("First", moved(-15.0, 0.0)), [Surprise::OffPage]);
    let long = "First ".repeat(20);
    assert_eq!(
        surprises("First", retyped(long.trim())),
        [Surprise::OffPage]
    );
    assert_eq!(surprises("Boxed", moved(5.0, 0.0)), []);
    // What it was on already is nothing to tell.
    assert_eq!(surprises("On it", moved(2.0, -3.0)), []);
    assert_eq!(surprises("Boxed", moved(200.0, -200.0)), [Surprise::OnTop]);
    assert_eq!(surprises("Pale", red()), [Surprise::OtherColor]);
    assert_eq!(surprises("Pale", moved(5.0, 0.0)), []);
    // It would look another way over the rest: it stays, and is cut.
    assert_eq!(surprises("Mixed", moved(200.0, 0.0)), [Surprise::Cut]);
}

/// A line written in one of many ways, some of which leave a state for the next one.
fn some_line(random: &mut impl FnMut(u32) -> u32, number: u32, y: u32) -> String {
    let x = 40 + random(60);
    let mut state = String::new();
    for (operator, values) in [
        ("Tc", ["0", "1", "-.2"]),
        ("Tw", ["0", "1", "-.5"]),
        ("Tz", ["100", "80", "120"]),
        ("TL", ["12", "0", "-7"]),
    ] {
        if random(3) == 0 {
            state += &format!("{} {operator} ", values[random(3) as usize]);
        }
    }
    let color = ["0 g", "1 0 0 rg", "0 0 1 rg"][random(3) as usize];
    let show = match random(5) {
        0 => format!("(Line {number}) Tj ( with) Tj ( words) Tj"),
        1 => format!("[(Li) 30 (ne {number}) -40 ( with w) 20 (ords)] TJ"),
        2 => format!("0 0 Td 0 TL (Line {number}) ' ( with words) Tj 0 -9 Td"),
        3 => format!("(Line {number} ) Tj [(with) -200] TJ (words) Tj"),
        _ => format!("0 TL 1 0 (Line {number} with words) \""),
    };
    match random(4) {
        0 => format!("q {color} 1 0 0 1 {x} {y} cm BT {state} /F1 9 Tf {show} ET Q\n"),
        1 => format!("{color} BT {state} /F1 4.5 Tf 2 0 0 2 {x} {y} Tm {show} ET\n"),
        2 => format!(
            "BT {color} /F1 9 Tf {state} {x} {} Td 0 -100 TD {show} ET\n",
            y + 100
        ),
        _ => format!("{color} BT {state} /F1 9 Tf {x} {y} Td {show} T* ET\n"),
    }
}

#[test]
fn many_changes_on_many_pages_do_what_they_say_and_nothing_else() {
    let mut last = 1_u32;
    let mut random = move |below: u32| {
        last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (last >> 8) % below
    };
    for page in 0..60 {
        let count = 3 + random(5);
        let places = (0..count).map(|number| (number, 60 + 45 * number));
        let content: String = places
            .map(|(number, y)| some_line(&mut random, number, y))
            .collect();
        let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
        let lines = Pieces::of(&{
            let document = QPdf::read_from_memory(&pdf).unwrap();
            ContentReader::new(&document).unwrap().page(0).unwrap()
        });
        let texts: Vec<String> = lines
            .seen
            .pieces
            .iter()
            .map(|one| one.line().unwrap().text.clone())
            .collect();
        assert_eq!(texts.len(), count as usize, "{texts:?}\n{content}");
        let mut changes: Vec<(&str, To)> = Vec::new();
        for text in &texts {
            let to = match random(4) {
                0 => continue,
                1 => To::Gone,
                _ => {
                    let by = |random: &mut dyn FnMut(u32) -> u32| f64::from(random(17)) - 8.0;
                    let has = [
                        random(2) == 0,
                        random(2) == 0,
                        random(2) == 0,
                        random(3) == 0,
                    ];
                    To::Line(LineChange {
                        moved: if has[0] {
                            Point::new(by(&mut random), by(&mut random))
                        } else {
                            Point::default()
                        },
                        scale: if has[1] {
                            0.8 + f64::from(random(5)) / 10.0
                        } else {
                            1.0
                        },
                        color: has[2].then_some(Color(10, 200, 30)),
                        text: has[3].then(|| text.rsplit_once('w').unwrap().0.trim_end().into()),
                    })
                }
            };
            changes.push((text, to));
        }
        let changed = change(&content, &changes);
        let mut expected = Vec::new();
        for (number, text) in (0..count).zip(&texts) {
            let y = f64::from(60 + 45 * number);
            let of_line = |one: &&Seen| (one.y - y).abs() < 1.0;
            let letters: Vec<&Seen> = changed.before.iter().filter(of_line).collect();
            let start = letters[0];
            let to = changes
                .iter()
                .find(|(line, _)| line == text)
                .map(|(_, to)| to);
            let change = match to {
                None => LineChange::default(),
                Some(To::Line(change)) => change.clone(),
                Some(_) => continue,
            };
            let kept = change.text.as_ref().unwrap_or(text).replace(' ', "").len();
            expected.extend(letters[..kept].iter().map(|one| Seen {
                c: one.c,
                x: start.x + change.moved.x + (one.x - start.x) * change.scale,
                y: one.y - change.moved.y,
                size: one.size * change.scale,
                color: change.color.unwrap_or(one.color),
            }));
        }
        assert_eq!(
            changed.after.len(),
            expected.len(),
            "{page} {changes:?}\n{content}"
        );
        for one in &expected {
            let is_it = |now: &&Seen| {
                let far = [now.x - one.x, now.y - one.y, now.size - one.size];
                now.c == one.c && now.color == one.color && far.iter().all(|by| by.abs() < 0.12)
            };
            let found = changed.after.iter().find(is_it);
            assert!(found.is_some(), "{page} {one:?} {changes:?}\n{content}");
        }
    }
}

/// What is copied and searched is in the order of the content.
#[test]
fn a_corrected_text_is_read_in_its_order() {
    let reads = |content: &str, line: &str, text: &str| {
        let after = change(content, &[(line, retyped(text))]);
        assert_eq!(after.text(), text.replace(' ', ""), "{content}");
        let own = after
            .page
            .letters
            .iter()
            .map(|one| one.characters.as_deref());
        let own: String = own.map(Option::unwrap_or_default).collect();
        assert_eq!(own.replace(' ', ""), text.replace(' ', ""), "{content}");
    };
    // A digit as wide as the one before it.
    reads("BT /F1 12 Tf 50 200 Td (250.00) Tj ET", "250.00", "258.00");
    // In one operator: some readers put a space, or another line, between two.
    let after = change(
        "BT /F1 12 Tf 50 200 Td (250.00) Tj ET",
        &[("250.00", retyped("258.00"))],
    );
    let page = after.page;
    assert_eq!(
        (page.shows.len(), page.letters(&page.shows[0]).len()),
        (1, 6)
    );
    reads(
        "BT /F1 12 Tf 50 200 Td (2) Tj (50.) Tj (00) Tj ET",
        "250.00",
        "158.07",
    );
    reads(
        "BT /F1 12 Tf 50 200 Td (one more test) Tj ET",
        "one more test",
        "eno more test",
    );
    // A word like the first, after another size, and before what is there already.
    let mixed = "BT /F1 12 Tf 50 200 Td (one ) Tj /F1 1 Tf 14 0 0 14 74 200 Tm (more ) Tj /F1 12 Tf 1 0 0 1 110 200 Tm \
                 (test) Tj ET";
    reads(mixed, "one more test", "one more old test");
    reads(mixed, "one more test", "one or more test");
    reads(mixed, "one more test", "ones mere tests");
    reads(mixed, "one more test", "test more one");
    // With another line in the same operator.
    let contents = "BT /F1 12 Tf 50 200 Td [(1) -900 (Foo) -20000 (2)] TJ 0 -20 Td (Next) Tj ET";
    let order = |text: &str| {
        let after = change(contents, &[("1 Foo", retyped(text))]);
        assert_eq!(after.lines(), [text, "2", "Next"]);
        after.text()
    };
    assert_eq!(
        (order("1 oof"), order("3 Bar"), order("1 Foo Foo")),
        (
            "1oof2Next".into(),
            "3Bar2Next".into(),
            "1FooFoo2Next".into()
        )
    );
    let after = change(contents, &[("1 Foo", moved(3.0, -9.0))]);
    assert_eq!(
        (after.text(), after.same()),
        ("1Foo2Next".into(), "2Next".into())
    );
    let after = change(
        contents,
        &[("2", retyped("37")), ("1 Foo", retyped("4 Fuu"))],
    );
    assert_eq!(after.text(), "4Fuu37Next");
    // Written from the end.
    let turned = "BT /F1 12 Tf 86 200 Td (words) Tj 1 0 0 rg -36 0 Td (Some) Tj ET";
    reads(turned, "Some words", "Some new words");
}

/// The looks of a word that is written by the operator of another one, and of all that comes after.
#[test]
fn a_letter_in_its_order_keeps_its_looks() {
    let content = "BT /F1 12 Tf 2 Tc 1 0 0 rg 80 200 Td (words) Tj 0 0 1 rg 90 Tz 0 Tc /F1 10 Tf 1 Ts -30 0 Td \
                   (Some) Tj 0 Ts 0 -40 Td (Next) Tj ( one) Tj ET";
    let after = change(content, &[("Some words", retyped("Some old words"))]);
    assert_eq!(after.text(), "SomeoldwordsNextone");
    let is_after = |one: &&Seen| one.y < 170.0;
    let next: Vec<&Seen> = after.before.iter().filter(is_after).collect();
    assert!(next.iter().all(|one| after.after.contains(one)));
    for word in ["Some", "words"] {
        for c in word.chars() {
            let looks = |all: &[Seen]| {
                let one = all.iter().find(|one| one.c == c && one.y > 190.0).unwrap();
                (one.y, one.size, one.color)
            };
            assert_eq!(looks(&after.before), looks(&after.after), "{c}");
        }
    }
}

/// `sc` has only numbers: what they mean was said before.
#[test]
fn the_lines_after_a_new_color_keep_theirs() {
    for content in [
        "0.5 sc BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
        "0 g 0.5 scn BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
        "0 0 0 1 k 0 1 0 0 sc BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
        "1 0 0 rg 0 .5 0 sc BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
        "BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj .5 sc (Gamma) Tj ET",
        "/DeviceCMYK cs 0 1 0 0 sc BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
        "1 Tr 1 0 0 RG 0 .5 0 SC BT /F1 20 Tf 50 200 Td (Alpha) Tj 0 -40 Td (Beta) Tj ET",
    ] {
        let after = change(content, &[("Alpha", colored(0, 0, 255))]);
        assert!(after.same().contains("Beta"), "{content}: {}", after.same());
        let paints = after.page.shows.iter().map(|show| show.paint().color);
        let paints: Vec<_> = paints.collect();
        let before = plain(content)
            .shows
            .iter()
            .map(|show| show.paint().color)
            .nth(1);
        assert_eq!(paints[1], before.unwrap(), "{content}");
    }
    let green = plain("1 0 0 rg 0 .5 0 sc BT /F1 9 Tf (a) Tj ET").shows[0]
        .paint()
        .color;
    assert_eq!(green, Some(crate::content::Color::Rgb([0.0, 0.5, 0.0])));
}

/// Down after going right, and right after going down.
#[test]
fn what_follows_a_vertical_text_stays_where_it_was() {
    let content = "BT /F1 12 Tf 90 Tz 50 200 Td (abc) Tj /F2 12 Tf <000100020003> Tj /F1 12 Tf (after) Tj \
                   0 -90 Td (last) Tj ET";
    let mut raw = RawPdf::new();
    let two = "1 begincodespacerange <0000> <ffff> endcodespacerange \
               1 beginbfrange <0001> <0009> <0041> endbfrange";
    let fonts = format!(
        "{HELVETICA} {}",
        composite(&mut raw, "/Identity-V", "", two)
    );
    let pdf = document(raw, &fonts, "", content.as_bytes());
    let page = ContentReader::new(&QPdf::read_from_memory(&pdf).unwrap())
        .unwrap()
        .page(0)
        .unwrap();
    let after = try_change(&pdf, &[("ABC", moved(40.0, 10.0))]).unwrap();
    let start = |page: &PageContent, text: &str| {
        let line = page
            .lines()
            .into_iter()
            .find(|line| line.text == text)
            .unwrap();
        line.start
    };
    for text in ["abc", "after", "last"] {
        let far = (start(&page, text) - start(&after.page, text)).length();
        assert!(far < 0.01, "{text} is {far} away");
    }
    // PDFium draws our pages, and reads some operators in its own way.
    for one in after.before.iter().filter(|one| !"ABC".contains(one.c)) {
        assert!(after.after.contains(one), "{one:?} {:?}", after.after);
    }
    let gone = try_change(&pdf, &[("ABC", To::Gone)]).unwrap();
    for one in gone.before.iter().filter(|one| !"ABC".contains(one.c)) {
        assert!(gone.after.contains(one), "{one:?} {:?}", gone.after);
    }
    let far = (start(&page, "ABC") - start(&after.page, "ABC")).length();
    assert!((far - 40.0_f64.hypot(10.0)).abs() < 0.01);
}

/// A line in words that have each looks of its own, written in any order.
fn mixed_line(random: &mut impl FnMut(u32) -> u32, y: u32) -> String {
    // Of Helvetica at ten points, with a space after each.
    let mut words = vec![
        ("One", 40.0),
        ("word 25", 62.0),
        ("and", 101.5),
        ("more", 121.5),
    ];
    let mut content = String::from("100 Tz 0 Tw ");
    let is_one = random(2) == 0;
    if is_one {
        content += "BT ";
    }
    while !words.is_empty() {
        let next = if random(3) == 0 {
            random(words.len() as u32)
        } else {
            0
        };
        let (word, x) = words.remove(next as usize);
        let size = ["10", "9.5", "10"][random(3) as usize];
        let color = ["0 g", "1 0 0 rg", "0 .5 0 sc"][random(3) as usize];
        let state = ["0 Tc 0 Ts", ".2 Tc 0 Ts", "0 Tc .5 Ts"][random(3) as usize];
        // Sometimes the operator goes on with another line, far away.
        let far = if random(3) == 0 { "-22000 (Z)" } else { "0" };
        let show = format!("{color} {state} /F1 {size} Tf 1 0 0 1 {x} {y} Tm [({word}) {far}] TJ");
        content += &if is_one {
            format!("{show} ")
        } else if random(2) == 0 {
            format!("BT {show} ET ")
        } else {
            // In units of its own.
            let (x, y) = (x / 2.0 - 10.0, f64::from(y) / 2.0);
            let size = size.parse::<f64>().unwrap() / 2.0;
            let state = state.replace(".2", ".1").replace(".5", ".25");
            format!(
                "q 2 0 0 2 20 0 cm BT {color} {state} /F1 {size} Tf 1 0 0 1 {x} {y} Tm \
                 [({word}) {far}] TJ ET Q "
            )
        };
    }
    content + if is_one { "ET\n" } else { "\n" }
}

#[test]
fn a_new_text_is_read_in_its_order_on_many_pages() {
    let mut last = 7_u32;
    let mut random = move |below: u32| {
        last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (last >> 8) % below
    };
    for page in 0..150 {
        let content = format!(
            "{}{}{}",
            some_line(&mut random, 0, 100),
            mixed_line(&mut random, 200),
            some_line(&mut random, 1, 300)
        );
        let mut letters: Vec<char> = "One word 25 and more".chars().collect();
        for _ in 0..1 + random(3) {
            let at = random(letters.len() as u32) as usize;
            let new = ['e', '8', 'W', 'n', 'm'][random(5) as usize];
            match random(3) {
                0 if letters[at] != ' ' => letters[at] = new,
                1 => letters.insert(at, new),
                _ if letters[at] != ' ' => drop(letters.remove(at)),
                _ => {}
            }
        }
        let text: String = letters.into_iter().collect();
        if text == "One word 25 and more" {
            continue;
        }
        let after = change(&content, &[("One word 25 and more", retyped(&text))]);
        // By their places, whatever the order.
        assert!(
            after.lines().contains(&text),
            "{page}: {:?} {content}",
            after.lines()
        );
        let is_near = |x: f64, y: f64| (y - 200.0).abs() < 2.0 && x < 230.0;
        let seen = after.after.iter().filter(|one| is_near(one.x, one.y));
        let seen: String = seen.map(|one| one.c).collect();
        assert_eq!(seen, text.replace(' ', ""), "{page}: {text}\n{content}");
        let own = after
            .page
            .letters
            .iter()
            .filter(|one| is_near(one.start.x, one.start.y));
        let own: String = own.filter_map(|one| one.characters.as_deref()).collect();
        assert_eq!(
            own.replace(' ', ""),
            text.replace(' ', ""),
            "{page}\n{content}"
        );
        for one in after.before.iter().filter(|one| !is_near(one.x, one.y)) {
            assert!(after.after.contains(one), "{page}: {one:?}\n{content}");
        }
    }
}

#[test]
fn a_text_that_would_come_out_wrong_is_refused() {
    let code = |fonts: &str, content: &str, text: &str| {
        let pdf = document(RawPdf::new(), fonts, "", content.as_bytes());
        try_change(&pdf, &[("One", retyped(text))])
            .err()
            .map(|error| error.code)
    };
    let content = "BT /F1 9 Tf 50 200 Td (One) Tj ET";
    assert_eq!(
        code(HELVETICA, content, "One\ttab"),
        Some(ErrorCode::InvalidOption)
    );
    assert_eq!(
        code(HELVETICA, content, "One\nmore"),
        Some(ErrorCode::InvalidOption)
    );
    // From left to right it would be the wrong way, though its font has the letters.
    let hebrew = "/F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences \
                  [97 /afii57664 /afii57665 /afii57666] >> >>";
    let content = "BT /F1 9 Tf 50 200 Td (One) Tj 0 -40 Td (abc) Tj ET";
    assert_eq!(
        code(hebrew, content, "One \u{5d0}\u{5d1}"),
        Some(ErrorCode::CannotWriteInLine)
    );
    assert_eq!(code(hebrew, content, "One more"), None);
}

/// A shade fills its crop, or all the page.
#[test]
fn a_line_moved_under_a_shade_is_drawn_over_it() {
    let others = "/Shading << /S << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 9 9] /Function \
                  << /FunctionType 2 /Domain [0 1] /N 1 >> >> >>";
    let content = b"BT /F1 9 Tf 50 200 Td (First) Tj ET q 40 90 200 30 re W n /S sh Q \
                    BT /F1 9 Tf 300 200 Td (Last) Tj ET";
    let pdf = document(RawPdf::new(), HELVETICA, others, content);
    let text = |by: f64| {
        let to = moved(10.0, by);
        try_change(&pdf, &[("First", to)]).unwrap().text()
    };
    assert_eq!(
        (text(100.0), text(50.0)),
        ("LastFirst".into(), "FirstLast".into())
    );
}

#[test]
fn the_changes_of_a_page_are_foreseen_together() {
    let content = "BT /F1 10 Tf 50 300 Td (First) Tj 0 -40 Td (Second) Tj 0 -40 Td (Third) Tj ET";
    let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
    let pdf = QPdf::read_from_memory(&pdf).unwrap();
    let page = ContentReader::new(&pdf).unwrap().page(0).unwrap();
    let pieces = Pieces::of(&page).seen.pieces;
    let told = |changes: [(usize, To); 2]| -> Vec<u32> {
        let changes = changes.map(|(piece, to)| Change::new(&pieces[piece], to));
        let all = super::foresee(&pdf, 0, &changes).unwrap();
        assert!(all.iter().all(|one| one.what == Surprise::OverNeighbor));
        all.into_iter().map(|one| one.piece.index).collect()
    };
    // Both to the same place, where nothing was.
    assert_eq!(
        told([(0, moved(100.0, 40.0)), (1, moved(100.0, 0.0))]),
        [0, 1]
    );
    // To where another one was, which goes away, or is deleted.
    assert_eq!(told([(0, moved(0.0, 40.0)), (1, moved(0.0, 40.0))]), [1]);
    assert!(told([(0, moved(0.0, 40.0)), (1, To::Gone)]).is_empty());
    assert_eq!(told([(0, moved(0.0, 40.0)), (2, To::Gone)]), [0]);
}

/// Some programs write a tab as a letter, and fonts say so.
#[test]
fn a_line_with_a_tab_can_be_written_again() {
    let mut raw = RawPdf::new();
    let map = "4 beginbfchar <20> <0020> <61> <0041> <62> <0009> <63> <0043> endbfchar";
    let map = raw.add_stream("", map.as_bytes());
    let fonts =
        format!("/F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode {map} 0 R >>");
    let content = b"BT /F1 12 Tf 50 200 Td (abc) Tj ET \
                    /P << /ActualText (Two\\nlines) >> BDC BT /F1 12 Tf 50 100 Td (c) Tj ET EMC";
    let pdf = document(raw, &fonts, "", content);
    let after = try_change(&pdf, &[("A C", retyped("C A C"))]).unwrap();
    assert_eq!(after.lines()[0], "C A C");
    assert_eq!(
        after.page.marks[0].actual_text.as_deref(),
        Some("Two lines")
    );
    // The new space is the usual one, and the tab is still the tab.
    let codes = after
        .page
        .letters
        .iter()
        .take(5)
        .map(|one| one.code.value as u8);
    assert_eq!(codes.collect::<Vec<u8>>(), b"c abc");
}

/// What multiplies what is under it does it only in its own operator.
#[test]
fn a_part_that_is_blended_is_not_written_by_the_others() {
    let others = "/ExtGState << /M << /BM /Multiply >> >>";
    let content =
        b"q /M gs BT /F1 12 Tf 90 200 Td (1234) Tj ET Q BT /F1 12 Tf 50 200 Td (Total) Tj ET";
    let pdf = document(RawPdf::new(), HELVETICA, others, content);
    let after = try_change(&pdf, &[("Total 1234", retyped("Fotal 1294"))]).unwrap();
    assert_eq!(after.lines(), ["Fotal 1294"]);
    let blended = after.page.letters.iter().map(|one| {
        let is_digit = one
            .characters
            .as_deref()
            .unwrap()
            .contains(|c: char| c.is_ascii_digit());
        (is_digit, after.page.show(one).state.is_blended)
    });
    assert!(
        blended
            .into_iter()
            .all(|(is_digit, is_blended)| is_digit == is_blended)
    );
}

/// A content can have units so small that their matrix needs many decimals. With still smaller ones what is
/// written is not where it must be: only the last look at the page knows it.
#[test]
fn a_line_in_very_small_units_is_changed_or_refused() {
    let moved = |scale: &str| {
        let one = 1.0 / scale.parse::<f64>().unwrap();
        let content = format!(
            "q {scale} 0 0 {scale} 0 0 cm {} {} {} {} re W n BT /F1 {} Tf {} {} Td (First) Tj ET Q",
            40.0 * one,
            190.0 * one,
            60.0 * one,
            30.0 * one,
            12.0 * one,
            50.0 * one,
            200.0 * one
        );
        let pdf = document(RawPdf::new(), HELVETICA, "", content.as_bytes());
        try_change(&pdf, &[("First", moved(0.0, 60.0))])
    };
    for scale in ["0.00123456", "0.0000437"] {
        let after = moved(scale).unwrap();
        assert_eq!(after.page.shows.last().unwrap().at.run, 0);
        let start = after.page.letters[0].start;
        assert!(
            (start - Point::new(50.0, 140.0)).length() < 0.02,
            "{scale}: {start:?}"
        );
    }
    let error = moved("0.0000000000437").err().unwrap();
    assert_eq!(error.code, ErrorCode::ChangeNotPossible);
}

#[test]
fn a_ligature_can_be_written_and_is_read_as_letters() {
    let content = "BT /F1 12 Tf 50 200 Td (One) Tj ET";
    let after = change(content, &[("One", retyped("One \u{fb01}ne"))]);
    let text: String = after.lines().concat();
    assert!(text == "One fine" || text == "One \u{fb01}ne", "{text}");
}

/// A layer can be that of the form around the letters, and not of the letters.
#[test]
fn a_line_drawn_over_the_rest_keeps_the_layer_of_its_form() {
    let mut raw = RawPdf::new();
    // The first object is a layer that is not shown.
    raw.add("<< /Type /OCG /Name (Hidden) >>");
    let layer = raw.add("<< /Type /OCG /Name (Shown) >>");
    let form = raw.add_stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [40 190 100 220] /OC {layer} 0 R /Resources << /Font << {HELVETICA} >> >>"
        ),
        b"BT /F1 12 Tf 50 200 Td (First) Tj ET",
    );
    let others = format!("/XObject << /X {form} 0 R >>");
    let pdf = document(
        raw,
        HELVETICA,
        &others,
        b"/X Do BT /F1 12 Tf 50 60 Td (Next) Tj ET",
    );
    let page = try_change(&pdf, &[("First", moved(0.0, 60.0))])
        .unwrap()
        .page;
    let last = page.shows.len() as u32 - 1;
    assert_eq!(
        page.letters(&page.shows[last as usize])[0]
            .characters
            .as_deref(),
        Some("F")
    );
    assert_eq!(layers_of(&page, last).unwrap().len(), 1);
}

/// Wherever the letters are written, each shadow is painted before its letter, and nothing is over them.
#[test]
fn a_line_with_a_shadow_keeps_it_under_its_letters() {
    let content = "BT /F1 12 Tf .6 g 51 199 Td (One) Tj 0 g -1 1 Td (One ) Tj ET 1 g 40 130 60 30 re f \
                   BT /F1 12 Tf .6 g 77 199 Td (two) Tj 0 g -1 1 Td (two) Tj ET";
    let after = change(content, &[("One two", moved(0.0, 60.0))]);
    let panel = after.page.fills[0].over;
    assert!(after.page.shows.iter().all(|show| show.painted >= panel));
    let page = &after.page;
    let is_gray = |one: &Letter| page.show(one).state.fill.color == Some(content::Color::Gray(0.6));
    let mut pairs = 0;
    for (index, letter) in page
        .letters
        .iter()
        .enumerate()
        .filter(|(_, one)| !is_gray(one))
    {
        let is_shadow = |one: &Letter| {
            let away = one.start - letter.start - Point::new(1.0, -1.0);
            is_gray(one) && one.characters == letter.characters && away.length() < 0.1
        };
        if let Some(shadow) = page.letters.iter().position(is_shadow) {
            assert!(shadow < index, "{:?}", letter.characters);
            pairs += 1;
        }
    }
    assert_eq!(pairs, 6);
}
