mod common;

use common::{Bench, Ran};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Secret, Suffix, ToolId};
use pdfapp_engine::Renderer;
use pdfapp_testkit::{Permissions, check, encrypt, labels, numbered, rotations};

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
    recovers(&[good, vec![b'y'; 5000]].concat(), &["1", "2"]);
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
