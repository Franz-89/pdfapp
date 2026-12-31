//! What a changed line shares with the rest of its document, and must leave as it was for the others.

use std::collections::BTreeMap;

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Change, Color, EditList, Fonts, LineChange, Piece, Point, Surprise, To};
use pdfapp_testkit::RawPdf;
use qpdf::{QPdf, QPdfDictionary, QPdfObjectLike};

use crate::content::pieces::Pieces;
use crate::content::tests::HELVETICA;
use crate::content::{self, ContentReader, PageContent};
use crate::document::{self, dict};
use crate::edits;

/// Pages with these contents, that have their resources from the tree.
fn pages(mut raw: RawPdf, resources: &str, contents: &[&str]) -> QPdf {
    let tree = raw.reserve();
    let mut kids = String::new();
    for content in contents {
        let content = raw.add_stream("", content.as_bytes());
        let page = format!("<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R >>");
        kids += &format!("{} 0 R ", raw.add(page));
    }
    let resources = raw.add(format!("<< /Font << {HELVETICA} >> {resources} >>"));
    raw.set(
        tree,
        format!(
            "<< /Type /Pages /Count {} /Kids [{kids}] /MediaBox [0 0 400 600] \
             /Resources {resources} 0 R >>",
            contents.len()
        ),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    QPdf::read_from_memory(raw.finish(root)).unwrap()
}

fn read(pdf: &QPdf, page: u32) -> PageContent {
    ContentReader::new(pdf).unwrap().page(page).unwrap()
}

fn change_of(pdf: &QPdf, text: &str, to: To) -> Change {
    let pieces = Pieces::of(&read(pdf, 0)).seen.pieces;
    let is_it = |piece: &&Piece| piece.line().is_some_and(|line| line.text == text);
    Change::new(pieces.iter().find(is_it).unwrap(), to)
}

fn write(pdf: &QPdf, changes: Vec<Change>) -> Result<QPdf, PdfError> {
    let list = EditList::new(Vec::new()).with_changes(changes);
    edits::write(pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {})?;
    let bytes = pdf.writer().write_to_memory().unwrap();
    Ok(QPdf::read_from_memory(&bytes).unwrap())
}

/// The document after a change of a line of its first page.
fn after(pdf: &QPdf, text: &str, to: To) -> QPdf {
    write(pdf, vec![change_of(pdf, text, to)]).unwrap()
}

fn to(change: LineChange) -> To {
    To::Line(change)
}

fn retyped(text: &str) -> To {
    to(LineChange {
        text: Some(text.into()),
        ..LineChange::default()
    })
}

fn colored() -> To {
    to(LineChange {
        color: Some(Color(0, 0, 255)),
        ..LineChange::default()
    })
}

/// Each line with where it starts.
fn places(page: &PageContent) -> Vec<(String, i64, i64)> {
    let round = |value: f64| (value * 100.0).round() as i64;
    let lines = page.lines().into_iter();
    let place = lines.map(|line| (line.text, round(line.start.x), round(line.start.y)));
    place.collect()
}

fn resources(page: &QPdfDictionary, part: &str) -> QPdfDictionary {
    let all = document::inherited(page, "/Resources").and_then(dict);
    all.and_then(|all| dict(all.get(part)?)).unwrap()
}

#[test]
fn a_form_that_is_copied_stays_where_it_was_and_the_others_too() {
    let mut raw = RawPdf::new();
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 200 100] /Matrix [2 0 0 2 30 40]",
        b"BT /F1 9 Tf 5 5 Td (One) Tj 0 20 Td (Two) Tj ET",
    );
    let draw = "/X Do BT /F1 9 Tf 9 500 Td (Page) Tj ET";
    let pdf = pages(raw, &format!("/XObject << /X {form} 0 R >>"), &[draw, draw]);
    let before = places(&read(&pdf, 0));
    let now = after(&pdf, "One", To::Gone);
    assert_eq!(places(&read(&now, 1)), before);
    let kept: Vec<_> = before
        .into_iter()
        .filter(|(text, ..)| text != "One")
        .collect();
    assert_eq!(places(&read(&now, 0)), kept);
}

