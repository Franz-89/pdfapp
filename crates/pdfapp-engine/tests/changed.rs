//! A page that a person has changed is drawn as it will be in the saved file.

use std::collections::BTreeMap;
use std::fs;

use pdfapp_core::{Area, Bitmap, ErrorCode, InputFile, Layer, PageChanges};
use pdfapp_engine::{Renderer, edits, open, save};
use pdfapp_page::{
    Change, Color, EditList, Fonts, ImageRef, LineChange, PageKey, Piece, Point, Surprise, To,
};
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

const LAYERS: [Layer; 3] = [Layer::Page, Layer::Multiply, Layer::Above];

/// Three pages. The second has all that a page can take from the rest of its document: entries of the tree,
/// a layer that is not shown, a field, a highlight, and is turned, cropped and in units of two points.
fn document() -> Vec<u8> {
    let mut raw = RawPdf::new();
    let tree = raw.reserve();
    let hidden = raw.add("<< /Type /OCG /Name (Hidden) >>");
    let gray = "/Width 32 /Height 32 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let image = raw.add_stream(
        &format!("/Type /XObject /Subtype /Image {gray}"),
        &[*b"PZPd"; 256].concat(),
    );
    let inner = "BT /F1 9 Tf 5 5 Td (In a form) Tj ET 0 0 1 rg 0 0 60 2 re f";
    let form = raw.add_stream("/Subtype /Form /BBox [0 0 80 20]", inner.as_bytes());
    let mut pages = Vec::new();
    for number in 0..3 {
        let content = format!(
            "1 1 .8 rg 20 20 150 100 re f 0 g BT /F1 12 Tf 30 100 Td (Page {number}) Tj ET \
             /OC /Hidden BDC BT /F1 12 Tf 30 85 Td (Nobody sees) Tj ET EMC \
             q 1 0 0 1 30 60 cm /X Do Q q 30 0 0 20 120 40 cm /I Do Q \
             q 100 90 40 20 re W n .5 g BT /F1 12 Tf 100 95 Td (Cut by its box) Tj ET Q"
        );
        let content = raw.add_stream("", content.as_bytes());
        let (page, field, mark) = (raw.reserve(), raw.reserve(), raw.reserve());
        let red = raw.add_stream("/Subtype /Form /BBox [0 0 9 9]", b"1 0 0 rg 0 0 9 9 re f");
        let look = "/Resources << /ExtGState << /M << /BM /Multiply >> >> >>";
        let yellow = format!("/Subtype /Form /BBox [0 0 9 9] /Group << /S /Transparency >> {look}");
        let yellow = raw.add_stream(&yellow, b"/M gs 1 1 0 rg 0 0 9 9 re f");
        raw.set(
            field,
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name{number}) /F 4 /P {page} 0 R \
                 /Rect [40 25 70 35] /AP << /N {red} 0 R >> >>"
            ),
        );
        raw.set(
            mark,
            format!(
                "<< /Type /Annot /Subtype /Highlight /F 4 /P {page} 0 R /Rect [30 98 60 110] \
                 /QuadPoints [30 110 60 110 30 98 60 98] /AP << /N {yellow} 0 R >> >>"
            ),
        );
        let place = match number {
            1 => "/Rotate 90 /CropBox [10 10 190 140] /UserUnit 2",
            _ => "",
        };
        raw.set(
            page,
            format!(
                "<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R {place} \
                 /Annots [{field} 0 R {mark} 0 R] >>"
            ),
        );
        pages.push((page, field));
    }
    let list = |of: fn(&(usize, usize)) -> usize| {
        let all = pages.iter().map(|page| format!("{} 0 R", of(page)));
        all.collect::<Vec<_>>().join(" ")
    };
    raw.set(
        tree,
        format!(
            "<< /Type /Pages /Count 3 /Kids [{}] /MediaBox [0 0 200 150] /Resources << \
             /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> \
             /XObject << /X {form} 0 R /I {image} 0 R >> /Properties << /Hidden {hidden} 0 R >> >> >>",
            list(|page| page.0)
        ),
    );
    let root = raw.add(format!(
        "<< /Type /Catalog /Pages {tree} 0 R /AcroForm << /Fields [{}] >> \
         /OCProperties << /OCGs [{hidden} 0 R] /D << /OFF [{hidden} 0 R] >> >> >>",
        list(|page| page.1)
    ));
    raw.finish(root)
}

