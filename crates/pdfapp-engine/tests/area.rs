//! Rectangles of pages in layers, and the lines of their text.

use std::fs;

use pdfapp_core::{Area, Bitmap, ErrorCode, InputFile, Layer, PageLayers, Point, Quad, TextLine};
use pdfapp_engine::Renderer;
use pdfapp_testkit::{Page, PdfBuilder, RawPdf};

struct Doc {
    _folder: tempfile::TempDir,
    input: InputFile,
    renderer: Renderer,
}

fn doc(bytes: Vec<u8>) -> Doc {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    fs::write(&path, bytes).unwrap();
    Doc {
        input: InputFile::new(path),
        _folder: folder,
        renderer: Renderer::new(),
    }
}

fn one(page: Page) -> Doc {
    doc(PdfBuilder::new().page(page).build())
}

impl Doc {
    fn area(
        &mut self,
        scale: f64,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        layer: Layer,
    ) -> Bitmap {
        let area = Area {
            page: 0,
            scale,
            x,
            y,
            width,
            height,
            layer,
        };
        self.renderer.render_area(&self.input, area).unwrap()
    }

    fn lines(&mut self) -> Vec<TextLine> {
        self.renderer.text_lines(&self.input, 0).unwrap().lines
    }
}

fn pixel(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = (y * bitmap.width + x) as usize * 4;
    bitmap.rgba[at..at + 4].try_into().unwrap()
}

/// As an editor puts the layers together: `multiply` multiplies what is under it, then `above`
/// covers it by its alpha.
fn together(page: &Bitmap, multiply: &Bitmap, above: &Bitmap) -> Bitmap {
    let mut rgba = page.rgba.clone();
    for ((under, factor), over) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(multiply.rgba.as_chunks::<4>().0)
        .zip(above.rgba.as_chunks::<4>().0)
    {
        let alpha = u32::from(over[3]);
        for c in 0..3 {
            let tinted = if factor[3] == 0 {
                u32::from(under[c])
            } else {
                (u32::from(under[c]) * u32::from(factor[c]) + 127) / 255
            };
            under[c] = ((u32::from(over[c]) * alpha + tinted * (255 - alpha) + 127) / 255) as u8;
        }
    }
    Bitmap {
        rgba,
        ..page.clone()
    }
}

fn worst(left: &Bitmap, right: &Bitmap) -> u8 {
    assert_eq!((left.width, left.height), (right.width, right.height));
    left.rgba
        .iter()
        .zip(&right.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap()
}

#[track_caller]
fn alike(left: &Bitmap, right: &Bitmap, tolerance: u8) {
    let worst = worst(left, right);
    assert!(worst <= tolerance, "{worst} apart");
}

/// The whole page, put together from tiles of this size.
fn tiled(doc: &mut Doc, scale: f64, size: (u32, u32), tile: (u32, u32), layer: Layer) -> Bitmap {
    let mut rgba = vec![0; size.0 as usize * size.1 as usize * 4];
    for top in (0..size.1).step_by(tile.1 as usize) {
        for left in (0..size.0).step_by(tile.0 as usize) {
            let part = doc.area(scale, left, top, tile.0, tile.1, layer);
            let wide = tile.0.min(size.0 - left) as usize * 4;
            for y in 0..tile.1.min(size.1 - top) {
                let from = (y * tile.0) as usize * 4;
                let to = ((top + y) * size.0 + left) as usize * 4;
                rgba[to..to + wide].copy_from_slice(&part.rgba[from..from + wide]);
            }
        }
    }
    Bitmap {
        width: size.0,
        height: size.1,
        rgba,
    }
}

/// Curves, thin and slanted lines, clipping, transparency, a shading and text of odd sizes:
/// what rounding shows.
const BUSY: &str = "0.3 w 10 10 m 180 137 l S 1 0 0 rg 20 30 m 90 190 130 20 190 160 c f \
    q 40 40 120 90 re W n /Sh sh Q /Half gs 0 1 0 rg 33.3 41.7 77.7 66.6 re f \
    BT /F1 7.3 Tf 0 0 1 rg 15 100 Td (small text among lines) Tj ET";
const RESOURCES: &str = "/Resources << /ExtGState << /Half << /ca 0.5 >> >> /Shading << /Sh \
    << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [40 40 160 130] /Function \
    << /FunctionType 2 /Domain [0 1] /C0 [1 1 0] /C1 [0 1 1] /N 1 >> >> >> >>";

fn busy() -> Page {
    Page::new("busy").size(200, 200).entry(RESOURCES).draw(BUSY)
}

/// The appearance of an annotation: a square of 100, stretched to its rectangle.
fn appearance(pdf: &mut PdfBuilder, entries: &str, operators: &str) -> usize {
    let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] {entries}");
    pdf.stream(&entries, operators.as_bytes())
}

