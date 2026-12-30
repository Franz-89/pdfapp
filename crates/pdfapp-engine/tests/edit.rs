//! What is added to a page is where it was put and looks as in the apps, and all the rest is as it
//! was.

mod common;
mod pictures;
#[path = "../../pdfapp-page/tests/page/raster.rs"]
mod raster;

use common::read::{dict, objects, verify};
use common::{Bench, Ran};
use jpeg_encoder::ColorType;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Suffix, ToolId};
use pdfapp_engine::Renderer;
use pdfapp_page::*;
use pdfapp_testkit::{
    Page, PdfBuilder, Permissions, RawPdf, check, encrypt, labels, numbered, open,
};
use qpdf::{
    ObjectStreamMode, QPdf, QPdfArray, QPdfDictionary, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};
use raster::Canvas;

const RED: Color = Color(220, 0, 0);
const BLUE: Color = Color(0, 60, 220);

fn object(id: u64, page: u32, place: Rect, content: Content) -> Object {
    Object {
        id: ObjectId(id),
        page: PageKey(page),
        placement: Placement::new(place),
        opacity: 1.0,
        content,
    }
}

fn shape(kind: ShapeKind, stroke: Option<f64>, fill: Option<Color>) -> Content {
    let stroke = stroke.map(|width| Stroke { color: BLUE, width });
    Content::Shape(Shape { kind, stroke, fill })
}

/// A square of one color.
fn block(id: u64, page: u32, left: f64, top: f64, color: Color) -> Object {
    let place = Rect::new(left, top, left + 20.0, top + 20.0);
    object(
        id,
        page,
        place,
        shape(ShapeKind::Rectangle, None, Some(color)),
    )
}

fn text(id: u64, page: u32, place: Rect, text: &str) -> Object {
    object(id, page, place, Content::Text(TextBox::new(text)))
}

fn edits(objects: Vec<Object>) -> Options {
    Options::new().with("edits", EditList::new(objects))
}

/// Runs the tool on one document without images.
fn edit(bench: &Bench, pdf: impl AsRef<[u8]>, objects: Vec<Object>) -> Result<Ran, PdfError> {
    let input = bench.file("a.pdf", pdf);
    bench.run(ToolId::Edit, &[input], edits(objects))
}

/// A page at two pixels for each point, as PDFium draws it.
struct Seen {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

const SCALE: f64 = 2.0;

impl Seen {
    fn new(file: &InputFile, page: u32) -> Seen {
        let dpi = (72.0 * SCALE) as u32;
        let bitmap = Renderer::new().render_at_dpi(file, page, dpi).unwrap();
        Seen {
            width: bitmap.width as usize,
            height: bitmap.height as usize,
            rgba: bitmap.rgba,
        }
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let at = (y * self.width + x) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
    }

    /// The color at a point of the page.
    fn at(&self, x: f64, y: f64) -> Color {
        let [r, g, b] = self.pixel((x * SCALE) as usize, (y * SCALE) as usize);
        Color(r, g, b)
    }