#[test]
fn what_pages_inherit_changes_for_one_of_them() {
    let mut raw = RawPdf::new();
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 200 100]",
        b"BT /F1 9 Tf 5 5 Td (Inner) Tj ET",
    );
    let content = "/X Do BT /F1 9 Tf 9 500 Td (Page) Tj ET";
    let others = format!("/XObject << /X {form} 0 R >>");
    let pdf = pages(raw, &others, &[content, content]);
    // A letter that needs another font, and a form.
    let changes = vec![
        change_of(&pdf, "Page", retyped("Pag\u{3b5}")),
        change_of(&pdf, "Inner", retyped("Other")),
    ];
    let now = write(&pdf, changes).unwrap();
    let all = document::pages(&now).unwrap();
    assert!(resources(&all[0], "/Font").keys().len() > 1);
    assert_eq!(resources(&all[1], "/Font").keys(), ["/F1"]);
    assert_eq!(resources(&all[1], "/XObject").keys(), ["/X"]);
    let lines = |page| -> Vec<String> {
        let all = places(&read(&now, page));
        all.into_iter().map(|(text, ..)| text).collect()
    };
    assert_eq!(
        (lines(0), lines(1)),
        (
            vec!["Pag\u{3b5}".into(), "Other".into()],
            vec!["Page".into(), "Inner".into()]
        )
    );
}

/// Two pages have the same list of what their marks say.
#[test]
fn the_marks_of_another_page_keep_their_words() {
    let content =
        "/P << /ActualText (outer) >> BDC /Span /M BDC BT /F1 9 Tf 9 500 Td (One) Tj ET EMC EMC";
    let others = "/Properties << /M << /ActualText (inner) >> >>";
    let pdf = pages(RawPdf::new(), others, &[content, content]);
    let said = |pdf: &QPdf, page| -> Vec<Option<String>> {
        let marks = read(pdf, page).marks;
        marks
            .iter()
            .map(|mark| mark.actual_text.as_deref().map(str::to_owned))
            .collect()
    };
    let both = [Some("outer".to_owned()), Some("inner".to_owned())];
    let now = after(&pdf, "One", retyped("Ones"));
    assert_eq!(
        (said(&now, 0), said(&now, 1)),
        (vec![None, None], both.to_vec())
    );
}

/// Drawn over the rest, it is out of its marks.
#[test]
fn a_line_that_leaves_its_marks_leaves_no_words_there() {
    let content = "/P << /ActualText (words) >> BDC q 40 490 60 20 re W n BT /F1 9 Tf 50 500 Td (One) Tj \
                   ET Q EMC";
    let pdf = pages(RawPdf::new(), "", &[content]);
    let moved = Point::new(200.0, 90.0);
    let now = after(
        &pdf,
        "One",
        to(LineChange {
            moved,
            ..LineChange::default()
        }),
    );
    let page = read(&now, 0);
    assert_eq!(page.shows.len(), 1);
    assert_eq!(
        (page.shows[0].mark, page.marks[0].actual_text.as_deref()),
        (None, None)
    );
}

#[test]
fn another_piece_or_one_that_cannot_change_is_refused() {
    let content = "BT /F1 9 Tf 9 500 Td (One) Tj 3 Tr 0 -90 Td (Hidden) Tj ET";
    let pdf = pages(RawPdf::new(), "", &[content]);
    let other = pages(RawPdf::new(), "", &["BT /F1 9 Tf 9 500 Td (Two) Tj ET"]);
    let code = |change: Change| write(&pdf, vec![change]).err().map(|error| error.code);
    let change = change_of(&other, "Two", To::Gone);
    assert_eq!(code(change), Some(ErrorCode::FileChanged));
    let change = change_of(&pdf, "Hidden", To::Gone);
    assert_eq!(code(change), Some(ErrorCode::InvalidOption));
    let mut change = change_of(&pdf, "One", To::Gone);
    change.piece.page.0 = 7;
    assert_eq!(code(change), Some(ErrorCode::ObjectPageOutOfRange));
}

#[test]
fn an_edge_has_the_new_color_and_the_new_size() {
    let content = "BT 2 Tr 1 w 1 0 0 RG 0 1 0 rg /F1 20 Tf 9 500 Td (One) Tj 0 -90 Td (Two) Tj ET";
    let pdf = pages(RawPdf::new(), "", &[content]);
    let of = |to: To| {
        let page = read(&after(&pdf, "One", to), 0);
        let line = |text: &str| {
            let line = page
                .lines()
                .into_iter()
                .find(|line| line.text == text)
                .unwrap();
            page.show(&page.letters[line.letters[0].letter as usize])
                .state
        };
        (line("One"), line("Two"))
    };
    let blue = Some(content::Color::Rgb([0.0, 0.0, 1.0]));
    let (one, two) = of(colored());
    assert_eq!((one.fill.color, one.stroke.color), (blue, blue));
    let red = Some(content::Color::Rgb([1.0, 0.0, 0.0]));
    assert_eq!((two.stroke.color, two.line_width), (red, 1.0));
    let (one, two) = of(to(LineChange {
        scale: 2.0,
        ..LineChange::default()
    }));
    assert_eq!((one.line_width, two.line_width), (2.0, 1.0));
}

