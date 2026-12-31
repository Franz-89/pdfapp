//! A deleted text is nowhere in the file, also where only programs and screen readers find it.

use std::collections::BTreeMap;

use pdfapp_page::{Change, EditList, Fonts, LineChange, PageKey, Point, Surprise, To};
use pdfapp_testkit::RawPdf;
use qpdf::{ObjectStreamMode, QPdf, StreamDataMode};

use crate::content::ContentReader;
use crate::content::pieces::Pieces;
use crate::content::tests::HELVETICA;
use crate::edits;

/// Pages with these contents, whose tags are `tags`, objects written after `first`. Each page finds its
/// own in the list with its number.
struct Tagged {
    raw: RawPdf,
    pages: Vec<(String, String)>,
    others: String,
    tags: Vec<String>,
    /// For each number, those of the tags of its marks.
    parents: Vec<Vec<usize>>,
}

impl Tagged {
    fn finish(mut self) -> QPdf {
        let numbers: Vec<usize> = self.tags.iter().map(|_| self.raw.reserve()).collect();
        for (tag, number) in self.tags.iter().zip(&numbers) {
            let mut tag = tag.clone();
            for (index, number) in numbers.iter().enumerate() {
                tag = tag.replace(&format!("@{index}"), &format!("{number} 0 R"));
            }
            self.raw.set(*number, tag);
        }
        let lists = self.parents.iter().enumerate().map(|(key, tags)| {
            let tags: Vec<String> = tags
                .iter()
                .map(|tag| format!("{} 0 R", numbers[*tag]))
                .collect();
            format!("{key} [{}] ", tags.join(" "))
        });
        let lists: String = lists.collect();
        let tree = self.raw.reserve();
        let mut kids = String::new();
        for (content, entries) in &self.pages {
            let content = self.raw.add_stream("", content.as_bytes());
            let page = self.raw.add(format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
                 {entries} /Resources << /Font << {HELVETICA} >> {} >> >>",
                self.others
            ));
            kids += &format!("{page} 0 R ");
        }
        let count = self.pages.len();
        self.raw.set(
            tree,
            format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
        );
        let first = numbers
            .first()
            .map_or("null".into(), |first| format!("{first} 0 R"));
        let root = self.raw.add(format!(
            "<< /Type /Catalog /Pages {tree} 0 R /StructTreeRoot << /Type /StructTreeRoot \
             /K {first} /ParentTree << /Nums [{lists}] >> >> >>"
        ));
        QPdf::read_from_memory(self.raw.finish(root)).unwrap()
    }
}

fn change_of(pdf: &QPdf, page: u32, text: &str, to: To) -> Change {
    let content = ContentReader::new(pdf).unwrap().page(page).unwrap();
    let pieces = Pieces::of(&content).seen.pieces;
    let is_it = |piece: &&pdfapp_page::Piece| piece.line().is_some_and(|line| line.text == text);
    Change::new(pieces.iter().find(is_it).unwrap(), to)
}

/// All that a file says after some changes: its objects as they are written, and what is in them.
fn after(pdf: &QPdf, changes: Vec<Change>) -> String {
    let list = EditList::new(Vec::new()).with_changes(changes);
    edits::write(pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
    let mut writer = pdf.writer();
    writer
        .compress_streams(false)
        .stream_data_mode(StreamDataMode::Uncompress)
        .object_stream_mode(ObjectStreamMode::Disable);
    let all = writer.write_to_memory().unwrap();
    let all = String::from_utf8_lossy(&all).into_owned();
    // The letters that the engine writes.
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    };
    all.replace(&hex("Secret"), "Secret")
        .replace(&hex("Public"), "Public")
}

fn retyped() -> To {
    To::Line(LineChange {
        text: Some("Other".into()),
        ..LineChange::default()
    })
}

