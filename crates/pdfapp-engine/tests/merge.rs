mod common;
mod pictures;

use common::Bench;
use common::read::{bookmarks, dict, entry, field, fields, links, list, names, objects, verify};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Suffix, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, labels, numbered, open, rotations};
use qpdf::{QPdfObjectLike, QPdfObjectType, QPdfScalar, QPdfStream, StreamDecodeLevel};

const HELVETICA: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

fn merge(bench: &Bench, inputs: &[InputFile]) -> common::Ran {
    let ran = bench.run(ToolId::Merge, inputs, Options::new()).unwrap();
    verify(ran.only(), None);
    ran
}

fn page(index: usize) -> usize {
    PdfBuilder::page_number(index)
}

#[test]
fn pages_follow_the_order_of_the_files() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", numbered(2));
    let b = bench.file(
        "b.pdf",
        PdfBuilder::new().page(Page::new("x").rotate(90)).build(),
    );
    let ran = merge(&bench, &[b, a]);
    assert_eq!(ran.files[0].0, Suffix::Tool);
    assert_eq!(labels(ran.only(), None), ["x", "1", "2"]);
    assert_eq!(rotations(ran.only(), None), [90, 0, 0]);
    assert_eq!(ran.notices, []);
    assert_eq!(ran.progress.last(), Some(&(3, 3)));
}

#[test]
fn what_pages_inherit_stays_with_them() {
    let bench = Bench::new();
    let a = PdfBuilder::new()
        .inherited("/Rotate 90 /MediaBox [0 0 100 200] /CropBox [10 10 90 190]")
        .page(Page::new("small").no_size())
        .page(Page::new("own").rotate(180))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(rotations(ran.only(), None), [90, 180, 0]);
    let info = pdfapp_engine::inspect(&InputFile::new(ran.only())).unwrap();
    let sizes: Vec<_> = info
        .pages
        .iter()
        .map(|size| (size.width, size.height))
        .collect();
    assert_eq!(sizes, [(180.0, 80.0), (80.0, 180.0), (595.0, 842.0)]);
}

/// The same bytes that no compression can make smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 1u32;
    let next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    std::iter::repeat_with(next).take(len).collect()
}

const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 100 /Height 100 \
                     /BitsPerComponent 8 /ColorSpace /DeviceGray";

#[test]
fn a_shared_image_is_copied_once() {
    let bench = Bench::new();
    let file = |name: &str, inherited: bool| {
        let mut pdf = PdfBuilder::new();
        let image = pdf.stream(IMAGE, &noise(10_000));
        let resources = format!("/XObject << /Im {image} 0 R >>");
        if inherited {
            pdf = pdf.inherited(&format!("/Resources << {resources} >>"));
        }
        for n in 0..20 {
            let page = Page::new(n.to_string()).draw("/Im Do");
            pdf = pdf.page(page.entry(&format!("/Resources << {resources} >>")));
        }
        bench.file(name, pdf.build())
    };
    let ran = merge(&bench, &[file("a.pdf", false), file("b.pdf", true)]);
    let size = std::fs::metadata(ran.only()).unwrap().len();
    assert!((20_000..40_000).contains(&size), "{size}");
}

#[test]
fn a_file_can_be_there_twice() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", form("name"));
    let ran = merge(&bench, &[a.clone(), a]);
    assert_eq!(labels(ran.only(), None), ["f", "f"]);
    assert_eq!(
        fields(ran.only()),
        [("name".into(), vec![1]), ("name_2".into(), vec![2])].into()
    );
}

#[test]
fn images_become_pages() {
    let bench = Bench::new();
    let photo = pictures::jpeg_at(40, 20, 72);
    let png = pictures::interlaced(20, 40);
    let inputs = [
        bench.file("a.jpg", &photo),
        bench.file("b.pdf", with_links()),
        // The content counts, not the name.
        bench.file("c.pdf", &png),
    ];
    let ran = merge(&bench, &inputs);
    assert_eq!(ran.notices, []);
    assert_eq!(labels(ran.only(), None)[1..3], ["1", "2"]);
    assert_eq!(links(ran.only())[1][0], "3");
    // The same pages that the tool for images makes.
    let merged = InputFile::new(ran.only());
    for (image, page) in [(0, 0), (2, 3)] {
        let alone = bench
            .run(ToolId::ImagesToPdf, &inputs[image..=image], Options::new())
            .unwrap();
        let alone = common::draw(&InputFile::new(alone.only()), 0);
        assert!(alone.iter().any(|&byte| byte != 255), "an empty page");
        assert!(alone == common::draw(&merged, page), "page {page}");
    }
    // The photo is not compressed again.
    let bytes = std::fs::read(ran.only()).unwrap();
    assert!(bytes.windows(photo.len()).any(|part| part == photo));
}

