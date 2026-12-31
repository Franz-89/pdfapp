//! Links and marks over a line, before and after it changes.

use std::collections::BTreeMap;

use pdfapp_page::{Change, EditList, Fonts, LineChange, Piece, Point, Surprise, To};
use pdfapp_testkit::RawPdf;
use qpdf::{ObjectStreamMode, QPdf, QPdfDictionary, StreamDataMode};

use crate::assemble::object::name;
use crate::content::ContentReader;
use crate::content::pieces::Pieces;
use crate::content::tests::HELVETICA;
use crate::document::{array, dict, number, pages};
use crate::edits;

/// In Courier each letter is six points wide at this size: `Some words here` starts at 100 and ends at
/// 190, `words` is from 130 to 160.
const CONTENT: &str = "BT /C 10 Tf 100 300 Td (Some words here) Tj 0 -20 Td (Another line ) Tj ET";

fn document(annotations: &[String]) -> QPdf {
    document_of(CONTENT, annotations)
}

fn document_of(content: &str, annotations: &[String]) -> QPdf {
    let mut raw = RawPdf::new();
    let content = raw.add_stream("", content.as_bytes());
    let tree = raw.reserve();
    let look = raw.add_stream("/Subtype /Form /BBox [0 0 9 9]", b"1 0 0 rg 0 0 9 9 re f");
    let numbers: Vec<usize> = annotations.iter().map(|_| raw.reserve()).collect();
    let mut list = String::new();
    for (one, number) in annotations.iter().zip(&numbers) {
        let mut one = one.replace("LOOK", &format!("/AP << /N {look} 0 R >>"));
        for (index, number) in numbers.iter().enumerate() {
            one = one.replace(&format!("@{index}"), &format!("{number} 0 R"));
        }
        raw.set(*number, format!("<< /Type /Annot /F 4 {one} >>"));
        list += &format!("{number} 0 R ");
    }
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
         /Annots [{list}] /Resources << /Font << {HELVETICA} /C << /Type /Font /Subtype /Type1 \
         /BaseFont /Courier >> >> >> >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
    );
    let tag = raw.add(format!(
        "<< /Type /StructElem /S /Link /K << /Type /OBJR /Obj {} 0 R >> >>",
        numbers[0]
    ));
    let root = raw.add(format!(
        "<< /Type /Catalog /Pages {tree} 0 R /StructTreeRoot << /K {tag} 0 R >> >>"
    ));
    QPdf::read_from_memory(raw.finish(root)).unwrap()
}

/// What is left of the annotations of a page.
struct After {
    all: Vec<QPdfDictionary>,
    file: String,
}

impl After {
    fn kinds(&self) -> Vec<String> {
        let kinds = self
            .all
            .iter()
            .map(|one| name(&one.get("/Subtype").unwrap()));
        kinds.map(Option::unwrap).collect()
    }

    fn numbers(&self, index: usize, key: &str) -> Vec<f64> {
        let list = self.all[index].get(key).and_then(array).unwrap();
        list.iter().map(|one| number(one).unwrap()).collect()
    }

    #[track_caller]
    fn is_at(&self, index: usize, key: &str, expected: &[f64]) {
        let found = self.numbers(index, key);
        let mut pairs = found.iter().zip(expected);
        let is_near = pairs.all(|(a, b)| (a - b).abs() < 0.02);
        assert!(
            is_near && found.len() == expected.len(),
            "{found:?}, not {expected:?}"
        );
    }
}

fn change_of(pdf: &QPdf, text: &str, to: To) -> Change {
    let content = ContentReader::new(pdf).unwrap().page(0).unwrap();
    let pieces = Pieces::of(&content).seen.pieces;
    let is_it = |piece: &&Piece| {
        piece.accepts(&to)
            && piece
                .line()
                .is_some_and(|line| line.text.trim_end() == text)
    };
    Change::new(pieces.iter().find(is_it).unwrap(), to)
}