fn blending(pdf: &mut PdfBuilder, mode: &str, alpha: f32, operators: &str) -> usize {
    let entries = format!("/Resources << /ExtGState << /M << /BM /{mode} /ca {alpha} >> >> >>");
    appearance(pdf, &entries, &format!("/M gs {operators}"))
}

fn annotation(pdf: &mut PdfBuilder, kind: &str, rect: [u32; 4], appearance: usize) -> usize {
    let [a, b, c, d] = rect;
    pdf.object(format!(
        "<< /Type /Annot /Subtype /{kind} /Rect [{a} {b} {c} {d}] /F 4 \
         /AP << /N {appearance} 0 R >> >>"
    ))
}

const YELLOW: &str = "1 1 0 rg 0 0 100 100 re f";
const BLUE: &str = "0 0 1 rg 0 0 100 100 re f";

/// The annotations of one page of 200 points, over its label and two grey and red squares.
struct Case {
    name: &'static str,
    annots: fn(&mut PdfBuilder) -> Vec<usize>,
}

fn case(case: &Case, extra: &str) -> Doc {
    let mut pdf = PdfBuilder::new();
    let annots: String = (case.annots)(&mut pdf)
        .iter()
        .map(|number| format!("{number} 0 R "))
        .collect();
    let page = Page::new("WORD")
        .size(200, 200)
        .entry(&format!("/Annots [{annots}]"))
        .draw("0.5 g 100 40 40 40 re f 0.8 0.1 0.1 rg 40 100 60 40 re f")
        .draw(extra);
    doc(pdf.page(page).build())
}

/// What three layers can give exactly.
const EXACT: [Case; 6] = [
    Case {
        name: "a highlight",
        annots: |pdf| {
            let yellow = blending(pdf, "Multiply", 1.0, YELLOW);
            vec![annotation(pdf, "Highlight", [30, 30, 180, 120], yellow)]
        },
    },
    Case {
        name: "a half transparent highlight",
        annots: |pdf| {
            let yellow = blending(pdf, "Multiply", 0.5, YELLOW);
            vec![annotation(pdf, "Highlight", [30, 30, 180, 120], yellow)]
        },
    },
    Case {
        name: "a square under a highlight",
        annots: |pdf| {
            let blue = blending(pdf, "Normal", 0.5, BLUE);
            let green = appearance(pdf, "", "0 0.6 0 rg 0 0 100 100 re f");
            let yellow = blending(pdf, "Multiply", 1.0, YELLOW);
            vec![
                annotation(pdf, "Square", [100, 30, 180, 120], blue),
                annotation(pdf, "Square", [40, 60, 110, 110], green),
                annotation(pdf, "Highlight", [30, 30, 150, 100], yellow),
            ]
        },
    },
    Case {
        name: "a square over a highlight",
        annots: |pdf| {
            let yellow = blending(pdf, "Multiply", 1.0, YELLOW);
            let blue = blending(pdf, "Normal", 0.5, BLUE);
            vec![
                annotation(pdf, "Highlight", [30, 30, 150, 100], yellow),
                annotation(pdf, "Square", [100, 30, 180, 120], blue),
            ]
        },
    },
    Case {
        name: "two highlights",
        annots: |pdf| {
            let yellow = blending(pdf, "Multiply", 1.0, YELLOW);
            let pink = blending(pdf, "Multiply", 0.7, "1 0.4 0.7 rg 0 0 100 100 re f");
            vec![
                annotation(pdf, "Highlight", [30, 30, 150, 100], yellow),
                annotation(pdf, "Highlight", [80, 60, 180, 140], pink),
            ]
        },
    },
    Case {
        name: "a group that multiplies inside and as a whole",
        annots: |pdf| {
            let inner = blending(pdf, "Multiply", 0.8, "0 1 1 rg 20 20 60 60 re f");
            let group = appearance(
                pdf,
                &format!(
                    "/Group << /S /Transparency >> /Resources << /XObject << /I {inner} 0 R >> \
                     /ExtGState << /M << /BM /Multiply >> >> >>"
                ),
                "1 1 0 rg 0 0 60 60 re f /M gs /I Do",
            );
            vec![annotation(pdf, "Stamp", [30, 30, 180, 140], group)]
        },
    },
];

