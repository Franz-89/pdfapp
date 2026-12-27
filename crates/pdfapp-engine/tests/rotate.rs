mod common;

use common::Bench;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Suffix, ToolId};
use pdfapp_testkit::{
    Page, PdfBuilder, Permissions, check, encrypt, labels, numbered, open, rotations,
};

fn rotate(angle: &str, pages: &str) -> Options {
    Options::new().with("angle", angle).with("pages", pages)
}

#[test]
fn every_page_turns() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(3));
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    assert_eq!(ran.files[0].0, Suffix::Tool);
    check(ran.only(), None);
    assert_eq!(rotations(ran.only(), None), [90, 90, 90]);
    assert_eq!(labels(ran.only(), None), ["1", "2", "3"]);
    assert_eq!(ran.notices, []);
    assert_eq!(ran.progress.last(), Some(&(3, 3)));
}

#[test]
fn only_the_chosen_pages_turn_and_only_once() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(4));
    let ran = bench
        .run(ToolId::Rotate, &[input], rotate("180", "4,2,1-2"))
        .unwrap();
    assert_eq!(rotations(ran.only(), None), [180, 180, 0, 180]);
}

#[test]
fn the_angle_is_added_to_the_rotation_of_the_page() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .inherited("/Rotate 90")
        .page(Page::new("inherits"))
        .page(Page::new("own").rotate(270))
        .page(Page::new("negative").rotate(-90))
        .page(Page::new("odd").rotate(45))
        .page(Page::new("untouched"))
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench
        .run(ToolId::Rotate, &[input], rotate("180", "1-4"))
        .unwrap();
    assert_eq!(rotations(ran.only(), None), [270, 90, 90, 180, 90]);
}

#[test]
fn a_page_used_twice_turns_by_itself() {
    let bench = Bench::new();
    let first = PdfBuilder::page_number(0);
    // The later `/Kids` wins over the one written by the builder.
    let pdf = PdfBuilder::new()
        .numbered(1)
        .inherited(&format!("/Kids [{first} 0 R {first} 0 R] /Count 2"))
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench
        .run(ToolId::Rotate, &[input], rotate("90", "2"))
        .unwrap();
    assert_eq!(rotations(ran.only(), None), [0, 90]);
}

#[test]
fn a_missing_page_is_an_error() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(3));
    let error = bench
        .run(ToolId::Rotate, &[input], rotate("90", "2-9"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
    assert_eq!(error.args, ["9", "3"]);
}

#[test]
fn passwords_and_restrictions_stay() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(1), "user", "owner", Permissions::None);
    let input = bench.file("a.pdf", bytes);

    let run = |input: InputFile| bench.run(ToolId::Rotate, &[input], Options::new());
    assert_eq!(
        run(input.clone()).unwrap_err().code,
        ErrorCode::PasswordRequired
    );
    assert_eq!(
        run(input.clone().with_password("wrong")).unwrap_err().code,
        ErrorCode::WrongPassword
    );
    let ran = run(input.with_password("user")).unwrap();
    for password in ["user", "owner"] {
        check(ran.only(), Some(password));
        assert_eq!(rotations(ran.only(), Some(password)), [90]);
    }
    let result = InputFile::new(ran.only());
    assert_eq!(
        pdfapp_engine::inspect(&result).unwrap_err().code,
        ErrorCode::PasswordRequired
    );
    let info = pdfapp_engine::inspect(&result.with_password("user")).unwrap();
    assert!(info.encrypted && info.restricted);
}

#[test]
fn a_document_with_only_restrictions_needs_no_password_and_keeps_them() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(2), "", "owner", Permissions::None);
    let input = bench.file("a.pdf", bytes);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    let info = pdfapp_engine::inspect(&InputFile::new(ran.only())).unwrap();
    assert!(info.encrypted && info.restricted);
    assert_eq!(rotations(ran.only(), None), [90, 90]);
}

#[test]
fn the_rest_of_the_document_stays() {
    let bench = Bench::new();
    let mut builder = PdfBuilder::new().numbered(2);
    let info = builder.object("<< /Title (Contract) >>");
    let first = PdfBuilder::page_number(0);
    let outline = builder.object("null");
    let item = builder.object(format!(
        "<< /Title (Chapter) /Parent {outline} 0 R /Dest [{first} 0 R /Fit] >>"
    ));
    let pdf = builder
        .catalog(&format!(
            "/Outlines << /First {item} 0 R /Last {item} 0 R /Count 1 >>"
        ))
        .trailer(&format!("/Info {info} 0 R"))
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    let pdf = open(ran.only(), None);
    assert!(pdf.get_root().unwrap().has("/Outlines"));
    assert!(pdf.get_trailer().unwrap().has("/Info"));
}

#[test]
fn a_signature_is_not_valid_any_more() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .numbered(1)
        .catalog("/AcroForm << /Fields [] /SigFlags 3 >>")
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, [Notice::SignatureInvalidated]);
}
