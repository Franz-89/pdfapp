mod common;

use common::{Bench, Ran};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Secret, Suffix, ToolId};
use pdfapp_engine::Renderer;
use pdfapp_testkit::{Permissions, RawPdf, check, encrypt, labels, numbered, rotations};

fn repair(bytes: &[u8]) -> (Bench, Result<Ran, PdfError>) {
    let bench = Bench::new();
    let input = bench.file("a.pdf", bytes);
    let ran = bench.run(ToolId::Repair, &[input], Options::new());
    (bench, ran)
}

/// The pages are counted, after the warning that not everything may be there if so.
#[track_caller]
fn assert_recovered(ran: &Ran, pages: u32) {
    let recovered = Notice::PagesRecovered(pages);
    assert!(
        ran.notices == [recovered.clone()] || ran.notices == [Notice::OriginalDamaged, recovered],
        "{:?}",
        ran.notices
    );
}

/// The result is sound for qpdf and PDFium and has these pages.
#[track_caller]
fn recovers(bytes: &[u8], pages: &[&str]) {
    let (_bench, ran) = repair(bytes);
    let ran = ran.unwrap();
    assert_eq!(ran.files[0].0, Suffix::Tool);
    assert_recovered(&ran, pages.len() as u32);
    sound(&ran, pages);
}

#[track_caller]
fn sound(ran: &Ran, pages: &[&str]) {
    check(ran.only(), None);
    assert_eq!(labels(ran.only(), None), pages);
    let result = InputFile::new(ran.only());
    let mut renderer = Renderer::new();
    for page in 0..pages.len() as u32 {
        let drawn = renderer.render(&result, page, 100).unwrap();
        let dark = drawn.rgba.chunks(4).any(|pixel| pixel[0] < 128);
        // A page whose content was cut off is blank.
        assert!(
            dark || pages[page as usize].is_empty(),
            "page {page} is blank"
        );
    }
}

fn position(bytes: &[u8], text: &str) -> usize {
    bytes
        .windows(text.len())
        .position(|window| window == text.as_bytes())
        .unwrap_or_else(|| panic!("no {text}"))
}

fn replace(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = position(bytes, from);
    [&bytes[..at], to.as_bytes(), &bytes[at + from.len()..]].concat()
}

const KIDS: &str = "/Kids [5 0 R 9 0 R 13 0 R]";

#[test]
fn a_healthy_file_is_copied_without_claiming_a_repair() {
    let (_bench, ran) = repair(&numbered(3));
    let ran = ran.unwrap();
    assert_eq!(ran.notices, []);
    sound(&ran, &["1", "2", "3"]);
}

#[test]
fn a_missing_or_broken_xref() {
    let good = numbered(3);
    let cut = position(&good, "\nxref\n");
    // With and without the end of the last line.
    for length in [cut, cut + 1] {
        recovers(&good[..length], &["1", "2", "3"]);
    }
    recovers(
        &replace(&good, "startxref\n", "startxref\n9"),
        &["1", "2", "3"],
    );
}

#[test]
fn a_truncated_file() {
    let good = numbered(3);
    // In the middle of the second page: only the first is whole.
    let cut = &good[..position(&good, "9 0 obj") + 20];
    recovers(cut, &["1"]);
}

#[test]
fn garbage_before_the_header_or_after_the_end() {
    let good = numbered(2);
    for length in [500, 5000] {
        let bytes = [vec![b'x'; length], good.clone()].concat();
        let (_bench, ran) = repair(&bytes);
        sound(&ran.unwrap(), &["1", "2"]);
    }
    // Nothing is lost by it, so nothing is claimed.
    let (_bench, ran) = repair(&[good, vec![b'y'; 5000]].concat());
    let ran = ran.unwrap();
    assert_eq!(ran.notices, []);
    sound(&ran, &["1", "2"]);
}

#[test]
fn a_file_without_its_header() {
    let good = numbered(2);
    recovers(&replace(&good, "%PDF-1.7", "%XXX-1.7"), &["1", "2"]);
}

#[test]
fn wrong_stream_lengths() {
    let good = numbered(2);
    recovers(&replace(&good, "/Length ", "/Length 9"), &["1", "2"]);
}

#[test]
fn a_page_that_is_listed_but_missing() {
    let broken = replace(&numbered(3), KIDS, "/Kids [5 0 R 99 0 R 13 0 R]");
    recovers(&broken, &["1", "3"]);
}