struct Doc {
    renderer: Renderer,
    input: InputFile,
    folder: tempfile::TempDir,
}

fn doc(bytes: impl AsRef<[u8]>) -> Doc {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    fs::write(&path, bytes).unwrap();
    Doc {
        renderer: Renderer::new(),
        input: InputFile::new(path),
        folder,
    }
}

impl Doc {
    fn line(&mut self, page: u32, text: &str) -> Piece {
        let pieces = self.renderer.pieces(&self.input, page).unwrap().pieces;
        let is_it = |piece: &Piece| piece.line().is_some_and(|line| line.text == text);
        pieces.into_iter().find(is_it).unwrap()
    }

    fn area(&mut self, page: u32, layer: Layer, changes: &PageChanges) -> Bitmap {
        let area = area(page, layer);
        let drawn = self
            .renderer
            .render_changed(&self.input, area, changes, &mut || false);
        drawn.unwrap().unwrap()
    }

    /// The file with the changes, as the tool saves it.
    fn saved(&self, changes: &PageChanges) -> InputFile {
        let pdf = open::pdf(&self.input).unwrap();
        let list = EditList::new(Vec::new()).with_changes(changes.list.clone());
        edits::write(&pdf, &list, &Fonts::new(), &BTreeMap::new(), &mut |_, _| {}).unwrap();
        // Each in a file of its own: those that were drawn are still open.
        let count = fs::read_dir(self.folder.path()).unwrap().count();
        let path = self.folder.path().join(format!("saved-{count}.pdf"));
        save::save(&pdf, &path).unwrap();
        InputFile::new(path)
    }
}

fn area(page: u32, layer: Layer) -> Area {
    Area {
        page,
        scale: 1.5,
        x: 0,
        y: 0,
        width: 600,
        height: 600,
        layer,
    }
}

fn of(list: Vec<Change>) -> PageChanges {
    PageChanges {
        list,
        images: Vec::new(),
    }
}

fn line_change(piece: &Piece, change: LineChange) -> Change {
    Change::new(piece, To::Line(change))
}

fn moved(piece: &Piece) -> Change {
    let moved = Point::new(9.0, 14.0);
    line_change(
        piece,
        LineChange {
            moved,
            ..LineChange::default()
        },
    )
}

#[test]
fn a_changed_page_is_drawn_as_it_is_saved() {
    let mut doc = doc(document());
    for page in 0..3 {
        let title = doc.line(page, &format!("Page {page}"));
        let inner = doc.line(page, "In a form");
        let text = LineChange {
            text: Some("Page é".into()),
            color: Some(Color(200, 0, 90)),
            ..LineChange::default()
        };
        for list in [
            vec![Change::new(&title, To::Gone)],
            vec![moved(&title), Change::new(&inner, To::Gone)],
            vec![line_change(&title, text), moved(&inner)],
        ] {
            let changes = of(list);
            let saved = doc.saved(&changes);
            for layer in LAYERS {
                let seen = doc.area(page, layer, &changes);
                let as_saved = doc.renderer.render_area(&saved, area(page, layer)).unwrap();
                assert!(seen == as_saved, "{page} {layer:?} {changes:?}");
            }
            let seen = doc.area(page, Layer::Page, &changes);
            assert!(seen != doc.area(page, Layer::Page, &PageChanges::default()));
            // The small pictures too, whole.
            let small = doc
                .renderer
                .render_with(&doc.input, page, 150, &changes)
                .unwrap();
            assert!(small == doc.renderer.render(&saved, page, 150).unwrap());
        }
    }
    // The original is as it was.
    for layer in LAYERS {
        let seen = doc.area(1, layer, &PageChanges::default());
        let fresh = Renderer::new()
            .render_area(&doc.input, area(1, layer))
            .unwrap();
        assert!(seen == fresh);
    }
}

