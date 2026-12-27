mod common;

use common::Bench;
use common::read::{bookmarks, fields, links, verify};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, Suffix, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, labels, numbered};

fn ranges(text: &str) -> Options {
    Options::new().with("mode", "ranges").with("ranges", text)
}

fn every(pages: i64) -> Options {
    Options::new().with("mode", "every").with("every", pages)
}

fn split(bench: &Bench, input: InputFile, options: Options) -> common::Ran {
    let ran = bench.run(ToolId::Split, &[input], options).unwrap();
    for (_, path) in &ran.files {
        verify(path, None);
    }
    ran
}

fn results(ran: &common::Ran) -> Vec<(Suffix, Vec<String>)> {
    ran.files
        .iter()
        .map(|(suffix, path)| (suffix.clone(), labels(path, None)))
        .collect()
}

#[test]
fn each_range_is_a_file() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(9));
    let ran = split(&bench, input, ranges("1-3, 5, 8-"));
    assert_eq!(
        results(&ran),
        [
            (
                Suffix::Range(1, 3),
                vec!["1".into(), "2".into(), "3".into()]
            ),
            (Suffix::Range(5, 5), vec!["5".into()]),
            (Suffix::Range(8, 9), vec!["8".into(), "9".into()]),
        ]
    );
    assert_eq!(ran.progress, [(1, 3), (2, 3), (3, 3)]);
    assert_eq!(ran.notices, []);
}

#[test]
fn every_so_many_pages() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(5));
    let ran = split(&bench, input.clone(), every(2));
    let suffixes: Vec<_> = ran.files.iter().map(|(suffix, _)| suffix.clone()).collect();
    assert_eq!(
        suffixes,
        [
            Suffix::Range(1, 2),
            Suffix::Range(3, 4),
            Suffix::Range(5, 5)
        ]
    );
    assert_eq!(labels(&ran.files[1].1, None), ["3", "4"]);
    assert_eq!(split(&bench, input.clone(), every(1)).files.len(), 5);
    let whole = split(&bench, input, every(100_000));
    assert_eq!(whole.files[0].0, Suffix::Range(1, 5));
}

#[test]
fn a_range_beyond_the_end_is_an_error() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(3));
    let error = bench
        .run(ToolId::Split, &[input], ranges("1-2,3-7"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
    assert_eq!(error.args, ["7", "3"]);
}

/// Four pages. Part one has no page of its own; part two is on page 3 and has page 4 in it.
fn with_bookmarks() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let p: Vec<usize> = (0..4).map(PdfBuilder::page_number).collect();
    pdf.object("<< /First 6 0 R /Last 12 0 R >>");
    pdf.object("<< /Title (One) /Parent 4 0 R /Next 12 0 R /First 8 0 R /Last 10 0 R /Count 2 >>");
    pdf.object(format!(
        "<< /Title (a) /Parent 6 0 R /Next 10 0 R /Dest [{} 0 R /Fit] >>",
        p[0]
    ));
    pdf.object(format!(
        "<< /Title (b) /Parent 6 0 R /Prev 8 0 R /Dest [{} 0 R /Fit] >>",
        p[1]
    ));
    pdf.object(format!(
        "<< /Title (Two) /Parent 4 0 R /Prev 6 0 R /First 14 0 R /Last 14 0 R \
         /Dest [{} 0 R /Fit] >>",
        p[2]
    ));
    pdf.object(format!(
        "<< /Title (c) /Parent 12 0 R /Dest [{} 0 R /Fit] >>",
        p[3]
    ));
    pdf.numbered(4).catalog("/Outlines 4 0 R").build()
}

#[test]
fn bookmarks_go_with_their_pages() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", with_bookmarks());
    let ran = split(&bench, input.clone(), every(1));
    let all: Vec<_> = ran
        .files
        .iter()
        .map(|(_, path)| bookmarks(path, None))
        .collect();
    assert_eq!(
        all,
        [
            vec!["One > -", "  a > 1"],
            vec!["One > -", "  b > 1"],
            vec!["Two > 1"],
            // The parent stays, because it says what the page belongs to.
            vec!["Two > -", "  c > 1"],
        ]
    );
    // Each one is in one of the files: none is lost.
    assert_eq!(ran.notices, []);

    let ran = split(&bench, input, ranges("1,2"));
    assert_eq!(ran.notices, [Notice::LinksRemoved(2)]);
}

