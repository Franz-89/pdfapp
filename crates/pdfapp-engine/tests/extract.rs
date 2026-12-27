mod common;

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

    // With all the pages, the attached file is still there.
    let ran = extract(&bench, input, "50,1-49");
    let pdf = open(ran.only(), None);
    assert!(entry(&pdf, "/OpenAction").is_some());
    assert_eq!(names(&pdf, "/EmbeddedFiles").len(), 1);
}
