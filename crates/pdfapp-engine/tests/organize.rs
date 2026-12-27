mod common;

use common::Bench;
use common::read::{bookmarks, names, verify};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Suffix, ToolId, pages};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, labels, numbered, open, rotations};

fn organize(bench: &Bench, inputs: &[InputFile], pages: &str) -> Result<common::Ran, PdfError> {
    let pages = pages::parse_page_list(pages).unwrap();
    bench.run(
        ToolId::Organize,
        inputs,
        Options::new().with("pages", pages),
    )
}

#[test]
fn pages_are_moved_turned_and_left_out() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .numbered(3)
        .page(Page::new("turned").rotate(270))
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = organize(&bench, &[input], "4r180,3,1r90").unwrap();
    verify(ran.only(), None);
    assert_eq!(ran.files[0].0, Suffix::Tool);
    assert_eq!(labels(ran.only(), None), ["turned", "3", "1"]);
    assert_eq!(rotations(ran.only(), None), [90, 0, 90]);
    assert_eq!(ran.notices, []);
}

#[test]
fn copies_of_a_page_turn_by_themselves() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(1));
    let ran = organize(&bench, &[input], "1,1r90,1r180").unwrap();
    verify(ran.only(), None);
    assert_eq!(rotations(ran.only(), None), [0, 90, 180]);
}

#[test]
fn pages_of_another_file_are_inserted() {
    let bench = Bench::new();
    let a = bench.file("a.pdf", numbered(2));
    let outline = |name: &str| {
        let mut pdf = PdfBuilder::new();
        pdf.object("<< /First 6 0 R /Last 6 0 R >>");
        let page = PdfBuilder::page_number(0);
        pdf.object(format!("<< /Title ({name}) /Dest [{page} 0 R /Fit] >>"));
        pdf.page(Page::new(name)).catalog("/Outlines 4 0 R").build()
    };
    let b = bench.file("b.pdf", outline("b"));
    let c = bench.file("c.pdf", outline("c"));
    let ran = organize(&bench, &[a, b, c], "1,2:1,1:2").unwrap();
    verify(ran.only(), None);
    assert_eq!(labels(ran.only(), None), ["1", "b", "2"]);
    // A file without pages in the result gives nothing, and nothing of it is lost.
    assert_eq!(bookmarks(ran.only(), None), ["b > 2"]);
    assert_eq!(ran.notices, []);
}

#[test]
fn a_missing_page_or_file_is_an_error() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(2));
    let error = organize(&bench, std::slice::from_ref(&input), "1,3").unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
    assert_eq!(error.args, ["3", "2"]);
    let error = organize(&bench, &[input], "2:1").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidOption);
}

#[test]
fn the_protection_of_the_first_file_stays() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(2), "user", "owner", Permissions::None);
    let a = bench.file("a.pdf", bytes).with_password("user");
    let b = bench.file("b.pdf", numbered(1));
    let ran = organize(&bench, &[a.clone(), b.clone()], "2:1,2").unwrap();
    verify(ran.only(), Some("user"));
    assert_eq!(labels(ran.only(), Some("owner")), ["1", "2"]);
    assert_eq!(ran.notices, []);

    let ran = organize(&bench, &[b, a], "1,2:2").unwrap();
    verify(ran.only(), None);
    assert_eq!(ran.notices, [Notice::PasswordRemoved]);
}

#[test]
fn every_protection_that_is_lost_is_told() {
    let bench = Bench::new();
    let file = |name: &str, user: &str, permissions| {
        let bytes = encrypt(&numbered(1), user, "owner", permissions);
        let file = bench.file(name, bytes);
        if user.is_empty() {
            file
        } else {
            file.with_password(user)
        }
    };
    let restricted = file("restricted.pdf", "", Permissions::None);
    let locked = file("locked.pdf", "one", Permissions::All);
    let other = file("other.pdf", "two", Permissions::All);
    let both = file("both.pdf", "three", Permissions::None);
    let check = |first: &InputFile, second: &InputFile, password, notices: &[Notice]| {
        let inputs = [first.clone(), second.clone()];
        let ran = organize(&bench, &inputs, "1:1,2:1").unwrap();
        verify(ran.only(), password);
        assert_eq!(ran.notices, notices);
    };
    check(&restricted, &locked, None, &[Notice::PasswordRemoved]);
    check(&restricted, &both, None, &[Notice::PasswordRemoved]);
    check(
        &locked,
        &restricted,
        Some("one"),
        &[Notice::RestrictionsRemoved],
    );
    check(&locked, &both, Some("one"), &[Notice::RestrictionsRemoved]);
    // Still protected by a password, and as much as before.
    check(&locked, &other, Some("one"), &[]);
    check(&both, &restricted, Some("three"), &[]);
}

#[test]
fn attached_files_stay_with_the_pages_of_their_file() {
    let bench = Bench::new();
    let file = |name: &str| {
        let mut pdf = PdfBuilder::new();
        let data = pdf.stream("/Type /EmbeddedFile", b"data");
        let pdf = pdf.numbered(2).catalog(&format!(
            "/Names << /EmbeddedFiles << /Names [({name}) << /Type /Filespec /F ({name}) \
             /EF << /F {data} 0 R >> >>] >> >>"
        ));
        bench.file(&format!("{name}.pdf"), pdf.build())
    };
    let inputs = [file("a"), file("b"), file("unused")];
    let ran = organize(&bench, &inputs, "1:1,2:2").unwrap();
    let pdf = open(ran.only(), None);
    let found: Vec<String> = names(&pdf, "/EmbeddedFiles").into_keys().collect();
    assert_eq!(found, ["a", "b"]);
    assert_eq!(ran.notices, []);
}
