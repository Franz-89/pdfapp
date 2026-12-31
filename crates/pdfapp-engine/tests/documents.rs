//! Opening, inspecting and drawing documents.

mod common;

use std::path::PathBuf;

use common::Bench;
use pdfapp_core::{
    EditList, ErrorCode, InputFile, Notice, OptionKind, Options, PageSize, Secret, ToolId,
    ToolSpec, all_tools,
};
use pdfapp_engine::{Renderer, boxes_above, inspect};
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

/// The size goes to the app as a number that it can read, whatever the document says.
#[test]
fn a_page_of_a_size_that_makes_no_sense_still_has_one() {
    let bench = Bench::new();
    let long = format!("{}.0", "9".repeat(60));
    let pdf = PdfBuilder::new()
        .page(
            Page::new("a")
                .size(100, 50)
                .entry(&format!("/UserUnit {long}")),
        )
        .page(
            Page::new("b")
                .no_size()
                .entry(&format!("/MediaBox [0 0 {long} {long}]")),
        )
        .build();
    let info = inspect(&bench.file("a.pdf", pdf)).unwrap();
    for page in info.pages {
        assert!(
            page.width.is_finite() && page.height.is_finite(),
            "{page:?}"
        );
        assert!(page.width > 0.0 && page.height > 0.0, "{page:?}");
    }
}

/// A pipe without a writer would keep a tool waiting for ever, and some devices never end.
#[cfg(unix)]
#[test]
fn only_real_files_are_opened_by_every_tool() {
    use std::os::unix::fs::symlink;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    let bench = Bench::new();
    let real = bench.file("real.pdf", numbered(2));
    let folder = real.path.parent().unwrap().to_owned();
    let pipe = folder.join("pipe.pdf");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let links = [(&real.path, "link.pdf"), (&pipe, "to-pipe.pdf")];
    for (target, name) in links {
        symlink(target, folder.join(name)).unwrap();
    }

    let (done, finished) = mpsc::channel();
    let work = std::thread::spawn(move || {
        for path in [pipe, folder.join("to-pipe.pdf"), "/dev/zero".into()] {
            let input = InputFile::new(path);
            assert_eq!(
                inspect(&input).unwrap_err().code,
                ErrorCode::FileNotReadable
            );
            let drawn = pdfapp_engine::Renderer::new().render(&input, 0, 10);
            assert_eq!(drawn.unwrap_err().code, ErrorCode::FileNotReadable);
            for spec in all_tools() {
                let request = pdfapp_core::protocol::RunRequest {
                    tool: spec.id,
                    inputs: vec![input.clone(); spec.min_files],
                    options: some_options(spec),
                    pages: None,
                    temp_dir: folder.clone(),
                    temp_prefix: "0-".into(),
                };
                let error = pdfapp_engine::run(&request, &mut |_, _| {}).unwrap_err();
                assert_eq!(
                    error.code,
                    ErrorCode::FileNotReadable,
                    "{}: {error}",
                    spec.id
                );
            }
        }
        done.send(()).unwrap();
    });
    if finished.recv_timeout(Duration::from_secs(60)) == Err(mpsc::RecvTimeoutError::Timeout) {
        panic!("something waits for ever");
    }
    work.join().unwrap();
    let linked = InputFile::new(real.path.with_file_name("link.pdf"));
    assert_eq!(
        inspect(&linked).unwrap().page_count(),
        2,
        "a link to a file is a file"
    );
}

/// On Windows they are names that no folder shows.
#[cfg(windows)]
#[test]
fn only_real_files_are_opened() {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open: u32,
            mode: u32,
            most: u32,
            out: u32,
            input: u32,
            wait: u32,
            security: *const c_void,
        ) -> *mut c_void;
    }
    let name = format!(r"\\.\pipe\pdfapp-test-{}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends with a zero, and no security means the usual one. The pipe goes away with
    // the process. In both directions, for as many programs as come.
    let pipe = unsafe { CreateNamedPipeW(wide.as_ptr(), 3, 0, 255, 64, 64, 0, std::ptr::null()) };
    assert!(!pipe.is_null() && pipe as isize != -1);
    for path in [name.as_str(), "NUL", r"\\.\NUL"] {
        let error = inspect(&InputFile::new(path)).unwrap_err();
        assert_eq!(error.code, ErrorCode::FileNotReadable, "{path}: {error}");
    }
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
    for spec in all_tools() {
        let result = bench.run(spec.id, std::slice::from_ref(&input), some_options(spec));
        assert!(result.is_err(), "{} accepted a text", spec.id);
    }
}