#[test]
fn a_missing_or_broken_page_tree() {
    let good = numbered(3);
    for (from, to) in [
        ("/Pages 2 0 R", ""),
        ("/Pages 2 0 R", "/Pages 77 0 R"),
        ("2 0 obj", "2 0 obx"),
        (KIDS, "/Kids []"),
    ] {
        recovers(&replace(&good, from, to), &["1", "2", "3"]);
    }
}

#[test]
fn a_missing_catalog() {
    let good = numbered(3);
    let broken = replace(&good, "1 0 obj", "1 0 obx");
    recovers(&broken, &["1", "2", "3"]);
    // With neither catalog nor trailer.
    recovers(
        &broken[..position(&broken, "\nxref\n") + 1],
        &["1", "2", "3"],
    );
}

/// The order and what the pages inherit come from the page tree, when it is still there.
#[test]
fn pages_found_again_keep_their_order_and_what_they_inherit() {
    let pdf = pdfapp_testkit::PdfBuilder::new()
        .inherited("/Rotate 90 /MediaBox [0 0 300 400]")
        .page(pdfapp_testkit::Page::new("a").no_size())
        .page(pdfapp_testkit::Page::new("b").no_size())
        .build();
    // The list is the other way round than the object numbers.
    let pdf = replace(&pdf, "[5 0 R 9 0 R]", "[9 0 R 5 0 R]");
    let broken = replace(&pdf, "1 0 obj", "1 0 obx");
    let (_bench, ran) = repair(&broken);
    let ran = ran.unwrap();
    sound(&ran, &["b", "a"]);
    assert_eq!(rotations(ran.only(), None), [90, 90]);
}

#[test]
fn a_tree_that_contains_itself() {
    let broken = replace(&numbered(3), KIDS, "/Kids [2 0 R 9 0 R 13 0 R]");
    recovers(&broken, &["2", "3"]);
}