#[test]
fn links_between_the_parts_are_removed() {
    let bench = Bench::new();
    let mut pdf = PdfBuilder::new();
    let link = |goal: usize| {
        format!(
            "<< /Subtype /Link /Rect [0 0 9 9] /Dest [{} 0 R /Fit] >>",
            PdfBuilder::page_number(goal)
        )
    };
    let (one, two, three) = (
        pdf.object(link(0)),
        pdf.object(link(1)),
        pdf.object(link(2)),
    );
    let pdf = pdf
        .page(Page::new("1").entry(&format!("/Annots [{two} 0 R {three} 0 R]")))
        .page(Page::new("2").entry(&format!("/Annots [{one} 0 R]")))
        .page(Page::new("3"));
    let input = bench.file("a.pdf", pdf.build());
    let ran = split(&bench, input, ranges("1-2,3"));
    assert_eq!(links(&ran.files[0].1), [["2"], ["1"]]);
    assert_eq!(ran.notices, [Notice::LinksRemoved(1)]);
}

/// Every page uses its own image, but the list of images is one for the whole document: an
/// object that the pages refer to, or an entry they inherit.
fn with_common_resources(pages: u32, inherited: bool) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let mut state = 7u32;
    let mut list = String::new();
    for n in 0..pages {
        let noise: Vec<u8> = (0..10_000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect();
        let image = pdf.stream(
            "/Type /XObject /Subtype /Image /Width 100 /Height 100 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray",
            &noise,
        );
        // Not used directly by the page, but by a drawing without its own list.
        let drawing = pdf.stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 200]",
            format!("q 200 0 0 200 0 0 cm /Im{n} Do Q").as_bytes(),
        );
        list += &format!("/Im{n} {image} 0 R /Fm{n} {drawing} 0 R ");
    }
    if inherited {
        // The builder gives each page its own fonts, which would hide what it inherits.
        let raw = pdf.inherited(&format!("/Resources << /XObject << {list} >> >>"));
        let contents = (0..pages).map(|n| format!("q 1 0 0 1 100 300 cm /Fm{n} Do Q"));
        let pages = contents.map(|content| Page::new("x").draw(&content));
        let bytes = pages.fold(raw, PdfBuilder::page).build();
        let own = b"/Resources << /Font << /F1 3 0 R >> >>";
        return replace(bytes, own, &[b' '; 38]);
    }
    let list = pdf.object(format!("<< {list} >>"));
    for n in 0..pages {
        pdf = pdf.page(
            Page::new(n.to_string())
                .entry(&format!("/Resources << /XObject {list} 0 R >>"))
                .draw(&format!("q 1 0 0 1 100 300 cm /Fm{n} Do Q")),
        );
    }
    pdf.build()
}

fn replace(mut bytes: Vec<u8>, old: &[u8], new: &[u8]) -> Vec<u8> {
    // The same length, or the positions of the objects would be wrong.
    assert_eq!(old.len(), new.len());
    for start in 0..bytes.len() - old.len() {
        if bytes[start..].starts_with(old) {
            bytes[start..start + old.len()].copy_from_slice(new);
        }
    }
    bytes
}

#[test]
fn a_part_has_only_the_images_of_its_pages() {
    let bench = Bench::new();
    for inherited in [false, true] {
        let input = bench.file("a.pdf", with_common_resources(10, inherited));
        let original = common::draw(&input, 6);
        let ran = split(&bench, input, every(1));
        for (_, path) in &ran.files {
            let size = std::fs::metadata(path).unwrap().len();
            assert!((10_000..13_000).contains(&size), "{size}");
        }
        let part = common::draw(&InputFile::new(&ran.files[6].1), 0);
        assert_eq!(part, original);
        // The image is there, not only a white page.
        let first = common::draw(&InputFile::new(&ran.files[0].1), 0);
        assert_ne!(part, first);
    }
}

/// The first button is on page 1 and the others on page 2.
fn with_radio_buttons(states: [&str; 3]) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    pdf.object(
        "<< /FT /Btn /Ff 49152 /T (choice) /Opt [(red) (green) (blue)] \
         /Kids [6 0 R 8 0 R 10 0 R] >>",
    );
    for state in states {
        pdf.object(format!(
            "<< /Subtype /Widget /Rect [0 0 9 9] /Parent 4 0 R \
             /AP << /N << /{state} 12 0 R /Off 12 0 R >> >> >>"
        ));
    }
    pdf.stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"");
    pdf.page(Page::new("1").entry("/Annots [6 0 R]"))
        .page(Page::new("2").entry("/Annots [8 0 R 10 0 R]"))
        .catalog("/AcroForm << /Fields [4 0 R] >>")
        .build()
}

