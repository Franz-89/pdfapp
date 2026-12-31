//! For the tests of the interface: makes PDFs, and reads those that the app made.
//!
//! ```text
//! papers make KIND PATH [PAGES]   KIND: plain, report, lease, slides, signed, heavy, loose,
//!                                 locked, locked-too, restricted, damaged, broken, torn, sizes, colors,
//!                                 turned, noted, whose pages have annotations over them,
//!                                 letter and letter-turned, with lines and an image to change,
//!                                 scan, an image as large as the page, crowded, with 2,000 lines,
//!                                 or named, whose pages have the name of the file too
//! papers measure FOLDER            the documents that the app measures itself with
//! papers draw PATH LONGEST PICTURE [PAGE]
//!                                 the first page, or another, as the engine draws it, all in one picture, whose
//!                                 longest side has so many pixels
//! papers read PATH [PASSWORD]     prints the label and the rotation of each page
//! ```
//!
//! The password of a locked file is `secret`, and `other` for the kind `locked-too`.

use std::path::Path;

use pdfapp_core::{Engine, EngineConfig, InputFile};
use pdfapp_testkit::{
    Page, PdfBuilder, Permissions, check, encrypt, labels, numbered, rotations, to_measure,
};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let word = |place: usize| args.get(place).and_then(|word| word.to_str());
    match word(0) {
        Some("make") => {
            let pages = word(3).map_or(3, |pages| pages.parse().expect("a number of pages"));
            let kind = word(1).expect("a kind");
            let pdf = match kind {
                "named" => named(Path::new(&args[2]), pages),
                _ => make(kind, pages),
            };
            std::fs::write(&args[2], pdf).expect("the file can be written");
        }
        Some("read") => {
            let (path, password) = (Path::new(&args[1]), word(2));
            check(path, password);
            let pages = labels(path, password)
                .into_iter()
                .zip(rotations(path, password));
            pages.for_each(|(label, rotation)| println!("{label} {}", rotation.rem_euclid(360)));
        }
        Some("draw") => {
            let longest = word(2).map(|longest| longest.parse().expect("a number of pixels"));
            let page = word(4).map_or(1, |page| page.parse().expect("a page"));
            let (path, picture) = (Path::new(&args[1]), Path::new(&args[3]));
            draw(path, page, longest.expect("a number of pixels"), picture);
        }
        // What `linux/tools/first_page.py` measures with.
        Some("measure") => to_measure(Path::new(&args[1])),
        _ => panic!(
            "papers make KIND PATH [PAGES] | papers draw PATH LONGEST PICTURE | papers read PATH [PASSWORD]"
        ),
    }
}

/// Nothing of the app is in it: the worker opens the file and draws it.
fn draw(path: &Path, page: u32, longest: u32, picture: &Path) {
    let here = std::env::current_exe().expect("this program has a path");
    // It is beside the app, and this is in the folder of the examples.
    let folder = here.parent().and_then(Path::parent).expect("a folder");
    let engine = Engine::new(EngineConfig::new(folder.join("pdfapp-worker"))).expect("the worker");
    let bitmap = engine
        .render(&InputFile::new(path), page - 1, longest)
        .expect("a page");
    let mut bytes = format!("P6 {} {} 255\n", bitmap.width, bitmap.height).into_bytes();
    for &[red, green, blue, alpha] in bitmap.rgba.as_chunks().0 {
        assert_eq!(alpha, 255, "a page is opaque");
        bytes.extend([red, green, blue]);
    }
    std::fs::write(picture, bytes).expect("the picture can be written");
}