/// Its letters are drawn in other units, here a hundred in the size of the font.
#[test]
fn a_new_letter_is_as_large_as_those_of_a_font_of_drawings() {
    let mut raw = RawPdf::new();
    let letter = raw.add_stream("", b"60 0 0 0 50 70 d1 0 0 50 70 re f");
    let map = "3 beginbfchar <61> <0061> <62> <0062> <63> <0063> endbfchar";
    let map = raw.add_stream("", map.as_bytes());
    let font = format!(
        "/Font << /T << /Type /Font /Subtype /Type3 /FontBBox [0 0 60 70] /FontMatrix [.01 0 0 .01 0 0] \
         /FirstChar 97 /LastChar 99 /Widths [60 60 60] /ToUnicode {map} 0 R /CharProcs << /a {letter} 0 R >> \
         /Encoding << /Differences [97 /a /a /a] >> >> >>"
    );
    let pdf = type3_page(raw, &font, "BT /T 20 Tf 9 500 Td (abc) Tj ET");
    let now = after(&pdf, "abc", retyped("abX"));
    let page = read(&now, 0);
    let line = &page.lines()[0];
    assert_eq!(line.text, "abX");
    let sizes = |page: &PageContent| -> Vec<f64> {
        let sizes = page.letters.iter().map(|one| page.show(one).size());
        sizes.map(|size| (size * 100.0).round() / 100.0).collect()
    };
    // Of a drawing the size is how tall it is.
    assert_eq!(
        (sizes(&read(&pdf, 0)), sizes(&page)),
        (vec![14.0; 3], vec![14.0; 3])
    );
}

fn type3_page(mut raw: RawPdf, resources: &str, content: &str) -> QPdf {
    let content = raw.add_stream("", content.as_bytes());
    let tree = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
         /Resources << {resources} >> >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    QPdf::read_from_memory(raw.finish(root)).unwrap()
}

/// The form has a list of its own, without the color.
#[test]
fn a_color_of_the_page_has_a_name_in_the_form_too() {
    let mut raw = RawPdf::new();
    let entries =
        format!("/Subtype /Form /BBox [0 0 200 100] /Resources << /Font << {HELVETICA} >> >>");
    let form = raw.add_stream(&entries, b"BT /F1 9 Tf 5 5 Td (One) Tj 0 20 Td (Two) Tj ET");
    let others = format!(
        "/XObject << /X {form} 0 R >> /ColorSpace << /Ink [/Separation /Gold /DeviceCMYK << \
         /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 .2 .8 .1] /N 1 >>] >>"
    );
    let pdf = pages(raw, &others, &["/Ink cs .7 scn /X Do"]);
    let now = after(&pdf, "One", colored());
    let page = read(&now, 0);
    let two = &page.shows[1];
    let (at, _) = two.paint().space.unwrap();
    let operands = page.stream(at).operands(page.operation(at));
    let name = String::from_utf8_lossy(operands)
        .trim()
        .trim_start_matches('/')
        .to_owned();
    let own = resources_of(&page, at.run);
    assert!(
        own.get("/ColorSpace")
            .and_then(dict)
            .unwrap()
            .has(&format!("/{name}"))
    );
    assert_eq!(two.paint().color, None);
}

fn resources_of(page: &PageContent, run: u32) -> QPdfDictionary {
    page.resources_of(run).cloned().and_then(dict).unwrap()
}

#[test]
fn a_color_seen_through_an_edge_is_told() {
    let others = "/ExtGState << /Edge << /CA .5 >> >>";
    let told = |mode: u8| {
        let content = format!("/Edge gs BT {mode} Tr /F1 20 Tf 9 500 Td (One) Tj ET");
        let pdf = pages(RawPdf::new(), others, &[&content]);
        let all = super::foresee(&pdf, 0, &[change_of(&pdf, "One", colored())]).unwrap();
        all.into_iter().map(|one| one.what).collect::<Vec<_>>()
    };
    assert_eq!(told(1), [Surprise::OtherColor]);
    assert_eq!(told(2), [Surprise::OtherColor]);
    assert_eq!(told(0), []);
}