#[test]
fn a_damaged_image_is_an_error() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", numbered(1));
    let photo = pictures::jpeg_at(40, 20, 72);
    let b = bench.file("b.jpg", &photo[..30]);
    let error = bench
        .run(ToolId::Merge, &[a, b], Options::new())
        .unwrap_err();
    assert_eq!(
        (error.code, error.input),
        (ErrorCode::DamagedImage, Some(1))
    );
}

// Bookmarks and links.

/// A document of three pages with bookmarks to all of them in every way there is.
fn with_bookmarks(name: &str) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let numbers: Vec<usize> = (0..5).map(|n| 4 + 2 * n).collect();
    let [top, direct, named, old, web] = numbers[..] else {
        unreachable!()
    };
    let (p1, p2, p3) = (page(0), page(1), page(2));
    assert_eq!(
        pdf.object(format!(
            "<< /Type /Outlines /First {direct} 0 R /Last {web} 0 R /Count 3 >>"
        )),
        top
    );
    pdf.object(format!(
        "<< /Title ({name} direct) /Parent {top} 0 R /Next {old} 0 R /Dest [{p1} 0 R /Fit] \
         /First {named} 0 R /Last {named} 0 R /Count -1 /F 2 /C [1 0 0] >>"
    ));
    pdf.object(format!(
        "<< /Title ({name} named) /Parent {direct} 0 R /A << /S /GoTo /D (two) >> >>"
    ));
    pdf.object(format!(
        "<< /Title ({name} old) /Parent {top} 0 R /Prev {direct} 0 R /Next {web} 0 R \
         /Dest /three >>"
    ));
    pdf.object(format!(
        "<< /Title ({name} web) /Parent {top} 0 R /Prev {old} 0 R \
         /A << /S /URI /URI (https://example.org) >> >>"
    ));
    pdf.numbered(3)
        .catalog(&format!(
            "/Outlines {top} 0 R /Dests << /three [{p3} 0 R /XYZ 0 800 null] >> \
             /Names << /Dests << /Names [(two) << /D [{p2} 0 R /FitH 5] >>] >> >>"
        ))
        .build()
}

#[test]
fn bookmarks_of_every_file_are_kept_in_order() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", with_bookmarks("A"));
    let b = bench.file("b.pdf", with_bookmarks("B"));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(
        bookmarks(ran.only(), None),
        [
            "A direct > 1",
            "  A named > 2",
            "A old > 3",
            "A web > https://example.org",
            "B direct > 4",
            "  B named > 5",
            "B old > 6",
            "B web > https://example.org",
        ]
    );
    assert_eq!(ran.notices, []);
    let pdf = open(ran.only(), None);
    let first = entry(&pdf, "/Outlines/First").and_then(dict).unwrap();
    assert_eq!(QPdfScalar::from(first.get("/F").unwrap()).as_i64(), 2);
    assert_eq!(list(first.get("/C")).len(), 3);
    assert_eq!(QPdfScalar::from(first.get("/Count").unwrap()).as_i64(), -1);
    let place = list(first.get("/Dest"));
    assert_eq!(place[1].as_name(), "/Fit");
}

fn link(goal: &str) -> String {
    format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] {goal} >>")
}

/// Two pages; the first has links to the second.
fn with_links() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let (p1, p2) = (page(0), page(1));
    let goals = [
        format!("/P {p1} 0 R /Dest [{p2} 0 R /Fit]"),
        "/Dest (place)".into(),
        "/Dest /old".into(),
        format!("/A << /S /GoTo /D [{p2} 0 R /XYZ 1.5 -2 null] >>"),
        "/A << /S /GoTo /D (place) >>".into(),
        "/A << /S /URI /URI (https://example.org) >>".into(),
        // Page numbers are for other files, but readers follow them.
        "/Dest [1 /Fit]".into(),
        // Written as a name and defined as a string.
        "/Dest /place".into(),
    ];
    let annotations: Vec<String> = goals
        .iter()
        .map(|goal| format!("{} 0 R", pdf.object(link(goal))))
        .collect();
    let annotations = annotations.join(" ");
    pdf.page(Page::new("1").entry(&format!("/Annots [{annotations}]")))
        .page(Page::new("2"))
        .catalog(&format!(
            "/Dests << /old [{p2} 0 R /Fit] >> /Names << /Dests << /Kids [\
             << /Limits [(place) (place)] /Names [(place) [{p2} 0 R /Fit]] >>] >> >>"
        ))
        .build()
}

#[test]
fn links_go_to_the_pages_of_their_file() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", with_links());
    let b = bench.file("b.pdf", with_links());
    let ran = merge(&bench, &[a, b]);
    let web = "https://example.org";
    assert_eq!(
        links(ran.only()),
        [
            vec!["2", "place=2", "/old=2", "2", "place=2", web, "2", "2"],
            vec![],
            vec![
                "4",
                "place_2=4",
                "/old_2=4",
                "4",
                "place_2=4",
                web,
                "4",
                "4"
            ],
            vec![],
        ]
    );
    assert_eq!(ran.notices, []);
    // The exact position on the page.
    let pdf = open(ran.only(), None);
    let links = list(pdf.get_page(0).unwrap().get("/Annots"));
    let action = dict(links[3].clone()).unwrap().get("/A").and_then(dict);
    let place = action.unwrap().get("/D").unwrap().to_string();
    assert!(place.ends_with("/XYZ 1.5 -2 null ]"), "{place}");
}

