mod common;
mod pictures;

use common::Bench;
use common::read::{dict, entry, fields, links, list, names, verify};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Suffix, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, labels, numbered, open};
use qpdf::QPdfObjectLike;

fn extract(bench: &Bench, input: InputFile, pages: &str) -> common::Ran {
    let options = Options::new().with("pages", pages);
    let ran = bench.run(ToolId::Extract, &[input], options).unwrap();
    verify(ran.only(), None);
    ran
}

#[test]
fn the_pages_go_in_one_file_in_the_order_written() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(6));
    let ran = extract(&bench, input, "5,1-2");
    assert_eq!(ran.files[0].0, Suffix::Tool);
    assert_eq!(labels(ran.only(), None), ["5", "1", "2"]);
}

#[test]
fn or_each_in_its_own() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(6));
    let options = Options::new().with("pages", "2,6").with("separate", true);
    let ran = bench.run(ToolId::Extract, &[input], options).unwrap();
    let suffixes: Vec<_> = ran.files.iter().map(|(suffix, _)| suffix.clone()).collect();
    assert_eq!(suffixes, [Suffix::Page(2), Suffix::Page(6)]);
    assert_eq!(labels(&ran.files[0].1, None), ["2"]);
    assert_eq!(labels(&ran.files[1].1, None), ["6"]);
}

#[test]
fn a_missing_page_is_an_error() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(3));
    let options = Options::new().with("pages", "4");
    let error = bench.run(ToolId::Extract, &[input], options).unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
}

#[test]
fn a_page_taken_twice_has_separate_fields() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let appearance = pdf.stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"");
    let field = pdf.object(format!(
        "<< /Subtype /Widget /FT /Tx /T (name) /Rect [0 0 9 9] /AP << /N {appearance} 0 R >> >>"
    ));
    let next = PdfBuilder::page_number(1);
    let link = pdf.object(format!(
        "<< /Subtype /Link /Rect [0 0 9 9] /Dest [{next} 0 R /Fit] >>"
    ));
    let pdf = pdf
        .page(Page::new("1").entry(&format!("/Annots [{field} 0 R {link} 0 R]")))
        .page(Page::new("2"))
        .catalog(&format!("/AcroForm << /Fields [{field} 0 R] >>"));
    let input = bench.file("a.pdf", pdf.build());
    let ran = extract(&bench, input, "1,2,1");
    assert_eq!(labels(ran.only(), None), ["1", "2", "1"]);
    assert_eq!(
        fields(ran.only()),
        [("name".into(), vec![1]), ("name_2".into(), vec![3])].into()
    );
    assert_eq!(links(ran.only()), [vec!["2"], vec![], vec!["2"]]);
    assert_eq!(ran.notices, [Notice::FieldsRenamed(1)]);

    // Filling in one does not change the other.
    let pdf = open(ran.only(), None);
    let one = common::read::field(&pdf, "name");
    let two = common::read::field(&pdf, "name_2");
    assert_ne!(one.get_id(), two.get_id());
}

#[test]
fn comments_stay_connected_to_their_windows_and_answers() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let (here, there) = (PdfBuilder::page_number(0), PdfBuilder::page_number(1));
    let (note, window, answer, other) = (4, 6, 8, 10);
    pdf.object(format!(
        "<< /Subtype /Text /Rect [0 0 9 9] /P {here} 0 R /Popup {window} 0 R \
         /Contents (note) /T (Ann) /StructParent 3 >>"
    ));
    pdf.object(format!(
        "<< /Subtype /Popup /Rect [0 0 9 9] /P {here} 0 R /Parent {note} 0 R >>"
    ));
    pdf.object(format!(
        "<< /Subtype /Text /Rect [0 0 9 9] /IRT {note} 0 R /Popup {other} 0 R >>"
    ));
    // On another page, with its own references.
    pdf.object(format!(
        "<< /Subtype /Popup /Rect [0 0 9 9] /P {there} 0 R /Parent {answer} 0 R >>"
    ));
    let tags = pdf.object(format!(
        "<< /Type /StructTreeRoot /K [<< /Type /StructElem /Pg {there} 0 R >>] >>"
    ));
    let pdf = pdf
        .page(
            Page::new("1")
                .entry(&format!("/Annots [{note} 0 R {window} 0 R {answer} 0 R]"))
                .entry("/StructParents 1"),
        )
        .page(Page::new("2").entry(&format!("/Annots [{other} 0 R]")))
        .catalog(&format!("/StructTreeRoot {tags} 0 R"));
    let input = bench.file("a.pdf", pdf.build());
    let ran = extract(&bench, input, "1");
    assert_eq!(ran.notices, [Notice::TagsLost]);

    let pdf = open(ran.only(), None);
    let page = pdf.get_page(0).unwrap();
    assert!(!page.has("/StructParents"));
    let all: Vec<_> = list(page.get("/Annots"))
        .into_iter()
        .filter_map(dict)
        .collect();
    let [note, window, answer] = &all[..] else {
        panic!("{all:?}", all = all.len())
    };
    assert!(!note.has("/StructParent"));
    assert_eq!(note.get("/T").unwrap().as_string(), "Ann");
    assert_eq!(note.get("/Popup").unwrap().get_id(), window.get_id());
    assert_eq!(window.get("/Parent").unwrap().get_id(), note.get_id());
    assert_eq!(answer.get("/IRT").unwrap().get_id(), note.get_id());
    assert!(!answer.has("/Popup"));
}