/// Something for each option that a tool cannot do without.
fn some_options(spec: &ToolSpec) -> Options {
    let mut options = Options::new();
    for option in spec.options.iter().filter(|option| option.required) {
        match option.kind {
            OptionKind::Edits => options.set(option.key, EditList::default()),
            OptionKind::Password => options.set(option.key, Secret::new("x")),
            kind => options.set(option.key, kind.parse("1").unwrap()),
        }
    }
    options.validated(spec).unwrap()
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

/// To tell a person that what they add will be hidden, page by page, on the page as it is seen.
#[test]
fn the_fields_and_annotations_that_hide_what_is_added_are_told() {
    let bench = Bench::new();
    let field = "<< /Type /Annot /Subtype /Widget /FT /Tx /Rect [10 20 60 40] >>";
    let words = "<< /Type /Annot /Subtype /Highlight /Rect [10 20 60 40] >>";
    let pdf = PdfBuilder::new()
        .page(Page::new("a").size(200, 100))
        .page(
            Page::new("b")
                .size(200, 100)
                .entry(&format!("/Annots [{field} {words}]")),
        )
        .page(
            Page::new("c")
                .size(200, 100)
                .rotate(90)
                .entry(&format!("/Annots [{field}]")),
        )
        .build();
    let found = boxes_above(&bench.file("a.pdf", pdf)).unwrap();
    let sides: Vec<(u32, Vec<[f64; 4]>)> = found
        .iter()
        .map(|page| {
            let sides = page
                .boxes
                .iter()
                .map(|b| [b.left, b.top, b.right, b.bottom]);
            (page.page, sides.collect())
        })
        .collect();
    assert_eq!(
        sides,
        [
            (1, vec![[10.0, 60.0, 60.0, 80.0]]),
            (2, vec![[20.0, 10.0, 40.0, 60.0]])
        ]
    );
}

/// Without it the page would be of another size.
#[test]
fn every_tool_keeps_the_unit_of_a_page() {
    let bench = Bench::new();
    let page = Page::new("a").size(100, 50).entry("/UserUnit 2");
    let input = bench.file("a.pdf", PdfBuilder::new().page(page).build());
    for spec in all_tools() {
        if matches!(
            spec.id,
            ToolId::ImagesToPdf | ToolId::PdfToImages | ToolId::Unlock
        ) {
            continue;
        }
        let inputs = vec![input.clone(); spec.min_files];
        let mut options = some_options(spec);
        if spec.id == ToolId::Rotate {
            options.set("angle", "180");
        }
        let ran = bench.run(spec.id, &inputs, options).unwrap();
        // Compressing can find nothing to do.
        for (_, path) in &ran.files {
            let password = (spec.id == ToolId::Protect).then_some("x");
            let mut result = InputFile::new(path);
            if let Some(password) = password {
                result = result.with_password(password);
            }
            let pages = inspect(&result).unwrap().pages;
            assert!(
                pages.iter().all(|page| *page == size(200.0, 100.0)),
                "{} {pages:?}",
                spec.id
            );
        }
    }
}

/// The same that the tools refuse in the end.
#[test]
fn a_form_that_only_adobe_shows_is_known_at_once() {
    let bench = Bench::new();
    let xfa = "/AcroForm << /Fields [] /XFA (x) >>";
    let rendered = format!("{xfa} /NeedsRendering true");
    for (entries, pages, only_adobe) in [
        (&rendered[..], 1, true),
        (&rendered, 2, true),
        (xfa, 1, true),
        // Real pages without fields.
        (xfa, 2, false),
        ("/AcroForm << /Fields [] >> /NeedsRendering true", 1, false),
        ("/AcroForm 7", 1, false),
        ("", 1, false),
    ] {
        let pdf = PdfBuilder::new().numbered(pages).catalog(entries).build();
        let file = bench.file("a.pdf", pdf);
        let info = inspect(&file).unwrap();
        assert_eq!(info.needs_adobe, only_adobe, "{entries}, {pages} pages");
        let edited = bench.run(ToolId::Merge, &[file.clone(), file], Options::new());
        let is_refused = edited.is_err_and(|error| error.code == ErrorCode::UnsupportedForm);
        assert_eq!(is_refused, only_adobe, "{entries}, {pages} pages");
    }
}