#[test]
fn a_damaged_protected_file_stays_protected() {
    let protected = encrypt(&numbered(2), "user", "owner", Permissions::All);
    let broken = replace(&protected, "startxref\n", "startxref\n9");
    let bench = Bench::new();
    let mut input = bench.file("a.pdf", broken);
    let error = bench
        .run(ToolId::Repair, std::slice::from_ref(&input), Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    input.password = Some(Secret::new("wrong"));
    let error = bench
        .run(ToolId::Repair, std::slice::from_ref(&input), Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
    input.password = Some(Secret::new("user"));
    let ran = bench.run(ToolId::Repair, &[input], Options::new()).unwrap();
    assert_recovered(&ran, 2);
    check(ran.only(), Some("user"));
    assert_eq!(labels(ran.only(), Some("user")), ["1", "2"]);
}

#[test]
fn when_nothing_can_be_saved_there_is_no_result() {
    for bytes in [
        &b"%PDF-1.7\n"[..],
        b"%PDF-1.7\nnothing to see here",
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n",
        &pdfapp_testkit::PdfBuilder::new().build(),
        &numbered(1)[..60],
    ] {
        let (_bench, ran) = repair(bytes);
        assert_eq!(
            ran.unwrap_err().code,
            ErrorCode::NothingToRecover,
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn what_is_not_a_pdf_says_so() {
    for bytes in [&b""[..], b"\xff\xd8\xff\xe0 a photograph"] {
        let (_bench, ran) = repair(bytes);
        assert_eq!(ran.unwrap_err().code, ErrorCode::NotAPdf);
    }
}

/// Whatever is left of a file, repairing it ends, with a result or with a reason.
#[test]
fn every_truncation_ends() {
    let good = numbered(2);
    for length in (0..good.len()).step_by(7) {
        let (_bench, ran) = repair(&good[..length]);
        match ran {
            Ok(ran) => check(ran.only(), None),
            Err(error) => assert!(
                matches!(error.code, ErrorCode::NothingToRecover | ErrorCode::NotAPdf),
                "{length}: {error}"
            ),
        }
    }
}

#[test]
fn a_protected_file_without_its_page_tree() {
    let protected = encrypt(&numbered(2), "user", "owner", Permissions::All);
    let bench = Bench::new();
    let mut input = bench.file("a.pdf", replace(&protected, "2 0 obj", "2 0 obx"));
    input.password = Some(Secret::new("user"));
    let ran = bench.run(ToolId::Repair, &[input], Options::new()).unwrap();
    assert_recovered(&ran, 2);
    check(ran.only(), Some("user"));
    assert_eq!(labels(ran.only(), Some("user")), ["1", "2"]);
}

/// Like the other tools, it says that something may be missing when something is.
#[test]
fn lost_pages_are_not_passed_over() {
    let good = numbered(3);
    let cut = &good[..position(&good, "9 0 obj") + 20];
    let (_bench, ran) = repair(cut);
    assert_eq!(
        ran.unwrap().notices,
        [Notice::OriginalDamaged, Notice::PagesRecovered(1)]
    );
}

/// As many programs write them: compressed, and often with the objects packed in streams.
fn rewritten(pdf: &[u8], mode: qpdf::ObjectStreamMode) -> Vec<u8> {
    let pdf = qpdf::QPdf::read_from_memory(pdf).unwrap();
    let mut writer = pdf.writer();
    writer.object_stream_mode(mode);
    writer.write_to_memory().unwrap()
}

/// A damaged stream is copied as it is, so it must be decoded to be noticed.
#[test]
fn a_damaged_stream_is_not_passed_over() {
    let drawing = "0 0 m 100 100 l S\n".repeat(200);
    let pdf = pdfapp_testkit::PdfBuilder::new()
        .page(pdfapp_testkit::Page::new("1").draw(&drawing))
        .page(pdfapp_testkit::Page::new("2"))
        .build();
    let mut bytes = rewritten(&pdf, qpdf::ObjectStreamMode::Disable);
    // The longest stream is the drawing: a hole in its middle, the offsets stay.
    let start = bytes
        .windows(8)
        .enumerate()
        .filter(|(_, window)| window == b"stream\nx")
        .map(|(at, _)| at + 7)
        .max_by_key(|&at| position(&bytes[at..], "endstream"))
        .unwrap();
    let length = position(&bytes[start..], "endstream");
    bytes[start + length / 4..start + length / 2].fill(0);
    let (_bench, ran) = repair(&bytes);
    let notices = ran.unwrap().notices;
    assert_eq!(
        notices.first(),
        Some(&Notice::OriginalDamaged),
        "{notices:?}"
    );
}

#[test]
fn packed_objects_are_unpacked() {
    let bytes = rewritten(&numbered(3), qpdf::ObjectStreamMode::Generate);
    assert!(bytes.windows(7).any(|window| window == b"/ObjStm"));
    // Cut before the table that says where the packed objects are.
    let table = position(&bytes, "/XRef");
    let cut = bytes[..table]
        .windows(9)
        .rposition(|window| window == b"endstream")
        .unwrap();
    let (_bench, ran) = repair(&bytes[..cut + 17]);
    let ran = ran.unwrap();
    assert_recovered(&ran, 3);
    sound(&ran, &["1", "2", "3"]);
}

#[test]
fn pages_without_their_content_are_not_counted() {
    let good = numbered(3);
    // The third page is there, what it shows is not.
    let cut = &good[..position(&good, "15 0 obj")];
    let (_bench, ran) = repair(cut);
    let ran = ran.unwrap();
    assert_recovered(&ran, 2);
    sound(&ran, &["1", "2", ""]);
}

/// Many healthy files have something that qpdf warns about.
#[test]
fn a_harmless_oddity_is_not_a_repair() {
    let pdf = numbered(2);
    let odd = replace(&pdf, ">>\nstream\n", ">>\nstream\r");
    let (_bench, ran) = repair(&odd);
    let ran = ran.unwrap();
    assert_eq!(ran.notices, []);
    sound(&ran, &["1", "2"]);
}

/// A file as pdfTeX writes it: the contents first, then the pages, the catalog and the font
/// packed in an object stream, which is cut in its last object.
fn cut_in_its_object_stream(last: usize) -> Vec<u8> {
    use std::io::Write;

    let mut pdf = RawPdf::new();
    let contents: Vec<usize> = (1..=3)
        .map(|n| pdf.add_stream("", format!("BT /F1 48 Tf 40 40 Td ({n}) Tj ET").as_bytes()))
        .collect();
    let (stream, catalog, tree, font, filler) = (4, 5, 6, 10, 11);
    let mut objects = vec![
        (catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>")),
        (
            tree,
            "<< /Type /Pages /Kids [7 0 R 8 0 R 9 0 R] /Count 3 >>".to_owned(),
        ),
    ];
    for (page, content) in (7..).zip(contents) {
        objects.push((
            page,
            format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Contents {content} 0 R \
                 /Resources << /Font << /F1 {font} 0 R >> >> >>"
            ),
        ));
    }
    // Long and unlike itself, so that the cut falls inside it.
    let noise: Vec<String> = (0..300).map(|n| (n * 7919 % 10007).to_string()).collect();
    let noise = format!("[{}]", noise.join(" "));
    let plain = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned();
    if last == font {
        objects.push((
            font,
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Widths {noise} >>"),
        ));
    } else {
        objects.push((font, plain));
        objects.push((filler, noise));
    }
    let (mut header, mut body) = (String::new(), String::new());
    for (number, object) in &objects {
        header += &format!("{number} {} ", body.len());
        body += &format!("{object}\n");
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    write!(packed, "{header}{body}").unwrap();
    let entries = format!(
        "/Type /ObjStm /N {} /First {} /Filter /FlateDecode",
        objects.len(),
        header.len()
    );
    assert_eq!(pdf.add_stream(&entries, &packed.finish().unwrap()), stream);
    let bytes = pdf.finish(catalog);
    let end = position(&bytes, "\nendstream\nendobj\nxref");
    bytes[..end - 100].to_vec()
}

#[test]
fn an_object_stream_cut_short_gives_what_it_still_holds() {
    let (_bench, ran) = repair(&cut_in_its_object_stream(11));
    let ran = ran.unwrap();
    assert_eq!(
        ran.notices,
        [Notice::OriginalDamaged, Notice::PagesRecovered(3)]
    );
    sound(&ran, &["1", "2", "3"]);
}

/// Without the font nothing says what the codes of the text mean: nothing is left to show.
#[test]
fn a_text_without_its_font_is_not_guessed() {
    let (_bench, ran) = repair(&cut_in_its_object_stream(10));
    assert_eq!(ran.unwrap_err().code, ErrorCode::NothingToRecover);
}

/// A damaged file (its table is gone) with one page for each font, each showing `text`.
fn with_fonts(fonts: &[(&str, &str)]) -> Vec<u8> {
    let mut pdf = RawPdf::new();
    let catalog = pdf.reserve();
    let tree = pdf.reserve();
    let mut pages = Vec::new();
    for (font, text) in fonts {
        let number = if font.is_empty() {
            // A reference to nothing.
            999
        } else {
            pdf.add(*font)
        };
        let drawing = format!("10 10 m 90 90 l S BT /F2 12 Tf 10 100 Td {text} ET");
        let content = pdf.add_stream("", drawing.as_bytes());
        pages.push(pdf.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Contents {content} 0 R \
             /Resources << /Font << /F2 {number} 0 R >> >> >>"
        )));
    }
    let kids: Vec<String> = pages.iter().map(|page| format!("{page} 0 R")).collect();
    pdf.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    pdf.set(
        tree,
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            kids.len(),
            kids.join(" ")
        ),
    );
    let bytes = pdf.finish(catalog);
    bytes[..position(&bytes, "\nxref\n") + 1].to_vec()
}

/// The content of each page of the result.
fn contents(ran: &Ran) -> Vec<String> {
    let pdf = pdfapp_testkit::open(ran.only(), None);
    pdf.get_pages()
        .unwrap()
        .iter()
        .map(|page| {
            let stream = qpdf::QPdfStream::from(page.get("/Contents").unwrap());
            let data = stream
                .get_data(qpdf::StreamDecodeLevel::Generalized)
                .unwrap();
            String::from_utf8_lossy(&data).into_owned()
        })
        .collect()
}

/// A font that was in the file, with these entries: its program is not there any more.
fn lost_program(entries: &str) -> String {
    format!(
        "<< /Type /Font /BaseFont /ABCDEF+Gone {entries} \
         /FontDescriptor << /Type /FontDescriptor /FontFile2 998 0 R >> >>"
    )
}

#[test]
fn text_is_kept_only_where_the_meaning_of_its_codes_is_known() {
    let win = lost_program("/Subtype /TrueType /Encoding /WinAnsiEncoding");
    let named =
        lost_program("/Subtype /Type1 /Encoding << /Differences [65 /H /i /g999 /ff 102 /f] >>");
    let tex = lost_program("/Subtype /Type1");
    let composite = lost_program(
        "/Subtype /Type0 /Encoding /Identity-H /DescendantFonts [<< /Type /Font \
         /Subtype /CIDFontType2 /BaseFont /ABCDEF+Gone >>]",
    );
    let bytes = with_fonts(&[
        (&win, "(Hello) Tj"),
        // H, i, an unknown glyph, the ligature, and a code that is not listed.
        (&named, "[(AB) -20 (CDz)] TJ"),
        (&tex, "(wrong) Tj"),
        (&composite, "<0041> Tj"),
        ("", "(gone) ' 1 2 (gone) \""),
    ]);
    let (_bench, ran) = repair(&bytes);
    let ran = ran.unwrap();
    assert_eq!(
        ran.notices,
        [
            Notice::OriginalDamaged,
            Notice::FontsLost,
            // Lines are left on the others, which is not enough.
            Notice::PagesRecovered(2),
        ]
    );
    check(ran.only(), None);
    let contents = contents(&ran);
    assert!(contents[0].contains("(Hello) Tj"), "{}", contents[0]);
    // "Hi" and, for the ligature, "ff".
    assert!(
        contents[1].contains("[<4142>-20 <6666>] TJ"),
        "{}",
        contents[1]
    );
    for page in &contents[2..] {
        assert!(!page.contains("Tj") && !page.contains("TJ"), "{page}");
        assert!(!page.contains("wrong") && !page.contains("gone"), "{page}");
    }
    assert!(contents[4].contains("1 Tw 2 Tc T*"), "{}", contents[4]);
}

/// A standard font is not in the file to begin with.
#[test]
fn a_font_that_was_never_in_the_file_is_not_lost() {
    let plain = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>";
    let (_bench, ran) = repair(&with_fonts(&[(plain, "(Hello) Tj")]));
    let ran = ran.unwrap();
    assert_eq!(
        ran.notices,
        [Notice::OriginalDamaged, Notice::PagesRecovered(1)]
    );
    assert!(contents(&ran)[0].contains("(Hello) Tj"));
}

/// Forms have their own fonts.
#[test]
fn a_form_is_cleaned_too() {
    let mut builder = pdfapp_testkit::PdfBuilder::new();
    let form = builder.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 200] \
         /Resources << /Font << /F9 999 0 R >> >>",
        b"BT /F9 12 Tf (hidden) Tj ET",
    );
    let bytes = builder
        .page(
            pdfapp_testkit::Page::new("shown")
                .entry(&format!("/Resources << /XObject << /X {form} 0 R >> >>"))
                .draw("/X Do"),
        )
        .build();
    let (_bench, ran) = repair(&bytes[..position(&bytes, "\nxref\n") + 1]);
    let ran = ran.unwrap();
    assert!(
        ran.notices.contains(&Notice::FontsLost),
        "{:?}",
        ran.notices
    );
    let pdf = pdfapp_testkit::open(ran.only(), None);
    let page = pdf.get_pages().unwrap().remove(0);
    let get = |dictionary: &qpdf::QPdfDictionary, key| {
        pdfapp_engine::document::dict(dictionary.get(key).unwrap()).unwrap()
    };
    let form = get(&get(&page, "/Resources"), "/XObject")
        .get("/X")
        .unwrap();
    let data = qpdf::QPdfStream::from(form)
        .get_data(qpdf::StreamDecodeLevel::Generalized)
        .unwrap();
    assert!(!String::from_utf8_lossy(&data).contains("hidden"));
}

/// A file without its table, so that repairing has something to do.
fn without_table(bytes: &[u8]) -> &[u8] {
    &bytes[..position(bytes, "\nxref\n") + 1]
}

#[test]
fn a_page_with_only_an_annotation_is_not_empty() {
    let mut builder = pdfapp_testkit::PdfBuilder::new();
    let look = builder.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 100]",
        b"10 10 80 80 re f",
    );
    let annotation = builder.object(format!(
        "<< /Type /Annot /Subtype /Stamp /Rect [0 0 100 100] /AP << /N {look} 0 R >> >>"
    ));
    let bytes = builder
        .page(pdfapp_testkit::Page::new("").entry(&format!("/Annots [{annotation} 0 R]")))
        .build();
    // Nothing on the page but the annotation.
    let bytes = replace(&bytes, "() Tj", "     ");
    let (_bench, ran) = repair(without_table(&bytes));
    assert_recovered(&ran.unwrap(), 1);
}