    /// The pixels that are not the same in another picture, without those within these boxes.
    fn changes(&self, other: &Seen, without: &[Rect]) -> usize {
        assert_eq!((self.width, self.height), (other.width, other.height));
        let pixels = (0..self.height).flat_map(|y| (0..self.width).map(move |x| (x, y)));
        pixels
            .filter(|&(x, y)| self.pixel(x, y) != other.pixel(x, y))
            .filter(|&(x, y)| {
                let at = Point::new((x as f64 + 0.5) / SCALE, (y as f64 + 0.5) / SCALE);
                !without.iter().any(|rect| rect.contains(at))
            })
            .count()
    }
}

/// The pixels that are nowhere near what they should be: each must be between the darkest and the
/// lightest of those around the same place, as two programs soften the edges in their own way.
/// Around images it is twice as far: PDFium makes them reach the next whole pixel on every side.
fn far_from(expected: &Canvas, seen: &Seen, images: &[Rect]) -> usize {
    const TOLERANCE: u8 = 24;
    let pixels = &expected.pixels;
    let (width, height) = (pixels.width() as usize, pixels.height() as usize);
    assert_eq!((width, height), (seen.width, seen.height));
    let wanted = |x: usize, y: usize| {
        let pixel = pixels.pixel(x as u32, y as u32).unwrap();
        [pixel.red(), pixel.green(), pixel.blue()]
    };
    let is_near = |around: &dyn Fn(usize, usize) -> [u8; 3], x: usize, y: usize, value: [u8; 3]| {
        let (mut low, mut high) = ([255; 3], [0; 3]);
        let point = Point::new(x as f64 / SCALE, y as f64 / SCALE);
        let far = if images.iter().any(|image| image.contains(point)) {
            2
        } else {
            1
        };
        for near_y in y.saturating_sub(far)..=(y + far).min(height - 1) {
            for near_x in x.saturating_sub(far)..=(x + far).min(width - 1) {
                for (i, part) in around(near_x, near_y).into_iter().enumerate() {
                    low[i] = part.min(low[i]);
                    high[i] = part.max(high[i]);
                }
            }
        }
        (0..3).all(|i| {
            let range = low[i].saturating_sub(TOLERANCE)..=high[i].saturating_add(TOLERANCE);
            range.contains(&value[i])
        })
    };
    let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    all.filter(|&(x, y)| {
        !is_near(&wanted, x, y, seen.pixel(x, y))
            || !is_near(&|x, y| seen.pixel(x, y), x, y, wanted(x, y))
    })
    .count()
}

/// Beside the pictures of [`Canvas::save`].
fn save(seen: &Seen, name: &str) {
    let mut canvas = Canvas::new(seen.width as f64, seen.height as f64, 1.0);
    canvas.pixels.data_mut().copy_from_slice(&seen.rgba);
    canvas.save(name);
}

/// One object of each kind, and some that are turned or transparent, on 300 x 200 points.
fn everything() -> Vec<Object> {
    let place = |x: f64, y: f64| Rect::new(x, y, x + 80.0, y + 40.0);
    let wave = (0..40).map(|i| {
        let t = f64::from(i) / 39.0;
        Point::new(t, 0.5 + 0.5 * (t * 12.0).sin())
    });
    let lines = vec![wave.collect(), vec![Point::new(0.5, 0.5)]];
    let ink = Ink {
        strokes: lines.clone(),
        color: RED,
        width: 3.0,
    };
    let signature = DrawnSignature {
        strokes: lines,
        color: BLUE,
        width: 2.0,
        drawn_size: None,
    };
    let accents = TextBox {
        color: BLUE,
        size: 14.0,
        ..TextBox::new("AVATAR x\u{30c} q\u{323} Ǚ Việt fi, on two lines")
    };
    let mut all = vec![
        object(1, 0, place(10.0, 10.0), Content::Text(accents.clone())),
        object(
            2,
            0,
            place(110.0, 10.0),
            shape(ShapeKind::Rectangle, Some(4.0), Some(RED)),
        ),
        object(
            3,
            0,
            place(210.0, 10.0),
            shape(ShapeKind::Ellipse, Some(4.0), Some(RED)),
        ),
        object(
            4,
            0,
            place(10.0, 80.0),
            shape(ShapeKind::Arrow, Some(3.0), None),
        ),
        object(5, 0, place(110.0, 80.0), Content::Ink(ink)),
        object(
            6,
            0,
            place(210.0, 80.0),
            Content::Signature(Signature::Drawn(signature)),
        ),
        object(7, 0, place(10.0, 140.0), Content::Image(ImageRef(0))),
        object(8, 0, place(110.0, 140.0), Content::Text(accents)),
        object(9, 0, place(210.0, 140.0), Content::Image(ImageRef(0))),
    ];
    all.push(object(
        10,
        0,
        Rect::new(100.0, 0.0, 150.0, 200.0),
        Content::Highlight(Highlight {
            color: Color::HIGHLIGHT,
            quads: vec![Rect::new(0.0, 0.0, 1.0, 1.0).into()],
        }),
    ));
    for (index, angle) in [(1, 20.0), (3, -35.0), (6, 10.0), (7, 15.0)] {
        all[index].placement.angle = angle;
    }
    for index in [2, 7, 8] {
        all[index].opacity = 0.5;
    }
    all
}

/// The image that the test canvas draws: red, green, blue and grey.
fn four_colors() -> Vec<u8> {
    let colors = [[255u16, 0, 0], [0, 200, 0], [0, 0, 255], [128, 128, 128]];
    let side = 64;
    let color = |x, y| colors[pictures::quarter(x, y, side, side)];
    pictures::Png::new(side, side, png::ColorType::Rgb, 8)
        .pixels(|x, y| color(x, y).to_vec())
        .build()
}

#[test]
fn a_saved_page_looks_as_in_the_apps_however_it_is_turned_and_cropped() {
    let bench = Bench::new();
    let image = bench.file("a.png", four_colors());
    let mut canvas = Canvas::new(300.0, 200.0, SCALE);
    canvas.show(&everything());
    canvas.save("engine-expected.png");
    let images = everything()
        .into_iter()
        .filter(|object| object.content.image().is_some());
    let images: Vec<Rect> = images
        .map(|object| object.placement.bounds().grown(1.5))
        .collect();
    // The page is larger than what is seen of it, and does not start at zero.
    for unit in [1.0, 2.0] {
        for turned in [0, 90, 180, 270] {
            let (width, height) = if turned % 180 == 0 {
                (300.0, 200.0)
            } else {
                (200.0, 300.0)
            };
            let (right, top) = (30.0 + width / unit, 50.0 + height / unit);
            let entries = format!(
                "/Contents [] /MediaBox [-10 -20 900 800] /CropBox [30 50 {right} {top}] \
                 /UserUnit {unit}"
            );
            let page = Page::new("a").no_size().rotate(turned).entry(&entries);
            let input = bench.file("a.pdf", PdfBuilder::new().page(page).build());
            let inputs = [input, image.clone()];
            let ran = bench
                .run(ToolId::Edit, &inputs, edits(everything()))
                .unwrap();
            check(ran.only(), None);
            let mut result = InputFile::new(ran.only());
            if unit != 1.0 {
                // PDFium draws a page in its own units: here they are larger, and the picture too.
                let bytes = std::fs::read(ran.only()).unwrap();
                result = bench.file("unit.pdf", bytes);
            }
            let dpi = (72.0 * SCALE * unit) as u32;
            let bitmap = Renderer::new().render_at_dpi(&result, 0, dpi).unwrap();
            let seen = Seen {
                width: bitmap.width as usize,
                height: bitmap.height as usize,
                rgba: bitmap.rgba,
            };
            save(&seen, &format!("engine-{turned}-{unit}.png"));
            // PDFium moves small letters to whole pixels: the dots of some accents are too far.
            let far = far_from(&canvas, &seen, &images);
            assert!(far <= 10, "{far} pixels, turned {turned}, unit {unit}");
        }
    }
}

/// The same with Poppler, where it is installed.
fn by_poppler(file: &std::path::Path) -> Option<Seen> {
    let output = std::process::Command::new("pdftoppm")
        .args(["-r", "144", "-f", "1", "-l", "1"])
        .arg(file)
        .output()
        .ok()?;
    // "P6", the width, the height and 255, each followed by one white space.
    let mut parts = output.stdout.splitn(5, |byte| byte.is_ascii_whitespace());
    let mut next = || std::str::from_utf8(parts.next()?).ok();
    next()?;
    let (width, height) = (next()?.parse().ok()?, next()?.parse().ok()?);
    next()?;
    let pixels = parts.next()?;
    let rgba = pixels
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255]);
    Some(Seen {
        width,
        height,
        rgba: rgba.collect(),
    })
}