#[test]
fn a_radio_button_on_two_pages_is_divided() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", with_radio_buttons(["a", "b", "c"]));
    let whole = split(&bench, input.clone(), ranges("1-2"));
    assert_eq!(
        fields(whole.only()),
        [("choice".into(), vec![1, 2, 2])].into()
    );

    let options = |path: &std::path::Path| {
        let pdf = pdfapp_testkit::open(path, None);
        let choice = common::read::field(&pdf, "choice");
        choice.get("/Opt").unwrap().to_string()
    };
    let ran = split(&bench, input, every(1));
    let [(_, one), (_, two)] = &ran.files[..] else {
        panic!("{:?}", ran.files)
    };
    assert_eq!(fields(one), [("choice".into(), vec![1])].into());
    assert_eq!(options(one), "[ (red) ]");
    assert_eq!(fields(two), [("choice".into(), vec![1, 1])].into());
    assert_eq!(options(two), "[ (green) (blue) ]");

    // Here the names of the states are positions in the list, which must not move.
    let input = bench.file("b.pdf", with_radio_buttons(["0", "1", "2"]));
    let ran = split(&bench, input, every(1));
    assert_eq!(options(&ran.files[1].1), "[ (red) (green) (blue) ]");
}

#[test]
fn the_parts_keep_passwords_and_restrictions() {
    let bench = Bench::new();
    let bytes = encrypt(&with_bookmarks(), "user", "owner", Permissions::None);
    let input = bench.file("a.pdf", bytes);
    let run = |input| bench.run(ToolId::Split, &[input], every(3));
    assert_eq!(
        run(input.clone()).unwrap_err().code,
        ErrorCode::PasswordRequired
    );
    let ran = run(input.with_password("user")).unwrap();
    assert_eq!(ran.notices, []);
    for (_, path) in &ran.files {
        for password in ["user", "owner"] {
            verify(path, Some(password));
        }
        let part = InputFile::new(path);
        assert_eq!(
            pdfapp_engine::inspect(&part).unwrap_err().code,
            ErrorCode::PasswordRequired
        );
        let info = pdfapp_engine::inspect(&part.with_password("user")).unwrap();
        assert!(info.encrypted && info.restricted);
    }
    assert_eq!(labels(&ran.files[1].1, Some("user")), ["4"]);
    assert_eq!(
        bookmarks(&ran.files[1].1, Some("user")),
        ["Two > -", "  c > 1"]
    );
}

#[test]
fn a_protected_file_is_divided_quickly() {
    let bench = Bench::new();
    let run = |bytes: Vec<u8>| {
        let input = bench.file("a.pdf", bytes).with_password("user");
        let start = std::time::Instant::now();
        let ran = bench.run(ToolId::Split, &[input], every(1)).unwrap();
        (ran, start.elapsed())
    };
    let plain = numbered(600);
    let (_, normal) = run(plain.clone());
    let (ran, time) = run(encrypt(&plain, "user", "owner", Permissions::None));
    assert_eq!(ran.files.len(), 600);
    // Reading the original, or only checking the password, for each part took much longer.
    assert!(
        time < normal * 4 + std::time::Duration::from_secs(2),
        "{time:?}"
    );
    for n in [0, 1, 599] {
        let (_, path) = &ran.files[n];
        verify(path, Some("user"));
        assert_eq!(labels(path, Some("user")), [(n + 1).to_string()]);
    }
}

/// The parts of a protected file are built one after the other in the same place, except when
/// there are layers.
#[test]
fn nothing_of_a_part_is_in_the_next() {
    let bench = Bench::new();
    for with_layers in [false, true] {
        let mut pdf = PdfBuilder::new();
        let field = pdf.object("<< /Subtype /Widget /FT /Tx /T (one) /Rect [0 0 9 9] >>");
        let layer = pdf.object("<< /Type /OCG /Name (Plan) >>");
        let here = PdfBuilder::page_number(0);
        let page = Page::new("1")
            .entry(&format!("/Annots [{field} 0 R]"))
            .entry(&format!(
                "/Resources << /Properties << /L {layer} 0 R >> >>"
            ))
            .draw("/OC /L BDC EMC");
        let layers = format!("/OCProperties << /OCGs [{layer} 0 R] /D << >> >>");
        let pdf = pdf.page(page).page(Page::new("2")).catalog(&format!(
            "/AcroForm << /Fields [{field} 0 R] >> \
             /Names << /Dests << /Names [(place) [{here} 0 R /Fit]] >> >> {}",
            if with_layers { &layers } else { "" }
        ));
        let bytes = encrypt(&pdf.build(), "user", "owner", Permissions::None);
        let input = bench.file("a.pdf", bytes).with_password("user");
        let ran = bench.run(ToolId::Split, &[input], every(1)).unwrap();
        let keys = |index: usize| {
            let pdf = pdfapp_testkit::open(&ran.files[index].1, Some("user"));
            let mut keys = pdf.get_root().unwrap().keys();
            // qpdf writes it for this kind of protection.
            keys.retain(|key| key != "/Extensions");
            keys.sort();
            keys
        };
        verify(&ran.files[1].1, Some("user"));
        let mut expected = vec!["/AcroForm", "/Names", "/Pages", "/Type"];
        if with_layers {
            expected.insert(2, "/OCProperties");
        }
        assert_eq!(keys(0), expected);
        assert_eq!(keys(1), ["/Pages", "/Type"]);
    }
}
