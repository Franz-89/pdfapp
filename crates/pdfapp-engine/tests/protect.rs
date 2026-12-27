mod common;

use common::Bench;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Secret, Suffix, ToolId};
use pdfapp_engine::{Renderer, inspect};
use pdfapp_testkit::{
    Page, PdfBuilder, Permissions, check, encrypt, labels, numbered, open, rotations,
};

fn with(password: &str) -> Options {
    Options::new().with("new-password", Secret::new(password))
}

fn locked(path: &std::path::Path, password: &str) -> InputFile {
    let mut input = InputFile::new(path);
    input.password = Some(Secret::new(password));
    input
}

#[test]
fn the_result_needs_the_password_and_allows_everything() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .page(Page::new("first").rotate(90))
        .page(Page::new("second"))
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench
        .run(ToolId::Protect, &[input], with("secret"))
        .unwrap();
    assert_eq!(ran.files[0].0, Suffix::Tool);
    assert_eq!(ran.notices, []);

    check(ran.only(), Some("secret"));
    assert_eq!(labels(ran.only(), Some("secret")), ["first", "second"]);
    assert_eq!(rotations(ran.only(), Some("secret")), [90, 0]);

    // AES-256, revision 6.
    let pdf = open(ran.only(), Some("secret"));
    let encrypt = pdf.get_trailer().unwrap().get("/Encrypt").unwrap();
    let encrypt = pdfapp_engine::document::dict(encrypt).unwrap();
    let number = |key| pdfapp_engine::document::number(encrypt.get(key).unwrap()).unwrap();
    assert_eq!((number("/V"), number("/R")), (5.0, 6.0));

    let info = inspect(&locked(ran.only(), "secret")).unwrap();
    assert!(info.encrypted);
    assert!(!info.restricted);
}

/// An empty or guessable owner password would open the file for anyone.
#[test]
fn nothing_but_the_password_opens_the_result() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(1));
    let ran = bench
        .run(ToolId::Protect, &[input], with("secret"))
        .unwrap();
    let mut renderer = Renderer::new();
    let mut draw = |input: &InputFile| renderer.render(input, 0, 20).map_err(|error| error.code);
    assert_eq!(
        draw(&InputFile::new(ran.only())),
        Err(ErrorCode::PasswordRequired)
    );
    assert_eq!(
        draw(&locked(ran.only(), "")),
        Err(ErrorCode::PasswordRequired)
    );
    assert_eq!(
        draw(&locked(ran.only(), "owner")),
        Err(ErrorCode::WrongPassword)
    );
    assert!(draw(&locked(ran.only(), "secret")).is_ok());
}

#[test]
fn any_password_opens_again() {
    // The longest that AES-256 takes.
    let long = "x".repeat(127);
    for password in ["pàss€", "密码 🔑", " spaces at the ends ", "(\\)", &long] {
        let bench = Bench::new();
        let input = bench.file("a.pdf", numbered(2));
        let ran = bench
            .run(ToolId::Protect, &[input], with(password))
            .unwrap();
        check(ran.only(), Some(password));
        assert_eq!(labels(ran.only(), Some(password)), ["1", "2"]);
        let result = locked(ran.only(), password);
        assert!(Renderer::new().render(&result, 1, 20).is_ok(), "{password}");
    }
}

#[test]
fn an_empty_password_is_refused() {
    let bench = Bench::new();
    for options in [with(""), Options::new()] {
        let input = bench.file("a.pdf", numbered(1));
        let error = bench.run(ToolId::Protect, &[input], options).unwrap_err();
        assert_eq!(error.code, ErrorCode::MissingOption);
    }
}

/// It would be cut, and the file would not open with what was typed, or with less.
#[test]
fn a_password_that_would_be_cut_is_refused() {
    // The second has 128 bytes in 64 characters.
    for (password, code) in [
        ("ab\0cd".to_owned(), ErrorCode::InvalidOption),
        ("é".repeat(64), ErrorCode::PasswordTooLong),
        ("x".repeat(128), ErrorCode::PasswordTooLong),
        // Nothing is left of it: the file would open for anyone.
        ("\u{ad}\u{ad}".to_owned(), ErrorCode::MissingOption),
    ] {
        let bench = Bench::new();
        let input = bench.file("a.pdf", numbered(1));
        let error = bench
            .run(ToolId::Protect, &[input], with(&password))
            .unwrap_err();
        assert_eq!(error.code, code);
        assert!(!format!("{error:?}").contains(&password));
    }
}

/// An accent can be typed as one character or as two, depending on the system, and some
/// characters are written in the file as others.
#[test]
fn the_password_is_written_as_the_standard_wants_it() {
    for (typed, written, also) in [
        ("caffe\u{300}", "caffè", "caffè"),
        ("caffè", "caffè", "caffe\u{300}"),
        ("1ª", "1a", "1ª"),
        // SASLprep refuses this mix of writing directions: the accents are still composed.
        ("e\u{301}\u{5d0}", "é\u{5d0}", "é\u{5d0}"),
    ] {
        let bench = Bench::new();
        let input = bench.file("a.pdf", numbered(1));
        let ran = bench.run(ToolId::Protect, &[input], with(typed)).unwrap();
        check(ran.only(), Some(written));
        for password in [typed, written, also] {
            let result = locked(ran.only(), password);
            assert!(Renderer::new().render(&result, 0, 20).is_ok(), "{typed}");
            let unlocked = bench.run(ToolId::Unlock, &[result], Options::new());
            assert!(unlocked.is_ok(), "{typed}: {unlocked:?}");
        }
    }
}

#[test]
fn a_protected_file_is_not_protected_again() {
    let bench = Bench::new();
    let user = encrypt(&numbered(1), "user", "owner", Permissions::All);
    let restricted = encrypt(&numbered(1), "", "owner", Permissions::None);
    for (bytes, password) in [
        (&user, None),
        (&user, Some("user")),
        (&user, Some("wrong")),
        (&restricted, None),
    ] {
        let mut input = bench.file("a.pdf", bytes);
        input.password = password.map(Secret::new);
        let error = bench
            .run(ToolId::Protect, &[input], with("new"))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AlreadyProtected, "{password:?}");
    }
}

#[test]
fn a_signed_document_is_told_that_the_signature_is_lost() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .numbered(1)
        .catalog("/AcroForm << /SigFlags 3 /Fields [] >>")
        .build();
    let input = bench.file("a.pdf", pdf);
    let ran = bench
        .run(ToolId::Protect, &[input], with("secret"))
        .unwrap();
    assert_eq!(ran.notices, [Notice::SignatureInvalidated]);
}

/// PDF/A does not allow encryption.
#[test]
fn a_pdfa_document_is_told_that_it_is_no_longer_one() {
    let bench = Bench::new();
    let mut builder = PdfBuilder::new().numbered(1);
    let xmp = builder.stream(
        "/Type /Metadata /Subtype /XML",
        b"<pdfaid:part>2</pdfaid:part>",
    );
    let input = bench.file(
        "a.pdf",
        builder.catalog(&format!("/Metadata {xmp} 0 R")).build(),
    );
    let ran = bench
        .run(ToolId::Protect, &[input], with("secret"))
        .unwrap();
    assert_eq!(ran.notices, [Notice::PdfaLost]);
}
