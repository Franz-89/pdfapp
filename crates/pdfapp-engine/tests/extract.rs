mod common;
mod pictures;

use common::Bench;
use common::read::{dict, entry, fields, links, list, names, verify};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Suffix, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, labels, numbered, open};
use qpdf::{QPdfObjectLike, QPdfObjectType, QPdfStream};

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
    let file = |category: &str| {
        let mut pdf = PdfBuilder::new();
        let square = pdf.stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 99 99]",
            b"0 0 99 99 re f",
        );
        let times = pdf.object("<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>");
        let unused = pdf.stream(PHOTO, &photo(2));
        let (lists, content) = match category {
            "/Font" => (
                format!(
                    "/Font << /#CB#CE#CC#E5 {times} 0 R /F1 3 0 R >> \
                     /XObject << /Im {unused} 0 R >>"
                ),
                "BT /#CB#CE#CC#E5 48 Tf 200 400 Td (text) Tj ET",
            ),
            _ => (
                format!("/XObject << /#CB#CE#CC#E5 {square} 0 R /Im {unused} 0 R >>"),
                "q 1 0 0 1 200 400 cm /#CB#CE#CC#E5 Do Q",
            ),
        };
        let page = Page::new("1")
            .entry(&format!("/Resources << {lists} >>"))
            .draw(content);
        bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build())
    };
    for (category, keeps_all) in [("/Font", false), ("/XObject", true)] {
        let input = file(category);
        let ran = extract(&bench, input.clone(), "1");
        let drawn = common::draw(&input, 0);
        assert_eq!(common::draw(&InputFile::new(ran.only()), 0), drawn);
        assert_ne!(common::draw(&input, 1), drawn);
        // What such a drawing needs cannot be known: then everything stays.
        assert_eq!(has_photo(ran.only(), 2), keeps_all, "{category}");
    }
}

/// Which of the photos from 1 to 5 are in a file.
fn photos(path: &std::path::Path) -> Vec<u16> {
    (1..=5).filter(|&n| has_photo(path, n)).collect()
}

/// Checks that pages look the same in the result, and that they are not empty.
#[track_caller]
fn assert_same_look(ran: &common::Ran, input: &InputFile, pages: &[u32]) {
    let empty = common::draw(&InputFile::new(empty_page().path()), 0);
    for (position, &page) in (0..).zip(pages) {
        let original = common::draw(input, page);
        assert!(original != empty, "page {page} draws nothing");
        let result = common::draw(&InputFile::new(ran.only()), position);
        assert!(result == original, "page {page} looks different");
    }
}

/// A page with only the label "x".
fn empty_page() -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), PdfBuilder::new().page(Page::new("x")).build()).unwrap();
    file
}

const FORM: &str = "/Type /XObject /Subtype /Form /BBox [0 0 600 800]";

/// Adds the photos from 1 to 5 and returns their list, `/Im1` to `/Im5`.
fn add_photos(pdf: &mut PdfBuilder) -> String {
    (1..=5)
        .map(|n| format!("/Im{n} {} 0 R ", pdf.stream(PHOTO, &photo(n))))
        .collect()
}

#[test]
fn images_of_a_soft_mask_are_kept() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let list = add_photos(&mut pdf);
    // Without a list of its own: the image is in that of the page.
    let mask = pdf.stream(
        &format!("{FORM} /Group << /S /Transparency /CS /DeviceRGB >>"),
        b"q 300 0 0 300 100 200 cm /Im2 Do Q",
    );
    let state = format!("<< /SMask << /Type /Mask /S /Luminosity /G {mask} 0 R >> >>");
    let page = Page::new("x")
        .entry(&format!(
            "/Resources << /XObject << {list} >> /ExtGState << /GS {state} >> >>"
        ))
        .draw("q /GS gs 1 0 0 rg 0 0 600 800 re f Q");
    let input = bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build());
    let ran = extract(&bench, input.clone(), "1");
    assert_same_look(&ran, &input, &[0]);
    assert_eq!(photos(ran.only()), [2]);
}

#[test]
fn a_drawing_can_use_the_list_of_the_page_too() {
    let bench = Bench::new();
    let own_lists = [
        ("", false),
        ("/Resources << >>", true),
        ("/Resources << /ProcSet [/PDF] >>", true),
        ("/Resources << /XObject << >> >>", false),
    ];
    for (own, is_drawn) in own_lists {
        let mut pdf = PdfBuilder::new();
        let list = add_photos(&mut pdf);
        let inner = pdf.stream(
            &format!("{FORM} {own}"),
            b"q 300 0 0 300 100 200 cm /Im3 Do Q",
        );
        // This one finds the inner drawing in its own list, and nothing else.
        let outer = pdf.stream(
            &format!("{FORM} /Resources << /XObject << /In {inner} 0 R >> >>"),
            b"/In Do",
        );
        let page = Page::new("x")
            .entry(&format!(
                "/Resources << /XObject << {list} /Out {outer} 0 R >> >>"
            ))
            .draw("/Out Do");
        let input = bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build());
        let ran = extract(&bench, input.clone(), "1");
        assert_eq!(photos(ran.only()), [3], "{own}");
        // PDFium does not look in the list of the page in every case, but others do.
        if is_drawn {
            assert_same_look(&ran, &input, &[0]);
        }
    }
}