#[test]
fn a_link_to_a_name_that_does_not_exist_is_removed() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let annotation = pdf.object(link("/Dest (place)"));
    let page = Page::new("1").entry(&format!("/Annots [{annotation} 0 R]"));
    let a = bench.file("a.pdf", pdf.page(page).build());
    // Otherwise it would go to the place of the other file.
    let b = bench.file("b.pdf", with_links());
    let ran = merge(&bench, &[a, b]);
    assert!(links(ran.only())[0].is_empty());
    // It was already broken: nothing was lost.
    assert_eq!(ran.notices, []);
}

#[test]
fn many_named_places_are_written_in_a_tree() {
    let bench = Bench::new();
    let names_of = |prefix: &str| {
        let all: String = (0..200)
            .map(|n| format!("({prefix}{n:03}) [{} 0 R /Fit] ", page(0)))
            .collect();
        PdfBuilder::new()
            .numbered(1)
            .catalog(&format!("/Names << /Dests << /Names [{all}] >> >>"))
            .build()
    };
    let a = bench.file("a.pdf", names_of("a"));
    let b = bench.file("b.pdf", names_of("b"));
    let ran = merge(&bench, &[b, a]);
    let pdf = open(ran.only(), None);
    assert_eq!(names(&pdf, "/Dests").len(), 400);
}

// Forms.

fn text_field(name: &str, more: &str) -> String {
    format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V (value of {name}) \
         /Rect [0 0 99 20] {more} >>"
    )
}

/// One page, "f", with a text field.
fn form(name: &str) -> Vec<u8> {
    form_with(name, "", "/DA (/Helv 0 Tf 0 g)", HELVETICA)
}

fn form_with(name: &str, field: &str, form: &str, font: &str) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let field = pdf.object(text_field(name, field));
    let font = pdf.object(font);
    pdf.page(Page::new("f").entry(&format!("/Annots [{field} 0 R]")))
        .catalog(&format!(
            "/AcroForm << /Fields [{field} 0 R] /DR << /Font << /Helv {font} 0 R >> >> {form} >>"
        ))
        .build()
}

#[test]
fn fields_with_different_names_stay_as_they_are() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", form("a"));
    let b = bench.file("b.pdf", form("b"));
    let c = bench.file("c.pdf", numbered(1));
    let ran = merge(&bench, &[a, b, c]);
    assert_eq!(
        fields(ran.only()),
        [("a".into(), vec![1]), ("b".into(), vec![2])].into()
    );
    assert_eq!(ran.notices, []);
    let pdf = open(ran.only(), None);
    assert_eq!(
        field(&pdf, "b").get("/V").unwrap().as_string(),
        "value of b"
    );
    // The same font: one is enough.
    let fonts = entry(&pdf, "/AcroForm/DR/Font").and_then(dict).unwrap();
    assert_eq!(fonts.keys(), ["/Helv"]);
    assert!(field(&pdf, "b").get("/DA").is_none());
}

#[test]
fn fields_with_the_same_name_are_renamed() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", form("a"));
    // The first free name is already used in the same file.
    let mut pdf = PdfBuilder::new();
    let one = pdf.object(text_field("a", ""));
    let two = pdf.object(text_field("a_2", ""));
    let script = "(this.getField('a_2'))";
    let button = pdf.object(format!(
        "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (clear) /Rect [0 0 9 9] \
         /A << /S /ResetForm /Fields [(a) {two} 0 R (other)] \
         /Next << /S /JavaScript /JS {script} >> >> >>"
    ));
    let all = format!("{one} 0 R {two} 0 R {button} 0 R");
    let b = pdf
        .page(Page::new("b").entry(&format!("/Annots [{all}]")))
        .catalog(&format!("/AcroForm << /Fields [{all}] /CO [{two} 0 R] >>"))
        .build();
    let b = bench.file("b.pdf", b);
    let ran = merge(&bench, &[a, b]);
    let names: Vec<String> = fields(ran.only()).into_keys().collect();
    assert_eq!(names, ["a", "a_2", "a_3", "clear"]);
    assert_eq!(ran.notices, [Notice::FieldsRenamed(1)]);

    let pdf = open(ran.only(), None);
    assert_eq!(
        field(&pdf, "a_3").get("/V").unwrap().as_string(),
        "value of a"
    );
    let action = field(&pdf, "clear").get("/A").and_then(dict).unwrap();
    let cleared = list(action.get("/Fields"));
    assert_eq!(cleared[0].as_string(), "a_3");
    assert_eq!(cleared[1].get_id(), field(&pdf, "a_2").get_id());
    assert_eq!(cleared[2].as_string(), "other");
    assert!(action.get("/Next").is_some());
    let order = list(entry(&pdf, "/AcroForm/CO"));
    assert_eq!(order.len(), 1);
    assert_eq!(order[0].get_id(), field(&pdf, "a_2").get_id());
}