/// What a page has under its label, and may leave in disorder.
const CONTENTS: &[&[u8]] = &[
    b"0.5 0 0 0.5 60 60 cm 1 0 0 rg 0.2 g 0 0 50 50 re f",
    b"q q 2 0 0 2 0 0 cm 1 0 0 RG 0 0 30 30 re S",
    b"0 0 30 30 re W n 0 1 0 rg 0 0 90 90 re f",
    // States restored that were never saved: readers go on with the one there is.
    b"1 0 0 1 50 50 cm 1 0 0 rg Q 0 0 30 30 re f",
    b"1 0 0 rg 1 0 0 1 20 0 cm Q 0 0 30 30 re f q Q Q 40 40 5 5 re f Q",
    // Cut in the middle of something.
    b"BT /F1 20 Tf 5 5 Td 1 0 0 rg 3 Tr 50 Tz (abc) Tj",
    b"0 1 0 rg 0 0 25 25 re f 0 0 200 200 re",
    b"0 1 0 rg 0 0 25 25 re f BT (cut",
    b"0 1 0 rg 0 0 25 25 re f BT [(cut) 3 <41",
    b"0 1 0 rg 0 0 25 25 re f 1 0 0",
    b"/P << /MCID 0 >> BDC BX 0 1 0 rg 0 0 25 25 re f",
    b"q 30 0 0 30 0 0 cm BI /W 2 /H 2 /BPC 8 /CS /G ID Q(q[ EI",
    b"/None gs /None Do 0 0 25 25 re f",
];