/// What they can only come near to.
const NEAR: [Case; 2] = [
    Case {
        name: "a mark that darkens",
        annots: |pdf| {
            let yellow = blending(pdf, "Darken", 1.0, "0.9 0.9 0.3 rg 0 0 100 100 re f");
            vec![annotation(pdf, "Stamp", [30, 30, 180, 120], yellow)]
        },
    },
    Case {
        name: "a mark that screens",
        annots: |pdf| {
            let yellow = blending(pdf, "Screen", 1.0, "0.9 0.9 0.1 rg 0 0 100 100 re f");
            vec![annotation(pdf, "Stamp", [30, 30, 180, 120], yellow)]
        },
    },
];

fn layers(doc: &mut Doc) -> PageLayers {
    doc.renderer.page_layers(&doc.input, 0).unwrap()
}

fn all(doc: &mut Doc) -> (Bitmap, Bitmap, Bitmap) {
    (
        doc.area(2.0, 0, 0, 400, 400, Layer::Page),
        doc.area(2.0, 0, 0, 400, 400, Layer::Multiply),
        doc.area(2.0, 0, 0, 400, 400, Layer::Above),
    )
}

#[test]
fn the_three_layers_are_the_whole_page() {
    for this in &EXACT {
        let mut doc = case(this, "");
        let whole = doc.renderer.render(&doc.input, 0, 400).unwrap();
        let (page, multiply, above) = all(&mut doc);
        let worst = worst(&together(&page, &multiply, &above), &whole);
        assert!(worst <= 2, "{}: {worst} apart", this.name);
        assert!(layers(&mut doc).exact, "{}", this.name);
    }
}

/// Light and white objects, where a highlight drawn under them would show.
const OBJECTS: &str = "1 g 50 50 40 40 re f 0.6 0.9 1 rg 95 65 50 30 re f";

#[test]
fn what_is_added_looks_under_the_annotations_as_in_the_saved_file() {
    for this in &EXACT {
        let mut doc = case(this, "");
        let (mut page, multiply, above) = all(&mut doc);
        // The same objects as an app would draw them over the content, in pixels at 200%.
        for (left, top, width, height, color) in [
            (100, 220, 80, 80, [255, 255, 255]),
            (190, 210, 100, 60, [153, 230, 255]),
        ] {
            for y in top..top + height {
                for x in left..left + width {
                    let at = (y * 400 + x) as usize * 4;
                    page.rgba[at..at + 3].copy_from_slice(&color);
                }
            }
        }
        let mut saved = case(this, OBJECTS);
        let whole = saved.renderer.render(&saved.input, 0, 400).unwrap();
        let worst = worst(&together(&page, &multiply, &above), &whole);
        assert!(worst <= 2, "{}: {worst} apart", this.name);
    }
}

#[test]
fn a_page_says_when_the_layers_only_come_near() {
    for this in &NEAR {
        let mut doc = case(this, "");
        assert!(!layers(&mut doc).exact, "{}", this.name);
    }
}

#[test]
fn the_page_layer_is_the_content_alone() {
    let mut with = case(&EXACT[2], "");
    let mut without = case(
        &Case {
            name: "none",
            annots: |_| Vec::new(),
        },
        "",
    );
    alike(
        &with.area(2.0, 0, 0, 400, 400, Layer::Page),
        &without.area(2.0, 0, 0, 400, 400, Layer::Page),
        0,
    );
}

#[test]
fn a_page_says_which_layers_have_something() {
    let has = |multiply, above| PageLayers {
        multiply,
        above,
        exact: true,
    };
    // In the order of `EXACT`: the highlights only multiply.
    assert_eq!(layers(&mut case(&EXACT[0], "")), has(true, false));
    assert_eq!(layers(&mut case(&EXACT[2], "")), has(true, true));
    assert_eq!(layers(&mut one(busy())), has(false, false));
    let square = Case {
        name: "a square",
        annots: |pdf| {
            let blue = blending(pdf, "Normal", 0.5, BLUE);
            vec![annotation(pdf, "Square", [100, 30, 180, 120], blue)]
        },
    };
    let mut doc = case(&square, "");
    assert_eq!(layers(&mut doc), has(false, true));
    let multiply = doc.area(1.0, 0, 0, 200, 200, Layer::Multiply);
    assert!(multiply.rgba.iter().all(|&byte| byte == 255));
}