fn make(kind: &str, pages: u32) -> Vec<u8> {
    match kind {
        "plain" => numbered(pages),
        "report" => document(pages, report),
        "lease" => document(pages, lease),
        "slides" => document(pages, slides),
        "heavy" => document(pages, heavy),
        "loose" => loose(pages),
        "signed" => signed(pages),
        "locked" => encrypt(
            &document(pages, lease),
            "secret",
            "secret",
            Permissions::All,
        ),
        "locked-too" => encrypt(&document(pages, lease), "other", "other", Permissions::All),
        "restricted" => encrypt(&document(pages, lease), "", "owner", Permissions::None),
        "damaged" => {
            // Without the table at the end that says where everything is.
            let whole = document(pages, lease);
            let table = b"xref\n0 ";
            let end = whole.windows(table.len()).rposition(|part| part == table);
            whole[..end.expect("a PDF has a table")].to_vec()
        }
        "sizes" => document(pages, |page| match page % 5 {
            1 | 3 => lease(page),
            2 => report(page),
            4 => slides(page),
            _ => lease(page).size(330, 842),
        }),
        // Each page is all of a color of its own.
        "colors" => document(pages, |page| {
            let part = |of: u32| f64::from(of % 6) / 5.0;
            let color = format!("{:.1} {:.1} 0.5 rg", part(page), part(page / 6));
            Page::new(page.to_string()).draw(&format!("{color} 0 0 595 842 re f"))
        }),
        // The page in the middle says that it is something else: it cannot be drawn.
        "torn" => document(pages, |page| match page {
            2 => lease(page).entry("/Type /Outlines"),
            _ => lease(page),
        }),
        "turned" => document(pages, |page| lease(page).rotate(90)),
        "noted" => noted(pages),
        "letter" => letters(pages, 0),
        "letter-turned" => letters(pages, 90),
        "scan" => scan(pages),
        "crowded" => document(pages, crowded),
        "broken" => b"This is not a PDF.".to_vec(),
        _ => panic!("no such kind: {kind}"),
    }
}

/// Its pages say which file they are from: `a1`, `a2`.
fn named(path: &Path, pages: u32) -> Vec<u8> {
    let stem = path.file_stem().expect("a name").to_string_lossy();
    let page = |pdf: PdfBuilder, page| pdf.page(Page::new(format!("{stem}{page}")));
    (1..=pages).fold(PdfBuilder::new(), page).build()
}

fn document(pages: u32, draw: fn(u32) -> Page) -> Vec<u8> {
    let builder = (1..=pages).fold(PdfBuilder::new(), |pdf, page| pdf.page(draw(page)));
    builder.build()
}

fn report(page: u32) -> Page {
    let circle = |x: i32, y: i32, r: i32, color: &str| {
        let k = r * 55 / 100;
        let (left, right, top, bottom) = (x - r, x + r, y + r, y - r);
        format!(
            "{color} rg {left} {y} m {left} {} {} {top} {x} {top} c {} {top} {right} {} {right} {y} c \
             {right} {} {} {bottom} {x} {bottom} c {} {bottom} {left} {} {left} {y} c f",
            y + k,
            x - k,
            x + k,
            y + k,
            y - k,
            x + k,
            x - k,
            y - k
        )
    };
    let hue = f64::from(page % 5) / 5.0;
    Page::new(page.to_string())
        .draw(&format!(
            "0.16 0.22 {:.2} rg 0 0 595 842 re f",
            0.36 + hue / 4.0
        ))
        .draw(&circle(390, 470, 230, "0.88 0.68 0.42"))
        .draw(&circle(170, 270, 130, "0.80 0.45 0.34"))
        .draw("1 1 1 rg 50 730 260 34 re f 50 680 180 34 re f 50 640 60 10 re f")
}

fn lease(page: u32) -> Page {
    let mut lines = "0.15 g 60 740 300 22 re f 0.6 g".to_owned();
    for line in 0..32 {
        let width = if line % 8 == 7 { 210 } else { 475 };
        if line % 8 != 0 {
            lines += &format!(" 60 {} {width} 5 re f", 690 - line * 19);
        }
    }
    Page::new(page.to_string()).draw(&lines)
}

fn slides(page: u32) -> Page {
    Page::new(page.to_string())
        .size(842, 474)
        .draw("0.96 0.94 0.89 rg 0 0 842 474 re f 0.1 g 70 250 420 34 re f")
        .draw("0.55 g 70 215 260 10 re f 0.27 0.42 0.75 rg 70 170 110 8 re f")
}

/// It takes a while to draw.
fn heavy(page: u32) -> Page {
    let mut lines = String::new();
    for line in 0..6000 {
        let (x, y) = (line * 37 % 595, line * 53 % 842);
        lines += &format!("{x} {y} m {} {} l S\n", 595 - x, 842 - y);
    }
    Page::new(page.to_string()).draw("0.2 w").draw(&lines)
}

