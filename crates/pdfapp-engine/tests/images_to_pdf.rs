mod common;
mod pictures;

use std::path::Path;

use common::{Bench, Ran};
use jpeg_encoder::ColorType;
use pdfapp_core::{ErrorCode, InputFile, Options, PdfError, Suffix, ToolId};
use pdfapp_engine::Renderer;
use pdfapp_engine::images::{Layout, image_to_page};
use pdfapp_testkit::{check, open};
use pictures::*;
use png::ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb as Truecolor, Rgba};
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfStream, StreamDecodeLevel,
};

fn options(size: &str, margin: &str, orientation: &str) -> Options {
    Options::new()
        .with("page-size", size)
        .with("margin", margin)
        .with("orientation", orientation)
}

fn as_image() -> Options {
    options("image", "none", "auto")
}

fn convert(files: &[(&str, Vec<u8>)], options: Options) -> (Bench, Result<Ran, PdfError>) {
    let bench = Bench::new();
    let inputs: Vec<InputFile> = files
        .iter()
        .map(|(name, bytes)| bench.file(name, bytes))
        .collect();
    let ran = bench.run(ToolId::ImagesToPdf, &inputs, options);
    (bench, ran)
}

/// Converts one file into a page as large as the image.
fn one(name: &str, bytes: Vec<u8>) -> (Bench, Ran) {
    let (bench, ran) = convert(&[(name, bytes)], as_image());
    (bench, ran.unwrap())
}

fn image(pdf: &QPdf, page: u32) -> QPdfStream {
    let page = pdf.get_page(page).unwrap();
    let resources = QPdfDictionary::from(page.get("/Resources").unwrap());
    let xobjects = QPdfDictionary::from(resources.get("/XObject").unwrap());
    xobjects.get("/Im0").unwrap().into()
}

fn entry(stream: &QPdfStream, key: &str) -> Option<QPdfObject> {
    stream.get_dictionary().get(key)
}

fn raw(stream: &QPdfStream) -> Vec<u8> {
    stream
        .get_data(StreamDecodeLevel::None)
        .unwrap()
        .as_ref()
        .to_vec()
}

fn render(path: &Path, page: u32, max_px: u32) -> Picture {
    let bitmap = Renderer::new()
        .render(&InputFile::new(path), page, max_px)
        .unwrap();
    Picture {
        width: bitmap.width,
        height: bitmap.height,
        color: None,
        rgba: bitmap.rgba,
        dpi: None,
    }
}

/// The page size and where the image is on it: width and height, then left, bottom, width,
/// height. Only for images without an EXIF rotation.
fn placement(path: &Path) -> ([f64; 2], [f64; 4]) {
    let pdf = open(path, None);
    let page = pdf.get_page(0).unwrap();
    let media = QPdfArray::from(page.get("/MediaBox").unwrap());
    let side = |index| media.get(index).unwrap().to_string().parse().unwrap();
    let content = QPdfStream::from(page.get("/Contents").unwrap());
    let content = content.get_data(StreamDecodeLevel::Generalized).unwrap();
    let words: Vec<f64> = String::from_utf8_lossy(content.as_ref())
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    assert_eq!(&words[1..3], &[0.0, 0.0], "not rotated");
    ([side(2), side(3)], [words[4], words[5], words[0], words[3]])
}

#[track_caller]
fn assert_about(actual: &[f64], expected: &[f64]) {
    let close = actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() < 0.01);
    assert!(close, "{actual:?} is not {expected:?}");
}

#[track_caller]
fn assert_quarters(path: &Path, expected: [pictures::Rgb; 4]) {
    for (actual, expected) in render(path, 0, 200).quarters().iter().zip(expected) {
        assert_close(actual, expected);
    }
}