#[test]
fn a_page_is_made_once_and_few_are_kept() {
    let mut doc = doc(document());
    let title = doc.line(0, "Page 0");
    let by = |x: f64| {
        let moved = Point::new(x, 0.0);
        of(vec![line_change(
            &title,
            LineChange {
                moved,
                ..LineChange::default()
            },
        )])
    };
    let first = doc.area(0, Layer::Page, &by(1.0));
    let drawings = doc.renderer.drawings();
    assert!(first == doc.area(0, Layer::Page, &by(1.0)));
    assert_eq!(doc.renderer.drawings(), drawings);
    doc.area(0, Layer::Page, &by(2.0));
    let bytes = doc.renderer.cached_bytes();
    for step in 3..30 {
        doc.area(0, Layer::Page, &by(step.into()));
    }
    // The pictures of those that went away went too.
    assert!(doc.renderer.cached_bytes() <= 3 * bytes);
    // The file is another one: so are its pages.
    let title = Change::new(&title, To::Gone);
    let bytes = String::from_utf8_lossy(&document())
        .replace("(Page 0)", "(Paged0)")
        .into_bytes();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&doc.input.path, bytes).unwrap();
    let area = area(0, Layer::Page);
    let error = doc
        .renderer
        .render_changed(&doc.input, area, &of(vec![title]), &mut || false);
    assert_eq!(error.unwrap_err().code, ErrorCode::FileChanged);
}

#[test]
fn a_piece_alone_has_its_own_ink_and_no_other() {
    let mut doc = doc(document());
    let pixel =
        |bitmap: &Bitmap, at: usize| <[u8; 4]>::try_from(&bitmap.rgba[at * 4..][..4]).unwrap();
    for page in 0..2 {
        let whole = doc.renderer.pieces(&doc.input, page).unwrap().pieces;
        assert!(whole.len() >= 4);
        for piece in &whole {
            let scale = 2.0;
            let alone = doc
                .renderer
                .picture_of(&doc.input, piece.id, scale)
                .unwrap();
            let place = piece.drawn_place().unwrap();
            let size = place.size();
            assert_eq!(f64::from(alone.width), (size.width * scale).round());
            assert_eq!(f64::from(alone.height), (size.height * scale).round());
            let inked = (0..alone.rgba.len() / 4).filter(|&at| pixel(&alone, at)[3] > 128);
            assert!(inked.clone().count() > 20, "{piece:?}");
            // Black, or a gray: neither the yellow around it nor the blue under it.
            let is_gray = |[r, g, b, _]: [u8; 4]| r.abs_diff(g) < 6 && g.abs_diff(b) < 6;
            assert!(inked.clone().all(|at| is_gray(pixel(&alone, at))));
            // Where it is on the page: without it, those pixels are others.
            let gone = of(vec![Change::new(piece, To::Gone)]);
            if !piece.accepts(&To::Gone) || piece.line().is_none() {
                continue;
            }
            let at_scale = Area {
                scale,
                ..area(page, Layer::Page)
            };
            let mut drawn = |changes: &PageChanges| {
                let drawn = doc
                    .renderer
                    .render_changed(&doc.input, at_scale, changes, &mut || false);
                drawn.unwrap().unwrap()
            };
            let (with, without) = (drawn(&PageChanges::default()), drawn(&gone));
            let corner = (place.left * scale, place.top * scale);
            let missed = inked.filter(|at| {
                let x = (at % alone.width as usize) as f64 + corner.0;
                let y = (at / alone.width as usize) as f64 + corner.1;
                // Half a pixel can be on either side.
                let around = |by: (i64, i64)| {
                    let at = (y.round() as i64 + by.1) * 600 + x.round() as i64 + by.0;
                    pixel(&with, at as usize) != pixel(&without, at as usize)
                };
                ![(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)]
                    .into_iter()
                    .any(around)
            });
            assert_eq!(missed.count(), 0, "{piece:?}");
        }
    }
    let title = doc.line(0, "Page 0");
    let large = doc
        .renderer
        .picture_of(&doc.input, title.id, 1000.0)
        .unwrap();
    assert_eq!(large.width.max(large.height), 2048);
    // To keep it, it has all the pixels asked for.
    let copy = doc.renderer.copy_of(&doc.input, title.id, 80.0).unwrap();
    let wide = title.drawn_place().unwrap().size().width;
    assert_eq!(f64::from(copy.width), (wide * 80.0).round());
    assert!(copy.width > 2048);
}