#[test]
fn a_page_does_not_bring_the_rest_of_the_document() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let data = pdf.stream("/Type /EmbeddedFile", &[b'x'; 100]);
    let last = PdfBuilder::page_number(49);
    // An action when the page opens, and one when the document does.
    let next = format!("<< /S /GoTo /D [{last} 0 R /Fit] >>");
    pdf = pdf.page(Page::new("first").entry(&format!("/AA << /O {next} >>")));
    let pdf = pdf.numbered(49).catalog(&format!(
        "/OpenAction {next} /Names << /EmbeddedFiles << /Names [(a) << /Type /Filespec /F (a) \
         /EF << /F {data} 0 R >> >>] >> >>"
    ));
    let input = bench.file("a.pdf", pdf.build());
    let ran = extract(&bench, input.clone(), "1");
    let pdf = open(ran.only(), None);
    assert!(entry(&pdf, "/OpenAction").is_none());
    assert!(names(&pdf, "/EmbeddedFiles").is_empty());
    assert!(std::fs::metadata(ran.only()).unwrap().len() < 1500);

    assert_eq!(
        ran.notices,
        [Notice::AttachmentsRemoved(1), Notice::LinksRemoved(1)]
    );

    let ran = extract(&bench, input, "50,1-49");
    let pdf = open(ran.only(), None);
    assert!(entry(&pdf, "/OpenAction").is_some());
    assert_eq!(ran.notices, [Notice::AttachmentsRemoved(1)]);
}

/// A photo that is different for each number.
fn photo(n: u16) -> Vec<u8> {
    pictures::jpeg_at(8, 8, 100 + n)
}

/// Whether a file contains a photo. The data of a JPEG is never changed.
fn has_photo(path: &std::path::Path, n: u16) -> bool {
    let (file, photo) = (std::fs::read(path).unwrap(), photo(n));
    file.windows(photo.len()).any(|part| part == photo)
}

const PHOTO: &str = "/Type /XObject /Subtype /Image /Width 8 /Height 8 /BitsPerComponent 8 \
                     /ColorSpace /DeviceRGB /Filter /DCTDecode";

#[test]
fn images_of_other_pages_are_left_out_even_if_every_page_lists_them() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let mut list = String::new();
    for n in 1..=5 {
        let image = pdf.stream(PHOTO, &photo(n));
        list += &format!("/Im{n} {image} 0 R ");
    }
    // Used by the appearance of a comment, which has no list of its own.
    let look = pdf.stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"/Im4 Do");
    let comment = pdf.object(format!(
        "<< /Subtype /Stamp /Rect [0 0 9 9] /AP << /N {look} 0 R >> >>"
    ));
    for n in 1..=3 {
        let page = Page::new(n.to_string())
            .entry(&format!("/Resources << /XObject << {list} >> >>"))
            .draw(&format!("/Im{n} Do"));
        pdf = pdf.page(match n {
            1 => page.entry(&format!("/Annots [{comment} 0 R]")),
            _ => page,
        });
    }
    let input = bench.file("a.pdf", pdf.build());
    let ran = extract(&bench, input.clone(), "1");
    let found =
        |path: &std::path::Path| -> Vec<u16> { (1..=5).filter(|&n| has_photo(path, n)).collect() };
    assert_eq!(found(ran.only()), [1, 4]);
    assert_eq!(found(extract(&bench, input.clone(), "2-3").only()), [2, 3]);
    // Nothing is left out when every page is there.
    let ran = extract(&bench, input, "1-3");
    assert_eq!(found(ran.only()), [1, 2, 3, 4, 5]);
}