/// The standard says what the codes of a font mean when it has Latin letters, no encoding of
/// its own and no program in the file.
#[test]
fn a_font_that_needs_no_encoding_keeps_its_text() {
    let font = |subtype: &str, flags: u32| {
        format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /Verdana \
             /FontDescriptor << /Type /FontDescriptor /Flags {flags} >> >>"
        )
    };
    let (truetype, type1) = (font("TrueType", 32), font("Type1", 32));
    let symbolic = font("TrueType", 4);
    let bytes = with_fonts(&[
        // The last byte, beyond ASCII, means different things to different programs.
        (&truetype, "(Hello\\351) Tj"),
        (&type1, "(Hello) Tj"),
        (&symbolic, "(wrong) Tj"),
    ]);
    let (_bench, ran) = repair(&bytes);
    let ran = ran.unwrap();
    assert!(
        ran.notices.contains(&Notice::PagesRecovered(2)),
        "{:?}",
        ran.notices
    );
    let contents = contents(&ran);
    assert!(contents[0].contains("[<48656C6C6F>] TJ"), "{}", contents[0]);
    assert!(contents[1].contains("(Hello) Tj"), "{}", contents[1]);
    assert!(!contents[2].contains("wrong"), "{}", contents[2]);
}

fn sizes(ran: &Ran) -> Vec<(f32, f32)> {
    let input = InputFile::new(ran.only());
    let info = pdfapp_engine::inspect(&input).unwrap();
    info.pages
        .iter()
        .map(|page| (page.width, page.height))
        .collect()
}