/// Only an accessibility tag names the form besides the page: it is changed where it is.
#[test]
fn a_form_that_a_tag_speaks_of_is_not_copied() {
    let mut raw = RawPdf::new();
    let form = raw.add_stream(
        "/Subtype /Form /BBox [0 0 200 100]",
        b"/P << /MCID 0 >> BDC BT /F1 9 Tf 5 5 Td (One) Tj ET EMC",
    );
    let content = raw.add_stream("", b"/X Do");
    let tree = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
         /Resources << /Font << {HELVETICA} >> /XObject << /X {form} 0 R >> >> >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
    );
    let tag = raw.add(format!(
        "<< /S /P /K << /Type /MCR /Pg {page} 0 R /Stm {form} 0 R /MCID 0 >> >>"
    ));
    let root = raw.add(format!(
        "<< /Type /Catalog /Pages {tree} 0 R /StructTreeRoot << /K {tag} 0 R >> >>"
    ));
    let pdf = QPdf::read_from_memory(raw.finish(root)).unwrap();
    let list = EditList::new(Vec::new()).with_changes(vec![change_of(&pdf, "One", To::Gone)]);
    edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
    let forms = resources(&document::pages(&pdf).unwrap()[0], "/XObject");
    assert_eq!(forms.keys(), ["/X"]);
    assert_eq!(forms.get("/X").unwrap().get_id(), form as u32);
    assert!(read(&pdf, 0).letters.is_empty());
}

#[test]
fn an_image_that_goes_too_is_no_neighbor() {
    let mut raw = RawPdf::new();
    let gray = "/Width 32 /Height 32 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let image = raw.add_stream(
        &format!("/Subtype /Image {gray}"),
        &[*b"PZPd"; 256].concat(),
    );
    let content = "q 90 0 0 90 50 300 cm /I Do Q BT /F1 9 Tf 60 500 Td (One) Tj ET";
    let pdf = pages(raw, &format!("/XObject << /I {image} 0 R >>"), &[content]);
    let pieces = Pieces::of(&read(&pdf, 0)).seen.pieces;
    let picture = pieces.iter().find(|piece| piece.line().is_none()).unwrap();
    let over = to(LineChange {
        moved: Point::new(10.0, 160.0),
        ..LineChange::default()
    });
    let over = change_of(&pdf, "One", over);
    let told = |changes: &[Change]| {
        let all = super::foresee(&pdf, 0, changes).unwrap().into_iter();
        let all = all
            .filter(|one| one.piece == over.piece)
            .map(|one| one.what);
        all.collect::<Vec<_>>()
    };
    assert_eq!(told(std::slice::from_ref(&over)), [Surprise::OverNeighbor]);
    assert_eq!(told(&[over.clone(), Change::new(picture, To::Gone)]), []);
}

/// A field is over the page, whatever moves there.
#[test]
fn a_line_moved_under_a_field_is_told() {
    let mut raw = RawPdf::new();
    let content = raw.add_stream("", b"BT /F1 9 Tf 60 500 Td (One) Tj ET");
    let tree = raw.reserve();
    let look = raw.add_stream("/Subtype /Form /BBox [0 0 9 9]", b".5 g 0 0 9 9 re f");
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 400 600] /Contents {content} 0 R \
         /Resources << /Font << {HELVETICA} >> >> /Rotate 90 /Annots [<< /Type /Annot \
         /Subtype /Widget /FT /Tx /F 4 /Rect [50 300 200 320] /AP << /N {look} 0 R >> >>] >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let pdf = QPdf::read_from_memory(raw.finish(root)).unwrap();
    let told = |x: f64| {
        let moved = Point::new(x, 0.0);
        let change = to(LineChange {
            moved,
            ..LineChange::default()
        });
        let all = super::foresee(&pdf, 0, &[change_of(&pdf, "One", change)]).unwrap();
        all.into_iter().map(|one| one.what).collect::<Vec<_>>()
    };
    // The page is turned: down on it is to the left.
    assert_eq!(
        (told(-190.0), told(-90.0)),
        (vec![Surprise::OverNeighbor], vec![])
    );
}

/// A person puts an image over a line, and gives the line another color.
#[test]
fn an_image_that_is_put_over_a_changed_line_is_no_fault() {
    let mut raw = RawPdf::new();
    let gray = "/Width 32 /Height 32 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let image = raw.add_stream(
        &format!("/Subtype /Image {gray}"),
        &[*b"PZPd"; 256].concat(),
    );
    let content = "BT /F1 9 Tf 60 500 Td (One) Tj ET q 90 0 0 90 50 300 cm /I Do Q";
    let pdf = pages(raw, &format!("/XObject << /I {image} 0 R >>"), &[content]);
    let pieces = Pieces::of(&read(&pdf, 0)).seen.pieces;
    let picture = pieces.iter().find(|piece| piece.line().is_none()).unwrap();
    let up = picture.moved(None, Point::new(0.0, -150.0)).unwrap();
    let changes = vec![change_of(&pdf, "One", colored()), Change::new(picture, up)];
    let now = write(&pdf, changes).unwrap();
    assert_eq!(read(&now, 0).letters.len(), 3);
}
