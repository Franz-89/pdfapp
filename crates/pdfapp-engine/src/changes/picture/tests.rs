//! Each change is made on a small page, and must look as another page, written by hand, where the
//! picture is where it must be. Nothing in that one is made by what is tested.

mod crops;
mod damaged;
mod leaving_the_file;
mod places;
mod strips;
mod words;

use pdfapp_core::{InputFile, PdfError};
use pdfapp_page::{
    Change, EditList, Fonts, ImageRef, PictureChange, Piece, Placement, Point, Size, Surprise, To,
};
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

use crate::content::pieces::Pieces;
use crate::content::{ContentReader, bytes};
use crate::render::to_memory;
use crate::{Renderer, edits, save};

const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 3 /Height 3 /BitsPerComponent 8";

/// Nine colors, all different: a picture that is mirrored or turned is another one.
const COLORS: [[u8; 3]; 9] = [
    [230, 20, 20],
    [20, 160, 20],
    [20, 20, 230],
    [230, 200, 20],
    [20, 200, 220],
    [200, 20, 200],
    [120, 60, 20],
    [90, 90, 90],
    [250, 140, 60],
];

/// The image that takes the place of others, 2 by 1.
const NEW_COLORS: [u8; 6] = [255, 0, 0, 0, 0, 255];

/// Pages of 200 by 200. They can draw `/I`, an image; `/M`, one with a mask; `/S`, a stencil; `/L`,
/// one on a layer; `/R`, one three times wider than tall; `/New`, the new one; `/F`, a form with an
/// image, a frame below it and a box over it; `/C`, one with an image and more than its box shows;
/// `/A`, a form with an image alone; `/B`, one that takes the image from the page; `/N`, one that
/// draws `/F` turned.
fn document(pages: &[&[u8]], entries: &str) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let layer = raw.add("<< /Type /OCG /Name (Seen) >>");
    let hidden = raw.add("<< /Type /OCG /Name (Hidden) >>");
    let rgb = format!("{IMAGE} /ColorSpace /DeviceRGB");
    let gray = format!("{IMAGE} /ColorSpace /DeviceGray");
    let image = raw.add_stream(&rgb, &COLORS.concat());
    let mask = raw.add_stream(&gray, &[255, 255, 0, 255, 90, 255, 0, 255, 255]);
    let masked = raw.add_stream(&format!("{rgb} /SMask {mask} 0 R"), &COLORS.concat());
    let stencil = "/Type /XObject /Subtype /Image /Width 3 /Height 3 /ImageMask true";
    let stencil = raw.add_stream(stencil, &[0b0100_0000, 0b1010_0000, 0b1100_0000]);
    let layered = raw.add_stream(&format!("{rgb} /OC {layer} 0 R"), &COLORS.concat());
    let new = "/Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 \
               /ColorSpace /DeviceRGB";
    let new = raw.add_stream(new, &NEW_COLORS);
    let row = "/Type /XObject /Subtype /Image /Width 9 /Height 3 /BitsPerComponent 8 \
               /ColorSpace /DeviceRGB";
    let row = raw.add_stream(row, &[COLORS; 3].concat().concat());
    let mut form = |entries: String, content: &str| {
        let entries = format!("/Type /XObject /Subtype /Form {entries}");
        raw.add_stream(&entries, content.as_bytes())
    };
    let own = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let framed = form(
        format!("/BBox [0 0 60 60] {own}"),
        "0 0 1 RG 5 5 50 50 re S q 30 0 0 30 15 15 cm /I Do Q 1 0 0 rg 15 15 6 6 re f",
    );
    let cut = form(
        format!("/BBox [0 0 60 60] {own}"),
        "0 0 1 rg -20 45 100 9 re f q 30 0 0 30 15 15 cm /I Do Q 1 0 0 rg 20 -20 9 100 re f",
    );
    let alone = form(
        format!("/BBox [0 0 20 60] {own} /Group << /S /Transparency >>"),
        "q 30 0 0 30 0 15 cm /I Do Q",
    );
    let bare = form(
        "/BBox [0 0 60 60]".into(),
        "0 1 0 rg 0 0 9 9 re f q 30 0 0 30 15 15 cm /I Do Q",
    );
    let turned = "/BBox [0 0 90 90] /Matrix [.8 .6 -.6 .8 60 0]";
    let around = form(
        format!("{turned} /Resources << /XObject << /F {framed} 0 R >> >>"),
        "0 1 0 rg 0 0 9 9 re f q 1 0 0 1 10 10 cm /F Do Q 2 2 86 86 re S",
    );
    let light = form(
        "/BBox [0 0 200 200] /Group << /S /Transparency /CS /DeviceGray >>".into(),
        "1 g 0 0 200 200 re f .3 g 60 60 200 200 re f",
    );
    let pattern = raw.add_stream(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 8 8] /XStep 8 \
         /YStep 8 /Resources << >>",
        b"1 0 0 rg 0 0 4 4 re f 0 0 1 rg 4 4 4 4 re f",
    );
    let font = raw.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let resources = raw.add(format!(
        "<< /XObject << /I {image} 0 R /M {masked} 0 R /S {stencil} 0 R /L {layered} 0 R \
         /R {row} 0 R /F {framed} 0 R /C {cut} 0 R /A {alone} 0 R /B {bare} 0 R /N {around} 0 R /New {new} 0 R >> \
         /Pattern << /P {pattern} 0 R >> /Font << /T {font} 0 R >> \
         /Properties << /On {layer} 0 R /Off {hidden} 0 R >> \
         /ExtGState << /Half << /ca .5 >> /Mixed << /BM /Multiply >> \
         /Light << /SMask << /S /Luminosity /G {light} 0 R >> >> >> >>"
    ));
    let layers = format!(
        "/OCProperties << /OCGs [{layer} 0 R {hidden} 0 R] /D << /OFF [{hidden} 0 R] >> >>"
    );
    let entries = format!("/Resources {resources} 0 R {entries}");
    with_pages(raw, pages, &entries, ["", &layers])
}

