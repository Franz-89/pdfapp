//! Files to use the app with, made here: documents that can be told apart at a glance.

use std::path::{Path, PathBuf};

use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, numbered};
use tempfile::TempDir;

/// A folder with the documents of a test.
pub struct Folder(TempDir);

impl Folder {
    pub fn new() -> Folder {
        Folder(TempDir::with_prefix("docs").unwrap())
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn add(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    /// As many pages, with their number on each.
    pub fn numbered(&self, name: &str, pages: u32) -> PathBuf {
        self.add(name, &numbered(pages))
    }

    /// Every page has the name of its file and its number: `a1`, `a2`.
    pub fn named(&self, name: &str, pages: u32) -> PathBuf {
        let stem = name.trim_end_matches(".pdf");
        let page = |pdf: PdfBuilder, page| pdf.page(Page::new(format!("{stem}{page}")));
        let pdf = (1..=pages).fold(PdfBuilder::new(), page);
        self.add(name, &pdf.build())
    }

    /// The second page cannot be drawn.
    pub fn torn(&self, name: &str) -> PathBuf {
        let pdf = PdfBuilder::new()
            .page(Page::new("1"))
            .page(Page::new("2").entry("/Type /Outlines"))
            .page(Page::new("3"));
        self.add(name, &pdf.build())
    }

    pub fn locked(&self, name: &str, password: &str) -> PathBuf {
        let open = lease(2);
        self.add(name, &encrypt(&open, password, "owner", Permissions::All))
    }

    /// Everything that is in the folder now, in order.
    pub fn names(&self) -> Vec<String> {
        names_in(self.path())
    }

    /// What was not there before.
    pub fn new_since(&self, before: &[String]) -> Vec<PathBuf> {
        let now = self.names().into_iter();
        now.filter(|name| !before.contains(name))
            .map(|name| self.path().join(name))
            .collect()
    }
}

pub fn names_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A circle as PDF draws it, with four curves.
fn circle(x: f32, y: f32, radius: f32) -> String {
    let near = radius * 0.5523;
    let (left, right, low, high) = (x - radius, x + radius, y - radius, y + radius);
    let (a, b, c, d) = (x - near, x + near, y - near, y + near);
    format!(
        "{right} {y} m {right} {d} {b} {high} {x} {high} c {a} {high} {left} {d} {left} {y} c \
         {left} {c} {a} {low} {x} {low} c {b} {low} {right} {c} {right} {y} c f"
    )
}

fn words(x: u32, y: u32, size: u32, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET")
}

const WHITE_PAGE: &str = "1 g 0 0 2000 2000 re f 0 g";

/// Paragraphs under a title.
pub fn lease(pages: u32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    for number in 1..=pages {
        let mut page = Page::new(number.to_string()).draw(WHITE_PAGE);
        page = page.draw(&words(72, 740, 26, "Residential Lease Agreement"));
        for part in 0..5 {
            let top = 660 - part * 120;
            page = page.draw(&words(72, top, 13, &format!("{}. Section", part + 1)));
            for line in 0..5 {
                let width = if line == 4 { 210 } else { 450 };
                page = page.draw(&format!(
                    "0.6 g 72 {} {width} 5 re f 0 g",
                    top - 18 - line * 14
                ));
            }
        }
        pdf = pdf.page(page);
    }
    pdf.build()
}

/// A cover with large shapes.
pub fn report(pages: u32) -> Vec<u8> {
    let cover = Page::new("1")
        .draw("0.15 0.22 0.36 rg 0 0 595 842 re f 0.88 0.67 0.4 rg")
        .draw(&circle(430.0, 440.0, 240.0))
        .draw("0.8 0.44 0.33 rg")
        .draw(&circle(210.0, 240.0, 150.0))
        .draw("1 g")
        .draw(&words(52, 700, 78, "Annual"))
        .draw(&words(52, 612, 78, "Report"))
        .draw(&words(54, 570, 24, "2026"));
    let mut pdf = PdfBuilder::new().page(cover);
    for number in 2..=pages {
        pdf = pdf.page(Page::new(number.to_string()));
    }
    pdf.build()
}

/// Every page has a title, some lines and its number: no two are the same.
pub fn report_of(pages: u32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    for number in 1..=pages {
        let mut page = Page::new(number.to_string()).draw(WHITE_PAGE).draw(&words(
            72,
            740,
            40,
            &format!("Chapter {number}"),
        ));
        for line in 0..28 {
            let width = 450 - (line * number * 37) % 160;
            page = page.draw(&format!("0.6 g 72 {} {width} 6 re f 0 g", 690 - line * 22));
        }
        pdf = pdf.page(page);
    }
    pdf.build()
}

/// Wider than tall.
pub fn slides(pages: u32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    for number in 1..=pages {
        let page = Page::new(number.to_string())
            .size(960, 540)
            .draw("0.97 0.95 0.91 rg 0 0 960 540 re f 0 g")
            .draw(&words(70, 290, 64, "Designing for paper"))
            .draw(&words(72, 235, 26, "A one-day workshop"))
            .draw("0.25 0.45 0.8 rg 72 195 130 8 re f");
        pdf = pdf.page(page);
    }
    pdf.build()
}

pub fn signed() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let signature = pdf.object("<< /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >>");
    let field = pdf.object(format!(
        "<< /Subtype /Widget /FT /Sig /T (s) /V {signature} 0 R /Rect [0 0 9 9] >>"
    ));
    let page = Page::new("1")
        .draw(WHITE_PAGE)
        .draw(&words(72, 740, 30, "Contratto di fornitura"))
        .draw("0.6 g 72 690 450 6 re f 72 672 450 6 re f 72 654 260 6 re f");
    pdf.page(page)
        .catalog(&format!(
            "/AcroForm << /SigFlags 3 /Fields [{field} 0 R] >>"
        ))
        .build()
}

/// The words of the lines of [`with_pieces`], each for what is done with it.
pub const LINES: [&str; 6] = [
    "Total 100",
    "Moved words",
    "Larger words",
    "Red words",
    "Deleted words",
    "Kept words",
];

/// A page of 420 by 300 with six lines on the left and four images on the right, far from each other. Every
/// image has a colour of its own and a darker corner, so that a turned one is seen.
pub fn with_pieces(rotation: i32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let colors: [[u8; 3]; 4] = [[200, 60, 40], [40, 120, 200], [230, 180, 40], [60, 160, 90]];
    let images = colors.map(|color| {
        let mut pixels = color.repeat(12 * 8);
        for row in 0..3 {
            pixels[row * 36..row * 36 + 12].fill(30);
        }
        pdf.stream(
            "/Type /XObject /Subtype /Image /Width 12 /Height 8 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8",
            &pixels,
        )
    });
    let names = (0..).zip(images);
    let names: String = names
        .map(|(at, number)| format!("/Im{at} {number} 0 R "))
        .collect();
    let mut page = Page::new("1")
        .size(420, 300)
        .rotate(rotation)
        .entry(&format!("/Resources << /XObject << {names}>> >>"))
        .draw("1 g 0 0 420 300 re f 0 g");
    for (line, text) in (0..).zip(LINES) {
        page = page.draw(&words(20, 260 - 32 * line, 16, text));
    }
    for at in 0..4 {
        let (x, y) = (220 + 100 * (at % 2), 230 - 80 * (at / 2));
        page = page.draw(&format!("q 60 0 0 40 {x} {y} cm /Im{at} Do Q"));
    }
    pdf.page(page).build()
}

/// How many pixels are in a row of [`with_large_image`]: more than the window ever shows.
pub const WIDE: u32 = 3000;

/// A page with one image, which goes from black to white.
pub fn with_large_image() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let row = (0..WIDE).map(|x| (x * 255 / (WIDE - 1)) as u8);
    let pixels: Vec<u8> = row.collect::<Vec<u8>>().repeat(400);
    let image = pdf.stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {WIDE} /Height 400 /ColorSpace /DeviceGray \
             /BitsPerComponent 8"
        ),
        &pixels,
    );
    let page = Page::new("1")
        .entry(&format!("/Resources << /XObject << /Im {image} 0 R >> >>"))
        .draw("q 450 0 0 60 72 600 cm /Im Do Q");
    pdf.page(page).build()
}