#[test]
fn the_tags_do_not_say_a_text_that_is_gone() {
    let tagged = || Tagged {
        raw: RawPdf::new(),
        pages: vec![(
            "/P << /MCID 0 >> BDC BT /F1 9 Tf 9 90 Td (Secret) Tj ET EMC \
             /P << /MCID 1 >> BDC BT /F1 9 Tf 9 50 Td (Public) Tj ET EMC"
                .into(),
            "/StructParents 0".into(),
        )],
        others: String::new(),
        tags: vec![
            "<< /S /Sect /K [@1 @2] /ActualText (Secret and Public) /Alt (Two lines) >>".into(),
            "<< /S /P /P @0 /K 0 /ActualText (Secret) /Alt (A Secret) /E (Secret) >>".into(),
            "<< /S /P /P @0 /K 1 /ActualText (Public) >>".into(),
        ],
        parents: vec![vec![1, 2]],
    };
    for to in [To::Gone, retyped()] {
        let pdf = tagged().finish();
        let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", to)]);
        assert!(!all.contains("Secret"), "{all}");
        // What describes the rest too stays, and so do the other lines.
        assert!(
            all.contains("(Two lines)") && all.contains("/ActualText (Public)"),
            "{all}"
        );
    }
    let pdf = tagged().finish();
    let moved = LineChange {
        moved: Point::new(9.0, 9.0),
        ..LineChange::default()
    };
    let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", To::Line(moved))]);
    assert_eq!(all.matches("Secret").count(), 5, "{all}");
}

/// A drawing with labels, described as a whole.
#[test]
fn a_drawing_keeps_its_description_when_one_of_its_labels_goes() {
    let tagged = |rest: &str| {
        let content = format!(
            "/Figure << /MCID 0 /Alt (A chart) >> BDC BT /F1 9 Tf 9 90 Td (Secret) Tj ET {rest} EMC"
        );
        let tags = vec!["<< /S /Figure /K 0 /Alt (A plan) /ActualText (Secret) >>".into()];
        Tagged {
            raw: RawPdf::new(),
            pages: vec![(content, "/StructParents 0".into())],
            others: String::new(),
            tags,
            parents: vec![vec![0]],
        }
        .finish()
    };
    let pdf = tagged("9 9 90 90 re S");
    let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", To::Gone)]);
    assert!(
        all.contains("(A chart)") && all.contains("(A plan)"),
        "{all}"
    );
    assert!(!all.contains("Secret"));
    let pdf = tagged("");
    let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", To::Gone)]);
    assert!(
        !all.contains("(A chart)") && !all.contains("(A plan)"),
        "{all}"
    );
}

/// The same form on two pages: what goes from one is still on the other, and in the file until it goes
/// from both.
#[test]
fn a_text_in_a_shared_form_is_told_and_leaves_with_the_last_one() {
    let shared = || {
        let mut raw = RawPdf::new();
        let entries =
            format!("/Subtype /Form /BBox [0 0 99 99] /Resources << /Font << {HELVETICA} >> >>");
        let form = raw.add_stream(&entries, b"BT /F1 9 Tf 5 5 Td (Secret) Tj ET");
        let page = |_| {
            (
                "/X Do BT /F1 9 Tf 9 200 Td (Public) Tj ET".into(),
                String::new(),
            )
        };
        Tagged {
            raw,
            pages: (0..2).map(page).collect(),
            others: format!("/XObject << /X {form} 0 R >>"),
            tags: Vec::new(),
            parents: Vec::new(),
        }
        .finish()
    };
    let pdf = shared();
    let foreseen = |page: u32, text: &str, to: To| {
        let change = change_of(&pdf, page, text, to);
        let all = super::foresee(&pdf, page, &[change]).unwrap();
        all.into_iter().map(|one| one.what).collect::<Vec<_>>()
    };
    assert_eq!(foreseen(0, "Secret", To::Gone), [Surprise::StaysElsewhere]);
    assert_eq!(foreseen(0, "Secret", retyped()), [Surprise::StaysElsewhere]);
    assert_eq!(foreseen(0, "Public", To::Gone), []);
    let first = change_of(&pdf, 0, "Secret", To::Gone);
    let second = change_of(&pdf, 1, "Secret", To::Gone);
    assert_eq!(
        (first.piece.page, second.piece.page),
        (PageKey(0), PageKey(1))
    );
    assert!(after(&pdf, vec![first.clone()]).contains("Secret"));
    let all = after(&shared(), vec![first, second]);
    assert!(!all.contains("Secret") && all.contains("Public"), "{all}");
}

