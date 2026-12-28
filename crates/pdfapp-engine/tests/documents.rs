//! Opening, inspecting and drawing documents.

mod common;

use std::path::PathBuf;

use common::Bench;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PageSize, ToolId, tools};
use pdfapp_engine::{Renderer, inspect};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, numbered};

fn size(width: f32, height: f32) -> PageSize {
    PageSize { width, height }
}

#[test]
fn sizes_are_those_on_the_screen() {
    let bench = Bench::new();
    let pdf = PdfBuilder::new()
        .inherited("/MediaBox [0 0 300 400]")
        .page(Page::new("a4"))
        .page(Page::new("turned").rotate(90))
        .page(Page::new("inherits").no_size())
        .page(Page::new("cropped").entry("/CropBox [10 10 110 60]"))
        .page(
            Page::new("corners")
                .no_size()
                .entry("/MediaBox [200 100 0 0]"),
        )
        .page(Page::new("units").size(100, 50).entry("/UserUnit 2"))
        .page(Page::new("broken").no_size().entry("/MediaBox [0 0]"))
        .build();
    let info = inspect(&bench.file("a.pdf", pdf)).unwrap();
    assert_eq!(
        info.pages,
        [
            size(595.0, 842.0),
            size(842.0, 595.0),
            size(300.0, 400.0),
            size(100.0, 50.0),
            size(200.0, 100.0),
            size(200.0, 100.0),
            size(612.0, 792.0),
        ]
    );
    assert!(!info.encrypted && !info.restricted && !info.signed && !info.pdfa && !info.tagged);
}

#[test]
fn protection_is_recognized() {
    let bench = Bench::new();
    let info = |user: &str, permissions| {
        let bytes = encrypt(&numbered(1), user, "owner", permissions);
        let info = inspect(&bench.file("a.pdf", bytes).with_password(user)).unwrap();
        (info.encrypted, info.restricted)
    };
    assert_eq!(info("user", Permissions::All), (true, false));
    assert_eq!(info("user", Permissions::None), (true, true));
    assert_eq!(info("", Permissions::None), (true, true));
}

#[test]
fn promises_of_the_document_are_recognized() {
    let bench = Bench::new();
    let mut builder = PdfBuilder::new().numbered(1);
    let metadata = builder.stream(
        "/Type /Metadata /Subtype /XML",
        b"<pdfaid:part>2</pdfaid:part>",
    );
    let field = builder.object("<< /T (group) /Kids [<< /FT /Sig /T (s) /V << >> >>] >>");
    let pdf = builder
        .catalog(&format!(
            "/Metadata {metadata} 0 R /StructTreeRoot << /Type /StructTreeRoot >> \
             /AcroForm << /Fields [{field} 0 R] >>"
        ))
        .build();
    let info = inspect(&bench.file("a.pdf", pdf)).unwrap();
    assert!(info.signed && info.pdfa && info.tagged, "{info:?}");

    let empty = PdfBuilder::new()
        .numbered(1)
        .catalog("/AcroForm << /Fields [<< /FT /Sig /T (s) >>] >>")
        .build();
    let info = inspect(&bench.file("b.pdf", empty)).unwrap();
    assert!(!info.signed, "an empty signature field is not a signature");
}

#[test]
fn a_field_that_contains_itself_does_not_hang() {
    let bench = Bench::new();
    let mut builder = PdfBuilder::new().numbered(1);
    // The first object added is number 4.
    let field = builder.object("<< /T (a) /Kids [4 0 R 4 0 R 4 0 R] >>");
    assert_eq!(field, 4);
    let pdf = builder.catalog("/AcroForm << /Fields [4 0 R] >>").build();
    assert!(!inspect(&bench.file("a.pdf", pdf)).unwrap().signed);
}

#[test]
fn a_path_can_be_longer_than_most_programs_take() {
    let bench = Bench::new();
    let mut name = bench.file("a.pdf", "").path;
    name.pop();
    while name.as_os_str().len() < 300 {
        name.push("a folder with a rather long name");
    }
    std::fs::create_dir_all(&name).unwrap();
    works(&bench, name.join("a.pdf"));
}