#[test]
fn whatever_state_the_page_leaves_the_rest_stays_and_what_is_added_is_in_place() {
    let bench = Bench::new();
    // Written in one piece, and in two that divide it anywhere. Not inside the names of an image,
    // where the readers themselves do not agree on what comes next.
    for content in CONTENTS {
        let is_image = content.windows(3).any(|letters| letters == b"BI ");
        let half = if is_image { 0 } else { content.len() / 2 };
        for cut in [content.len(), half] {
            let mut builder = PdfBuilder::new();
            let (first, second) = content.split_at(cut);
            let parts = [builder.stream("", first), builder.stream("", second)];
            let [first, second] = parts;
            let page = Page::new("a")
                .size(200, 200)
                .entry(&format!("/Contents [{first} 0 R {second} 0 R]"));
            let input = bench.file("a.pdf", builder.page(page).build());
            let added = [
                block(1, 0, 100.0, 40.0, RED),
                block(2, 0, 10.0, 170.0, BLUE),
            ];
            let ran = bench
                .run(
                    ToolId::Edit,
                    std::slice::from_ref(&input),
                    edits(added.to_vec()),
                )
                .unwrap();
            check(ran.only(), None);
            let name = String::from_utf8_lossy(content);
            let boxes = added.clone().map(|object| object.placement.bounds());
            let result = InputFile::new(ran.only());
            let pictures = [
                (Some(Seen::new(&input, 0)), Some(Seen::new(&result, 0))),
                (by_poppler(&input.path), by_poppler(ran.only())),
            ];
            for (before, after) in pictures {
                let (Some(before), Some(after)) = (before, after) else {
                    continue;
                };
                assert_eq!(before.changes(&after, &boxes), 0, "{name} {cut}");
                for (color, [x, y]) in [
                    (RED, [101.0, 41.0]),
                    (RED, [119.0, 59.0]),
                    (BLUE, [20.0, 180.0]),
                ] {
                    assert_eq!(after.at(x, y), color, "{name} {cut}");
                }
            }
        }
    }
}

#[test]
fn a_content_that_cannot_be_read_is_not_written_on() {
    let bench = Bench::new();
    let mut builder = PdfBuilder::new();
    let content = builder.stream("/Filter /ASCIIHexDecode", b"28 zz 71");
    let page = Page::new("a").entry(&format!("/Contents {content} 0 R"));
    let pdf = builder.page(page).numbered(1).build();
    let error = edit(&bench, &pdf, vec![block(1, 0, 50.0, 50.0, RED)]).unwrap_err();
    assert_eq!(error.code, ErrorCode::DamagedPdf);
    edit(&bench, &pdf, vec![block(1, 1, 50.0, 50.0, RED)]).unwrap();
}

/// The streams of the content of a page, as they are read.
fn contents(page: &QPdfDictionary) -> Vec<Vec<u8>> {
    let contents = page.get("/Contents").unwrap();
    let parts: Vec<_> = match contents.get_type() {
        QPdfObjectType::Array => QPdfArray::from(contents).iter().collect(),
        _ => vec![contents],
    };
    let read = |part| {
        QPdfStream::from(part)
            .get_data(StreamDecodeLevel::All)
            .unwrap()
            .to_vec()
    };
    parts.into_iter().map(read).collect()
}

#[test]
fn the_original_content_is_there_byte_for_byte() {
    let bench = Bench::new();
    for content in CONTENTS {
        let mut builder = PdfBuilder::new();
        let number = builder.stream("", content);
        let page = Page::new("a").entry(&format!("/Contents {number} 0 R"));
        let pdf = builder.page(page).build();
        let ran = edit(&bench, pdf, vec![block(1, 0, 50.0, 50.0, RED)]).unwrap();
        let page = open(ran.only(), None).get_page(0).unwrap();
        let parts = contents(&page);
        let [before, middle @ .., added] = &parts[..] else {
            panic!("{parts:?}")
        };
        assert_eq!(before, b"q\n");
        assert!(added.ends_with(b"Q\n"));
        let middle: Vec<u8> = middle
            .iter()
            .filter(|part| *part != b"q\n")
            .flatten()
            .copied()
            .collect();
        assert_eq!(middle, *content);
    }
}