#[test]
fn groups_of_fields_are_renamed_as_a_whole() {
    let bench = Bench::new();
    let group = || {
        let mut pdf = PdfBuilder::new();
        let (top, one, two) = (4, 6, 8);
        pdf.object(format!(
            "<< /T (address) /Kids [{one} 0 R {two} 0 R] /FT /Tx >>"
        ));
        for name in ["street", "town"] {
            pdf.object(format!(
                "<< /Subtype /Widget /T ({name}) /Parent {top} 0 R /Rect [0 0 9 9] >>"
            ));
        }
        pdf.page(Page::new("g").entry(&format!("/Annots [{one} 0 R {two} 0 R]")))
            .catalog(&format!("/AcroForm << /Fields [{top} 0 R] >>"))
            .build()
    };
    let a = bench.file("a.pdf", group());
    let b = bench.file("b.pdf", group());
    let ran = merge(&bench, &[a, b]);
    let names: Vec<String> = fields(ran.only()).into_keys().collect();
    assert_eq!(
        names,
        [
            "address.street",
            "address.town",
            "address_2.street",
            "address_2.town"
        ]
    );
    assert_eq!(ran.notices, [Notice::FieldsRenamed(2)]);
}

#[test]
fn each_field_keeps_its_font_and_its_defaults() {
    let bench = Bench::new();
    let times = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>";
    let a = bench.file("a.pdf", form("a"));
    let b = bench.file(
        "b.pdf",
        form_with(
            "b",
            "",
            "/DA (/Helv 9 Tf 1 g) /Q 2 /NeedAppearances true",
            times,
        ),
    );
    let c = bench.file(
        "c.pdf",
        form_with("c", "/DA (/Helv 7 Tf)", "/XFA (old)", times),
    );
    let ran = merge(&bench, &[a, b, c]);
    assert_eq!(ran.notices, [Notice::XfaRemoved]);
    let pdf = open(ran.only(), None);
    let form = entry(&pdf, "/AcroForm").and_then(dict).unwrap();
    assert!(form.get("/XFA").is_none());
    assert!(form.get("/NeedAppearances").unwrap().as_bool());
    assert_eq!(form.get("/DA").unwrap().as_string(), "/Helv 0 Tf 0 g");
    let font = |field_name: &str| {
        let text = field(&pdf, field_name).get("/DA").unwrap().as_string();
        let name = text.split(' ').next().unwrap().to_owned();
        let font = entry(&pdf, &format!("/AcroForm/DR/Font{name}")).unwrap();
        (
            dict(font).unwrap().get("/BaseFont").unwrap().as_name(),
            text,
        )
    };
    assert!(field(&pdf, "a").get("/DA").is_none());
    let (name, text) = font("b");
    assert_eq!(name, "/Times-Roman");
    assert!(text.ends_with(" 9 Tf 1 g"));
    assert_eq!(
        QPdfScalar::from(field(&pdf, "b").get("/Q").unwrap()).as_i64(),
        2
    );
    let (name, text) = font("c");
    assert_eq!(name, "/Times-Roman");
    assert!(text.ends_with(" 7 Tf"));
}

#[test]
fn fields_missing_from_the_list_or_without_a_place_are_kept() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let forgotten = pdf.object(text_field("forgotten", ""));
    let hidden = pdf.object("<< /FT /Tx /T (hidden) /V (x) >>");
    let page = Page::new("1").entry(&format!("/Annots [{forgotten} 0 R]"));
    let a = pdf
        .page(page)
        .catalog(&format!("/AcroForm << /Fields [{hidden} 0 R] >>"))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(
        fields(ran.only()),
        [("forgotten".into(), vec![1]), ("hidden".into(), vec![])].into()
    );
}

#[test]
fn a_part_of_a_field_in_the_list_keeps_what_its_parent_says() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    // The parent is in no list, and does not know its kids.
    let parent = pdf.object("<< /FT /Tx /T (parent) /V (x) >>");
    let kid = pdf.object(format!(
        "<< /Subtype /Widget /Rect [0 0 9 9] /Parent {parent} 0 R >>"
    ));
    let a = pdf
        .page(Page::new("1").entry(&format!("/Annots [{kid} 0 R]")))
        .catalog(&format!("/AcroForm << /Fields [{kid} 0 R] >>"))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(fields(ran.only()), [("parent".into(), vec![1])].into());
}