#[test]
fn a_long_path_can_go_back() {
    let bench = Bench::new();
    let mut folder = bench.file("a.pdf", "").path;
    folder.pop();
    let first = folder.join("x".repeat(120));
    let deep = first.join("y".repeat(100));
    std::fs::create_dir_all(&deep).unwrap();
    let path = deep.join("..").join("a.pdf");
    assert!(path.as_os_str().len() > 240);
    works(&bench, path);
}

/// What other programs do with a file that they keep open.
#[cfg(windows)]
#[test]
fn a_file_that_another_program_has_open() {
    use std::os::windows::fs::OpenOptionsExt;
    const READ: u32 = 1;
    const WRITE: u32 = 2;
    const DELETE: u32 = 4;
    let hold = |path: &PathBuf, writes: bool, shares: u32| {
        let mut how = std::fs::OpenOptions::new();
        how.read(true).write(writes).share_mode(shares);
        how.open(path).unwrap()
    };
    // Who lets the others read is no obstacle, also while it can write.
    for (writes, shares) in [
        (false, READ),
        (true, READ),
        (true, READ | WRITE),
        (true, READ | WRITE | DELETE),
    ] {
        let bench = Bench::new();
        let path = bench.file("a.pdf", numbered(2)).path;
        let _held = hold(&path, writes, shares);
        let file = InputFile::new(path);
        let made = bench.run(ToolId::Rotate, std::slice::from_ref(&file), Options::new());
        let made = made.unwrap_or_else(|error| panic!("{writes} {shares}: {error}"));
        pdfapp_testkit::check(made.only(), None);
        assert_eq!(inspect(&file).unwrap().page_count(), 2);
    }

    // A password is asked for, and damage is noticed, as without the other program.
    let bench = Bench::new();
    let locked = encrypt(&numbered(1), "secret", "owner", Permissions::All);
    let locked = bench.file("locked.pdf", locked);
    let _held = hold(&locked.path, true, READ | WRITE);
    let error = inspect(&locked).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    let whole = numbered(2);
    let end = whole.windows(4).rposition(|word| word == b"xref").unwrap();
    let damaged = bench.file("damaged.pdf", &whole[..end - 5]);
    let _held = hold(&damaged.path, true, READ | WRITE);
    assert!(inspect(&damaged).unwrap().damaged);

    // One that shares nothing.
    let alone = bench.file("alone.pdf", numbered(1));
    let _held = hold(&alone.path, false, 0);
    assert_eq!(inspect(&alone).unwrap_err().code, ErrorCode::FileInUse);
}

/// Some disks refuse such a name: then there is nothing to try.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_name_can_be_something_that_is_not_a_text() {
    #[cfg(windows)]
    let odd: std::ffi::OsString = {
        use std::os::windows::ffi::OsStringExt;
        OsStringExt::from_wide(&[0x61, 0xD800, 0x2E, 0x70, 0x64, 0x66])
    };
    #[cfg(not(windows))]
    let odd: std::ffi::OsString = {
        use std::os::unix::ffi::OsStringExt;
        OsStringExt::from_vec(b"a\xFF.pdf".to_vec())
    };
    let bench = Bench::new();
    let folder = bench.file("a.pdf", "").path;
    works(&bench, folder.with_file_name(odd));
}

fn works(bench: &Bench, path: PathBuf) {
    std::fs::write(&path, numbered(2)).unwrap();
    let file = InputFile::new(path);
    assert_eq!(inspect(&file).unwrap().page_count(), 2);
    let made = bench.run(ToolId::Rotate, &[file], Options::new()).unwrap();
    pdfapp_testkit::check(made.only(), None);
}

#[test]
fn what_cannot_be_opened_says_why() {
    let bench = Bench::new();
    let code = |input: &InputFile| inspect(input).unwrap_err().code;
    let missing = InputFile::new("/nowhere/a.pdf");
    assert_eq!(code(&missing), ErrorCode::FileNotFound);
    assert_eq!(
        code(&InputFile::new(std::env::temp_dir())),
        ErrorCode::FileNotReadable
    );
    assert_eq!(code(&bench.file("a.pdf", "")), ErrorCode::NotAPdf);
    assert_eq!(code(&bench.file("b.pdf", "hello")), ErrorCode::NotAPdf);
    assert_eq!(
        code(&bench.file("c.pdf", "%PDF-1.7\nhello")),
        ErrorCode::DamagedPdf
    );
    assert_eq!(code(&bench.file("d.pdf", numbered(0))), ErrorCode::EmptyPdf);

    let mut renderer = Renderer::new();
    let mut draw = |input: &InputFile| renderer.render(input, 0, 10).unwrap_err().code;
    assert_eq!(draw(&missing), ErrorCode::FileNotFound);
    assert_eq!(draw(&bench.file("b.pdf", "hello")), ErrorCode::DamagedPdf);
}