#[test]
fn jpeg_bytes_go_in_unchanged() {
    let rgb = quarters(64, 48);
    let gray: Vec<u8> = rgb.chunks(3).map(|p| p[1]).collect();
    let progressive = jpeg_with(64, 48, ColorType::Rgb, &rgb, |e| e.set_progressive(true));
    for (bytes, space) in [
        (jpeg(64, 48, ColorType::Rgb, &rgb), "/DeviceRGB"),
        (jpeg(64, 48, ColorType::Luma, &gray), "/DeviceGray"),
        (progressive, "/DeviceRGB"),
    ] {
        let (_bench, ran) = one("a.jpg", bytes.clone());
        assert_eq!(ran.files[0].0, Suffix::Tool);
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        let stream = image(&pdf, 0);
        assert!(raw(&stream) == bytes, "the JPEG changed");
        assert_eq!(entry(&stream, "/Filter").unwrap().as_name(), "/DCTDecode");
        assert_eq!(entry(&stream, "/ColorSpace").unwrap().as_name(), space);
        assert!(entry(&stream, "/Decode").is_none());
    }
}

#[test]
fn cmyk_of_adobe_programs_is_read_inverted() {
    // Red ink: no cyan, much magenta and yellow. The encoder stores it as Photoshop does,
    // with 255 for no ink.
    let inks: Vec<u8> = [0, 230, 230, 0].repeat(32 * 32);
    for color in [ColorType::Cmyk, ColorType::CmykAsYcck] {
        let bytes = jpeg(32, 32, color, &inks);
        let (_bench, ran) = one("a.jpg", bytes.clone());
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        let stream = image(&pdf, 0);
        assert!(raw(&stream) == bytes);
        assert_eq!(
            entry(&stream, "/ColorSpace").unwrap().as_name(),
            "/DeviceCMYK"
        );
        assert!(entry(&stream, "/Decode").is_some());
        let pixel = render(ran.only(), 0, 32).at(16, 16);
        assert!(
            pixel[0] > 180 && pixel[1] < 80 && pixel[2] < 80,
            "{pixel:?} is not red"
        );
    }
}

#[test]
fn the_color_profile_is_kept() {
    let rgb = quarters(16, 16);
    let icc = profile(b"RGB ");
    let with = jpeg_with(16, 16, ColorType::Rgb, &rgb, |e| {
        e.add_icc_profile(&icc).unwrap();
    });
    let png = {
        let plain = Png::new(16, 16, Truecolor, 8)
            .pixels(|_, _| vec![200, 10, 10])
            .build();
        // Name, compression method, compressed profile.
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        std::io::Write::write_all(&mut zlib, &icc).unwrap();
        let data = [b"test\0\0".as_slice(), &zlib.finish().unwrap()].concat();
        with_chunk(&plain, b"iCCP", &data)
    };
    for (name, bytes) in [("a.jpg", with), ("a.png", png)] {
        let (_bench, ran) = one(name, bytes);
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        let space = QPdfArray::from(entry(&image(&pdf, 0), "/ColorSpace").unwrap());
        assert_eq!(space.get(0).unwrap().as_name(), "/ICCBased");
        let stored = QPdfStream::from(space.get(1).unwrap());
        let stored = stored.get_data(StreamDecodeLevel::Generalized).unwrap();
        assert!(stored.as_ref() == icc);
    }
}

#[test]
fn a_profile_for_other_channels_is_left_out() {
    let gray = vec![128; 16 * 16];
    let bytes = jpeg_with(16, 16, ColorType::Luma, &gray, |e| {
        e.add_icc_profile(&profile(b"RGB ")).unwrap();
    });
    let (_bench, ran) = one("a.jpg", bytes);
    let pdf = open(ran.only(), None);
    let space = entry(&image(&pdf, 0), "/ColorSpace").unwrap();
    assert_eq!(space.as_name(), "/DeviceGray");
}

#[test]
fn photos_are_turned_as_their_camera_says() {
    // As seen: 64 wide and 40 high, with the four quarters.
    let (width, height) = (64u32, 40u32);
    for orientation in 1..=8u16 {
        let turned = orientation >= 5;
        let (stored_w, stored_h) = if turned {
            (height, width)
        } else {
            (width, height)
        };
        let data: Vec<u8> = (0..stored_h)
            .flat_map(|row| (0..stored_w).map(move |column| (column, row)))
            .flat_map(|(c, r)| {
                // Where the stored pixel is seen, by the definition of the EXIF values.
                let (right, bottom) = (stored_w - 1 - c, stored_h - 1 - r);
                let (x, y) = match orientation {
                    1 => (c, r),
                    2 => (right, r),
                    3 => (right, bottom),
                    4 => (c, bottom),
                    5 => (r, c),
                    6 => (bottom, c),
                    7 => (bottom, right),
                    _ => (r, right),
                };
                QUARTERS[quarter(x, y, width, height)]
            })
            .collect();
        let bytes = jpeg(stored_w as u16, stored_h as u16, ColorType::Rgb, &data);
        let (_bench, ran) = one("a.jpg", with_exif(&bytes, orientation, None));
        check(ran.only(), None);
        let picture = render(ran.only(), 0, 64);
        assert_eq!(
            (picture.width, picture.height),
            (width, height),
            "orientation {orientation}"
        );
        assert_quarters(ran.only(), QUARTERS);
    }
}