/// A page with a highlight, squares and a form field, for tiles.
fn annotated() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let yellow = blending(&mut pdf, "Multiply", 1.0, YELLOW);
    let blue = blending(&mut pdf, "Normal", 0.5, BLUE);
    let green = appearance(&mut pdf, "", "0 0.6 0 rg 0 0 100 100 re f");
    let under = annotation(&mut pdf, "Square", [100, 30, 140, 120], blue);
    let highlight = annotation(&mut pdf, "Highlight", [30, 30, 120, 90], yellow);
    let apart = annotation(&mut pdf, "Square", [150, 150, 190, 190], blue);
    let field = pdf.object(format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (n) /Rect [20 150 80 180] /F 4 \
         /AP << /N {green} 0 R >> >>"
    ));
    pdf.catalog(&format!("/AcroForm << /Fields [{field} 0 R] >>"))
        .page(Page::new("WORD").size(200, 200).entry(&format!(
            "/Annots [{under} 0 R {highlight} 0 R {apart} 0 R {field} 0 R]"
        )))
        .build()
}

#[test]
fn fields_and_plain_annotations_are_above_with_their_alpha() {
    let mut doc = doc(annotated());
    let above = doc.area(1.0, 0, 0, 200, 200, Layer::Above);
    let [r, g, b, a] = pixel(&above, 170, 30);
    assert!(r == 0 && g == 0 && b == 255 && a.abs_diff(128) <= 2);
    assert_eq!(pixel(&above, 50, 35), [0, 153, 0, 255]);
    // The highlight, over white, is all in the layer that multiplies.
    assert_eq!(pixel(&above, 90, 120), [0; 4]);
    let multiply = doc.area(1.0, 0, 0, 200, 200, Layer::Multiply);
    assert_eq!(pixel(&multiply, 90, 120), [255, 255, 0, 255]);
}

#[test]
fn a_page_without_annotations_has_nothing_above_it() {
    let mut doc = one(busy());
    let above = doc.area(1.0, 0, 0, 200, 200, Layer::Above);
    assert!(above.rgba.iter().all(|&byte| byte == 0));
    let page = doc.area(1.0, 0, 0, 200, 200, Layer::Page);
    let whole = doc.renderer.render(&doc.input, 0, 200).unwrap();
    alike(&page, &whole, 0);
}

#[test]
fn tiles_have_the_pixels_of_the_whole_page_turned_and_cropped() {
    for degrees in [0, 90, 180, 270] {
        let page = busy()
            .size(200, 260)
            .rotate(degrees)
            .entry("/CropBox [7.5 9 190.25 240]");
        let mut doc = one(page);
        for scale in [0.37, 1.0, 3.3, 8.0] {
            let (width, height) = if degrees % 180 == 0 {
                (182.75_f64, 231.0)
            } else {
                (231.0, 182.75)
            };
            let size = (
                (width * scale).round() as u32,
                (height * scale).round() as u32,
            );
            let whole = doc.area(scale, 0, 0, size.0, size.1, Layer::Page);
            let parts = tiled(&mut doc, scale, size, (97, 61), Layer::Page);
            alike(&parts, &whole, 0);
        }
    }
}

#[test]
fn tiles_of_the_layers_of_annotations_have_the_pixels_of_the_whole_one() {
    let mut doc = doc(annotated());
    for layer in [Layer::Multiply, Layer::Above] {
        let whole = doc.area(3.7, 0, 0, 740, 740, layer);
        let parts = tiled(&mut doc, 3.7, (740, 740), (113, 89), layer);
        alike(&parts, &whole, 0);
    }
}

#[test]
fn tiny_and_huge_pages_are_drawn_where_asked() {
    let mut tiny = one(Page::new("t").size(9, 9).draw("0 g 0 0 4.5 4.5 re f"));
    let area = tiny.area(8.0, 0, 0, 72, 72, Layer::Page);
    assert_eq!(pixel(&area, 10, 60), [0, 0, 0, 255]);
    assert_eq!(pixel(&area, 60, 10), [255; 4]);

    // Five metres, at 800%: the bottom right corner.
    let mut huge = one(Page::new("h")
        .size(14173, 14173)
        .draw("0 g 14163 0 10 10 re f"));
    let far = 14173 * 8 - 100;
    let area = huge.area(8.0, far, far, 100, 100, Layer::Page);
    assert_eq!(pixel(&area, 90, 90), [0, 0, 0, 255]);
    assert_eq!(pixel(&area, 10, 10), [255; 4]);
}

#[test]
fn user_units_count_in_the_size_of_the_page() {
    let mut doc = one(Page::new("u")
        .size(100, 50)
        .entry("/UserUnit 2")
        .draw("0 g 90 0 10 10 re f"));
    let area = doc.area(1.0, 0, 0, 210, 110, Layer::Page);
    assert_eq!(pixel(&area, 195, 95), [0, 0, 0, 255]);
    assert_eq!(pixel(&area, 195, 5), [255; 4]);
    assert_eq!(pixel(&area, 205, 50), [0; 4]);
}