/// `entries` are of each page, the last ones of what is above them and of the document.
fn with_pages(
    mut raw: RawPdf,
    pages: &[&[u8]],
    entries: &str,
    [above, catalog]: [&str; 2],
) -> Vec<u8> {
    let tree = raw.reserve();
    let mut kids = Vec::new();
    for content in pages {
        let content = raw.add_stream("", content);
        let page = raw.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Contents {content} 0 R \
             {entries} >>"
        ));
        kids.push(format!("{page} 0 R"));
    }
    let (count, kids) = (pages.len(), kids.join(" "));
    raw.set(
        tree,
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] {above} >>"),
    );
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R {catalog} >>"));
    raw.finish(root)
}

fn open(pdf: &[u8]) -> QPdf {
    QPdf::read_from_memory(pdf).unwrap()
}

fn pictures(pdf: &QPdf, page: u32) -> Vec<Piece> {
    let content = ContentReader::new(pdf).unwrap().page(page).unwrap();
    let pieces = Pieces::of(&content).seen.pieces.into_iter();
    pieces.filter(|piece| piece.picture().is_some()).collect()
}

/// What is done to a picture. Lengths are as on the page as it is seen, where y goes down.
#[derive(Clone, Copy, Debug)]
enum Do {
    Delete,
    Move(f64, f64),
    Scale(f64),
    Turn(f64),
    /// With the new image.
    Replace,
    /// With the same one, kept on its side by its file, as a phone does.
    ReplaceTurned,
}

fn change(piece: &Piece, what: Do) -> Change {
    let mut placement: Placement = piece.placement().unwrap();
    match what {
        Do::Move(x, y) => placement.center = placement.center + Point::new(x, y),
        Do::Scale(by) => {
            let Size { width, height } = placement.size;
            placement.size = Size::new(width * by, height * by);
        }
        Do::Turn(by) => placement.angle = (placement.angle + by).rem_euclid(360.0),
        Do::Delete => return Change::new(piece, To::Gone),
        Do::Replace | Do::ReplaceTurned => {
            let image = ImageRef(u32::from(matches!(what, Do::ReplaceTurned)));
            let new = piece.new_picture(None, image, (2, 1)).unwrap();
            return Change::new(piece, To::Picture(new));
        }
    }
    let image = None;
    Change::new(piece, To::Picture(PictureChange { placement, image }))
}

