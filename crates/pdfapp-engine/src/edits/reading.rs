//! Copies the text that was added, as a person does in a reader.

use std::collections::BTreeMap;

use pdfapp_core::InputFile;
use pdfapp_page::{
    Content, EditList, Family, Fonts, Object, ObjectId, PageKey, Placement, Rect, TextBox,
};
use pdfapp_testkit::{Page, PdfBuilder, poppler};
use pdfium_render::prelude::PdfDocument;
use qpdf::{QPdf, QPdfDictionary, QPdfStream, StreamDecodeLevel};

use crate::{open, render, save};

const WIDTH: f64 = 300.0;

fn boxed(text: &str, font: Family) -> TextBox {
    TextBox {
        font,
        ..TextBox::new(text)
    }
}

/// A document with one empty page and a text on it, saved.
fn written(text: TextBox, page_turned: i32, angle: f64) -> tempfile::TempDir {
    let blank = Page::new("a")
        .size(400, 400)
        .rotate(page_turned)
        .entry("/Contents []");
    let pdf = QPdf::read_from_memory(PdfBuilder::new().page(blank).build()).unwrap();
    let mut object = Object {
        id: ObjectId(1),
        page: PageKey(0),
        placement: Placement::new(Rect::new(50.0, 100.0, 50.0 + WIDTH, 200.0)),
        opacity: 1.0,
        content: Content::Text(text),
    };
    object.placement.angle = angle;
    let list = EditList::new(vec![object]);
    let fonts = Fonts::new();
    super::check_characters(&list, &fonts).unwrap();
    super::write(&pdf, &list, &fonts, &BTreeMap::new(), &mut |_, _| {}).unwrap();
    let folder = tempfile::tempdir().unwrap();
    save::save(&pdf, &folder.path().join("a.pdf")).unwrap();
    folder
}

fn by_pdfium(folder: &tempfile::TempDir) -> String {
    let input = InputFile::new(folder.path().join("a.pdf"));
    let document: PdfDocument = open::pdfium(render::library().unwrap(), &input).unwrap();
    let page = document.pages().get(0).unwrap();
    page.text().unwrap().all()
}

/// `None` where Poppler is not installed.
fn by_poppler(folder: &tempfile::TempDir) -> Option<String> {
    let output = poppler("pdftotext")?
        .args(["-enc", "UTF-8", "a.pdf", "-"])
        .current_dir(folder.path())
        .output()
        .unwrap();
    Some(String::from_utf8(output.stdout).unwrap())
}

/// Readers write one space for several, and an end of line where a line wraps.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

const TEXTS: [&str; 7] = [
    "Tiếng Việt: Đường phố Hồ Chí Minh ở phía Nam",
    "Ελληνικά γράμματα, Русский й язык, їжак",
    "office fi ffl waffle AVATAR To, 10 € «½»",
    "two  spaces   three, a tab\there",
    // Typed with accents of their own, and with letters that the fonts have only in parts.
    "x\u{30c} q\u{323}\u{301} ẍ and Ǚ",
    "one\ntwo\n\nfour",
    "A longer text that wraps on more than one line, because its box is not so wide as it is",
];

#[test]
fn the_text_is_copied_as_it_was_typed() {
    for text in TEXTS {
        for family in [Family::Sans, Family::Serif, Family::Mono] {
            // On a turned page the text is upright, but not in the file.
            for page_turned in [0, 90, 180, 270] {
                let folder = written(boxed(text, family), page_turned, 0.0);
                let copied = by_pdfium(&folder);
                assert_eq!(words(&copied), words(text), "{family:?} {page_turned}");
                if let Some(copied) = by_poppler(&folder) {
                    assert_eq!(words(&copied), words(text), "{family:?} {page_turned}");
                }
            }
        }
    }
}

#[test]
fn a_turned_text_is_copied_too() {
    for text in TEXTS {
        for angle in [30.0, 90.0, 180.0, 270.0, 345.0] {
            let folder = written(boxed(text, Family::Sans), 0, angle);
            // PDFium puts the lines of a text that goes up or down in another order.
            let sorted = |text: &str| {
                let mut letters: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
                letters.sort_unstable();
                letters
            };
            assert_eq!(sorted(&by_pdfium(&folder)), sorted(text), "{angle}");
            if let Some(copied) = by_poppler(&folder) {
                assert_eq!(sorted(&copied), sorted(text), "{angle}");
            }
        }
    }
}

/// What the file says, without what the readers make of it: every space, and the one where a line
/// wraps.
#[test]
fn every_character_is_in_the_file() {
    for text in TEXTS {
        let folder = written(boxed(text, Family::Serif), 0, 0.0);
        let pdf = QPdf::read(folder.path().join("a.pdf")).unwrap();
        let page = pdf.get_page(0).unwrap();
        let fonts: QPdfDictionary = page.get("/Resources").unwrap().into();
        let fonts: QPdfDictionary = fonts.get("/Font").unwrap().into();
        let font: QPdfDictionary = fonts.get(&fonts.keys()[0]).unwrap().into();
        let map = QPdfStream::from(font.get("/ToUnicode").unwrap());
        let _alone = crate::content::bytes::alone();
        let map = map.get_data(StreamDecodeLevel::All).unwrap();
        let map = String::from_utf8(map.to_vec()).unwrap();
        let units = |hex: &str| -> Vec<u16> {
            let digits = hex.as_bytes().as_chunks::<4>().0.iter();
            let digits = digits.map(|unit| std::str::from_utf8(unit).unwrap());
            digits
                .map(|unit| u16::from_str_radix(unit, 16).unwrap())
                .collect()
        };
        let meanings: BTreeMap<u16, String> = map
            .lines()
            .filter_map(|line| line.strip_prefix('<')?.strip_suffix('>')?.split_once("> <"))
            .filter(|(code, _)| *code != "0000")
            .map(|(code, text)| (units(code)[0], String::from_utf16(&units(text)).unwrap()))
            .collect();

        let content = page.get_page_content_data().unwrap();
        let content = String::from_utf8(content.to_vec()).unwrap();
        let codes = content.split('<').skip(1);
        let codes = codes.flat_map(|part| units(part.split_once('>').unwrap().0));
        let said: String = codes.map(|code| meanings[&code].as_str()).collect();
        // The end of a paragraph is a space, or the readers would join two words.
        let lines = text.lines().filter(|line| !line.is_empty());
        let expected: String = lines.map(|line| format!("{line} ")).collect();
        assert_eq!(said, expected.replace('\t', " "));
    }
}