#[test]
fn what_is_outside_the_page_is_transparent() {
    let mut doc = one(Page::new("o").size(100, 100));
    let area = doc.area(1.0, 90, 90, 20, 20, Layer::Page);
    assert_eq!(pixel(&area, 0, 0), [255; 4]);
    assert_eq!(pixel(&area, 15, 0), [0; 4]);
    assert_eq!(pixel(&area, 0, 15), [0; 4]);
    for layer in [Layer::Page, Layer::Above] {
        let beyond = doc.area(1.0, u32::MAX, 500, 8, 8, layer);
        assert!(beyond.rgba.iter().all(|&byte| byte == 0));
    }
}

#[test]
fn areas_too_large_and_scales_that_mean_nothing_are_refused() {
    let mut doc = one(Page::new("l"));
    let good = Area {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 10,
        height: 10,
        layer: Layer::Page,
    };
    let bad = [
        Area { width: 0, ..good },
        Area {
            width: 20_000,
            ..good
        },
        Area {
            width: 10_000,
            height: 10_000,
            ..good
        },
        Area { scale: 0.0, ..good },
        Area {
            scale: -1.0,
            ..good
        },
        Area {
            scale: f64::NAN,
            ..good
        },
        Area { scale: 1e9, ..good },
    ];
    for area in bad {
        let error = doc.renderer.render_area(&doc.input, area).unwrap_err();
        assert_eq!(error.code, ErrorCode::RenderFailed, "{area:?}");
    }
    let past = Area { page: 1, ..good };
    let error = doc.renderer.render_area(&doc.input, past).unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
}

#[track_caller]
fn near(point: Point, x: f64, y: f64, within: f64) {
    assert!(
        (point.x - x).abs() <= within && (point.y - y).abs() <= within,
        "{point:?} is not at {x}, {y}"
    );
}

#[test]
fn the_lines_of_a_page_with_a_box_for_each_character() {
    let mut doc = one(Page::new("first")
        .size(200, 200)
        .draw("BT /F1 10 Tf 20 150 Td (ab cd) Tj ET"));
    let lines = doc.lines();
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["first", "ab cd"], "in the order of the content");
    let line = &lines[1];
    assert_eq!(line.chars.len(), 5);
    let Quad([top_left, top_right, bottom_right, bottom_left]) = line.quad;
    // The baseline is 150 up, so 50 down.
    assert!(top_left.y < 46.0 && bottom_left.y > 50.0 && bottom_left.y < 54.0);
    near(top_left, 20.0, top_left.y, 0.5);
    near(bottom_right, top_right.x, bottom_left.y, 0.01);
    // Each character follows the one before.
    for pair in line.chars.windows(2) {
        assert!(pair[1].0[0].x >= pair[0].0[0].x);
        assert!(pair[1].0[0].x <= pair[0].0[1].x + 1.0);
    }
}

#[test]
fn lines_are_where_the_page_shows_them_when_it_is_turned_and_cropped() {
    let draw = "BT /F1 10 Tf 20 150 Td (turned) Tj ET";
    let mut upright = one(Page::new(" ").size(300, 200).draw(draw));
    let Quad(flat) = upright.lines()[0].quad;
    let mut turned = one(Page::new(" ")
        .size(300, 200)
        .rotate(90)
        .entry("/CropBox [10 0 300 200]")
        .draw(draw));
    let Quad(quad) = turned.lines()[0].quad;
    // Clockwise by a quarter: across becomes down, and the bottom of the page its left.
    for (point, before) in quad.into_iter().zip(flat) {
        near(point, 200.0 - before.y, before.x - 10.0, 0.01);
    }
}

#[test]
fn text_at_an_angle_has_a_box_at_that_angle() {
    let mut doc = one(Page::new(" ")
        .size(300, 300)
        .draw("BT /F1 20 Tf 0.866 0.5 -0.5 0.866 50 100 Tm (slanted words) Tj ET"));
    let lines = doc.lines();
    assert_eq!(lines.len(), 1);
    let Quad([top_left, top_right, bottom_right, bottom_left]) = lines[0].quad;
    let angle = (top_right.y - top_left.y).atan2(top_right.x - top_left.x);
    assert!((angle.to_degrees() + 30.0).abs() < 0.5, "{angle}");
    let long = (top_right.x - top_left.x).hypot(top_right.y - top_left.y);
    let high = (bottom_left.x - top_left.x).hypot(bottom_left.y - top_left.y);
    // Thirteen characters of Helvetica at 20 points.
    assert!(long > 100.0 && long < 135.0, "{long}");
    assert!(high > 15.0 && high < 30.0, "{high}");
    assert!(bottom_right.y < bottom_left.y);
}