/// The page has its resources from the tree, as other pages could: its form is copied, and nothing draws
/// the old one any more.
#[test]
fn a_text_in_a_form_that_pages_inherit_leaves_the_file() {
    let mut raw = RawPdf::new();
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 99 99]",
        b"BT /F1 9 Tf 5 5 Td (Secret) Tj ET",
    );
    let tree = raw.reserve();
    let mut kids = String::new();
    for content in ["/X Do", "BT /F1 9 Tf 9 200 Td (Public) Tj ET"] {
        let content = raw.add_stream("", content.as_bytes());
        let page = format!("<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R >>");
        kids += &format!("{} 0 R ", raw.add(page));
    }
    raw.set(
        tree,
        format!(
            "<< /Type /Pages /Count 2 /Kids [{kids}] /MediaBox [0 0 400 600] /Resources \
             << /Font << {HELVETICA} >> /XObject << /X {form} 0 R >> >> >>"
        ),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let pdf = QPdf::read_from_memory(raw.finish(root)).unwrap();
    let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", To::Gone)]);
    assert!(!all.contains("Secret") && all.contains("Public"), "{all}");
}

/// In so large a document nobody counts who uses a form, and all are copied.
#[test]
fn a_deleted_text_leaves_a_large_document_too() {
    let mut raw = RawPdf::new();
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 99 99]",
        b"BT /F1 9 Tf 5 5 Td (Secret) Tj ET",
    );
    let many = raw.add(format!("[{}]", "7 ".repeat(250_000)));
    let content = "/X Do BT /F1 9 Tf 9 200 Td (Public) Tj ET".to_owned();
    let tagged = Tagged {
        raw,
        pages: vec![(content, format!("/Many {many} 0 R"))],
        others: format!("/XObject << /X {form} 0 R >>"),
        tags: Vec::new(),
        parents: Vec::new(),
    };
    let pdf = tagged.finish();
    let change = change_of(&pdf, 0, "Secret", To::Gone);
    let told = super::foresee(&pdf, 0, std::slice::from_ref(&change)).unwrap();
    assert_eq!(told, []);
    let all = after(&pdf, vec![change]);
    assert!(!all.contains("Secret") && all.contains("Public"));
}

fn told(pdf: &QPdf, page: u32, text: &str, to: To) -> Vec<Surprise> {
    let change = change_of(pdf, page, text, to);
    let all = super::foresee(pdf, page, &[change]).unwrap();
    all.into_iter().map(|one| one.what).collect()
}

/// What describes more than the line stays, and is told when it has its words. A title is a description too.
#[test]
fn a_description_that_still_says_the_words_is_told() {
    let tagged = |around: &str, own: &str, content: &str| {
        Tagged {
            raw: RawPdf::new(),
            pages: vec![(
                format!(
                    "/P << /MCID 0 {content} >> BDC BT /F1 9 Tf 9 90 Td (Secret) Tj ET BT /F1 9 Tf 9 70 Td \
                     (Secret plan) Tj ET EMC /P << /MCID 1 >> BDC BT /F1 9 Tf 9 50 Td (Public) Tj ET EMC"
                ),
                "/StructParents 0".into(),
            )],
            others: String::new(),
            tags: vec![
                format!("<< /S /Sect /K [@1 @2] {around} >>"),
                format!("<< /S /P /P @0 /K 0 {own} >>"),
                "<< /S /P /P @0 /K 1 /T (Public) >>".into(),
            ],
            parents: vec![vec![1, 2]],
        }
        .finish()
    };
    for words in [
        "/T (About Secret things)",
        "/Alt (A SECRET, told)",
        "/E (Secret)",
    ] {
        for pdf in [
            tagged(words, "", ""),
            tagged("", words, ""),
            tagged("", "", words),
        ] {
            // `/T` means nothing in a content.
            let is_in_content = after(&pdf, Vec::new()).contains(&format!("/MCID 0 {words}"));
            if is_in_content && words.starts_with("/T") {
                continue;
            }
            assert_eq!(
                told(&pdf, 0, "Secret", To::Gone),
                [Surprise::StaysElsewhere],
                "{words}"
            );
            assert_eq!(told(&pdf, 0, "Public", To::Gone), [], "{words}");
        }
    }
    // The words of other lines are nothing to tell, and neither is a part of a word.
    let pdf = tagged("/T (Secretary)", "/Alt (A chart)", "/E (Two lines)");
    assert_eq!(told(&pdf, 0, "Secret", To::Gone), []);
    let pdf = tagged("", "", "");
    let all = after(&pdf, vec![change_of(&pdf, 0, "Public", To::Gone)]);
    assert!(!all.contains("Public"), "{all}");
}