#[test]
fn a_field_with_a_wrong_parent_is_kept() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    // The number of the page tree.
    let field = pdf.object(text_field("a", "/Parent 2 0 R"));
    let a = pdf
        .page(Page::new("1").entry(&format!("/Annots [{field} 0 R]")))
        .catalog("/AcroForm << /Fields [2 0 R 1 0 R] >>")
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", form("b"));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(
        fields(ran.only()),
        [("a".into(), vec![1]), ("b".into(), vec![2])].into()
    );
}

#[test]
fn a_parent_with_a_type_of_its_own_is_still_a_field() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let parent = pdf.object("<< /Type /Field /FT /Tx /T (total) /V (12) /Kids [6 0 R] >>");
    let kid = pdf.object(format!(
        "<< /Subtype /Widget /Rect [0 0 9 9] /Parent {parent} 0 R >>"
    ));
    let a = pdf
        .page(Page::new("1").entry(&format!("/Annots [{kid} 0 R]")))
        .catalog(&format!("/AcroForm << /Fields [{parent} 0 R] >>"))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(fields(ran.only()), [("total".into(), vec![1])].into());
    let pdf = open(ran.only(), None);
    let total = field(&pdf, "total");
    assert_eq!(total.get("/V").unwrap().as_string(), "12");
}

/// `a`, `b` and their sum, with the script written in two ways.
fn with_total(total: &str) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let script = pdf.stream("", b"AFSimple_Calculate('SUM', new Array('a', 'b'));");
    let sum = format!(
        "/AA << /C << /S /JavaScript /JS {script} 0 R >> /F << /S /JavaScript /JS (AFNumber_Format\\(2\\)) >> >>"
    );
    let other = "/AA << /C << /S /JavaScript /JS (AFSimple_Calculate\\('SUM', 'ab, ba'\\)) >> >>";
    let all: Vec<String> = [("a", ""), ("b", ""), (total, &sum), ("free", other)]
        .iter()
        .map(|(name, more)| format!("{} 0 R", pdf.object(text_field(name, more))))
        .collect();
    let fields = all.join(" ");
    pdf.page(Page::new("t").entry(&format!("/Annots [{fields}]")))
        .catalog(&format!(
            "/AcroForm << /Fields [{fields}] /CO [{} {}] >>",
            all[2], all[3]
        ))
        .build()
}

#[test]
fn a_sum_does_not_use_the_fields_of_another_file() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", form("a"));
    // The sum keeps its name, but one of the fields it adds does not.
    let b = bench.file("b.pdf", with_total("total"));
    let ran = merge(&bench, &[a, b.clone()]);
    assert_eq!(
        ran.notices,
        [Notice::FieldsRenamed(1), Notice::CalculationsRemoved(1)]
    );
    let pdf = open(ran.only(), None);
    let total = field(&pdf, "total");
    assert_eq!(total.get("/V").unwrap().as_string(), "value of total");
    let events = dict(total.get("/AA").unwrap()).unwrap();
    assert_eq!(events.keys(), ["/F"]);
    // This one only adds fields that are not renamed.
    let free = field(&pdf, "free");
    assert!(dict(free.get("/AA").unwrap()).unwrap().has("/C"));
    let order = list(entry(&pdf, "/AcroForm/CO"));
    assert_eq!(order.len(), 1);
    assert_eq!(order[0].get_id(), free.get_id());

    // Both sums, with the same name: the first one goes on working.
    let ran = merge(&bench, &[b.clone(), b]);
    assert_eq!(
        ran.notices,
        [Notice::FieldsRenamed(4), Notice::CalculationsRemoved(2)]
    );
    let pdf = open(ran.only(), None);
    assert!(
        dict(field(&pdf, "total").get("/AA").unwrap())
            .unwrap()
            .has("/C")
    );
    assert!(
        !dict(field(&pdf, "total_2").get("/AA").unwrap())
            .unwrap()
            .has("/C")
    );
    assert_eq!(list(entry(&pdf, "/AcroForm/CO")).len(), 2);
}

#[test]
fn fonts_with_names_that_are_not_text_are_kept() {
    let bench = Bench::new();
    let file = |name: &str, font: &str| {
        let mut pdf = PdfBuilder::new();
        let field = pdf.object(text_field(name, "/DA (/F\\351 9 Tf)"));
        let font = pdf.object(font);
        pdf.page(Page::new("f").entry(&format!("/Annots [{field} 0 R]")))
            .catalog(&format!(
                "/AcroForm << /Fields [{field} 0 R] /DR << /Font << /F#E9 {font} 0 R >> >> >>"
            ))
            .build()
    };
    let a = bench.file("a.pdf", file("a", HELVETICA));
    let times = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>";
    let b = bench.file("b.pdf", file("b", times));
    let plain = bench.file("c.pdf", numbered(1));
    let ran = merge(&bench, &[a.clone(), plain]);
    let pdf = open(ran.only(), None);
    let fonts = entry(&pdf, "/AcroForm/DR/Font").and_then(dict).unwrap();
    assert_eq!(fonts.keys().len(), 1);

    let ran = merge(&bench, &[a, b]);
    let pdf = open(ran.only(), None);
    for (name, font) in [("a", "/Helvetica"), ("b", "/Times-Roman")] {
        let own = dict(field(&pdf, name).get("/DR").unwrap()).unwrap();
        let fonts = dict(own.get("/Font").unwrap()).unwrap().to_string();
        assert!(fonts.starts_with("<< /F#e9 "), "{fonts}");
        let number = fonts.split(' ').nth(2).unwrap().parse().unwrap();
        let found = pdf.get_object_by_id(number, 0).and_then(dict).unwrap();
        assert_eq!(found.get("/BaseFont").unwrap().as_name(), font);
    }
}