#[test]
fn user_units_count_in_the_boxes_of_text() {
    let draw = "BT /F1 10 Tf 20 20 Td (unit) Tj ET";
    let page = |entries| Page::new(" ").size(100, 50).entry(entries).draw(draw);
    let Quad(plain) = one(page("")).lines()[0].quad;
    let Quad(double) = one(page("/UserUnit 2")).lines()[0].quad;
    for (point, before) in double.into_iter().zip(plain) {
        near(point, before.x * 2.0, before.y * 2.0, 0.01);
    }
}

#[test]
fn a_page_without_text_has_no_lines() {
    assert!(
        one(Page::new(" ").draw("0 0 10 10 re f"))
            .lines()
            .is_empty()
    );
}

#[test]
fn the_text_of_a_line_stays_out_of_logs() {
    let lines = one(Page::new("secret")).lines();
    assert!(!format!("{lines:?}").contains("secret"));
}

#[test]
fn a_file_that_changes_is_read_again() {
    let mut doc = one(Page::new(" ").size(20, 20));
    assert_eq!(
        pixel(&doc.area(1.0, 0, 0, 20, 20, Layer::Page), 10, 10),
        [255; 4]
    );
    let black = PdfBuilder::new()
        .page(Page::new(" ").size(20, 20).draw("0 g 0 0 20 20 re f"))
        .build();
    fs::write(&doc.input.path, black).unwrap();
    assert_eq!(
        pixel(&doc.area(1.0, 0, 0, 20, 20, Layer::Page), 10, 10),
        [0, 0, 0, 255]
    );
}

#[test]
fn nothing_breaks_where_the_cells_of_a_large_page_meet() {
    // Lines of text across every edge of the cells.
    let lines: String = (0..12)
        .map(|n| {
            format!(
                "BT /F1 9 Tf 0 {} Td ({}) Tj ET\n",
                n * 24,
                "mmmm wwww ".repeat(8)
            )
        })
        .collect();
    let mut doc = one(Page::new(" ").size(300, 300).draw(&lines));
    let whole = doc.renderer.render(&doc.input, 0, 1200).unwrap();
    let cut = doc.area(4.0, 0, 0, 1200, 1200, Layer::Page);
    alike(&cut, &whole, 3);
}

#[test]
fn a_field_of_a_document_without_a_form_shows_as_on_the_whole_page() {
    let mut pdf = PdfBuilder::new();
    let green = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 100]",
        b"0 0.6 0 rg 0 0 100 100 re f",
    );
    let field = pdf.object(format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (n) /Rect [20 20 80 80] /F 4 \
         /AP << /N {green} 0 R >> >>"
    ));
    let page = Page::new(" ")
        .size(100, 100)
        .entry(&format!("/Annots [{field} 0 R]"));
    let mut doc = doc(pdf.page(page).build());
    let whole = doc.renderer.render(&doc.input, 0, 100).unwrap();
    let page = doc.area(1.0, 0, 0, 100, 100, Layer::Page);
    let multiply = doc.area(1.0, 0, 0, 100, 100, Layer::Multiply);
    let above = doc.area(1.0, 0, 0, 100, 100, Layer::Above);
    alike(&together(&page, &multiply, &above), &whole, 2);
}

#[test]
fn hundreds_of_annotations_and_a_field_are_put_together() {
    let mut pdf = PdfBuilder::new();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 100 100]";
    let yellow = pdf.stream(
        &format!("{form} /Resources << /ExtGState << /M << /BM /Multiply >> >> >>"),
        b"/M gs 1 1 0 rg 0 0 100 100 re f",
    );
    let green = pdf.stream(form, b"0 0.6 0 rg 0 0 100 100 re f");
    let mut annots: String = (0..250)
        .map(|n| {
            let (x, y) = (n % 25 * 8, n / 25 * 8);
            let number = pdf.object(format!(
                "<< /Type /Annot /Subtype /Highlight /Rect [{x} {y} {} {}] /F 4 \
                 /AP << /N {yellow} 0 R >> >>",
                x + 6,
                y + 6
            ));
            format!("{number} 0 R ")
        })
        .collect();
    let field = pdf.object(format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (n) /Rect [20 150 80 180] /F 4 \
         /AP << /N {green} 0 R >> >>"
    ));
    annots += &format!("{field} 0 R");
    let page = Page::new(" ")
        .size(200, 200)
        .entry(&format!("/Annots [{annots}]"));
    let pdf = pdf.catalog(&format!("/AcroForm << /Fields [{field} 0 R] >>"));
    let mut doc = doc(pdf.page(page).build());
    let whole = doc.renderer.render(&doc.input, 0, 200).unwrap();
    let under = doc.area(1.0, 0, 0, 200, 200, Layer::Page);
    let multiply = doc.area(1.0, 0, 0, 200, 200, Layer::Multiply);
    let above = doc.area(1.0, 0, 0, 200, 200, Layer::Above);
    alike(&together(&under, &multiply, &above), &whole, 2);
    assert_eq!(pixel(&above, 50, 35), [0, 153, 0, 255]);
}