#[test]
fn a_page_that_lost_its_size_takes_that_of_its_neighbour() {
    let bytes = pdfapp_testkit::PdfBuilder::new()
        .page(pdfapp_testkit::Page::new("1").size(400, 300))
        .page(pdfapp_testkit::Page::new("2").no_size())
        .build();
    let (_bench, ran) = repair(without_table(&bytes));
    assert_eq!(sizes(&ran.unwrap()), [(400.0, 300.0), (400.0, 300.0)]);
}

#[test]
fn a_page_that_lost_its_size_is_large_enough_for_what_it_shows() {
    for (drawing, size) in [
        ("10 10 100 100 re f", (595.0, 842.0)),
        ("q 1 0 0 1 700 0 cm 0 0 100 100 re f Q", (842.0, 595.0)),
        ("0 0 m 1000 1200 l S", (1000.0, 1200.0)),
        // A path that only cuts is not seen.
        ("0 0 5000 5000 re W n", (595.0, 842.0)),
    ] {
        let bytes = pdfapp_testkit::PdfBuilder::new()
            .page(pdfapp_testkit::Page::new("1").no_size().draw(drawing))
            .build();
        // Both when qpdf reads the file and when the pages have to be looked for.
        let lost_tree = replace(&bytes, "1 0 obj", "1 0 obx");
        for damaged in [without_table(&bytes), without_table(&lost_tree)] {
            let (_bench, ran) = repair(damaged);
            assert_eq!(sizes(&ran.unwrap()), [size], "{drawing}");
        }
    }
}

#[test]
fn a_photograph_cut_short_is_not_passed_over() {
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 90)
        .encode(&[128; 64 * 64 * 3], 64, 64, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let file = |data: &[u8]| {
        let mut builder = pdfapp_testkit::PdfBuilder::new();
        builder.stream(
            "/Type /XObject /Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /DCTDecode",
            data,
        );
        builder.numbered(1).build()
    };
    let (_bench, ran) = repair(&file(&jpeg));
    assert_eq!(ran.unwrap().notices, []);
    let mut without_start = jpeg.clone();
    without_start[..4].fill(0);
    for broken in [&jpeg[..jpeg.len() - 2], &without_start] {
        let (_bench, ran) = repair(&file(broken));
        let notices = ran.unwrap().notices;
        assert_eq!(
            notices.first(),
            Some(&Notice::OriginalDamaged),
            "{notices:?}"
        );
    }
}
