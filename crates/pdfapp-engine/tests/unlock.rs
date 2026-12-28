mod common;

use common::Bench;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Secret, Suffix, ToolId};
use pdfapp_engine::{Renderer, inspect};
use pdfapp_testkit::{
    Legacy, PdfBuilder, Permissions, RawPdf, check, encrypt, encrypt_legacy, labels, numbered,
    rotations,
};

fn with_password(mut input: InputFile, password: &str) -> InputFile {
    input.password = Some(Secret::new(password));
    input
}

#[track_caller]
fn is_free(path: &std::path::Path, pages: &[&str]) {
    check(path, None);
    assert_eq!(labels(path, None), pages);
    let input = InputFile::new(path);
    let info = inspect(&input).unwrap();
    assert!(!info.encrypted && !info.restricted);
    assert!(Renderer::new().render(&input, 0, 20).is_ok());
}

#[test]
fn the_right_password_removes_the_protection() {
    for password in ["user", "owner"] {
        let bench = Bench::new();
        let pdf = encrypt(&numbered(2), "user", "owner", Permissions::All);
        let input = with_password(bench.file("a.pdf", pdf), password);
        let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
        assert_eq!(ran.files[0].0, Suffix::Tool);
        assert_eq!(ran.notices, [Notice::PasswordRemoved]);
        is_free(ran.only(), &["1", "2"]);
    }
}

#[test]
fn restrictions_are_removed_and_the_person_is_reminded_of_the_right() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(2), "", "owner", Permissions::None);
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, [Notice::RestrictionsRemoved]);
    is_free(ran.only(), &["1", "2"]);
}

#[test]
fn a_password_and_restrictions_are_both_reported() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "user", "owner", Permissions::None);
    let input = with_password(bench.file("a.pdf", pdf), "user");
    let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
    assert_eq!(
        ran.notices,
        [Notice::PasswordRemoved, Notice::RestrictionsRemoved]
    );
    is_free(ran.only(), &["1"]);
}

/// Encrypted, but with nothing to ask and nothing forbidden.
#[test]
fn encryption_that_restricts_nothing_is_removed_too() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "", "owner", Permissions::All);
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, []);
    is_free(ran.only(), &["1"]);
}

#[test]
fn a_file_without_protection_says_so() {
    let bench = Bench::new();
    for password in [None, Some("useless")] {
        let mut input = bench.file("a.pdf", numbered(1));
        input.password = password.map(Secret::new);
        let error = bench
            .run(ToolId::Unlock, &[input], Options::new())
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::NotProtected);
    }
}

#[test]
fn without_the_right_password_nothing_happens() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "user", "owner", Permissions::All);
    let input = bench.file("a.pdf", &pdf);
    let error = bench
        .run(ToolId::Unlock, std::slice::from_ref(&input), Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    let input = with_password(input, "guess-me-not");
    let error = bench
        .run(ToolId::Unlock, &[input], Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
    assert!(!format!("{error:?}").contains("guess-me-not"));
}

#[test]
fn a_signed_document_is_told_that_the_signature_is_lost() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .numbered(1)
        .catalog("/AcroForm << /SigFlags 3 /Fields [] >>")
        .build();
    let pdf = encrypt(&pdf, "", "owner", Permissions::None);
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
    assert_eq!(
        ran.notices,
        [Notice::SignatureInvalidated, Notice::RestrictionsRemoved]
    );
}

/// RC4 and AES-128 take the password as bytes, in the encoding of the program that wrote the
/// file: rarely UTF-8.
#[test]
fn old_files_with_accented_passwords_open() {
    let cases: [(&str, &[u8]); 5] = [
        // Latin-1, the same in PDFDocEncoding and in the Windows code page.
        ("pàssé", b"p\xe0ss\xe9"),
        // The euro in PDFDocEncoding and in the Windows code page.
        ("pàss€", b"p\xe0ss\xa0"),
        ("pàss€", b"p\xe0ss\x80"),
        // Some programs write UTF-8 even here.
        ("pàssé", "pàssé".as_bytes()),
        ("œuvre—ł", b"\x9cuvre\x84\x9b"),
    ];
    for kind in [Legacy::Rc4, Legacy::Aes128] {
        for (typed, written) in cases {
            let bench = Bench::new();
            let pdf = encrypt_legacy(&numbered(1), written, b"owner", kind);
            let input = with_password(bench.file("a.pdf", pdf), typed);
            let mut renderer = Renderer::new();
            assert!(renderer.render(&input, 0, 20).is_ok(), "{typed} {kind:?}");
            assert!(inspect(&input).unwrap().encrypted);

            let turned = bench
                .run(ToolId::Rotate, std::slice::from_ref(&input), Options::new())
                .unwrap();
            // The protection stays as it was, so the same password opens the result.
            let result = with_password(InputFile::new(turned.only()), typed);
            assert!(inspect(&result).unwrap().encrypted);

            let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
            assert_eq!(ran.notices, [Notice::PasswordRemoved]);
            is_free(ran.only(), &["1"]);
        }
    }
}