#[test]
fn only_the_page_asked_for_changes() {
    let bench = Bench::new();
    // Two pages with the same content and resources, one that inherits them, and one twice.
    let mut builder = PdfBuilder::new();
    let content = builder.stream("", b"BT /F1 30 Tf 9 9 Td (a) Tj ET");
    let resources = builder.object("<< /Font 8 0 R /ExtGState << /Added1 << /ca 1 >> >> >>");
    assert_eq!(resources, 6);
    let fonts = builder.object("<< /F1 3 0 R /Added1 3 0 R >>");
    assert_eq!(fonts, 8);
    let shared = format!("/Contents {content} 0 R /Resources {resources} 0 R");
    let third = PdfBuilder::page_number(2);
    let pdf = builder
        .page(Page::new("a").size(100, 100).entry(&shared))
        .page(Page::new("a").size(100, 100).entry(&shared))
        .page(Page::new("a").size(100, 100))
        .inherited(&format!(
            "/Kids [{} 0 R {} 0 R {third} 0 R {third} 0 R] /Count 4",
            PdfBuilder::page_number(0),
            PdfBuilder::page_number(1)
        ))
        .build();
    let input = bench.file("a.pdf", pdf);
    for page in 0..4 {
        let mut words = text(1, page, Rect::new(10.0, 10.0, 90.0, 40.0), "added");
        words.opacity = 0.5;
        let options = edits(vec![words, block(2, page, 40.0, 40.0, RED)]);
        let ran = bench
            .run(ToolId::Edit, std::slice::from_ref(&input), options)
            .unwrap();
        verify(ran.only(), None);
        assert_eq!(ran.progress, [(1, 1)]);
        let result = InputFile::new(ran.only());
        for other in 0..4 {
            let changes = Seen::new(&input, other).changes(&Seen::new(&result, other), &[]);
            assert_eq!(changes > 0, other == page, "{page} {other}");
        }
        // The names there were still say the same.
        let pdf = open(ran.only(), None);
        let resources = dict(pdf.get_page(page).unwrap().get("/Resources").unwrap()).unwrap();
        let fonts = dict(resources.get("/Font").unwrap()).unwrap();
        let first = dict(fonts.get("/F1").unwrap()).unwrap();
        assert_eq!(first.get("/BaseFont").unwrap().as_name(), "/Helvetica");
    }
}

#[test]
fn resources_of_the_parents_are_kept() {
    let bench = Bench::new();
    let mut raw = RawPdf::new();
    let (font, pages, page) = (raw.reserve(), raw.reserve(), raw.reserve());
    raw.set(
        font,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    raw.set(
        pages,
        format!(
            "<< /Type /Pages /Count 1 /Kids [{page} 0 R] /MediaBox [0 0 100 100] /Resources \
             << /Font << /Big {font} 0 R >> /Pattern << /P {font} 0 R >> >> >>"
        ),
    );
    let content = raw.add_stream("", b"BT /Big 30 Tf 9 9 Td (a) Tj ET");
    let entries = format!("/Parent {pages} 0 R /Contents {content} 0 R");
    raw.set(page, format!("<< /Type /Page {entries} >>"));
    let root = raw.add(format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    let pdf = raw.finish(root);
    let input = bench.file("a.pdf", pdf);
    let options = edits(vec![text(1, 0, Rect::new(10.0, 10.0, 90.0, 40.0), "added")]);
    let ran = bench
        .run(ToolId::Edit, std::slice::from_ref(&input), options)
        .unwrap();
    let pdf = open(ran.only(), None);
    let page = pdf.get_page(0).unwrap();
    let resources = dict(page.get("/Resources").unwrap()).unwrap();
    assert!(resources.has("/Pattern"));
    assert_eq!(
        dict(resources.get("/Font").unwrap()).unwrap().keys().len(),
        2
    );
    let parent = dict(page.get("/Parent").unwrap()).unwrap();
    let parent = dict(parent.get("/Resources").unwrap()).unwrap();
    assert_eq!(dict(parent.get("/Font").unwrap()).unwrap().keys(), ["/Big"]);
}

/// The images and the fonts in the file.
fn count(pdf: &QPdf, key: &str, value: &str) -> usize {
    let is = |entries: QPdfDictionary| {
        entries
            .get(key)
            .is_some_and(|v| v.get_type() == QPdfObjectType::Name && v.as_name() == value)
    };
    objects(pdf)
        .into_iter()
        .filter(|object| match object.get_type() {
            QPdfObjectType::Stream => is(QPdfStream::from(object.clone()).get_dictionary()),
            QPdfObjectType::Dictionary => is(object.clone().into()),
            _ => false,
        })
        .count()
}

#[test]
fn an_image_and_a_font_are_in_the_file_once() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(3));
    let photo = pictures::jpeg(40, 20, ColorType::Rgb, &pictures::quarters(40, 20));
    // The same file twice, and one that no object uses, which is not even looked at.
    let inputs = [
        input,
        bench.file("a.jpg", &photo),
        bench.file("b.jpg", &photo),
        bench.file("unused.png", "not an image"),
    ];
    let place = Rect::new(50.0, 50.0, 150.0, 100.0);
    let mut list = Vec::new();
    for page in 0..3 {
        let id = u64::from(page) * 10;
        list.push(object(id + 1, page, place, Content::Image(ImageRef(0))));
        list.push(object(id + 2, page, place, Content::Image(ImageRef(1))));
        list.push(text(id + 3, page, place, "the same font"));
        let mut faded = text(id + 4, page, place, "and in a group");
        faded.opacity = 0.5;
        list.push(faded);
    }
    let ran = bench.run(ToolId::Edit, &inputs, edits(list)).unwrap();
    verify(ran.only(), None);
    let pdf = open(ran.only(), None);
    assert_eq!(count(&pdf, "/Subtype", "/Image"), 1);
    assert_eq!(count(&pdf, "/Subtype", "/CIDFontType2"), 1);
    assert_eq!(count(&pdf, "/Type", "/ExtGState"), 1);
    // The bytes of the photo are those of its file.
    let image = objects(&pdf).into_iter().find(|object| {
        object.get_type() == QPdfObjectType::Stream
            && QPdfStream::from(object.clone())
                .get_dictionary()
                .has("/Width")
    });
    let data = QPdfStream::from(image.unwrap())
        .get_data(StreamDecodeLevel::None)
        .unwrap();
    assert_eq!(data.as_ref(), photo);
    // Only the letters used: a whole font takes hundreds of kilobytes.
    assert!(std::fs::metadata(ran.only()).unwrap().len() < 40_000);
}