#[test]
fn a_form_that_only_adobe_can_show_is_refused() {
    let bench = Bench::new();
    let plain = bench.file("a.pdf", numbered(1));
    let refused = [
        ("/NeedsRendering true", 1),
        ("/NeedsRendering true", 2),
        ("", 1),
    ];
    for (more, pages) in refused {
        let form = format!("/AcroForm << /Fields [] /XFA (x) >> {more}");
        let pdf = PdfBuilder::new().numbered(pages).catalog(&form).build();
        let b = bench.file("b.pdf", pdf);
        let error = bench
            .run(ToolId::Merge, &[plain.clone(), b], Options::new())
            .unwrap_err();
        assert_eq!(
            (error.code, error.input),
            (ErrorCode::UnsupportedForm, Some(1))
        );
    }
    // Real pages without fields.
    let form = "/AcroForm << /Fields [] /XFA (x) >>";
    let b = bench.file("b.pdf", PdfBuilder::new().numbered(2).catalog(form).build());
    assert_eq!(merge(&bench, &[plain, b]).notices, [Notice::XfaRemoved]);
}

// The rest of the document.

#[test]
fn layers_of_every_file_are_kept() {
    let bench = Bench::new();
    let file = |name: &str, base: &str| {
        let mut pdf = PdfBuilder::new();
        let shown = pdf.object(format!("<< /Type /OCG /Name ({name} shown) >>"));
        let hidden = pdf.object(format!("<< /Type /OCG /Name ({name} hidden) >>"));
        let settings = if base == "ON" {
            format!("/OFF [{hidden} 0 R]")
        } else {
            format!("/BaseState /OFF /ON [{shown} 0 R]")
        };
        let page = Page::new(name)
            .entry(&format!(
                "/Resources << /Properties << /L {hidden} 0 R >> >>"
            ))
            .draw("/OC /L BDC EMC");
        let layers = format!("{shown} 0 R {hidden} 0 R");
        let pdf = pdf.page(page).catalog(&format!(
            "/OCProperties << /OCGs [{layers}] /D << /Order [{layers}] {settings} >> >>"
        ));
        bench.file(&format!("{name}.pdf"), pdf.build())
    };
    let inputs = [
        file("a", "ON"),
        file("b", "OFF"),
        bench.file("c.pdf", numbered(1)),
    ];
    let ran = merge(&bench, &inputs);
    let pdf = open(ran.only(), None);
    let titles = |path: &str| -> Vec<String> {
        list(entry(&pdf, path))
            .into_iter()
            .map(|layer| dict(layer).unwrap().get("/Name").unwrap().as_string())
            .collect()
    };
    let all = ["a shown", "a hidden", "b shown", "b hidden"];
    assert_eq!(titles("/OCProperties/OCGs"), all);
    assert_eq!(titles("/OCProperties/D/Order"), all);
    assert_eq!(titles("/OCProperties/D/OFF"), ["a hidden", "b hidden"]);
    // The layer in the page is the same object.
    let page = pdf.get_page(0).unwrap();
    let resources = dict(page.get("/Resources").unwrap()).unwrap();
    let used = dict(resources.get("/Properties").unwrap()).unwrap();
    let hidden = &list(entry(&pdf, "/OCProperties/D/OFF"))[0];
    assert_eq!(used.get("/L").unwrap().get_id(), hidden.get_id());
}

#[test]
fn the_first_file_gives_title_and_language() {
    let bench = Bench::new();
    let file = |name: &str| {
        let mut pdf = PdfBuilder::new();
        let info = pdf.object(format!("<< /Title ({name}) >>"));
        let xmp = pdf.stream("/Type /Metadata /Subtype /XML", name.as_bytes());
        let pdf = pdf
            .numbered(1)
            .trailer(&format!("/Info {info} 0 R"))
            .catalog(&format!("/Lang ({name}) /Metadata {xmp} 0 R"));
        bench.file(&format!("{name}.pdf"), pdf.build())
    };
    let ran = merge(&bench, &[file("first"), file("second")]);
    let pdf = open(ran.only(), None);
    let info = pdf.get_trailer().unwrap().get("/Info").and_then(dict);
    assert_eq!(info.unwrap().get("/Title").unwrap().as_string(), "first");
    assert_eq!(entry(&pdf, "/Lang").unwrap().as_string(), "first");
    let xmp = QPdfStream::from(entry(&pdf, "/Metadata").unwrap());
    let xmp = xmp.get_data(StreamDecodeLevel::Generalized).unwrap();
    assert_eq!(&*xmp, b"first");
}