#[test]
fn a_wrong_accented_password_stays_wrong() {
    let bench = Bench::new();
    let pdf = encrypt_legacy(&numbered(1), b"p\xe0ss", b"owner", Legacy::Rc4);
    let input = with_password(bench.file("a.pdf", pdf), "péss");
    let error = bench
        .run(ToolId::Unlock, std::slice::from_ref(&input), Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
    let error = Renderer::new().render(&input, 0, 20).unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
}

#[test]
fn restrictions_survive_a_rotation() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(2), "", "owner", Permissions::None);
    let input = bench.file("a.pdf", pdf);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    check(ran.only(), None);
    assert_eq!(rotations(ran.only(), None), [90, 90]);
    let info = inspect(&InputFile::new(ran.only())).unwrap();
    assert!(info.encrypted && info.restricted);
}

/// One password given for many files: those that open without one must not fail.
#[test]
fn a_password_that_is_not_needed_is_ignored() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "", "owner", Permissions::None);
    for password in ["for another file", "un’altra pàssword"] {
        let input = with_password(bench.file("a.pdf", &pdf), password);
        let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
        assert_eq!(ran.notices, [Notice::RestrictionsRemoved]);
        is_free(ran.only(), &["1"]);
    }
}

/// The standard normalizes AES-256 passwords: here `ª` is `a`, and the soft hyphen is nothing.
#[test]
fn a_password_that_the_writer_normalized_opens() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "SaSLprep", "owner", Permissions::All);
    let input = with_password(bench.file("a.pdf", pdf), "SªSL\u{ad}prep");
    assert!(Renderer::new().render(&input, 0, 20).is_ok());
    let ran = bench.run(ToolId::Unlock, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, [Notice::PasswordRemoved]);
    is_free(ran.only(), &["1"]);
}

#[test]
fn a_password_with_a_null_character_is_just_wrong() {
    let bench = Bench::new();
    let pdf = encrypt(&numbered(1), "user", "owner", Permissions::All);
    // Not cut at the null, which would open the file.
    let input = with_password(bench.file("a.pdf", pdf), "user\0more");
    let error = bench
        .run(ToolId::Unlock, std::slice::from_ref(&input), Options::new())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
    let error = Renderer::new().render(&input, 0, 20).unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);

    let free = with_password(bench.file("b.pdf", numbered(1)), "a\0b");
    assert!(bench.run(ToolId::Rotate, &[free], Options::new()).is_ok());
}

/// Pages and texts are in clear, so readers show the document. qpdf asks for the password.
#[test]
fn a_document_with_only_encrypted_attachments_says_so() {
    let mut pdf = RawPdf::new();
    let catalog = pdf.add("<< /Type /Catalog /Pages 2 0 R >>");
    pdf.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    pdf.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>");
    let [long, short] = [48, 32].map(|length| "ab".repeat(length));
    let encrypt = pdf.add(format!(
        "<< /Filter /Standard /V 5 /R 6 /Length 256 /P -4 /O <{long}> /U <{long}> \
         /OE <{short}> /UE <{short}> /Perms <{}> /StmF /Identity /StrF /Identity /EFF /StdCF \
         /CF << /StdCF << /CFM /AESV3 /AuthEvent /EFOpen /Length 32 >> >> >>",
        "ab".repeat(16)
    ));
    pdf.trailer(&format!("/Encrypt {encrypt} 0 R /ID [<00><00>]"));
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf.finish(catalog));
    for tool in [ToolId::Unlock, ToolId::Rotate, ToolId::Repair] {
        let error = bench
            .run(tool, std::slice::from_ref(&input), Options::new())
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AttachmentsEncrypted, "{tool}");
    }
    let error = inspect(&input).unwrap_err();
    assert_eq!(error.code, ErrorCode::AttachmentsEncrypted);
}