#[test]
fn drawings_with_a_list_of_every_image_keep_only_theirs() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let list = add_photos(&mut pdf);
    let resources = format!("/Resources << /XObject << {list} >> >>");
    // On every page. It also draws something that each page chooses.
    let common = pdf.stream(
        &format!("{FORM} {resources}"),
        b"q 90 0 0 90 0 200 cm /Im1 Do Q /Own Do",
    );
    let look = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 90 90] \
         /Resources << /XObject << /A 4 0 R /B 12 0 R >> >>",
        b"90 0 0 90 0 0 cm /B Do",
    );
    let stamp = pdf.object(format!(
        "<< /Subtype /Stamp /Rect [400 400 490 490] /F 4 /AP << /N {look} 0 R >> >>"
    ));
    let mut pages = Vec::new();
    for n in [2, 3, 2, 4] {
        // It has no list, so it looks in that of the drawing around it.
        let own = pdf.stream(
            FORM,
            format!("q 90 0 0 90 200 {n}00 cm /Im{n} Do Q").as_bytes(),
        );
        pages.push(
            Page::new("x")
                .entry(&format!(
                    "/Resources << /XObject << /All {common} 0 R /Own {own} 0 R >> >>"
                ))
                .draw("/All Do"),
        );
    }
    pages[3] = pages[3].clone().entry(&format!("/Annots [{stamp} 0 R]"));
    let bytes = pages.into_iter().fold(pdf, PdfBuilder::page).build();
    let plain = bench.file("a.pdf", &bytes);
    let restricted = encrypt(&bytes, "", "owner", Permissions::None);
    let restricted = bench.file("b.pdf", restricted);

    let forms = |ran: &common::Ran| {
        let pdf = open(ran.only(), None);
        let objects = common::read::objects(&pdf);
        let streams = objects
            .into_iter()
            .filter(|object| object.get_type() == QPdfObjectType::Stream);
        streams
            .filter(|stream| {
                let entries = QPdfStream::from(stream.clone()).get_dictionary();
                entries.has("/BBox") && entries.has("/Resources")
            })
            .count()
    };
    for (pages, expected, copies) in [
        ("1", vec![1, 2], 1),
        ("2", vec![1, 3], 1),
        // The same needs share a copy, different ones do not.
        ("1,3", vec![1, 2], 1),
        ("1-3", vec![1, 2, 3], 2),
        // With the appearance of the comment, which draws photo 5.
        ("4", vec![1, 4, 5], 2),
    ] {
        let ran = extract(&bench, plain.clone(), pages);
        assert_eq!(photos(ran.only()), expected, "{pages}");
        assert_eq!(forms(&ran), copies, "{pages}");
        let numbers = pdfapp_core::pages::parse_ranges(pages, 4).unwrap();
        assert_same_look(&ran, &plain, &numbers);
        // The content of a protected file is copied readable.
        assert_same_look(
            &extract(&bench, restricted.clone(), pages),
            &plain,
            &numbers,
        );
    }
    // The document can be used again, and is still whole.
    assert_eq!(
        photos(extract(&bench, plain, "1-4").only()),
        [1, 2, 3, 4, 5]
    );
}

#[test]
fn drawings_inside_themselves_do_not_loop() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let list = add_photos(&mut pdf);
    let again = 14;
    let same = pdf.stream(
        &format!("{FORM} /Resources << /XObject << {list} /Me {again} 0 R >> >>"),
        b"/Me Do q 90 0 0 90 0 200 cm /Im1 Do Q",
    );
    assert_eq!(same, again);
    let page = Page::new("1")
        .entry(&format!("/Resources << /XObject << /Me {again} 0 R >> >>"))
        .draw("/Me Do");
    let input = bench.file("a.pdf", pdf.page(page).page(Page::new("2")).build());
    let ran = extract(&bench, input, "1");
    assert!(has_photo(ran.only(), 1));
}

#[test]
fn a_false_number_of_objects_does_not_take_minutes() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let times = pdf.object("<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>");
    let page = Page::new("1").entry(&format!("/Resources << /Font << /F#E9 {times} 0 R >> >>"));
    let pdf = pdf.page(page).page(Page::new("2"));
    let bytes = pdf.trailer("/Size 2000000000").build();
    let input = bench.file("a.pdf", bytes);
    let size = open(&input.path, None).get_trailer().unwrap().get("/Size");
    assert_eq!(size.unwrap().to_string(), "2000000000");
    let start = std::time::Instant::now();
    let ran = extract(&bench, input, "1");
    assert_eq!(labels(ran.only(), None), ["1"]);
    let time = start.elapsed();
    assert!(time < std::time::Duration::from_secs(10), "{time:?}");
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