fn after(annotations: &[String], changes: &[(&str, To)]) -> After {
    let pdf = document(annotations);
    let changes = changes
        .iter()
        .map(|(text, to)| change_of(&pdf, text, to.clone()));
    let list = EditList::new(Vec::new()).with_changes(changes.collect());
    edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
    let mut writer = pdf.writer();
    writer
        .stream_data_mode(StreamDataMode::Uncompress)
        .object_stream_mode(ObjectStreamMode::Disable);
    let bytes = writer.write_to_memory().unwrap();
    let pdf = QPdf::read_from_memory(&bytes).unwrap();
    let all = pages(&pdf).unwrap()[0].get("/Annots").and_then(array);
    let all = all
        .iter()
        .flat_map(|all| all.iter())
        .filter_map(dict)
        .collect();
    After {
        all,
        file: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn foreseen(annotations: &[String], text: &str, to: To) -> Vec<Surprise> {
    let pdf = document(annotations);
    let change = change_of(&pdf, text, to);
    let all = super::foresee(&pdf, 0, &[change]).unwrap();
    all.into_iter().map(|one| one.what).collect()
}

fn to(change: LineChange) -> To {
    To::Line(change)
}

fn moved(x: f64, y: f64) -> To {
    to(LineChange {
        moved: Point::new(x, y),
        ..LineChange::default()
    })
}

fn retyped(text: &str) -> To {
    to(LineChange {
        text: Some(text.into()),
        ..LineChange::default()
    })
}

const LINE: &str = "Some words here";

fn link(rect: &str) -> String {
    format!("/Subtype /Link /Rect [{rect}] /Border [0 0 1] /A << /S /URI /URI (https://e.org/x) >>")
}

/// The corners in the order that programs use, which is not that of the standard.
fn mark(kind: &str, boxes: &[[u32; 4]], others: &str) -> String {
    let sides = |at: usize, low: bool| {
        let all = boxes.iter().map(|one| one[at]);
        if low {
            all.min().unwrap()
        } else {
            all.max().unwrap()
        }
    };
    let quads = boxes
        .iter()
        .map(|&[l, b, r, t]| format!("{l} {t} {r} {t} {l} {b} {r} {b} "));
    format!(
        "/Subtype /{kind} /Rect [{} {} {} {}] /QuadPoints [{}] /C [1 1 0] LOOK {others}",
        sides(0, true),
        sides(1, true),
        sides(2, false),
        sides(3, false),
        quads.collect::<String>()
    )
}

#[test]
fn a_link_and_a_mark_follow_their_line() {
    let all = [
        link("98 297 192 309"),
        mark("Highlight", &[[130, 298, 160, 308]], ""),
    ];
    let now = after(&all, &[(LINE, moved(10.0, -50.0))]);
    now.is_at(0, "/Rect", &[108.0, 347.0, 202.0, 359.0]);
    now.is_at(1, "/Rect", &[140.0, 348.0, 170.0, 358.0]);
    now.is_at(
        1,
        "/QuadPoints",
        &[140.0, 358.0, 170.0, 358.0, 140.0, 348.0, 170.0, 348.0],
    );
    assert!(now.all[1].has("/AP"));
    // Larger, from the start of the line on its base.
    let now = after(
        &all,
        &[(
            LINE,
            to(LineChange {
                scale: 2.0,
                ..LineChange::default()
            }),
        )],
    );
    now.is_at(0, "/Rect", &[96.0, 294.0, 284.0, 318.0]);
    now.is_at(1, "/Rect", &[160.0, 296.0, 220.0, 316.0]);
    // Another line, another color: nothing moves.
    let color = Some(pdfapp_page::Color(9, 9, 200));
    let color = to(LineChange {
        color,
        ..LineChange::default()
    });
    let now = after(&all, &[(LINE, color), ("Another line", To::Gone)]);
    now.is_at(0, "/Rect", &[98.0, 297.0, 192.0, 309.0]);
    now.is_at(1, "/Rect", &[130.0, 298.0, 160.0, 308.0]);
}

#[test]
fn a_mark_follows_the_words_that_stay() {
    let all = [
        link("98 297 192 309"),
        mark("Underline", &[[130, 298, 160, 308]], ""),
    ];
    // Over all of the line: its new width. Over a word: where the word is now.
    let now = after(&all, &[(LINE, retyped("Some more words here"))]);
    now.is_at(0, "/Rect", &[98.0, 297.0, 222.0, 309.0]);
    now.is_at(1, "/Rect", &[160.0, 298.0, 190.0, 308.0]);
    let now = after(&all, &[(LINE, retyped("words here"))]);
    now.is_at(0, "/Rect", &[98.0, 297.0, 162.0, 309.0]);
    now.is_at(1, "/Rect", &[100.0, 298.0, 130.0, 308.0]);
    // The word is gone, the line is not.
    let now = after(&all, &[(LINE, retyped("Some here"))]);
    assert_eq!(now.kinds(), ["/Link"]);
    now.is_at(0, "/Rect", &[98.0, 297.0, 156.0, 309.0]);
}

#[test]
fn what_is_over_a_line_that_goes_goes_too() {
    let popup = "/Subtype /Popup /Rect [300 300 380 380] /Parent @1".to_owned();
    let all = [
        link("98 297 192 309"),
        mark(
            "Highlight",
            &[[130, 298, 160, 308]],
            "/Contents (words) /Popup @2",
        ),
        popup,
        link("98 277 172 289"),
        "/Subtype /Text /Rect [100 296 110 306] /Contents (Mine)".into(),
    ];
    let now = after(&all, &[(LINE, To::Gone)]);
    assert_eq!(now.kinds(), ["/Link", "/Text"]);
    now.is_at(0, "/Rect", &[98.0, 277.0, 172.0, 289.0]);
    // Its address leaves the file, though a tag was about it.
    assert_eq!(
        now.file.matches("https://e.org/x").count(),
        1,
        "{}",
        now.file
    );
    assert_eq!(foreseen(&all, LINE, To::Gone), []);
}

#[test]
fn what_a_person_wrote_is_never_thrown_away() {
    let mine = "/Contents (Ask Anna)";
    let word = [[130, 298, 160, 308]];
    let answer = "/Subtype /Text /IRT @0 /Rect [0 0 9 9] /Contents (Yes)".to_owned();
    for all in [
        vec![mark("Highlight", &word, mine)],
        vec![mark("StrikeOut", &word, "/RC (<p>Ask</p>)")],
        vec![mark("Highlight", &word, ""), answer],
    ] {
        for to in [To::Gone, retyped("Some here")] {
            assert_eq!(foreseen(&all, LINE, to.clone()), [Surprise::NoteStays]);
            let now = after(&all, &[(LINE, to)]);
            assert_eq!(now.all.len(), all.len());
            now.is_at(0, "/Rect", &[130.0, 298.0, 160.0, 308.0]);
        }
        // With its word it goes along, as the others.
        assert_eq!(foreseen(&all, LINE, moved(10.0, -50.0)), []);
        let now = after(&all, &[(LINE, moved(10.0, -50.0))]);
        now.is_at(0, "/Rect", &[140.0, 348.0, 170.0, 358.0]);
    }
}

#[test]
fn what_is_over_more_lines_stays_but_for_a_line_that_is_gone() {
    let both = [[100, 298, 190, 308], [100, 278, 172, 288]];
    let all = [link("98 276 192 309"), mark("Highlight", &both, "")];
    let now = after(&all, &[(LINE, moved(10.0, -50.0))]);
    now.is_at(0, "/Rect", &[98.0, 276.0, 192.0, 309.0]);
    now.is_at(1, "/Rect", &[100.0, 278.0, 190.0, 308.0]);
    assert!(now.all[1].has("/AP"));
    let now = after(&all, &[(LINE, To::Gone)]);
    now.is_at(0, "/Rect", &[98.0, 276.0, 192.0, 309.0]);
    now.is_at(1, "/Rect", &[100.0, 278.0, 172.0, 288.0]);
    now.is_at(
        1,
        "/QuadPoints",
        &[100.0, 288.0, 172.0, 288.0, 100.0, 278.0, 172.0, 278.0],
    );
    // It was drawn in one piece for both.
    assert!(!now.all[1].has("/AP"));
    let now = after(&all, &[(LINE, To::Gone), ("Another line", To::Gone)]);
    assert!(now.all.is_empty());
}

#[test]
fn a_mark_keeps_its_distance_from_the_words() {
    // It touches the line below too, as links often do.
    let all = [
        link("98 285 192 309"),
        mark("Highlight", &[[128, 298, 162, 308]], ""),
    ];
    let scale = to(LineChange {
        scale: 2.0,
        ..LineChange::default()
    });
    let now = after(&all, &[(LINE, scale)]);
    now.is_at(0, "/Rect", &[96.0, 270.0, 284.0, 318.0]);
    now.is_at(
        1,
        "/QuadPoints",
        &[156.0, 316.0, 224.0, 316.0, 156.0, 296.0, 224.0, 296.0],
    );
    // A space at the end of a line is not under its mark.
    let all_of_other = [link("98 277 172 289")];
    let now = after(&all_of_other, &[("Another line", moved(4.0, 0.0))]);
    now.is_at(0, "/Rect", &[102.0, 277.0, 176.0, 289.0]);
    // Over all of a line, whose new words are after the others, or are all new.
    let now = after(&all, &[(LINE, retyped("Some words here now"))]);
    now.is_at(0, "/Rect", &[98.0, 285.0, 216.0, 309.0]);
    let now = after(&all, &[(LINE, retyped("Zzz"))]);
    assert_eq!(now.kinds(), ["/Link"]);
    now.is_at(0, "/Rect", &[98.0, 285.0, 120.0, 309.0]);
}

/// Only what says the words under the mark, and nothing else, was copied from there.
#[test]
fn a_comment_that_is_in_the_line_is_still_of_who_wrote_it() {
    let some = [[100, 298, 126, 310]];
    let all = [[100, 298, 190, 310]];
    for (over, words) in [
        (&all[..], "/Contents (or)"),
        (&all[..], "/Contents (words)"),
        (&some[..], "/Contents (Some words here)"),
        (&some[..], "/Contents (words)"),
        (
            &all[..],
            "/Contents (Some words here) /RC (<body><p>Please check</p></body>)",
        ),
        (&all[..], "/RC (<body><p>Some</p></body>)"),
    ] {
        let mark = [mark("Highlight", over, words)];
        assert_eq!(
            foreseen(&mark, LINE, To::Gone),
            [Surprise::NoteStays],
            "{words}"
        );
        assert_eq!(after(&mark, &[(LINE, To::Gone)]).all.len(), 1, "{words}");
    }
    for (over, words) in [
        (&all[..], "/Contents (Some words  here)"),
        (&some[..], "/Contents (Some)"),
        (&all[..], "/RC (<body><p>Some <b>words</b> here</p></body>)"),
        (&all[..], "/T (Anna)"),
    ] {
        let mark = [mark("Highlight", over, words)];
        assert_eq!(foreseen(&mark, LINE, To::Gone), [], "{words}");
        assert_eq!(after(&mark, &[(LINE, To::Gone)]).all.len(), 0, "{words}");
    }
}

/// Copies of a page can have the same annotations, or the same list of them.
#[test]
fn the_marks_of_another_page_stay_there() {
    let boxes = "/Rect [98 298 192 310] /QuadPoints [100 310 190 310 100 298 190 298]";
    for is_list in [true, false] {
        let mut raw = RawPdf::new();
        let content = raw.add_stream("", CONTENT.as_bytes());
        let (tree, mark) = (raw.reserve(), raw.reserve());
        let answer = raw.add(format!(
            "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /IRT {mark} 0 R >>"
        ));
        raw.set(
            mark,
            format!("<< /Type /Annot /Subtype /Highlight {boxes} >>"),
        );
        let list = format!("[{mark} 0 R {answer} 0 R]");
        let list = if is_list {
            format!("{} 0 R", raw.add(list))
        } else {
            list
        };
        let page = |raw: &mut RawPdf| {
            raw.add(format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
                 /Annots {list} /Resources << /Font << /C << /Type /Font /Subtype /Type1 \
                 /BaseFont /Courier >> >> >> >>"
            ))
        };
        let (one, two) = (page(&mut raw), page(&mut raw));
        raw.set(
            tree,
            format!("<< /Type /Pages /Count 2 /Kids [{one} 0 R {two} 0 R] >>"),
        );
        let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
        let pdf = QPdf::read_from_memory(raw.finish(root)).unwrap();
        let change = change_of(&pdf, LINE, moved(10.0, 0.0));
        let list = EditList::new(Vec::new()).with_changes(vec![change]);
        edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
        let left = |page: usize| {
            let all = pages(&pdf).unwrap()[page]
                .get("/Annots")
                .and_then(array)
                .unwrap();
            let all: Vec<QPdfDictionary> = all.iter().filter_map(dict).collect();
            let rect = all[0].get("/Rect").and_then(array).unwrap();
            // The answer is to the mark of its page.
            let to = all[1].get("/IRT").and_then(dict).unwrap();
            let own = to.get("/Rect").and_then(array).unwrap();
            assert_eq!(number(own.get(0).unwrap()), number(rect.get(0).unwrap()));
            number(rect.get(0).unwrap()).unwrap()
        };
        assert_eq!((left(0), left(1)), (108.0, 98.0), "{is_list}");
    }
}

#[test]
fn among_thousands_of_notes_a_link_goes_with_its_line() {
    let note = "/Subtype /Text /Rect [0 0 9 9] /Contents (Note)".to_owned();
    let mut all = vec![note; 6000];
    all.push(link("100 298 190 310"));
    let after = after(&all, &[(LINE, To::Gone)]);
    assert_eq!(after.all.len(), 6000);
    assert!(!after.file.contains("/Link /Rect"));
}

#[test]
fn a_mark_over_two_lines_goes_with_both() {
    let over = [mark(
        "Highlight",
        &[[100, 298, 190, 310], [100, 278, 178, 290]],
        "",
    )];
    let both = |second: To| {
        after(
            &over,
            &[(LINE, moved(10.0, -5.0)), ("Another line", second)],
        )
    };
    let together = both(moved(10.0, -5.0));
    let quads = [
        110, 315, 200, 315, 110, 303, 200, 303, 110, 295, 188, 295, 110, 283, 188, 283,
    ];
    together.is_at(0, "/QuadPoints", &quads.map(f64::from));
    assert!(together.all[0].has("/AP"));
    for other in [moved(10.0, 5.0), retyped("Other line")] {
        assert_eq!(both(other).numbers(0, "/QuadPoints")[0], 100.0);
    }
}

/// The words that a program recognised are in the same place, and are no other line for a mark.
#[test]
fn a_mark_follows_a_line_with_an_invisible_copy() {
    let hidden = "BT 3 Tr /C 10 Tf 103.6 296.4 Td (Some words here) Tj ET BT 0 Tr ET";
    let marks = [mark("Highlight", &[[100, 298, 190, 310]], "")];
    let pdf = document_of(&format!("{hidden} {CONTENT}"), &marks);
    let change = change_of(&pdf, LINE, moved(10.0, 0.0));
    let list = EditList::new(Vec::new()).with_changes(vec![change]);
    edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
    let all = pages(&pdf).unwrap()[0]
        .get("/Annots")
        .and_then(array)
        .unwrap();
    let rect = dict(all.get(0).unwrap())
        .unwrap()
        .get("/Rect")
        .and_then(array);
    assert_eq!(rect.unwrap().get(0).and_then(number), Some(110.0));
}

/// Nothing follows on a page with more annotations than are looked at: it is told.
#[test]
fn too_many_notes_are_told() {
    let pdf = document(&[link("100 298 190 310")]);
    let page = pages(&pdf).unwrap().remove(0);
    let many = QPdf::parse_object(&pdf, &format!("[{}]", "null ".repeat(200_001))).unwrap();
    page.set("/Annots", many);
    let change = change_of(&pdf, LINE, To::Gone);
    let told = super::foresee(&pdf, 0, &[change]).unwrap();
    assert_eq!(told[0].what, Surprise::NoteStays);
}