fn new_image() -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&NEW_COLORS).unwrap();
    writer.finish().unwrap();
    file
}

/// One column, the left one of the new image at the bottom, to be seen after a turn to the right.
fn turned_image() -> Vec<u8> {
    const TO_THE_RIGHT: &[u8] = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let mut info = png::Info::with_size(1, 2);
    info.color_type = png::ColorType::Rgb;
    info.exif_metadata = Some(TO_THE_RIGHT.into());
    let mut file = Vec::new();
    let encoder = png::Encoder::with_info(&mut file, info).unwrap();
    let mut writer = encoder.write_header().unwrap();
    let [red, blue] = NEW_COLORS.as_chunks::<3>().0 else {
        unreachable!("it has two pixels")
    };
    writer.write_image_data(&[*blue, *red].concat()).unwrap();
    writer.finish().unwrap();
    file
}

/// How many images that were taken away are said to be still in the file.
fn write(pdf: &QPdf, changes: Vec<Change>) -> Result<u32, PdfError> {
    let list = EditList::default().with_changes(changes);
    let files = [new_image(), turned_image()];
    let files = (0..).map(ImageRef).zip(files).collect();
    edits::write(pdf, &list, &Fonts::new(), &files, &mut |_, _| {}).map(|written| written.staying)
}

/// The document with some changes, each to a page and to one of its pictures, saved and read again.
fn changed(pdf: &[u8], changes: &[(u32, usize, Do)]) -> QPdf {
    told(pdf, changes).0
}

/// The same, with how many images are said to be still in the file.
fn told(pdf: &[u8], changes: &[(u32, usize, Do)]) -> (QPdf, u32) {
    let pdf = open(pdf);
    let changes = changes
        .iter()
        .map(|&(page, index, what)| change(&pictures(&pdf, page)[index], what));
    let staying = write(&pdf, changes.collect()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    let alone = bytes::alone();
    save::save(&pdf, &path).unwrap();
    pdfapp_testkit::check(&path, None);
    drop(alone);
    (open(&std::fs::read(&path).unwrap()), staying)
}

/// What is said before a change of one picture of a page.
fn foreseen(pdf: &[u8], page: u32, index: usize, what: Do) -> Vec<Surprise> {
    let pdf = open(pdf);
    let change = change(&pictures(&pdf, page)[index], what);
    let warnings = crate::changes::foresee(&pdf, page, &[change]).unwrap();
    warnings.into_iter().map(|warning| warning.what).collect()
}

fn drawn(pdf: &[u8], page: u32) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    std::fs::write(&path, pdf).unwrap();
    let bitmap = Renderer::new().render(&InputFile::new(path), page, 400);
    bitmap.unwrap().rgba
}

/// How many pixels a person could tell apart.
fn different(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    let is_far = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 8);
    a.iter().zip(b).filter(|(a, b)| is_far(a, b)).count()
}

fn content(pdf: &QPdf, page: u32) -> String {
    let _alone = bytes::alone();
    let data = pdf.get_page(page).unwrap().get_page_content_data().unwrap();
    String::from_utf8_lossy(data.as_ref()).into_owned()
}

/// Changes the pictures of a page, by their numbers, and compares it with another one.
#[track_caller]
fn check(before: impl AsRef<[u8]>, changes: &[(usize, Do)], after: impl AsRef<[u8]>) {
    check_on("", before, changes, after, 0);
}

/// `entries` are of the page. `most` pixels can be different: along a slanted edge, the last decimal
/// of a number decides them.
#[track_caller]
fn check_on(
    entries: &str,
    before: impl AsRef<[u8]>,
    changes: &[(usize, Do)],
    after: impl AsRef<[u8]>,
    most: usize,
) {
    let changes: Vec<_> = changes
        .iter()
        .map(|&(index, what)| (0, index, what))
        .collect();
    let result = changed(&document(&[before.as_ref()], entries), &changes);
    let found = drawn(&to_memory(&result).unwrap(), 0);
    let expected = drawn(&document(&[after.as_ref()], entries), 0);
    let different = different(&found, &expected);
    let content = content(&result, 0);
    assert!(
        different <= most,
        "{different} pixels, {changes:?}\n{content}"
    );
}
