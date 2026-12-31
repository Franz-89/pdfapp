//! Every letter of a new text is seen on the page, whatever is painted between the parts of its line.

use std::collections::BTreeMap;
use std::path::Path;

use pdfapp_core::{Bitmap, ErrorCode, InputFile, PdfError};
use pdfapp_page::{Change, EditList, Fonts, LineChange, Point, Surprise, To};
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

use crate::content::ContentReader;
use crate::content::pieces::Pieces;
use crate::content::tests::{HELVETICA, document};
use crate::render::{self, Renderer};
use crate::{edits, open, save};

const LONGEST: u32 = 1800;

/// A letter that PDFium reads, and whether its ink is on the page.
struct Seen {
    c: char,
    has_ink: bool,
}

/// What is written in a file with a line changed, or without the line.
fn saved(pdf: &[u8], line: &str, to: To, path: &Path) -> Result<Vec<Surprise>, PdfError> {
    let pdf = QPdf::read_from_memory(pdf).unwrap();
    let page = ContentReader::new(&pdf).unwrap().page(0).unwrap();
    let pieces = Pieces::of(&page).seen.pieces;
    let mut lines = pieces
        .iter()
        .filter_map(|piece| Some((piece, piece.line()?)));
    let found = lines.find(|(_, one)| one.text == line);
    let (piece, _) = found.unwrap_or_else(|| {
        let all: Vec<_> = page.lines().into_iter().map(|line| line.text).collect();
        panic!("no line says {line}, but {all:?}")
    });
    let change = Change::new(piece, to);
    let foreseen = super::foresee(&pdf, 0, std::slice::from_ref(&change))?;
    let list = EditList::new(Vec::new()).with_changes(vec![change]);
    edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {})?;
    save::save(&pdf, path).unwrap();
    Ok(foreseen.into_iter().map(|one| one.what).collect())
}

/// The letters of a file in the order in which PDFium reads them, but for spaces, with their ink: where the
/// page is not as it is in `without`.
fn letters(path: &Path, without: &Path) -> Vec<Seen> {
    let draw = |path: &Path| -> Bitmap {
        Renderer::new()
            .render(&InputFile::new(path), 0, LONGEST)
            .unwrap()
    };
    let (page, other) = (draw(path), draw(without));
    let input = InputFile::new(path);
    let file = open::pdfium(render::library().unwrap(), &input).unwrap();
    let shown = file.pages().get(0).unwrap();
    let height = f64::from(shown.height().value);
    let scale = f64::from(LONGEST) / height;
    let text = shown.text().unwrap();
    let chars = text.chars();
    let real = chars.iter().filter(|one| !one.is_generated().unwrap());
    let real = real.filter(|one| one.unicode_char().is_some_and(|c| !c.is_whitespace()));
    let letters = real.map(|one| {
        let ink = one.tight_bounds().unwrap();
        let side = |value: f32| (f64::from(value) * scale) as usize;
        let (left, right) = (side(ink.left().value), side(ink.right().value));
        let top = ((height - f64::from(ink.top().value)) * scale) as usize;
        let bottom = ((height - f64::from(ink.bottom().value)) * scale) as usize;
        let mut inked = 0;
        for y in top..=bottom.min(page.height as usize - 1) {
            for x in left..=right.min(page.width as usize - 1) {
                let at = (y * page.width as usize + x) * 4;
                inked += usize::from(page.rgba[at..at + 4] != other.rgba[at..at + 4]);
            }
        }
        Seen {
            c: one.unicode_char().unwrap(),
            has_ink: inked * 8 > (bottom - top + 1) * (right - left + 1),
        }
    });
    letters.collect()
}

/// Changes the text of a line, and wants it on the page: whole, in its order, and all inked.
#[track_caller]
fn writes(pdf: &[u8], line: &str, text: &str) -> Vec<Surprise> {
    let folder = tempfile::tempdir().unwrap();
    let (new, without) = (folder.path().join("a.pdf"), folder.path().join("b.pdf"));
    let foreseen = saved(pdf, line, retyped(text), &new).unwrap();
    saved(pdf, line, To::Gone, &without).unwrap();
    let wanted: String = text.split(' ').collect();
    let seen = letters(&new, &without);
    let own: Vec<&Seen> = seen.iter().filter(|one| one.has_ink).collect();
    let read: String = own.iter().map(|one| one.c).collect();
    assert_eq!(read, wanted, "{text}: {foreseen:?}");
    foreseen
}

fn retyped(text: &str) -> To {
    To::Line(LineChange {
        text: Some(text.into()),
        ..LineChange::default()
    })
}

/// `Total` starts at 50 and the number at 90.
const TOTAL: &str = "BT /F1 12 Tf 1 0 0 1 50 200 Tm (Total) Tj ET";
const NUMBER: &str = "BT /F1 12 Tf 1 0 0 1 90 200 Tm (250.00) Tj ET";
const TEXTS: [&str; 5] = [
    "Total 850.00",
    "Total 258.00",
    "Fotal 250.00",
    "Totals 1250.00",
    "Sum 7",
];

fn page(content: &str) -> Vec<u8> {
    let mut raw = RawPdf::new();
    raw.add("<< /Type /OCG /Name (Other) >>");
    let layer = raw.add("<< /Type /OCG /Name (Shown) >>");
    let form = |raw: &mut RawPdf, sides: &str, inner: &str| {
        let entries =
            format!("/Subtype /Form /BBox [{sides}] /Resources << /Font << {HELVETICA} >> >>");
        raw.add_stream(&entries, inner.as_bytes())
    };
    let total = form(&mut raw, "49 196 78 212", TOTAL);
    let number = form(&mut raw, "89 196 128 212", NUMBER);
    let gray = "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let image = raw.add_stream(&format!("/Subtype /Image {gray}"), b"\xb0");
    let others = format!(
        "/XObject << /T {total} 0 R /N {number} 0 R /I {image} 0 R >> /Properties << /L {layer} 0 R >>"
    );
    document(raw, HELVETICA, &others, content.as_bytes())
}