/// Very many short lines on one page, as in a large table.
pub fn crowded(lines: u32) -> Vec<u8> {
    let mut page = Page::new("1").draw(WHITE_PAGE);
    for line in 0..lines {
        let (column, row) = (line % 20, line / 20);
        page = page.draw(&words(
            20 + 28 * column,
            830 - 8 * row,
            6,
            &line.to_string(),
        ));
    }
    PdfBuilder::new().page(page).build()
}

/// A page that is an image from edge to edge, as a scanner makes them.
pub fn scan() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let pixels: Vec<u8> = (0..60 * 85).map(|at| 215 + (at % 7) as u8 * 5).collect();
    let image = pdf.stream(
        "/Type /XObject /Subtype /Image /Width 60 /Height 85 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        &pixels,
    );
    let page = Page::new("1")
        .entry(&format!("/Resources << /XObject << /Im {image} 0 R >> >>"))
        .draw("q 595 0 0 842 0 0 cm /Im Do Q")
        // As a program that reads scans writes them: to search for, and not to see.
        .draw("BT 3 Tr /F1 24 Tf 72 600 Td (Unseen words) Tj ET");
    pdf.page(page).build()
}

/// Without the table that says where everything is.
pub fn damaged() -> Vec<u8> {
    let whole = lease(2);
    let end = whole.windows(4).rposition(|word| word == b"xref").unwrap();
    whole[..end - 5].to_vec()
}

/// Much larger than it needs to be.
pub fn bulky() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    for number in 1..=4 {
        let mut page = Page::new(number.to_string());
        for line in 0..6000 {
            page = page.draw(&format!("0.5 g 72 {} 450 1 re f", line % 800));
        }
        pdf = pdf.page(page);
    }
    pdf.build()
}

/// A sunset over the mountains.
pub fn photo(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        let down = y as f32 / height as f32;
        for x in 0..width {
            let across = x as f32 / width as f32;
            let first = 0.55 + (across - 0.3).abs() * 1.1;
            let second = 0.45 + (across - 0.7).abs() * 0.9;
            let is_mountain = down > first.min(second);
            let sky = [
                96.0 + 120.0 * down,
                110.0 + 50.0 * down,
                180.0 - 70.0 * down,
            ];
            let color = if is_mountain { [42.0, 52.0, 82.0] } else { sky };
            pixels.extend(color.map(|part| part as u8));
        }
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    file
}