#[test]
fn a_photo_stored_on_a_side_is_upright() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(1));
    for orientation in 1..=8 {
        let photo = pictures::jpeg(40, 20, ColorType::Rgb, &pictures::quarters(40, 20));
        let photo = pictures::with_exif(&photo, orientation, None);
        let as_page = [bench.file("a.jpg", photo)];
        let size = Options::new().with("page-size", "image");
        let page = bench.run(ToolId::ImagesToPdf, &as_page, size).unwrap();
        let page = Seen::new(&InputFile::new(page.only()), 0);

        let place = Rect::new(100.0, 100.0, 180.0, 180.0);
        let list = vec![object(1, 0, place, Content::Image(ImageRef(0)))];
        let inputs = [input.clone(), as_page[0].clone()];
        let ran = bench.run(ToolId::Edit, &inputs, edits(list)).unwrap();
        let seen = Seen::new(&InputFile::new(ran.only()), 0);
        for (x, y) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let at = |side: usize, part: f64| (side as f64 * part) as usize;
            let expected = page.pixel(at(page.width, x), at(page.height, y));
            let Color(r, g, b) = seen.at(100.0 + 80.0 * x, 100.0 + 80.0 * y);
            pictures::assert_close(&[r, g, b], expected);
        }
    }
}

#[test]
fn a_transparent_png_lets_the_page_through_and_a_highlight_keeps_the_text_black() {
    let bench = Bench::new();
    let page = Page::new("a").size(200, 200).draw("0 g 0 100 200 100 re f");
    let input = bench.file("a.pdf", PdfBuilder::new().page(page).build());
    let clear = pictures::Png::new(8, 8, png::ColorType::Rgba, 8)
        .pixels(|x, _| vec![255, 0, 0, if x < 4 { 0 } else { 255 }])
        .build();
    let inputs = [input, bench.file("a.png", clear)];
    let list = vec![
        object(
            1,
            0,
            Rect::new(20.0, 20.0, 60.0, 60.0),
            Content::Image(ImageRef(0)),
        ),
        object(
            2,
            0,
            Rect::new(100.0, 50.0, 150.0, 150.0),
            Content::Highlight(Highlight {
                color: Color::HIGHLIGHT,
                quads: vec![Rect::new(0.0, 0.0, 1.0, 1.0).into()],
            }),
        ),
    ];
    let ran = bench.run(ToolId::Edit, &inputs, edits(list)).unwrap();
    let seen = Seen::new(&InputFile::new(ran.only()), 0);
    assert_eq!(seen.at(25.0, 40.0), Color::BLACK);
    assert_eq!(seen.at(55.0, 40.0), Color(255, 0, 0));
    assert_eq!(seen.at(125.0, 75.0), Color::BLACK);
    assert_eq!(seen.at(125.0, 125.0), Color::HIGHLIGHT);
}