#[test]
fn images_drawn_by_letters_are_kept() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let photos = [1, 2].map(|n| pdf.stream(PHOTO, &photo(n)));
    let letter = pdf.stream("", b"9 0 d0 /Im1 Do");
    let font = pdf.object(format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /FontMatrix [1 0 0 1 0 0] \
         /CharProcs << /a {letter} 0 R >> /Encoding << /Differences [97 /a] >> \
         /FirstChar 97 /LastChar 97 /Widths [9] >>"
    ));
    let [one, two] = photos;
    let page = Page::new("1")
        .entry(&format!(
            // This list of fonts takes the place of the one of the builder.
            "/Resources << /XObject << /Im1 {one} 0 R /Im2 {two} 0 R >> \
             /Font << /T3 {font} 0 R >> >>"
        ))
        .draw("BT /T3 9 Tf (a) Tj ET");
    let input = bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build());
    let ran = extract(&bench, input, "1");
    assert!(has_photo(ran.only(), 1));
    assert!(!has_photo(ran.only(), 2));
}

#[test]
fn names_that_are_not_text_are_kept() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let image = pdf.stream(PHOTO, &photo(1));
    let square = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 99 99]",
        b"0 0 99 99 re f",
    );
    let other = pdf.stream(PHOTO, &photo(2));
    let page = Page::new("1")
        .entry(&format!(
            "/Resources << /XObject << /#CB#CE#CC#E5 {square} 0 R /Im#E9 {image} 0 R >> \
             /ExtGState << /G {other} 0 R >> >>"
        ))
        .draw("q 1 0 0 1 200 400 cm /#CB#CE#CC#E5 Do Q");
    let input = bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build());
    let ran = extract(&bench, input.clone(), "1");
    assert_eq!(
        common::draw(&InputFile::new(ran.only()), 0),
        common::draw(&input, 0)
    );
    assert!(has_photo(ran.only(), 1));
    // The other lists are still reduced.
    assert!(!has_photo(ran.only(), 2));
}

#[test]
fn nothing_of_the_pages_left_out_can_be_found() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let there = PdfBuilder::page_number(1);
    // On page 2, but page 2 does not say so.
    let forgotten = pdf.object(format!(
        "<< /Subtype /Widget /FT /Tx /T (salary) /V (secret) /Rect [0 0 9 9] /P {there} 0 R >>"
    ));
    let hidden = pdf.object("<< /FT /Tx /T (hidden) /V (x) >>");
    let shown = pdf.object("<< /Subtype /Widget /FT /Tx /T (name) /Rect [0 0 9 9] >>");
    let here = pdf.object("<< /Type /OCG /Name (Plan) >>");
    let absent = pdf.object("<< /Type /OCG /Name (Client) >>");
    let layer = |number: usize| format!("/Resources << /Properties << /L {number} 0 R >> >>");
    let pdf = pdf
        .page(
            Page::new("1")
                .entry(&format!("/Annots [{shown} 0 R] {}", layer(here)))
                .draw("/OC /L BDC EMC"),
        )
        .page(Page::new("2").entry(&layer(absent)).draw("/OC /L BDC EMC"))
        .catalog(&format!(
            "/AcroForm << /Fields [{shown} 0 R {forgotten} 0 R {hidden} 0 R] >> \
             /OCProperties << /OCGs [{here} 0 R {absent} 0 R] /D << /OFF [{absent} 0 R] \
             /Order [[(Drawings) {here} 0 R] [(Offers) {absent} 0 R]] \
             /AS [<< /Event /View /Category [/View] /OCGs [{here} 0 R {absent} 0 R] >>] >> >>"
        ));
    let input = bench.file("a.pdf", pdf.build());

    let ran = extract(&bench, input.clone(), "1");
    let names: Vec<String> = fields(ran.only()).into_keys().collect();
    assert_eq!(names, ["hidden", "name"]);
    let pdf = open(ran.only(), None);
    let all: String = common::read::objects(&pdf)
        .iter()
        .filter_map(|object| dict(object.clone()))
        .flat_map(|object| {
            let values = object
                .keys()
                .into_iter()
                .filter_map(move |key| object.get(&key));
            values.map(|value| value.to_string()).collect::<Vec<_>>()
        })
        .collect();
    for word in ["Plan", "Drawings"] {
        assert!(all.contains(word), "{word} is missing");
    }
    for word in ["secret", "salary", "Client", "Offers"] {
        assert!(!all.contains(word), "{word} is still there");
    }
    let layers = |path: &str| list(entry(&pdf, path)).len();
    assert_eq!(layers("/OCProperties/OCGs"), 1);
    assert_eq!(layers("/OCProperties/D/OFF"), 0);
    assert_eq!(layers("/OCProperties/D/Order"), 1);
    assert_eq!(layers("/OCProperties/D/AS"), 1);

    // It goes with the page it says it is on.
    let options = Options::new().with("pages", "2");
    let ran = bench.run(ToolId::Extract, &[input], options).unwrap();
    assert!(fields(ran.only()).contains_key("salary"));
}