#[test]
fn a_file_name_can_have_any_character() {
    let bench = Bench::new();
    let input = bench.file("perché 日本 'a' %20.pdf", numbered(1));
    assert_eq!(inspect(&input).unwrap().page_count(), 1);
    assert!(Renderer::new().render(&input, 0, 10).is_ok());
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    pdfapp_testkit::check(ran.only(), None);
}

/// Colours of the pixels at these positions, from 0 to 1.
fn pixel(bitmap: &pdfapp_core::Bitmap, x: f32, y: f32) -> [u8; 4] {
    let at = |position: f32, side: u32| ((position * side as f32) as u32).min(side - 1);
    let index = (at(y, bitmap.height) * bitmap.width + at(x, bitmap.width)) as usize * 4;
    bitmap.rgba[index..index + 4].try_into().unwrap()
}

#[test]
fn pages_are_drawn_upright_and_in_the_right_colours() {
    let bench = Bench::new();
    // The top left quarter is red.
    let red = "1 0 0 rg 0 100 50 100 re f";
    let pdf = PdfBuilder::new()
        .page(Page::new("").size(100, 200).draw(red))
        .page(Page::new("").size(100, 200).draw(red).rotate(90))
        .build();
    let input = bench.file("a.pdf", pdf);
    let mut renderer = Renderer::new();
    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];

    let page = renderer.render(&input, 0, 300).unwrap();
    assert_eq!((page.width, page.height), (150, 300));
    assert_eq!(page.rgba.len(), 150 * 300 * 4);
    assert_eq!(pixel(&page, 0.25, 0.25), RED);
    assert_eq!(pixel(&page, 0.75, 0.25), WHITE);
    assert_eq!(pixel(&page, 0.25, 0.75), WHITE);

    let turned = renderer.render(&input, 1, 300).unwrap();
    assert_eq!((turned.width, turned.height), (300, 150));
    assert_eq!(pixel(&turned, 0.75, 0.25), RED);
    assert_eq!(pixel(&turned, 0.25, 0.25), WHITE);

    let dpi = renderer.render_at_dpi(&input, 0, 144).unwrap();
    assert_eq!((dpi.width, dpi.height), (200, 400));

    assert_eq!(
        renderer.render(&input, 2, 300).unwrap_err().args,
        ["3", "2"]
    );
    assert_eq!(
        renderer.render(&input, 0, 100_000).unwrap_err().code,
        ErrorCode::RenderFailed
    );
    assert!(renderer.render(&input, 0, 0).is_ok());
}

#[test]
fn protected_documents_are_drawn_with_their_password() {
    let bench = Bench::new();
    let bytes = encrypt(&numbered(1), "user", "owner", Permissions::None);
    let input = bench.file("a.pdf", bytes);
    let mut renderer = Renderer::new();
    let mut draw = |input: &InputFile| renderer.render(input, 0, 50).map_err(|error| error.code);
    assert_eq!(draw(&input), Err(ErrorCode::PasswordRequired));
    let wrong = input.clone().with_password("wrong");
    assert_eq!(draw(&wrong), Err(ErrorCode::WrongPassword));
    let right = input.clone().with_password("user");
    assert!(draw(&right).is_ok());
    assert_eq!(
        draw(&input),
        Err(ErrorCode::PasswordRequired),
        "the open document is not for who has no password"
    );
}

#[test]
fn a_document_changed_on_disk_is_drawn_again() {
    let bench = Bench::new();
    let page = |draw: &str| {
        let page = Page::new("").size(100, 100).draw(draw);
        PdfBuilder::new().page(page).build()
    };
    let mut renderer = Renderer::new();
    let input = bench.file("a.pdf", page(""));
    let before = renderer.render(&input, 0, 10).unwrap();
    bench.file("a.pdf", page("0 0 1 rg 0 0 100 100 re f"));
    let after = renderer.render(&input, 0, 10).unwrap();
    assert_ne!(before, after);
}