#[test]
fn a_photo_leaves_behind_where_and_when_it_was_taken() {
    let plain = jpeg(64, 32, ColorType::Rgb, &quarters(64, 32));
    let (photo, expected) = with_private_notes(&plain, 6);
    let (_bench, ran) = one("a.jpg", photo);
    check(ran.only(), None);
    assert_eq!(raw(&image(&open(ran.only(), None), 0)), expected);
    let bytes = std::fs::read(ran.only()).unwrap();
    assert!(!bytes.windows(6).any(|part| part == b"secret"));
    let page = render(ran.only(), 0, 64);
    assert_eq!((page.width, page.height), (32, 64), "still upright");
}

#[test]
fn what_follows_the_end_of_a_png_stays_out() {
    let whole = Png::new(8, 8, png::ColorType::Rgb, 8)
        .pixels(|x, _| vec![x as u16 * 30, 0, 200])
        .build();
    let (_bench, plain) = one("a.png", whole.clone());
    let more = [whole, chunk(b"IDAT", b"secret")].concat();
    let (_bench, ran) = one("a.png", more);
    let stored = |ran: &Ran| raw(&image(&open(ran.only(), None), 0));
    assert_eq!(stored(&ran), stored(&plain));
}

#[test]
fn png_of_every_depth_keeps_its_grays() {
    for depth in [1, 2, 4, 8, 16] {
        let max = ((1u32 << depth) - 1) as u16;
        let png = Png::new(40, 40, Grayscale, depth)
            .pixels(|x, _| vec![if x < 20 { 0 } else { max }])
            .build();
        let (_bench, ran) = one("a.png", png);
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        assert_eq!(
            entry(&image(&pdf, 0), "/BitsPerComponent")
                .unwrap()
                .to_string(),
            depth.to_string()
        );
        assert_quarters(ran.only(), [[0; 3], WHITE, [0; 3], WHITE]);
    }
}

#[test]
fn png_colors_and_palettes() {
    let color = |x, y| QUARTERS[quarter(x, y, 40, 40)];
    for depth in [8, 16] {
        let png = Png::new(40, 40, Truecolor, depth)
            .pixels(|x, y| {
                let scale = if depth == 16 { 257 } else { 1 };
                color(x, y).map(|c| u16::from(c) * scale).to_vec()
            })
            .build();
        let (_bench, ran) = one("a.png", png);
        check(ran.only(), None);
        assert_quarters(ran.only(), QUARTERS);
    }
    for depth in [1, 2, 4, 8] {
        let mut png = Png::new(40, 40, Indexed, depth)
            .pixels(|x, y| vec![(quarter(x, y, 40, 40) % (1 << depth.min(2))) as u16]);
        let colors = QUARTERS.len().min(1 << depth);
        png.palette = Some(QUARTERS[..colors].concat());
        let (_bench, ran) = one("a.png", png.build());
        check(ran.only(), None);
        let expected = if depth == 1 {
            [RED, GREEN, RED, GREEN]
        } else {
            QUARTERS
        };
        assert_quarters(ran.only(), expected);
    }
}

#[test]
fn interlaced_png() {
    for (width, height) in [(40, 40), (3, 2), (1, 1)] {
        let (_bench, ran) = one("a.png", interlaced(width, height));
        check(ran.only(), None);
        if width == 40 {
            assert_quarters(ran.only(), QUARTERS);
        }
    }
}