/// Half of an image is hidden by its mask. In a picture that goes to other programs nothing of it is left.
#[test]
fn what_a_mask_hides_is_not_in_a_picture() {
    let mut raw = RawPdf::new();
    let mask = "/Type /XObject /Subtype /Image /Width 32 /Height 32 /BitsPerComponent 8 \
                /ColorSpace /DeviceGray";
    let half: Vec<u8> = (0..32 * 32)
        .map(|at| if at % 32 < 16 { 255 } else { 0 })
        .collect();
    let mask = raw.add_stream(mask, &half);
    let image = format!(
        "/Type /XObject /Subtype /Image /Width 32 /Height 32 /BitsPerComponent 8 \
         /ColorSpace /DeviceRGB /SMask {mask} 0 R"
    );
    let image = raw.add_stream(&image, &[200, 30, 30].repeat(32 * 32));
    let content = raw.add_stream("", b"q 64 0 0 64 20 20 cm /I Do Q");
    let tree = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Contents {content} 0 R \
         /Resources << /XObject << /I {image} 0 R >> >> >>"
    ));
    raw.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let mut doc = doc(raw.finish(root));
    let piece = doc.renderer.pieces(&doc.input, 0).unwrap().pieces[0].id;
    let pictures = [
        doc.renderer.picture_of(&doc.input, piece, 2.0).unwrap(),
        doc.renderer.copy_of(&doc.input, piece, 2.0).unwrap(),
    ];
    for picture in pictures {
        let pixels = picture.rgba.as_chunks::<4>().0;
        let hidden = pixels.iter().filter(|pixel| pixel[3] == 0);
        assert!(hidden.clone().count() > 1000);
        assert!({ hidden }.all(|pixel| *pixel == [0; 4]));
        assert!(pixels.iter().any(|pixel| pixel[3] == 255 && pixel[0] > 190));
    }
}

#[test]
fn the_letters_of_a_line_and_what_will_surprise_are_told() {
    let mut doc = doc(document());
    let title = doc.line(1, "Page 1");
    let letters = doc.renderer.letters(&doc.input, title.id).unwrap();
    assert_eq!(letters.text(), "Page 1");
    let far = Point::new(4000.0, 0.0);
    let far = LineChange {
        moved: far,
        ..LineChange::default()
    };
    let list = [line_change(&title, far)];
    let warnings = doc.renderer.foresee(&doc.input, 1, &list).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        (warnings[0].piece, warnings[0].what),
        (title.id, Surprise::OffPage)
    );

    // What is not there, or cannot be.
    let mut nothing = title.id;
    nothing.index = 99;
    let error = doc.renderer.letters(&doc.input, nothing).unwrap_err();
    assert_eq!(error.code, ErrorCode::FileChanged);
    let error = doc
        .renderer
        .picture_of(&doc.input, nothing, 1.0)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::FileChanged);
    nothing.page = PageKey(3);
    let error = doc.renderer.letters(&doc.input, nothing).unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
    assert!(doc.renderer.pieces(&doc.input, 3).is_err());
}

#[test]
fn a_protected_document_is_changed_too() {
    let locked = pdfapp_testkit::encrypt(
        &document(),
        "sesame",
        "owner",
        pdfapp_testkit::Permissions::None,
    );
    let mut doc = doc(locked);
    assert!(QPdf::read(&doc.input.path).is_err());
    doc.input = doc.input.clone().with_password("sesame");
    let title = doc.line(1, "Page 1");
    let changes = of(vec![moved(&title)]);
    let saved = doc.saved(&changes).with_password("sesame");
    let seen = doc.area(1, Layer::Page, &changes);
    assert!(
        seen == doc
            .renderer
            .render_area(&saved, area(1, Layer::Page))
            .unwrap()
    );
    assert!(doc.renderer.is_open());
    doc.renderer.close();
    assert!(!doc.renderer.is_open());
}