#[test]
fn every_tool_answers() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", "not a pdf");
    for spec in tools() {
        let mut options = Options::new();
        for option in spec.options.iter().filter(|option| option.required) {
            let value = match option.key {
                "new-password" => "x",
                _ => "1",
            };
            options.set(option.key, option.kind.parse(value).unwrap());
        }
        let result = bench.run(spec.id, std::slice::from_ref(&input), options);
        assert!(result.is_err(), "{} accepted a text", spec.id);
    }
}

/// 200 pages, of which only the first ones are left.
fn truncated() -> Vec<u8> {
    let mut bytes = numbered(200);
    bytes.truncate(20_000);
    bytes
}

#[test]
fn a_document_that_lost_pages_says_so() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", truncated());
    let info = inspect(&input).unwrap();
    assert!(info.damaged && info.page_count() < 200);
    let ran = bench.run(ToolId::Rotate, &[input], Options::new()).unwrap();
    assert_eq!(ran.notices, [Notice::OriginalDamaged]);

    // The page tree is whole, but one of the pages has become something else.
    let mut builder = PdfBuilder::new().numbered(2);
    let wreck = builder.object("42");
    let missing = builder
        .inherited(&format!(
            "/Kids [{} 0 R {wreck} 0 R] /Count 2",
            PdfBuilder::page_number(0)
        ))
        .build();
    let info = inspect(&bench.file("b.pdf", missing)).unwrap();
    assert!(info.damaged && info.page_count() == 1);
}

#[test]
fn damage_is_seen_in_protected_documents_too() {
    let bench = Bench::new();
    for (user, given) in [("user", "user"), ("", ""), ("", "not needed")] {
        let healthy = encrypt(&numbered(200), user, "owner", Permissions::None);
        let input = |name: &str, bytes: &[u8]| bench.file(name, bytes).with_password(given);
        assert!(!inspect(&input("a.pdf", &healthy)).unwrap().damaged);
        // Only the address of the table of contents is wrong: the keys are still there.
        let start = b"startxref\n";
        let at = healthy
            .windows(start.len())
            .rposition(|bytes| bytes == start);
        let mut broken = healthy[..at.unwrap()].to_vec();
        broken.extend(b"startxref\n7\n%%EOF\n");
        assert!(
            inspect(&input("b.pdf", &broken)).unwrap().damaged,
            "{user:?}"
        );
    }
}

/// qpdf warns about these too, but nothing is missing.
#[test]
fn harmless_oddities_are_not_damage() {
    let bench = Bench::new();
    let healthy = numbered(3);
    let text = String::from_utf8_lossy(&healthy);
    let size = text
        .split("/Size ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let replace = |from: &str, to: &str| {
        let from = from.as_bytes();
        let at = healthy.windows(from.len()).rposition(|bytes| bytes == from);
        let at = at.unwrap();
        [&healthy[..at], to.as_bytes(), &healthy[at + from.len()..]].concat()
    };
    let first = PdfBuilder::page_number(0);
    let repeated = PdfBuilder::new()
        .numbered(1)
        .inherited(&format!("/Kids [{first} 0 R {first} 0 R] /Count 2"));
    for (what, bytes) in [
        ("nothing", healthy.clone()),
        (
            "a wrong number of objects",
            replace(&format!("/Size {size}"), "/Size 500"),
        ),
        (
            "garbage after the end",
            [&healthy[..], &[b' '; 5000]].concat(),
        ),
        (
            "garbage before the start",
            [b"HTTP\r\n\r\n", &healthy[..]].concat(),
        ),
        ("the same page twice", repeated.build()),
        (
            "a page without size",
            PdfBuilder::new().page(Page::new("1").no_size()).build(),
        ),
    ] {
        let input = bench.file("a.pdf", bytes);
        assert!(!inspect(&input).unwrap().damaged, "{what}");
    }
}