/// Left half opaque red, right half as transparent as PNG allows: the page is white there.
#[test]
fn transparent_png_shows_the_page_behind() {
    let mut cases = Vec::new();
    for depth in [8, 16] {
        let max = if depth == 16 { 65535 } else { 255 };
        let rgba = Png::new(40, 40, Rgba, depth)
            .pixels(|x, _| vec![max, 0, 0, if x < 20 { max } else { 0 }]);
        cases.push((rgba.build(), [255, 0, 0]));
        let gray = Png::new(40, 40, GrayscaleAlpha, depth)
            .pixels(|x, _| vec![0, if x < 20 { max } else { 0 }]);
        cases.push((gray.build(), [0, 0, 0]));
    }
    // One color declared transparent.
    let mut rgb = Png::new(40, 40, Truecolor, 8).pixels(|x, _| {
        if x < 20 {
            vec![255, 0, 0]
        } else {
            vec![0, 0, 255]
        }
    });
    rgb.transparency = Some(vec![0, 0, 0, 0, 0, 255]);
    cases.push((rgb.build(), [255, 0, 0]));
    let mut gray =
        Png::new(40, 40, Grayscale, 16).pixels(|x, _| vec![if x < 20 { 0 } else { 999 }]);
    gray.transparency = Some(999u16.to_be_bytes().to_vec());
    cases.push((gray.build(), [0, 0, 0]));
    // A level for each color of the palette.
    for depth in [1, 8] {
        let mut indexed = Png::new(40, 40, Indexed, depth).pixels(|x, _| vec![u16::from(x >= 20)]);
        indexed.palette = Some([RED, BLUE].concat());
        indexed.transparency = Some(vec![255, 0]);
        cases.push((indexed.build(), RED));
    }
    for (png, left) in cases {
        let (_bench, ran) = one("a.png", png);
        check(ran.only(), None);
        assert_quarters(ran.only(), [left, WHITE, left, WHITE]);
    }
}

#[test]
fn files_that_are_not_good_images_are_refused_by_name() {
    let whole = jpeg(64, 64, ColorType::Rgb, &quarters(64, 64));
    let png = Png::new(64, 64, Truecolor, 8)
        .pixels(|x, y| vec![x as u16, y as u16, 9])
        .build();
    let huge_png = {
        let mut header = [100_000u32.to_be_bytes(), 100_000u32.to_be_bytes()].concat();
        header.extend([8, 2, 0, 0, 0]);
        [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header)].concat()
    };
    let huge_jpeg = {
        let mut bytes = whole.clone();
        let sof = bytes.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        bytes[sof + 5..sof + 9].fill(0xff);
        bytes
    };
    let cases: [(&str, Vec<u8>, ErrorCode); 10] = [
        (
            "cut.jpg",
            whole[..whole.len() - 20].to_vec(),
            ErrorCode::DamagedImage,
        ),
        ("header.jpg", whole[..30].to_vec(), ErrorCode::DamagedImage),
        (
            "cut.png",
            png[..png.len() / 2].to_vec(),
            ErrorCode::DamagedImage,
        ),
        (
            "noend.png",
            png[..png.len() - 12].to_vec(),
            ErrorCode::DamagedImage,
        ),
        ("signature.png", png[..8].to_vec(), ErrorCode::DamagedImage),
        ("empty.jpg", Vec::new(), ErrorCode::DamagedImage),
        (
            "text.png",
            b"not an image".to_vec(),
            ErrorCode::UnsupportedImage,
        ),
        (
            "photo.jpg",
            b"\0\0\0\x18ftypheic".to_vec(),
            ErrorCode::UnsupportedImage,
        ),
        ("huge.png", huge_png, ErrorCode::OutOfMemory),
        ("huge.jpg", huge_jpeg, ErrorCode::OutOfMemory),
    ];
    for (name, bytes, code) in cases {
        let (_bench, ran) = convert(&[("good.jpg", whole.clone()), (name, bytes)], as_image());
        let error = ran.unwrap_err();
        assert_eq!(error.code, code, "{name}: {}", error.detail);
        assert_eq!(error.input, Some(1), "{name}");
    }
}