/// The words that a program recognised, under those that a person sees or over them.
#[test]
fn an_invisible_copy_goes_with_its_line() {
    let page = |hidden: &str, at: f64, is_first: bool| {
        let hidden = format!(
            "BT 3 Tr /F1 9 Tf {at} {at} Td ({hidden}) Tj 0 -40 Td (Secret) Tj ET BT 0 Tr ET"
        );
        let seen = "BT /F1 9 Tf 90 90 Td (Secret) Tj ET";
        let content = if is_first {
            format!("{hidden} {seen}")
        } else {
            format!("{seen} {hidden}")
        };
        Tagged {
            raw: RawPdf::new(),
            pages: vec![(content, String::new())],
            others: String::new(),
            tags: Vec::new(),
            parents: Vec::new(),
        }
        .finish()
    };
    let seen = |pdf: &QPdf, to: To| {
        let page = ContentReader::new(pdf).unwrap().page(0).unwrap();
        let pieces = Pieces::of(&page).seen.pieces;
        let mut all = pieces.iter().filter(|piece| piece.accepts(&to));
        let one = all.next().expect("the one that is seen can change");
        assert!(all.next().is_none());
        assert_eq!(one.line().unwrap().text, "Secret");
        Change::new(one, to)
    };
    let moved = To::Line(LineChange {
        moved: Point::new(100.0, 9.0),
        ..LineChange::default()
    });
    for is_first in [true, false] {
        // The second is read as another line.
        for at in [90.0, 90.5, 86.5] {
            for (to, most) in [(To::Gone, 1), (moved.clone(), 3)] {
                let pdf = page("Secret", at, is_first);
                let change = seen(&pdf, to.clone());
                let told = super::foresee(&pdf, 0, std::slice::from_ref(&change)).unwrap();
                assert_eq!(told, [], "{at}");
                let left = after(&pdf, vec![change]).matches("Secret").count();
                // That of another place stays.
                assert!((1..=most).contains(&left), "{at} {to:?}: {left}");
            }
        }
        let pdf = page("Secret plan", 90.0, is_first);
        let told = super::foresee(&pdf, 0, &[seen(&pdf, To::Gone)]).unwrap();
        assert_eq!(told[0].what, Surprise::StaysElsewhere);
    }
}

/// Another page has the form in its list, and draws another one: the file is without it after.
#[test]
fn a_form_that_nothing_else_draws_is_not_told() {
    let mut raw = RawPdf::new();
    let entries =
        format!("/Subtype /Form /BBox [0 0 99 99] /Resources << /Font << {HELVETICA} >> >>");
    let one = raw.add_stream(&entries, b"BT /F1 9 Tf 5 5 Td (Secret) Tj ET");
    let two = raw.add_stream(&entries, b"BT /F1 9 Tf 5 5 Td (Public) Tj ET");
    let resources = raw.add(format!("<< /X {one} 0 R /Y {two} 0 R >>"));
    let pdf = Tagged {
        raw,
        pages: vec![
            ("/X Do".into(), String::new()),
            ("/Y Do".into(), String::new()),
        ],
        others: format!("/XObject {resources} 0 R"),
        tags: Vec::new(),
        parents: Vec::new(),
    }
    .finish();
    assert_eq!(told(&pdf, 0, "Secret", To::Gone), []);
    let all = after(&pdf, vec![change_of(&pdf, 0, "Secret", To::Gone)]);
    assert!(!all.contains("Secret") && all.contains("Public"), "{all}");
}