#[test]
fn a_password_that_is_not_needed_is_ignored() {
    let bench = Bench::new();
    let restricted = encrypt(&numbered(1), "", "owner", Permissions::None);
    let locked = encrypt(&numbered(1), "user", "owner", Permissions::None);
    for bytes in [restricted, numbered(1)] {
        let input = bench.file("a.pdf", bytes).with_password("of another file");
        assert_eq!(inspect(&input).unwrap().page_count(), 1);
        assert!(Renderer::new().render(&input, 0, 10).is_ok());
        assert!(bench.run(ToolId::Rotate, &[input], Options::new()).is_ok());
    }
    let input = bench.file("a.pdf", locked).with_password("of another file");
    assert_eq!(inspect(&input).unwrap_err().code, ErrorCode::WrongPassword);
    let error = Renderer::new().render(&input, 0, 10).unwrap_err();
    assert_eq!(error.code, ErrorCode::WrongPassword);
}

/// Trials of the review.
mod review {
    use super::*;
    use pdfapp_core::protocol::RunRequest;
    use std::io::{Seek, SeekFrom, Write};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn run(tool: ToolId, file: &InputFile, folder: &std::path::Path) -> String {
        let _ = std::fs::remove_dir_all(folder);
        std::fs::create_dir(folder).unwrap();
        let request = RunRequest {
            tool,
            inputs: vec![file.clone()],
            options: Options::new().validated(tool.spec()).unwrap(),
            pages: None,
            temp_dir: folder.to_owned(),
            temp_prefix: "0-".into(),
        };
        match pdfapp_engine::run(&request, &mut |_, _| {}) {
            Ok(made) => {
                let new = InputFile::new(made.files[0].temp.clone());
                let pages = inspect(&new).map(|info| (info.page_count(), info.encrypted));
                format!("{pages:?}, notices {:?}", made.notices)
            }
            Err(error) => format!("{:?}", error.code),
        }
    }

    struct Over<'a>(&'a AtomicBool);

    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    /// Another program writes the file again and again while it is used.
    #[test]
    fn review_a_file_being_written() {
        let whole = numbered(60);
        let mut counts = std::collections::BTreeMap::<String, u32>::new();
        for how in ["cut", "grow"] {
            let bench = Bench::new();
            let results = tempfile::tempdir().unwrap();
            let path = bench.file("a.pdf", &whole).path;
            let mut how_open = std::fs::OpenOptions::new();
            let mut held = how_open.read(true).write(true).open(&path).unwrap();
            let is_over = AtomicBool::new(false);
            std::thread::scope(|scope| {
                let _over = Over(&is_over);
                scope.spawn(|| {
                    let pause = std::time::Duration::from_millis(2);
                    while !is_over.load(Ordering::Relaxed) {
                        let third = whole.len() / 3;
                        let part = if how == "cut" { third * 2 } else { third };
                        held.set_len(part as u64).unwrap();
                        std::thread::sleep(pause);
                        held.seek(SeekFrom::Start(part as u64)).unwrap();
                        held.write_all(&whole[part..]).unwrap();
                        std::thread::sleep(pause);
                    }
                });
                for _ in 0..200 {
                    let file = InputFile::new(path.clone());
                    let what = run(ToolId::Rotate, &file, &results.path().join("x"));
                    *counts.entry(format!("{how}: {what}")).or_default() += 1;
                }
            });
        }
        panic!("REVIEW {counts:#?}");
    }

    #[test]
    fn review_unlocking_a_file_that_is_open_elsewhere() {
        let mut said = Vec::new();
        for (name, content, password) in [
            ("no password", numbered(3), None),
            (
                "right",
                encrypt(&numbered(3), "secret", "owner", Permissions::All),
                Some("secret"),
            ),
            (
                "wrong",
                encrypt(&numbered(3), "secret", "owner", Permissions::All),
                Some("no"),
            ),
            (
                "only the owner has one",
                encrypt(&numbered(3), "", "owner", Permissions::All),
                None,
            ),
        ] {
            for is_held in [false, true] {
                let bench = Bench::new();
                let results = tempfile::tempdir().unwrap();
                let mut file = bench.file("a.pdf", &content);
                file.password = password.map(pdfapp_core::Secret::new);
                let mut how = std::fs::OpenOptions::new();
                let _held = is_held.then(|| how.read(true).write(true).open(&file.path).unwrap());
                let what = run(ToolId::Unlock, &file, &results.path().join("x"));
                said.push(format!("{name}, held {is_held}: {what}"));
            }
        }
        panic!("REVIEW {said:#?}");
    }
}