#[test]
fn letters_that_cannot_be_written_are_refused_without_being_logged() {
    let bench = Bench::new();
    let place = Rect::new(10.0, 10.0, 200.0, 40.0);
    let list = vec![
        text(1, 0, place, "good"),
        text(2, 0, place, "secret 漢 and 漢字 \u{7}"),
    ];
    let error = edit(&bench, numbered(1), list).unwrap_err();
    assert_eq!(error.code, ErrorCode::MissingCharacters);
    assert_eq!(error.args, ["漢 字 U+0007", "2"]);
    for logged in [error.to_string(), format!("{error:?}")] {
        assert!(
            !logged.contains('漢') && !logged.contains("secret"),
            "{logged}"
        );
    }
}

#[test]
fn a_page_or_an_image_that_is_not_there_is_an_error() {
    let bench = Bench::new();
    let error = edit(&bench, numbered(2), vec![block(1, 2, 0.0, 0.0, RED)]).unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
    assert_eq!(error.args, ["3", "2"]);

    let place = Rect::new(0.0, 0.0, 9.0, 9.0);
    let picture = || edits(vec![object(1, 0, place, Content::Image(ImageRef(1)))]);
    let document = bench.file("a.pdf", numbered(1));
    let good = bench.file("a.png", four_colors());
    let run = |inputs: &[InputFile]| bench.run(ToolId::Edit, inputs, picture()).unwrap_err();
    let error = run(&[document.clone(), good.clone()]);
    assert_eq!(error.code, ErrorCode::InvalidOption);
    let error = run(&[
        document.clone(),
        good.clone(),
        bench.file("b.png", "nothing"),
    ]);
    assert_eq!(
        (error.code, error.input),
        (ErrorCode::UnsupportedImage, Some(2))
    );
    let error = run(&[document, good, InputFile::new("missing.png")]);
    assert_eq!(
        (error.code, error.input),
        (ErrorCode::FileNotFound, Some(2))
    );
}

#[test]
fn passwords_and_restrictions_stay() {
    let bench = Bench::new();
    for (user, password) in [("user", Some("user")), ("", None)] {
        let bytes = encrypt(&numbered(1), user, "owner", Permissions::None);
        let mut input = bench.file("a.pdf", bytes);
        if let Some(password) = password {
            input = input.with_password(password);
        }
        let list = vec![text(1, 0, Rect::new(10.0, 10.0, 200.0, 40.0), "added")];
        let ran = bench.run(ToolId::Edit, &[input], edits(list)).unwrap();
        check(ran.only(), password);
        let mut result = InputFile::new(ran.only());
        if let Some(password) = password {
            let error = pdfapp_engine::inspect(&result).unwrap_err();
            assert_eq!(error.code, ErrorCode::PasswordRequired);
            result = result.with_password(password);
        }
        let info = pdfapp_engine::inspect(&result).unwrap();
        assert!(info.encrypted && info.restricted);
    }
}

#[test]
fn the_person_is_told_what_the_result_lost() {
    let bench = Bench::new();
    let marks = || vec![block(1, 0, 50.0, 50.0, RED), block(2, 0, 300.0, 300.0, RED)];
    let ran = edit(&bench, numbered(1), marks()).unwrap();
    assert_eq!(
        (&ran.files[0].0, &ran.notices[..]),
        (&Suffix::Tool, &[][..])
    );

    let field =
        "/Annots [<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /Rect [60 700 200 780] >>]";
    let pdf = PdfBuilder::new()
        .page(Page::new("a").size(600, 800).entry(field))
        .catalog(
            "/AcroForm << /Fields [] /SigFlags 3 >> /StructTreeRoot << /Type /StructTreeRoot >>",
        )
        .build();
    let ran = edit(&bench, &pdf, marks()).unwrap();
    let told = [
        Notice::SignatureInvalidated,
        Notice::AddedNotDescribed,
        Notice::ObjectsCovered(1),
    ];
    assert_eq!(ran.notices, told);
    let root = open(ran.only(), None).get_root().unwrap();
    assert!(root.has("/StructTreeRoot") && root.has("/AcroForm"));

    // Nothing was added, so only what saving does is told.
    let ran = edit(&bench, &pdf, Vec::new()).unwrap();
    assert_eq!(ran.notices, [Notice::SignatureInvalidated]);
}