#[test]
fn nothing_painted_between_the_parts_of_a_line_hides_a_letter() {
    let panel = |x: u32, width: u32| format!("1 1 0 rg {x} 190 {width} 30 re f 0 g");
    let image = |x: u32, width: u32| format!("q {width} 0 0 30 {x} 190 cm /I Do Q");
    let crop = |x: u32, width: u32, inner: &str| format!("q {x} 196 {width} 16 re W n {inner} Q");
    let on_layer = |inner: &str| format!("/OC /L BDC {inner} EMC");
    for content in [
        // A label, a panel, and the number on it.
        format!("{TOTAL} {} {NUMBER}", panel(88, 50)),
        format!("{TOTAL} {} {NUMBER}", image(88, 50)),
        format!("{NUMBER} {} {TOTAL}", panel(45, 40)),
        // Each in a crop, or in a form, as large as its words.
        format!("{NUMBER} {}", crop(49, 29, TOTAL)),
        format!("{TOTAL} {}", crop(89, 39, NUMBER)),
        format!("{NUMBER} /T Do"),
        format!("{TOTAL} /N Do"),
        // On a layer that can go away.
        format!("{TOTAL} {}", on_layer(NUMBER)),
        format!("{} {NUMBER}", on_layer(TOTAL)),
        format!("{} {TOTAL}", on_layer(NUMBER)),
    ] {
        let pdf = page(&content);
        for text in TEXTS {
            println!("{content} {text}");
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("a.pdf");
            match saved(&pdf, "Total 250.00", retyped(text), &path) {
                Ok(_) => {
                    writes(&pdf, "Total 250.00", text);
                    let has_layer = |word| content.contains(&on_layer(word));
                    let file = QPdf::read(&path).unwrap();
                    let page = ContentReader::new(&file).unwrap().page(0).unwrap();
                    for letter in page.letters.iter().filter(|one| one.start.y == 200.0) {
                        let word = if letter.start.x < 85.0 { TOTAL } else { NUMBER };
                        let is_on_one = page.show(letter).mark.is_some();
                        assert_eq!(is_on_one, has_layer(word), "{content} {text}");
                    }
                }
                Err(error) => panic!("{content} {text}: {error:?}"),
            }
        }
    }
}

#[test]
fn every_letter_of_a_new_text_is_seen_on_many_pages() {
    let mut last = 11_u32;
    let mut random = move |below: u32| {
        last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (last >> 8) % below
    };
    for number in 0..240 {
        // Each word with its panel, its crop or its layer, in any order.
        let mut words = vec![("Total", 50, 29), ("250.00", 90, 39), ("EUR", 134, 27)];
        let mut content = String::new();
        let mut was_cropped = false;
        while !words.is_empty() {
            let (word, x, width) = words.remove(random(words.len() as u32) as usize);
            let color = ["0 g", "0 0 1 rg", ".5 g"][random(3) as usize];
            let show = format!("{color} BT /F1 12 Tf 1 0 0 1 {x} 200 Tm ({word}) Tj ET");
            // It can go a little under the word before.
            let left = x - 1 - random(7);
            content += &match random(9) {
                0 | 1 => format!("1 1 0 rg {left} 190 {width} 30 re f {show} "),
                6 => {
                    format!("1 1 0 rg {left} 190 {width} 10 re {left} 200 {width} 20 re f {show} ")
                }
                7 => format!("30 w 1 1 0 RG {left} 205 m {} 205 l S {show} ", x + width),
                2 if !was_cropped => {
                    was_cropped = true;
                    format!("q {} 196 {width} 16 re W n {show} Q ", x - 1)
                }
                3 => format!("/OC /L BDC {show} EMC "),
                4 => format!("q {width} 0 0 30 {} 190 cm /I Do Q {show} ", x - 1),
                _ => format!("{show} "),
            };
        }
        let mut text: Vec<char> = "Total 250.00 EUR".chars().collect();
        for _ in 0..1 + random(3) {
            let at = random(text.len() as u32) as usize;
            match random(3) {
                0 if text[at] != ' ' => text[at] = ['8', 'e', 'W'][random(3) as usize],
                1 => text.insert(at, ['8', 'e'][random(2) as usize]),
                _ if text[at] != ' ' => drop(text.remove(at)),
                _ => {}
            }
        }
        let text: String = text.into_iter().collect();
        let pdf = page(&content);
        println!("{number}: {content} {text}");
        writes(&pdf, "Total 250.00 EUR", &text);
    }
}

/// What multiplies the page cannot be drawn over the rest, and a letter out of its crop would vanish.
#[test]
fn a_text_that_would_be_hidden_is_refused() {
    let others = "/ExtGState << /M << /BM /Multiply >> >>";
    let content = b"q 49 196 29 16 re W n /M gs BT /F1 12 Tf 50 200 Td (Total) Tj ET Q";
    let pdf = document(RawPdf::new(), HELVETICA, others, content);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    let error = saved(&pdf, "Total", retyped("Total amount"), &path).unwrap_err();
    assert_eq!(error.code, ErrorCode::ChangeNotPossible);
    assert!(!path.exists());
    assert_eq!(saved(&pdf, "Total", retyped("Tota"), &path), Ok(Vec::new()));
    // Who moves it sees it.
    let moved = To::Line(LineChange {
        moved: Point::new(20.0, 0.0),
        ..LineChange::default()
    });
    assert_eq!(saved(&pdf, "Total", moved, &path), Ok(vec![Surprise::Cut]));
}