#[test]
fn page_numbers_attached_files_and_scripts_are_kept() {
    let bench = Bench::new();
    let file = |name: &str, labels: &str| {
        let mut pdf = PdfBuilder::new();
        let data = pdf.stream("/Type /EmbeddedFile", name.as_bytes());
        let pdf = pdf.numbered(3).catalog(&format!(
            "{labels} /Names << /EmbeddedFiles << /Names [(data.txt) << /Type /Filespec \
             /F (data.txt) /EF << /F {data} 0 R >> >>] >> /JavaScript << /Names [(init) \
             << /S /JavaScript /JS ({name}) >>] >> >>"
        ));
        bench.file(&format!("{name}.pdf"), pdf.build())
    };
    let a = file(
        "a",
        "/PageLabels << /Nums [0 << /S /r >> 2 << /S /D /P (A-) >>] >>",
    );
    let b = file("b", "");
    let ran = merge(&bench, &[a, b]);
    let pdf = open(ran.only(), None);
    let labels: Vec<String> = list(entry(&pdf, "/PageLabels/Nums"))
        .iter()
        .map(|item| item.to_string())
        .collect();
    assert_eq!(
        labels,
        [
            "0",
            "<< /S /r >>",
            "2",
            "<< /P (A-) /S /D >>",
            "3",
            "<< /S /D >>"
        ]
    );
    for (tree, expected) in [
        ("/EmbeddedFiles", ["data.txt", "data.txt_2"]),
        ("/JavaScript", ["init", "init_2"]),
    ] {
        let found: Vec<String> = names(&pdf, tree).into_keys().collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn what_is_lost_is_told() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let tags = pdf.object("<< /Type /StructTreeRoot >>");
    let xmp = pdf.stream(
        "/Type /Metadata /Subtype /XML",
        b"<x><pdfaid:part>1</pdfaid:part><title>T</title></x>",
    );
    let signature = pdf.object("<< /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >>");
    let field = pdf.object(format!(
        "<< /Subtype /Widget /FT /Sig /T (s) /V {signature} 0 R /Rect [0 0 9 9] >>"
    ));
    let page = Page::new("1").entry(&format!("/StructParents 0 /Annots [{field} 0 R]"));
    let a = pdf
        .page(page)
        .catalog(&format!(
            "/StructTreeRoot {tags} 0 R /MarkInfo << /Marked true >> /Metadata {xmp} 0 R \
             /AcroForm << /SigFlags 3 /Fields [{field} 0 R] >>"
        ))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(
        ran.notices,
        [
            Notice::SignatureInvalidated,
            Notice::PdfaLost,
            Notice::TagsLost
        ]
    );
    // The result does not pretend to have them.
    let info = pdfapp_engine::inspect(&InputFile::new(ran.only())).unwrap();
    assert!(!info.signed && !info.pdfa && !info.tagged);
    let pdf = open(ran.only(), None);
    let xmp = QPdfStream::from(entry(&pdf, "/Metadata").unwrap());
    let xmp = xmp.get_data(StreamDecodeLevel::Generalized).unwrap();
    assert_eq!(&*xmp, b"<x><title>T</title></x>");
    assert_eq!(fields(ran.only()), [("s".into(), vec![1])].into());
}

#[test]
fn damaged_trees_do_not_loop() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    // Bookmarks, fields and names that contain themselves.
    let item = pdf.object("<< /Title (again) /Next 4 0 R /First 4 0 R >>");
    let field = pdf.object("<< /T (loop) /Kids [6 0 R] /Parent 6 0 R >>");
    let tree = pdf.object("<< /Kids [8 0 R] >>");
    let widget = pdf.object("<< /Subtype /Widget /T (w) /Rect [0 0 9 9] /Parent 10 0 R >>");
    let action = pdf.object("<< /S /JavaScript /JS (x) /Next 12 0 R >>");
    let button = pdf.object(link(&format!("/A {action} 0 R")));
    let a = pdf
        .page(Page::new("1").entry(&format!("/Annots [{widget} 0 R {button} 0 R 99 0 R 5]")))
        .catalog(&format!(
            "/Outlines << /First {item} 0 R >> /AcroForm << /Fields [{field} 0 R 7] >> \
             /Names << /Dests {tree} 0 R >> /PageLabels {tree} 0 R"
        ))
        .build();
    let a = bench.file("a.pdf", a);
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[a, b]);
    assert_eq!(labels(ran.only(), None), ["1", "1"]);
    assert_eq!(bookmarks(ran.only(), None), ["again > -"]);
}

// Passwords.