#[test]
fn an_object_that_shows_nothing_leaves_nothing() {
    let bench = Bench::new();
    let mut invisible = block(1, 0, 50.0, 50.0, RED);
    invisible.opacity = 0.0;
    let empty = text(2, 0, Rect::new(10.0, 10.0, 90.0, 40.0), "");
    let ran = edit(&bench, numbered(1), vec![invisible, empty]).unwrap();
    assert_eq!(labels(ran.only(), None), ["1"]);
    let page = open(ran.only(), None).get_page(0).unwrap();
    assert_eq!(contents(&page).len(), 1);
}

#[test]
fn the_version_of_the_format_is_the_one_needed() {
    let bench = Bench::new();
    let old = |version: &str| {
        let mut pdf = numbered(1);
        pdf[..8].copy_from_slice(format!("%PDF-{version}").as_bytes());
        pdf
    };
    let version = |ran: Ran| open(ran.only(), None).get_pdf_version();
    let mut clear = block(1, 0, 50.0, 50.0, RED);
    clear.opacity = 0.5;
    let plain = block(1, 0, 50.0, 50.0, RED);
    assert_eq!(
        version(edit(&bench, old("1.1"), vec![plain.clone()]).unwrap()),
        "1.3"
    );
    assert_eq!(
        version(edit(&bench, old("1.1"), vec![clear.clone()]).unwrap()),
        "1.4"
    );
    assert_eq!(
        version(edit(&bench, old("1.7"), vec![clear]).unwrap()),
        "1.7"
    );
}

#[test]
fn a_result_can_be_edited_again() {
    let bench = Bench::new();
    let mut input = bench.file("a.pdf", numbered(1));
    for round in 0..3 {
        let top = 50.0 + 40.0 * f64::from(round);
        let place = Rect::new(50.0, top, 250.0, top + 30.0);
        let list = vec![text(1, 0, place, &format!("round {round}"))];
        let ran = bench.run(ToolId::Edit, &[input], edits(list)).unwrap();
        verify(ran.only(), None);
        input = InputFile::new(ran.only());
    }
    assert_eq!(
        count(&open(&input.path, None), "/Subtype", "/CIDFontType2"),
        3
    );
}

/// The original with a later version of its first page after its end, as programs that only add to a
/// file leave it.
fn with_history() -> Vec<u8> {
    let mut pdf = numbered(2);
    let text = String::from_utf8_lossy(&pdf).into_owned();
    let (_, last) = text.rsplit_once("startxref\n").unwrap();
    let previous = last.lines().next().unwrap().to_owned();
    let start = pdf.len();
    let first = PdfBuilder::page_number(0);
    let content = PdfBuilder::page_number(1) + 2;
    pdf.extend_from_slice(
        format!(
            "{first} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents \
             {content} 0 R /Resources << /Font << /F1 3 0 R >> >> >>\nendobj\n"
        )
        .as_bytes(),
    );
    let table = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n{first} 1\n{start:010} 00000 n \ntrailer\n<< /Size 50 /Root 1 0 R /Prev \
             {previous} >>\nstartxref\n{table}\n%%EOF\n"
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn however_the_file_is_stored_the_result_is_sound_and_has_no_leftovers() {
    let bench = Bench::new();
    let packed = {
        let pdf = QPdf::read_from_memory(numbered(2)).unwrap();
        let mut writer = pdf.writer();
        writer.object_stream_mode(ObjectStreamMode::Generate);
        writer.linearize(true);
        writer.write_to_memory().unwrap()
    };
    for (pdf, expected) in [(packed, ["1", "2"]), (with_history(), ["2", "2"])] {
        let place = Rect::new(50.0, 50.0, 250.0, 90.0);
        let mut faded = text(2, 0, place, "added");
        faded.opacity = 0.5;
        let ran = edit(&bench, pdf, vec![text(1, 0, place, "added"), faded]).unwrap();
        assert_eq!(ran.notices, []);
        verify(ran.only(), None);
        assert_eq!(labels(ran.only(), None), expected);
        // Everything in the file is reached from its root: writing it again finds nothing to drop.
        let pdf = open(ran.only(), None);
        let again = QPdf::read_from_memory(pdf.writer().write_to_memory().unwrap()).unwrap();
        assert_eq!(objects(&pdf).len(), objects(&again).len());
    }
}