/// While a person has a line changed, another program can save the document, and the next answer says that it
/// is another one. On Windows a file that is held open cannot be written, replaced or removed.
#[test]
fn a_document_can_be_replaced_while_its_changed_pages_are_kept() {
    let mut doc = doc(document());
    let title = doc.line(1, "Page 1");
    let changes = of(vec![Change::new(&title, To::Gone)]);
    let mut ask_all = || {
        let (renderer, input) = (&mut doc.renderer, &doc.input);
        renderer.letters(input, title.id).unwrap();
        renderer.picture_of(input, title.id, 1.0).unwrap();
        renderer.foresee(input, 1, &changes.list).unwrap();
        renderer.render_with(input, 1, 100, &changes).unwrap();
        let area = area(1, Layer::Page);
        renderer
            .render_changed(input, area, &changes, &mut || false)
            .unwrap();
    };
    ask_all();
    // Its page is there without the file, until the file is another one.
    let away = doc.folder.path().join("away.pdf");
    fs::rename(&doc.input.path, &away).unwrap();
    fs::rename(&away, &doc.input.path).unwrap();
    let written = fs::OpenOptions::new().write(true).open(&doc.input.path);
    drop(written.unwrap());
    fs::remove_file(&doc.input.path).unwrap();
    let other = String::from_utf8_lossy(&document()).replace("(Page 1)", "(Other)");
    fs::write(&away, other).unwrap();
    fs::rename(&away, &doc.input.path).unwrap();

    let error = |result: Result<(), pdfapp_core::PdfError>| result.unwrap_err().code;
    let (renderer, input) = (&mut doc.renderer, &doc.input);
    let drawn = renderer.render_changed(input, area(1, Layer::Page), &changes, &mut || false);
    assert_eq!(error(drawn.map(drop)), ErrorCode::FileChanged);
    let foreseen = renderer.foresee(input, 1, &changes.list);
    assert_eq!(error(foreseen.map(drop)), ErrorCode::FileChanged);
    assert_eq!(doc.line(1, "Other").id.page, PageKey(1));
}

/// Pages asked for one after the other, each with its own number.
#[test]
fn many_pages_are_taken_one_at_a_time() {
    let mut doc = doc(pdfapp_testkit::numbered(40));
    for page in (0..40).chain([3, 39, 0]) {
        let piece = doc.line(page, &(page + 1).to_string());
        assert_eq!(piece.id.page, PageKey(page));
        let letters = doc.renderer.letters(&doc.input, piece.id).unwrap();
        assert_eq!(letters.text(), (page + 1).to_string());
    }
}

fn png(gray: u8) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 2, 1);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[gray; 2]).unwrap();
    writer.finish().unwrap();
    file
}

#[test]
fn a_new_image_that_changes_on_the_disk_is_drawn_again() {
    let mut doc = doc(document());
    let path = doc.folder.path().join("new.png");
    fs::write(&path, png(40)).unwrap();
    let pieces = doc.renderer.pieces(&doc.input, 0).unwrap().pieces;
    let picture = pieces
        .iter()
        .find(|piece| piece.picture().is_some())
        .unwrap();
    let new = picture.new_picture(None, ImageRef(0), (2, 1)).unwrap();
    let changes = PageChanges {
        list: vec![Change::new(picture, To::Picture(new))],
        images: vec![InputFile::new(&path)],
    };
    let dark = doc.area(0, Layer::Page, &changes);
    assert!(dark == doc.area(0, Layer::Page, &changes));
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&path, png(200)).unwrap();
    assert!(dark != doc.area(0, Layer::Page, &changes));
}

/// Packed they are nothing, and PDFium holds each of their points.
#[test]
fn pages_with_a_long_content_are_kept_one_at_a_time() {
    let kept = |points: usize| {
        let content = format!(
            "BT /F1 12 Tf 30 100 Td (Page) Tj ET {}",
            "0 0 m ".repeat(points)
        );
        let mut raw = RawPdf::new();
        let (tree, content) = (raw.reserve(), raw.add_stream("", content.as_bytes()));
        let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
        let page = raw.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 150] /Contents {content} 0 R \
             /Resources << /Font << /F1 {font} >> >> >>"
        ));
        raw.set(
            tree,
            format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>"),
        );
        let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
        let mut doc = doc(raw.finish(root));
        let line = doc.line(0, "Page");
        let gone = of(vec![Change::new(&line, To::Gone)]);
        let red = LineChange {
            color: Some(Color(255, 0, 0)),
            ..LineChange::default()
        };
        let red = of(vec![line_change(&line, red)]);
        for changes in [&gone, &red] {
            doc.area(0, Layer::Page, changes);
        }
        let drawings = doc.renderer.drawings();
        doc.area(0, Layer::Page, &gone);
        doc.renderer.drawings() == drawings
    };
    assert!(kept(1000));
    assert!(!kept(800_000));
}