#[test]
fn a_protected_file_gives_a_result_without_password() {
    let bench = Bench::new();
    let bytes = encrypt(&with_bookmarks("A"), "user", "owner", Permissions::None);
    let a = bench.file("a.pdf", bytes).with_password("user");
    let b = bench.file("b.pdf", numbered(1));
    let ran = merge(&bench, &[b.clone(), a.clone()]);
    assert_eq!(ran.notices, [Notice::PasswordRemoved]);
    assert!(!open(ran.only(), None).is_encrypted());
    assert_eq!(labels(ran.only(), None), ["1", "1", "2", "3"]);

    // Also when the protected one is the first.
    let ran = merge(&bench, &[a, b]);
    assert!(!open(ran.only(), None).is_encrypted());
}

#[test]
fn removed_restrictions_are_told() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(1), "", "owner", Permissions::None);
    let a = bench.file("a.pdf", bytes);
    let b = bench.file("b.pdf", numbered(1));
    for a in [a.clone(), a.with_password("owner")] {
        let ran = merge(&bench, &[a, b.clone()]);
        assert_eq!(ran.notices, [Notice::RestrictionsRemoved]);
        assert!(!open(ran.only(), None).is_encrypted());
    }
}

#[test]
fn the_result_can_have_a_new_password() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(1), "user", "owner", Permissions::All);
    let a = bench.file("a.pdf", bytes).with_password("user");
    let b = bench.file("b.pdf", numbered(2));
    let options = Options::new().with("new-password", pdfapp_core::Secret::new("new"));
    let ran = bench.run(ToolId::Merge, &[a, b], options).unwrap();
    assert_eq!(ran.notices, []);
    verify(ran.only(), Some("new"));
    assert_eq!(labels(ran.only(), Some("new")), ["1", "1", "2"]);
    for password in [None, Some("user"), Some("owner")] {
        let mut file = InputFile::new(ran.only());
        if let Some(password) = password {
            file = file.with_password(password);
        }
        assert!(pdfapp_engine::inspect(&file).is_err());
    }
}

#[test]
fn the_new_password_is_prepared_like_the_standard_says() {
    let bench = Bench::new();
    let inputs = [
        bench.file("a.pdf", numbered(1)),
        bench.file("b.pdf", numbered(1)),
    ];
    let run = |password: &str| {
        let options = Options::new().with("new-password", pdfapp_core::Secret::new(password));
        bench.run(ToolId::Merge, &inputs, options)
    };
    // A space that cannot be told from the normal one.
    let ran = run("a\u{a0}b").unwrap();
    verify(ran.only(), Some("a b"));
    assert!(run(&"x".repeat(200)).is_err());
}

#[test]
fn an_error_says_which_file_it_is_about() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", numbered(1));
    let run = |b: InputFile| {
        let error = bench
            .run(ToolId::Merge, &[a.clone(), b], Options::new())
            .unwrap_err();
        assert_eq!(error.input, Some(1));
        error.code
    };
    assert_eq!(run(bench.file("b.pdf", "hello")), ErrorCode::NotAPdf);
    let bytes = encrypt(&numbered(1), "secret", "owner", Permissions::All);
    let b = bench.file("b.pdf", bytes);
    assert_eq!(run(b.clone()), ErrorCode::PasswordRequired);
    assert_eq!(run(b.with_password("wrong")), ErrorCode::WrongPassword);
}

#[test]
fn nothing_is_left_of_what_was_not_copied() {
    let bench = Bench::new();
    // Articles lead from page to page, and private data to anything.
    let mut pdf = PdfBuilder::new();
    let bead = pdf.object(format!("<< /Type /Bead /P {} 0 R /N 4 0 R >>", page(1)));
    let page = Page::new("1").entry(&format!("/B [{bead} 0 R]"));
    let a = pdf
        .page(page)
        .page(Page::new("2"))
        .catalog(&format!("/Threads [<< /F {bead} 0 R >>]"))
        .build();
    let a = bench.file("a.pdf", a);
    let ran = merge(&bench, &[a.clone(), a]);
    let pdf = open(ran.only(), None);
    let beads = objects(&pdf).into_iter().filter(|object| {
        object.get_type() == QPdfObjectType::Dictionary && object.to_string().contains("/Bead")
    });
    assert_eq!(beads.count(), 0);
}

#[test]
fn a_photo_among_the_files_leaves_its_private_notes_behind() {
    let bench = Bench::new();
    let plain = pictures::jpeg_at(40, 20, 72);
    let (photo, expected) = pictures::with_private_notes(&plain, 1);
    let inputs = [bench.file("a.pdf", numbered(1)), bench.file("b.jpg", photo)];
    let ran = bench.run(ToolId::Merge, &inputs, Options::new()).unwrap();
    let bytes = std::fs::read(ran.only()).unwrap();
    assert!(!bytes.windows(6).any(|part| part == b"secret"));
    assert!(bytes.windows(expected.len()).any(|part| part == expected));
}