#[test]
fn a_line_that_ends_with_a_hyphen_ends_there() {
    let rows = "BT /F1 12 Tf 20 150 Td (The report explains the differ-) Tj ET \
        BT /F1 12 Tf 20 134 Td (ences between the two offices) Tj ET \
        BT /F1 12 Tf 20 118 Td (in the last year.) Tj ET";
    let mut doc = one(Page::new(" ").size(300, 200).draw(rows));
    let lines = doc.lines();
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "The report explains the differ-",
            "ences between the two offices",
            "in the last year."
        ]
    );
    for line in &lines {
        assert!(line.quad.0[3].y - line.quad.0[0].y < 16.0, "{line:?}");
    }
}

#[test]
fn columns_written_row_by_row_are_separate_lines() {
    let rows: String = (0..3)
        .map(|row| {
            let y = 250 - row * 14;
            format!(
                "BT /F1 10 Tf 20 {y} Td (left words here) Tj ET \
                 BT /F1 10 Tf 160 {y} Td (right words there) Tj ET\n"
            )
        })
        .collect();
    let mut doc = one(Page::new(" ").size(300, 300).draw(&rows));
    let texts: Vec<String> = doc.lines().into_iter().map(|line| line.text).collect();
    let both = ["left words here", "right words there"];
    assert_eq!(texts, [both, both, both].concat());
}

#[test]
fn a_wide_space_alone_in_its_line_does_not_split_it() {
    let rows = "BT /F1 10 Tf 20 150 Td (name) Tj 100 0 Td (value) Tj ET \
        BT /F1 10 Tf 20 136 Td (a whole line of words under it, with no gap at all) Tj ET";
    let mut doc = one(Page::new(" ").size(300, 200).draw(rows));
    assert_eq!(doc.lines().len(), 2);
}