/// Everything in it is written at full length: it can become much smaller.
fn loose(pages: u32) -> Vec<u8> {
    let report = |pdf: PdfBuilder, page| pdf.page(report(page).draw(&"0 0 m\n".repeat(40_000)));
    (1..=pages).fold(PdfBuilder::new(), report).build()
}

/// On each page a highlight, which tints what is under it, and a box that hides it.
fn noted(pages: u32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 240 60]";
    let tint = pdf.stream(
        &format!("{form} /Resources << /ExtGState << /G << /BM /Multiply >> >> >>"),
        b"/G gs 1 0.9 0.2 rg 0 0 240 60 re f",
    );
    let lid = pdf.stream(form, b"0.6 0.8 1 rg 0 0 240 60 re f");
    let annotation = |kind: &str, bottom: i32, look: usize| {
        let place = format!("/Rect [60 {bottom} 300 {}]", bottom + 60);
        format!("<< /Type /Annot /Subtype /{kind} {place} /F 4 /AP << /N {look} 0 R >> >>")
    };
    let notes = [
        annotation("Highlight", 640, tint),
        annotation("Square", 400, lid),
    ]
    .join(" ");
    let page = |pdf: PdfBuilder, page| pdf.page(lease(page).entry(&format!("/Annots [{notes}]")));
    (1..=pages).fold(pdf, page).build()
}

/// The entry of a page with an image that it calls `/Im`.
fn image(pdf: &mut PdfBuilder, width: usize, height: usize) -> String {
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| {
            let (x, y) = (at % width, at / width);
            // Never the same from one side to the other: it is seen when it is turned.
            let shade = |of: usize, all: usize| (of * 200 / all) as u8;
            [40 + shade(x, width), 40 + shade(y, height), 150]
        })
        .collect();
    let entries = format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB \
         /BitsPerComponent 8"
    );
    let image = pdf.stream(&entries, &pixels);
    format!("/Resources << /XObject << /Im {image} 0 R >> >>")
}

/// Lines and an image to change. The first line has nothing around it. Each page but the first has its number in
/// every line.
fn letters(pages: u32, turned: i32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let image = image(&mut pdf, 120, 80);
    let line = |y: u32, color: &str, size: u32, words: &str, page: u32| {
        let page = if page > 1 {
            format!(" p{page}")
        } else {
            String::new()
        };
        format!("{color} rg BT /F1 {size} Tf 60 {y} Td ({words}{page}) Tj ET\n")
    };
    let page = |pdf: PdfBuilder, page: u32| {
        let content = [
            line(740, "0 0 0", 18, "The parties agree", page),
            line(690, "0 0 0", 18, "on the price of 100", page),
            line(640, "0.1 0.25 0.7", 24, "before the end of May", page),
            line(590, "0 0 0", 12, "in two copies, one for each", page),
            "q 180 0 0 120 60 400 cm /Im Do Q\n".to_owned(),
        ];
        pdf.page(
            Page::new(page.to_string())
                .draw(&content.concat())
                .entry(&image)
                .rotate(turned),
        )
    };
    (1..=pages).fold(pdf, page).build()
}

fn scan(pages: u32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let image = image(&mut pdf, 298, 421);
    let page = |pdf: PdfBuilder, page: u32| {
        pdf.page(
            Page::new(page.to_string())
                .draw("q 595 0 0 842 0 0 cm /Im Do Q")
                .entry(&image),
        )
    };
    (1..=pages).fold(pdf, page).build()
}

/// As many lines as a page of a list of prices has at most: ten columns of two hundred.
fn crowded(page: u32) -> Page {
    let mut lines = "BT /F1 6 Tf\n".to_owned();
    for place in 0..2000 {
        let (column, row) = (place / 200, place % 200);
        let (x, y) = (60 + column * 110, 1640 - row * 7);
        lines += &format!("1 0 0 1 {x} {y} Tm (item {place} at {row}.50) Tj\n");
    }
    Page::new(page.to_string())
        .size(1190, 1684)
        .draw(&(lines + "ET"))
}

fn signed(pages: u32) -> Vec<u8> {
    let pdf = (1..=pages).fold(PdfBuilder::new(), |pdf, page| pdf.page(lease(page)));
    pdf.catalog("/AcroForm << /SigFlags 3 /Fields [<< /FT /Sig /T (s) /V << >> >>] >>")
        .build()
}