#[test]
fn several_images_make_pages_in_the_order_given() {
    let solid = |color: pictures::Rgb| {
        Png::new(8, 8, Truecolor, 8)
            .pixels(move |_, _| color.map(u16::from).to_vec())
            .build()
    };
    let (_bench, ran) = convert(
        &[
            ("z.png", solid(BLUE)),
            ("a.png", solid(RED)),
            ("m.jpg", jpeg(8, 8, ColorType::Rgb, &GREEN.repeat(64))),
        ],
        Options::new(),
    );
    let ran = ran.unwrap();
    check(ran.only(), None);
    assert_eq!(open(ran.only(), None).get_num_pages().unwrap(), 3);
    for (page, color) in (0..).zip([BLUE, RED, GREEN]) {
        let picture = render(ran.only(), page, 300);
        assert_close(&picture.at(picture.width / 2, picture.height / 2), color);
    }
    assert_eq!(ran.progress, [(1, 3), (2, 3), (3, 3)]);
}

const A4: [f64; 2] = [595.276, 841.89];
const A4_TURNED: [f64; 2] = [841.89, 595.276];

fn placed(width: u16, height: u16, options: Options) -> ([f64; 2], [f64; 4]) {
    let (_bench, ran) = convert(&[("a.jpg", jpeg_at(width, height, 144))], options);
    placement(ran.unwrap().only())
}

#[test]
fn large_images_fit_the_paper_without_changing_shape() {
    let (page, at) = placed(2000, 1000, Options::new());
    assert_about(&page, &A4_TURNED);
    let height = A4_TURNED[0] / 2.0;
    assert_about(
        &at,
        &[0.0, (A4_TURNED[1] - height) / 2.0, A4_TURNED[0], height],
    );

    let (page, at) = placed(1000, 2000, options("letter", "large", "auto"));
    assert_about(&page, &[612.0, 792.0]);
    assert_about(&at, &[135.0, 54.0, 342.0, 684.0]);
}

#[test]
fn the_orientation_can_be_forced() {
    let (page, at) = placed(2000, 1000, options("a4", "small", "portrait"));
    assert_about(&page, &A4);
    let width = A4[0] - 40.0;
    assert_about(
        &at,
        &[20.0, (A4[1] - width / 2.0) / 2.0, width, width / 2.0],
    );

    let (page, _) = placed(1000, 2000, options("a4", "none", "landscape"));
    assert_about(&page, &A4_TURNED);

    // 500 x 1000 points at 144 dpi, on its side.
    let (page, at) = placed(1000, 2000, options("image", "none", "landscape"));
    assert_about(&page, &[1000.0, 500.0]);
    assert_about(&at, &[375.0, 0.0, 250.0, 500.0]);
}

#[test]
fn small_images_are_not_blown_up() {
    // 96 pixels are one inch on a screen.
    let (page, at) = placed(96, 48, Options::new());
    assert_about(&page, &A4_TURNED);
    assert_about(&at[2..], &[72.0, 36.0]);
}

#[test]
fn the_page_as_large_as_the_image_follows_its_resolution() {
    let (page, at) = placed(288, 144, as_image());
    assert_about(&page, &[144.0, 72.0]);
    assert_about(&at, &[0.0, 0.0, 144.0, 72.0]);

    let (page, at) = placed(288, 144, options("image", "small", "auto"));
    assert_about(&page, &[184.0, 112.0]);
    assert_about(&at, &[20.0, 20.0, 144.0, 72.0]);
}

#[test]
fn a_resolution_that_makes_no_sense_is_ignored() {
    let data = quarters(192, 96);
    let plain = jpeg(192, 96, ColorType::Rgb, &data);
    for bytes in [
        plain.clone(),
        jpeg_at(192, 96, 1),
        with_exif(&plain, 1, Some(100_000)),
    ] {
        let (_bench, ran) = one("a.jpg", bytes);
        assert_about(&placement(ran.only()).0, &[144.0, 72.0]);
    }
    // EXIF tells it when nothing else does; so does PNG.
    let exif = with_exif(&plain, 1, Some(192));
    let png = Png::new(192, 96, Grayscale, 8)
        .pixels(|_, _| vec![0])
        .build();
    // 7559 pixels per metre are 192 per inch.
    let size = [&7559u32.to_be_bytes()[..], &7559u32.to_be_bytes(), &[1]].concat();
    for (name, bytes) in [("a.jpg", exif), ("a.png", with_chunk(&png, b"pHYs", &size))] {
        let (_bench, ran) = one(name, bytes);
        assert_about(&placement(ran.only()).0, &[72.0, 36.0]);
    }
}