/// Text whose letters read as Hebrew, so that PDFium takes it from right to left.
fn right_to_left() -> Vec<u8> {
    let mut pdf = RawPdf::new();
    let catalog = pdf.reserve();
    let pages = pdf.reserve();
    let map = pdf.add_stream(
        "",
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
          1 begincodespacerange <00> <FF> endcodespacerange \
          1 beginbfrange <61> <7A> <05D0> endbfrange \
          endcmap CMapName currentdict /CMap defineresource pop end end",
    );
    let font = pdf.add(format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode {map} 0 R >>"
    ));
    let content = pdf.add_stream(
        "",
        b"BT /F1 20 Tf 40 100 Td (abcd) Tj ET BT /F1 20 Tf 120 100 Td (efgh) Tj ET",
    );
    let page = pdf.add(format!(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 300 200] /Contents {content} 0 R \
         /Resources << /Font << /F1 {font} 0 R >> >> >>"
    ));
    pdf.set(
        pages,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    pdf.set(catalog, format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    pdf.finish(catalog)
}

#[test]
fn a_space_in_text_from_right_to_left_fills_the_gap() {
    let lines = doc(right_to_left()).lines();
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    let at = line.text.chars().position(|c| c == ' ').expect("a space");
    let Quad(space) = line.chars[at];
    assert!(space[1].x >= space[0].x, "{space:?}");
    for (index, Quad(letter)) in line.chars.iter().enumerate() {
        let apart = space[1].x <= letter[0].x + 0.1 || space[0].x >= letter[1].x - 0.1;
        assert!(index == at || apart, "{space:?} covers {letter:?}");
    }
}

#[test]
fn text_that_is_cut_short_says_so() {
    let row = format!("({}) Tj 0 -1 Td\n", "a".repeat(1000));
    let long = format!("BT /F1 1 Tf 0 800 Td {} ET", row.repeat(201));
    let mut doc = one(Page::new(" ").size(900, 900).draw(&long));
    assert!(!doc.renderer.text_lines(&doc.input, 0).unwrap().complete);
    let mut doc = one(Page::new("short"));
    assert!(doc.renderer.text_lines(&doc.input, 0).unwrap().complete);
}

#[test]
fn a_mode_that_mixes_channels_over_the_content_is_told() {
    for mode in ["Hue", "Saturation"] {
        let mut pdf = PdfBuilder::new();
        let red = blending(&mut pdf, mode, 1.0, "1 0 0 rg 0 0 100 100 re f");
        let stamp = annotation(&mut pdf, "Stamp", [50, 50, 150, 150], red);
        let page = Page::new(" ")
            .size(200, 200)
            .entry(&format!("/Annots [{stamp} 0 R]"))
            .draw("0 0.7 0.2 rg 0 0 200 100 re f 0.2 0.3 0.9 rg 0 100 200 100 re f");
        let mut doc = doc(pdf.page(page).build());
        assert!(!layers(&mut doc).exact, "{mode}");
    }
}

fn of_page(doc: &mut Doc, page: u32, scale: f64, width: u32, height: u32, layer: Layer) {
    let area = Area {
        page,
        scale,
        x: 0,
        y: 0,
        width,
        height,
        layer,
    };
    doc.renderer.render_area(&doc.input, area).unwrap();
}

#[test]
fn several_pages_of_several_documents_stay_drawn() {
    let mut first = doc(PdfBuilder::new().numbered(3).build());
    let second = doc(PdfBuilder::new().numbered(2).build());
    let inputs = [first.input.clone(), second.input.clone()];
    let mut look = || {
        for input in &inputs {
            first.input = input.clone();
            for page in 0..2 {
                of_page(&mut first, page, 2.0, 1190, 700, Layer::Page);
            }
        }
        first.renderer.drawings()
    };
    let drawn = look();
    assert!(drawn > 0);
    assert_eq!(look(), drawn, "everything was kept");
}

#[test]
fn a_screen_with_every_layer_is_kept_within_the_limit() {
    let mut pdf = PdfBuilder::new();
    let yellow = blending(&mut pdf, "Multiply", 1.0, YELLOW);
    let highlight = annotation(&mut pdf, "Highlight", [30, 700, 300, 730], yellow);
    let page = Page::new("large").entry(&format!("/Annots [{highlight} 0 R]"));
    let mut doc = doc(pdf.page(page).numbered(1).build());
    let look = |doc: &mut Doc| {
        for layer in [Layer::Page, Layer::Multiply, Layer::Above] {
            of_page(doc, 0, 8.0, 2000, 1400, layer);
        }
        doc.renderer.drawings()
    };
    let drawn = look(&mut doc);
    assert_eq!(look(&mut doc), drawn, "everything was kept");
}

#[test]
fn scrolling_through_many_pages_keeps_within_the_limit() {
    let mut doc = doc(PdfBuilder::new().numbered(100).build());
    for first in 0..98 {
        for page in first..first + 3 {
            of_page(&mut doc, page, 2.0, 1190, 1684, Layer::Page);
        }
        assert!(doc.renderer.cached_bytes() <= pdfapp_engine::CACHED_CELLS);
    }
    const { assert!(pdfapp_engine::CACHED_CELLS <= 64 << 20) };
}

#[test]
fn a_page_with_a_large_picture_is_drawn_in_one_go() {
    let mut pdf = PdfBuilder::new();
    let photo = pdf.stream(
        "/Type /XObject /Subtype /Image /Width 2500 /Height 2500 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        &vec![90; 2500 * 2500],
    );
    let page = Page::new(" ")
        .entry(&format!("/Resources << /XObject << /I {photo} 0 R >> >>"))
        .draw("q 595 0 0 842 0 0 cm /I Do Q");
    let mut doc = doc(pdf.page(page).build());
    of_page(&mut doc, 0, 2.0, 1190, 1400, Layer::Page);
    assert_eq!(doc.renderer.drawings(), 1);
    // The cells beside it came with it.
    of_page(&mut doc, 0, 2.0, 1190, 1684, Layer::Page);
    assert_eq!(doc.renderer.drawings(), 1);
}

#[test]
fn drawing_stops_between_cells_when_nobody_wants_it() {
    let mut doc = one(busy());
    let area = Area {
        page: 0,
        scale: 16.0,
        x: 0,
        y: 0,
        width: 3200,
        height: 3200,
        layer: Layer::Page,
    };
    let mut asked = 0;
    let dropped = doc.renderer.render_area_while(&doc.input, area, &mut || {
        asked += 1;
        asked > 2
    });
    assert_eq!(dropped.unwrap(), None);
    let done = doc.renderer.drawings();
    assert!(done < 10, "{done}");
    // What was drawn is not drawn again.
    doc.renderer.render_area(&doc.input, area).unwrap();
    assert_eq!(doc.renderer.drawings(), 49);
}
