//! Rectangles of pages in two layers, and the lines of their text.

use std::fs;

use pdfapp_core::{Area, Bitmap, ErrorCode, InputFile, Layer, Point, Quad, TextLine};
use pdfapp_engine::Renderer;
use pdfapp_testkit::{Page, PdfBuilder};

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
        self.renderer.text_lines(&self.input, 0).unwrap()
    }
}

fn pixel(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = (y * bitmap.width + x) as usize * 4;
    bitmap.rgba[at..at + 4].try_into().unwrap()
}

/// `Above` over `Page`.
fn together(page: &Bitmap, above: &Bitmap) -> Bitmap {
    let mut rgba = page.rgba.clone();
    for (under, over) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(above.rgba.as_chunks::<4>().0)
    {
        let alpha = u32::from(over[3]);
        for c in 0..3 {
            under[c] = ((u32::from(over[c]) * alpha + u32::from(under[c]) * (255 - alpha) + 127)
                / 255) as u8;
        }
    }
    Bitmap {
        rgba,
        ..page.clone()
    }
}

#[track_caller]
fn alike(left: &Bitmap, right: &Bitmap, tolerance: u8) {
    assert_eq!((left.width, left.height), (right.width, right.height));
    let worst = left
        .rgba
        .iter()
        .zip(&right.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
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

/// A page with a highlight that multiplies over the label, a half transparent square partly
/// under it and another one away from it, and a form field.
fn annotated() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let form = |pdf: &mut PdfBuilder, resources: &str, operators: &str| {
        let entries = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << {resources} >>"
        );
        pdf.stream(&entries, operators.as_bytes())
    };
    let yellow = form(
        &mut pdf,
        "/ExtGState << /M << /BM /Multiply >> >>",
        "/M gs 1 1 0 rg 0 0 100 100 re f",
    );
    let blue = form(
        &mut pdf,
        "/ExtGState << /H << /ca 0.5 >> >>",
        "/H gs 0 0 1 rg 0 0 100 100 re f",
    );
    let green = form(&mut pdf, "", "0 0.6 0 rg 0 0 100 100 re f");
    let annot = |pdf: &mut PdfBuilder, kind: &str, rect: &str, ap: usize| {
        pdf.object(format!(
            "<< /Type /Annot /Subtype /{kind} /Rect [{rect}] /F 4 /AP << /N {ap} 0 R >> >>"
        ))
    };
    let under = annot(&mut pdf, "Square", "100 30 140 120", blue);
    let highlight = annot(&mut pdf, "Highlight", "30 30 120 90", yellow);
    let apart = annot(&mut pdf, "Square", "150 150 190 190", blue);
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
fn a_whole_area_of_both_layers_is_the_whole_page() {
    let mut doc = doc(annotated());
    let whole = doc.renderer.render(&doc.input, 0, 400).unwrap();
    let page = doc.area(2.0, 0, 0, 400, 400, Layer::Page);
    let above = doc.area(2.0, 0, 0, 400, 400, Layer::Above);
    alike(&together(&page, &above), &whole, 3);
}

#[test]
fn what_blends_and_what_it_covers_is_in_the_page_and_the_rest_above_it() {
    let mut doc = doc(annotated());
    let page = doc.area(1.0, 0, 0, 200, 200, Layer::Page);
    let above = doc.area(1.0, 0, 0, 200, 200, Layer::Above);
    // y counts from the top: the highlight, over white.
    assert_eq!(pixel(&page, 90, 120), [255, 255, 0, 255]);
    assert_eq!(pixel(&above, 90, 120), [0; 4]);
    // The square under the highlight stays under it.
    assert_eq!(pixel(&above, 130, 100), [0; 4]);
    assert_ne!(pixel(&page, 130, 100), [255; 4]);
    // The other square and the field are above, and not in the page.
    let [r, g, b, a] = pixel(&above, 170, 30);
    assert!(r == 0 && g == 0 && b == 255 && a.abs_diff(128) <= 2);
    assert_eq!(pixel(&page, 170, 30), [255; 4]);
    assert_eq!(pixel(&above, 50, 35), [0, 153, 0, 255]);
    assert_eq!(pixel(&page, 50, 35), [255; 4]);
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
fn tiles_of_the_layer_above_have_the_pixels_of_the_whole_one() {
    let mut doc = doc(annotated());
    let whole = doc.area(3.7, 0, 0, 740, 740, Layer::Above);
    let parts = tiled(&mut doc, 3.7, (740, 740), (113, 89), Layer::Above);
    alike(&parts, &whole, 0);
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
    let above = doc.area(1.0, 0, 0, 100, 100, Layer::Above);
    alike(&together(&page, &above), &whole, 3);
}

#[test]
fn hundreds_of_annotations_that_blend_keep_the_fields_above() {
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
    let above = doc.area(1.0, 0, 0, 200, 200, Layer::Above);
    alike(&together(&under, &above), &whole, 3);
    assert_eq!(pixel(&above, 50, 35), [0, 153, 0, 255]);
}