#[test]
fn a_page_is_never_larger_than_readers_accept() {
    let png = Png::new(30_000, 10, Grayscale, 8)
        .pixels(|_, _| vec![0])
        .build();
    let (_bench, ran) = one("a.png", png);
    let (page, _) = placement(ran.only());
    assert_about(&page, &[14_400.0, 4.8]);
}

#[test]
fn the_page_of_an_image_can_join_another_document() {
    let bench = Bench::new();
    let input = bench.file("a.png", interlaced(40, 40));
    let pdf = QPdf::read_from_memory(pdfapp_testkit::numbered(1)).unwrap();
    {
        let page = image_to_page(&input, &Layout::default()).unwrap();
        pdf.add_page(page.get_page(0).unwrap(), false).unwrap();
    }
    let path = input.path.with_file_name("joined.pdf");
    pdf.writer().write(&path).unwrap();
    check(&path, None);
    let picture = render(&path, 1, 800);
    assert_close(
        &picture.at(picture.width / 2 - 5, picture.height / 2 - 5),
        RED,
    );
}

/// Preview and Poppler ignore a color key on 16-bit samples.
#[test]
fn a_transparent_color_of_16_bits_becomes_a_mask() {
    for color in [Grayscale, Truecolor] {
        let channels = if color == Grayscale { 1 } else { 3 };
        let mut png = Png::new(40, 40, color, 16)
            // The two halves differ only in the low byte.
            .pixels(|x, _| vec![if x < 20 { 0x1200 } else { 0x1234 }; channels]);
        png.transparency = Some(0x1234u16.to_be_bytes().repeat(channels));
        let (_bench, ran) = one("a.png", png.build());
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        let stream = image(&pdf, 0);
        assert!(entry(&stream, "/Mask").is_none());
        assert!(entry(&stream, "/SMask").is_some());
        assert_quarters(ran.only(), [[18; 3], WHITE, [18; 3], WHITE]);
    }
}

#[test]
fn a_truncated_png_with_transparency_is_refused() {
    let png = Png::new(64, 64, Rgba, 8)
        .pixels(|x, y| vec![x as u16, y as u16, 9, 200])
        .build();
    let (_bench, ran) = convert(&[("a.png", png[..png.len() / 2].to_vec())], as_image());
    assert_eq!(ran.unwrap_err().code, ErrorCode::DamagedImage);
}

/// An app that writes a PNG while a person waits does not compress it, and the document would stay as
/// large for ever.
#[test]
fn a_png_written_in_a_hurry_is_compressed_again_without_loss() {
    // Of more than a dozen blocks of a megabyte, and of less than one.
    for (width, height) in [(4000, 2500), (300, 200)] {
        let mut png = Png::new(width, height, png::ColorType::Rgb, 8);
        png.data = (0..width * height * 3)
            .map(|i| (i / 3 % width / 9 + i / 3 / width / 7 + i % 7 % 5) as u8)
            .collect();
        let hurried = png.written(png::Compression::NoCompression);
        let (_bench, ran) = one("a.png", hurried.clone());
        check(ran.only(), None);
        let pdf = open(ran.only(), None);
        let stored = image(&pdf, 0);
        assert!(raw(&stored).len() * 2 < hurried.len(), "{width}");
        let samples = stored.get_data(StreamDecodeLevel::Specialized).unwrap();
        assert!(samples.as_ref() == png.data, "{width}");
    }
}

#[test]
fn a_png_goes_in_as_it_is_when_it_cannot_be_smaller() {
    let mut seed = 1_u32;
    let mut png = Png::new(3000, 1700, png::ColorType::Rgb, 8);
    png.data = (0..3000 * 1700 * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 24) as u8
        })
        .collect();
    let bytes = png.build();
    let (_bench, ran) = one("a.png", bytes.clone());
    let stored = raw(&image(&open(ran.only(), None), 0));
    assert!(stored.len() < bytes.len());
    // It is in the file, in one piece or more.
    let start = &stored[..4000];
    assert!(bytes.windows(start.len()).any(|part| part == start));
}
