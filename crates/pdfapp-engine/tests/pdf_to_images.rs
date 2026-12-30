mod common;
mod pictures;

use std::fs;
use std::io::Write;

use common::{Bench, Ran};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use jpeg_encoder::ColorType;
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Suffix, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, encrypt, numbered};
use pictures::*;

fn pages(format: &str, dpi: &str) -> Options {
    Options::new()
        .with("mode", "pages")
        .with("format", format)
        .with("dpi", dpi)
}

fn embedded() -> Options {
    Options::new().with("mode", "embedded")
}

fn run(bench: &Bench, input: InputFile, options: Options) -> Result<Ran, PdfError> {
    bench.run(ToolId::PdfToImages, &[input], options)
}

fn convert(pdf: Vec<u8>, options: Options) -> (Bench, Result<Ran, PdfError>) {
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf);
    let ran = run(&bench, input, options);
    (bench, ran)
}

fn suffixes(ran: &Ran) -> Vec<Suffix> {
    ran.files.iter().map(|(suffix, _)| suffix.clone()).collect()
}

fn extensions(ran: &Ran) -> Vec<String> {
    ran.files
        .iter()
        .map(|(_, path)| path.extension().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn every_page_becomes_a_jpeg_at_150_dpi() {
    let (_bench, ran) = convert(numbered(3), Options::new());
    let ran = ran.unwrap();
    assert_eq!(suffixes(&ran), [1, 2, 3].map(Suffix::Page));
    assert_eq!(extensions(&ran), ["jpg", "jpg", "jpg"]);
    for (_, path) in &ran.files {
        // An A4 page of 595 x 842 points.
        assert_eq!(jpeg_facts(path), (1240, 1754, Some(150)));
    }
    assert_eq!(ran.progress.last(), Some(&(3, 3)));
    assert_eq!(ran.notices, []);
}

#[test]
fn png_at_300_dpi_is_on_white_and_tells_its_resolution() {
    let pdf = PdfBuilder::new()
        .page(Page::new("").size(72, 36).draw("1 0 0 rg 0 0 36 36 re f"))
        .build();
    let (_bench, ran) = convert(pdf, pages("png", "300"));
    let picture = read_png(ran.unwrap().only());
    assert_eq!((picture.width, picture.height), (300, 150));
    assert!((picture.dpi.unwrap() - 300.0).abs() < 0.1);
    assert_close(&picture.at(75, 75), [255, 0, 0]);
    assert_close(&picture.at(225, 75), WHITE);
}

#[test]
fn only_the_pages_of_this_worker() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", numbered(12));
    let ran = bench
        .run_span(
            ToolId::PdfToImages,
            &[input],
            pages("jpg", "150"),
            Some(9..12),
        )
        .unwrap();
    assert_eq!(suffixes(&ran), [10, 11, 12].map(Suffix::Page));
    // The first one says that the drawing starts.
    assert_eq!(ran.progress, [(0, 3), (1, 3), (2, 3), (3, 3)]);
}

#[test]
fn rotation_and_crop_box_are_followed() {
    let pdf = PdfBuilder::new()
        .page(
            Page::new("")
                .size(200, 100)
                .rotate(90)
                .entry("/CropBox [0 0 100 72]")
                .draw("1 0 0 rg 0 0 50 72 re f"),
        )
        .build();
    let (_bench, ran) = convert(pdf, pages("png", "150"));
    let picture = read_png(ran.unwrap().only());
    // 72 x 100 points once turned clockwise: the left half went to the top.
    assert_eq!((picture.width, picture.height), (150, 208));
    assert_close(&picture.at(75, 40), [255, 0, 0]);
    assert_close(&picture.at(75, 170), WHITE);
}

#[test]
fn annotations_and_form_fields_are_drawn() {
    let mut builder = PdfBuilder::new();
    let look = |builder: &mut PdfBuilder, color: &str| {
        builder.stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            format!("{color} rg 0 0 20 20 re f").as_bytes(),
        )
    };
    let red = look(&mut builder, "1 0 0");
    let blue = look(&mut builder, "0 0 1");
    let square = builder.object(format!(
        "<< /Type /Annot /Subtype /Square /Rect [10 60 30 80] /F 4 /AP << /N {red} 0 R >> >>"
    ));
    let field = builder.object(format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [60 60 80 80] /F 4 \
         /AP << /N {blue} 0 R >> >>"
    ));
    let pdf = builder
        .page(
            Page::new("")
                .size(100, 100)
                .entry(&format!("/Annots [{square} 0 R {field} 0 R]")),
        )
        .catalog(&format!("/AcroForm << /Fields [{field} 0 R] >>"))
        .build();
    let (_bench, ran) = convert(pdf, pages("png", "150"));
    let picture = read_png(ran.unwrap().only());
    let at = |x: u32, y: u32| picture.at(x * 150 / 72, y * 150 / 72);
    assert_close(&at(20, 30), [255, 0, 0]);
    assert_close(&at(70, 30), [0, 0, 255]);
}

#[test]
fn a_page_with_its_own_unit_has_its_real_size() {
    // 200 x 100 units: with the first of these, 400 x 200 points.
    let draw = |unit: &str| {
        let page = Page::new("a")
            .size(200, 100)
            .entry(&format!("/UserUnit {unit}"));
        let pdf = PdfBuilder::new().page(page).build();
        let (_bench, ran) = convert(pdf, pages("png", "150"));
        let ran = ran.unwrap();
        let picture = read_png(ran.only());
        (picture.width, picture.height, ran.notices)
    };
    assert_eq!(draw("2"), (833, 417, vec![]));
    // As large as a page can be here, however far from it the unit takes it.
    for unit in ["1000", "75000", "1000000000000"] {
        let (width, height, notices) = draw(unit);
        assert_eq!(notices, [Notice::ResolutionReduced(1)], "{unit}");
        assert!(
            width > 8000 && width.abs_diff(2 * height) <= 2,
            "{unit}: {width}"
        );
    }
    for unit in ["0", "-3", "/Two"] {
        assert_eq!(draw(unit), (417, 208, vec![]), "{unit}");
    }
    assert_eq!(draw("0.0000001"), (1, 1, vec![]));
}

#[test]
fn a_huge_page_is_drawn_less_sharp() {
    // 200 inches: 30000 pixels at 150 dpi.
    let pdf = PdfBuilder::new()
        .page(Page::new("big").size(14_400, 14_400))
        .build();
    let (_bench, ran) = convert(pdf, pages("jpg", "150"));
    let ran = ran.unwrap();
    assert_eq!(ran.notices, [Notice::ResolutionReduced(1)]);
    let (width, height, dpi) = jpeg_facts(ran.only());
    assert!(width == height && (8000..9000).contains(&width), "{width}");
    assert_eq!(dpi, Some((f64::from(width) / 200.0).round() as u16));
}

#[test]
fn a_protected_document_needs_its_password() {
    let pdf = encrypt(&numbered(1), "secret", "owner", Permissions::All);
    let bench = Bench::new();
    let mut input = bench.file("a.pdf", pdf);
    let error = run(&bench, input.clone(), Options::new()).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    input.password = Some(pdfapp_core::Secret::new("secret"));
    assert_eq!(run(&bench, input, Options::new()).unwrap().files.len(), 1);
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Adds an image object. `entries` are those besides the size.
fn image(builder: &mut PdfBuilder, size: (u32, u32), entries: &str, data: &[u8]) -> usize {
    let (width, height) = size;
    builder.stream(
        &format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} {entries}"),
        data,
    )
}

fn showing(objects: &[usize]) -> Page {
    let names: String = objects
        .iter()
        .enumerate()
        .map(|(i, object)| format!("/I{i} {object} 0 R "))
        .collect();
    let draw: String = (0..objects.len())
        .map(|i| format!("q 100 0 0 100 0 0 cm /I{i} Do Q "))
        .collect();
    Page::new("")
        .entry(&format!("/Resources << /XObject << {names}>> >>"))
        .draw(&draw)
}

const RGB8: &str = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
const GRAY8: &str = "/ColorSpace /DeviceGray /BitsPerComponent 8";

#[test]
fn a_jpeg_comes_out_as_it_went_in() {
    let rgb = jpeg(40, 40, ColorType::Rgb, &quarters(40, 40));
    let gray = jpeg(40, 40, ColorType::Luma, &[90; 1600]);
    let mut builder = PdfBuilder::new();
    let first = image(
        &mut builder,
        (40, 40),
        &format!("{RGB8} /Filter /DCTDecode"),
        &rgb,
    );
    let second = image(
        &mut builder,
        (40, 40),
        &format!("{GRAY8} /Filter /DCTDecode"),
        &gray,
    );
    let (_bench, ran) = convert(builder.page(showing(&[first, second])).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(suffixes(&ran), [Suffix::Image(1), Suffix::Image(2)]);
    assert!(fs::read(&ran.files[0].1).unwrap() == rgb);
    assert!(fs::read(&ran.files[1].1).unwrap() == gray);
}

#[test]
fn pixels_come_out_exactly() {
    let rgb = quarters(5, 3);
    let gray: Vec<u8> = (0..15).map(|i| i * 17).collect();
    let mut builder = PdfBuilder::new();
    let flate = "/Filter /FlateDecode";
    let objects = [
        image(
            &mut builder,
            (5, 3),
            &format!("{RGB8} {flate}"),
            &zlib(&rgb),
        ),
        image(
            &mut builder,
            (5, 3),
            &format!("{GRAY8} {flate}"),
            &zlib(&gray),
        ),
        // Four bits of an index in a palette.
        image(
            &mut builder,
            (4, 1),
            "/ColorSpace [/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffffff>] \
             /BitsPerComponent 4",
            &[0x01, 0x23],
        ),
        // One bit for each pixel.
        image(
            &mut builder,
            (8, 1),
            "/ColorSpace /DeviceGray /BitsPerComponent 1",
            &[0b1010_0101],
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(extensions(&ran), ["png"; 4]);
    let pictures: Vec<Picture> = ran.files.iter().map(|(_, path)| read_png(path)).collect();
    assert_eq!((pictures[0].width, pictures[0].height), (5, 3));
    let colors: Vec<u8> = pictures[0]
        .rgba
        .chunks(4)
        .flat_map(|p| p[..3].to_vec())
        .collect();
    assert_eq!(colors, rgb);
    assert_eq!(pictures[1].color, Some(png::ColorType::Grayscale));
    let grays: Vec<u8> = pictures[1].rgba.chunks(4).map(|p| p[0]).collect();
    assert_eq!(grays, gray);
    let row = |p: &Picture| {
        p.rgba
            .chunks(4)
            .map(|p| [p[0], p[1], p[2]])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        row(&pictures[2]),
        [[255, 0, 0], [0, 255, 0], [0, 0, 255], WHITE]
    );
    let bits: Vec<u8> = row(&pictures[3]).iter().map(|p| p[0]).collect();
    assert_eq!(bits, [255, 0, 255, 0, 0, 255, 0, 255]);
}

#[test]
fn transparency_is_kept_in_a_png() {
    let mut builder = PdfBuilder::new();
    // Half the size of the image: it covers the same square.
    let mask = image(&mut builder, (4, 1), GRAY8, &[255, 128, 0, 0]);
    let colored = image(
        &mut builder,
        (8, 2),
        &format!("{RGB8} /SMask {mask} 0 R"),
        &RED.repeat(16),
    );
    let jpeg = jpeg(8, 2, ColorType::Rgb, &BLUE.repeat(16));
    let photo = image(
        &mut builder,
        (8, 2),
        &format!("{RGB8} /Filter /DCTDecode /SMask {mask} 0 R"),
        &jpeg,
    );
    // Also listed by the page, as some programs do.
    let (_bench, ran) = convert(
        builder.page(showing(&[colored, mask, photo])).build(),
        embedded(),
    );
    let ran = ran.unwrap();
    assert_eq!(extensions(&ran), ["png", "png"]);
    for (index, color) in [RED, BLUE].into_iter().enumerate() {
        let picture = read_png(&ran.files[index].1);
        assert_eq!((picture.width, picture.height), (8, 2));
        for (x, alpha) in [(0, 255), (2, 128), (5, 0), (7, 0)] {
            let pixel = picture.at(x, 1);
            assert_eq!(pixel[3], alpha, "{x}");
            if alpha > 0 {
                assert_close(&pixel, color);
            }
        }
    }
}

#[test]
fn a_color_key_is_transparency_too() {
    let mut builder = PdfBuilder::new();
    let keyed = image(
        &mut builder,
        (2, 1),
        &format!("{GRAY8} /Mask [200 200]"),
        &[10, 200],
    );
    let (_bench, ran) = convert(builder.page(showing(&[keyed])).build(), embedded());
    let picture = read_png(ran.unwrap().only());
    assert_eq!(picture.at(0, 0), [10, 10, 10, 255]);
    assert_eq!(picture.at(1, 0)[3], 0);
}

#[test]
fn jpegs_that_others_would_show_differently_are_converted() {
    let cmyk = jpeg(16, 16, ColorType::Cmyk, &[0, 230, 230, 0].repeat(256));
    let turned = jpeg(16, 16, ColorType::Luma, &[30; 256]);
    let mut builder = PdfBuilder::new();
    let objects = [
        image(
            &mut builder,
            (16, 16),
            "/ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode \
             /Decode [1 0 1 0 1 0 1 0]",
            &cmyk,
        ),
        image(
            &mut builder,
            (16, 16),
            &format!("{GRAY8} /Filter /DCTDecode /Decode [1 0]"),
            &turned,
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(extensions(&ran), ["jpg", "jpg"]);
    let bench = Bench::new();
    let inputs: Vec<InputFile> = ran
        .files
        .iter()
        .map(|(_, path)| InputFile::new(path))
        .collect();
    // Seen through the other tool, which is tested on its own.
    let back = bench
        .run(
            ToolId::ImagesToPdf,
            &inputs,
            Options::new().with("page-size", "image"),
        )
        .unwrap();
    let mut renderer = pdfapp_engine::Renderer::new();
    let back = InputFile::new(back.only());
    let red = renderer.render(&back, 0, 16).unwrap().rgba;
    assert!(
        red[0] > 180 && red[1] < 90 && red[2] < 90,
        "{:?}",
        &red[..4]
    );
    let light = renderer.render(&back, 1, 16).unwrap().rgba;
    assert_close(&light, [225; 3]);
}

#[test]
fn a_fax_compressed_scan_is_extracted() {
    let mut builder = PdfBuilder::new();
    // Group 4: the first line has 4 white and 4 black pixels (0011011011), the others are
    // like the one above (two 1 bits each), then the end of the block.
    let scan = image(
        &mut builder,
        (8, 8),
        "/ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode \
         /DecodeParms << /K -1 /Columns 8 /Rows 8 >>",
        &[0x36, 0xff, 0xff, 0x00, 0x10, 0x01],
    );
    let (_bench, ran) = convert(builder.page(showing(&[scan])).build(), embedded());
    let picture = read_png(ran.unwrap().only());
    for y in [0, 7] {
        assert_eq!(picture.at(3, y), [255, 255, 255, 255]);
        assert_eq!(picture.at(4, y), [0, 0, 0, 255]);
    }
}

#[test]
fn a_shared_image_is_extracted_once_also_from_inside_forms() {
    let mut builder = PdfBuilder::new();
    let shared = image(&mut builder, (1, 1), GRAY8, &[1]);
    let inside = image(&mut builder, (2, 1), GRAY8, &[2, 2]);
    let stamp = image(&mut builder, (3, 1), GRAY8, &[3, 3, 3]);
    let stencil = image(
        &mut builder,
        (8, 1),
        "/ImageMask true /BitsPerComponent 1",
        &[0xf0],
    );
    let form = builder.stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9] \
             /Resources << /XObject << /A {inside} 0 R /B {shared} 0 R >> >>"
        ),
        b"",
    );
    let look = builder.stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9] \
             /Resources << /XObject << /S {stamp} 0 R >> >>"
        ),
        b"",
    );
    let annotation = builder.object(format!(
        "<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /AP << /N {look} 0 R >> >>"
    ));
    let pdf = builder
        .page(showing(&[shared, form, stencil]))
        .page(showing(&[shared]).entry(&format!("/Annots [{annotation} 0 R]")))
        .build();
    let (_bench, ran) = convert(pdf, embedded());
    let ran = ran.unwrap();
    let widths: Vec<u32> = ran.files.iter().map(|(_, p)| read_png(p).width).collect();
    assert_eq!(widths, [1, 2, 3]);
    // The stencil is painted on the page: it is not extracted, and that is said.
    assert_eq!(ran.notices, [Notice::ImagesSkipped(1)]);
}

#[test]
fn what_cannot_be_read_is_counted() {
    let mut builder = PdfBuilder::new();
    let good = image(&mut builder, (1, 1), GRAY8, &[1]);
    let strange = image(
        &mut builder,
        (2, 2),
        &format!("{GRAY8} /Filter /MadeUpDecode"),
        b"????",
    );
    let broken = image(
        &mut builder,
        (2, 2),
        &format!("{GRAY8} /Filter /DCTDecode"),
        b"not a JPEG",
    );
    let endless = image(&mut builder, (1_000_000, 1_000_000), GRAY8, &[0]);
    let pdf = builder
        .page(showing(&[good, strange, broken, endless]))
        .build();
    let (_bench, ran) = convert(pdf, embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.files.len(), 1);
    assert_eq!(ran.notices, [Notice::ImagesSkipped(3)]);
    assert_eq!(ran.progress.last(), Some(&(4, 4)));
}

#[test]
fn images_of_a_protected_document_can_be_extracted() {
    let photo = jpeg(8, 8, ColorType::Rgb, &quarters(8, 8));
    let mut builder = PdfBuilder::new();
    let plain = image(
        &mut builder,
        (8, 8),
        &format!("{RGB8} /Filter /DCTDecode"),
        &photo,
    );
    let raw = image(&mut builder, (8, 8), RGB8, &quarters(8, 8));
    let pdf = builder.page(showing(&[plain, raw])).build();
    let bench = Bench::new();
    let mut input = bench.file("a.pdf", encrypt(&pdf, "secret", "owner", Permissions::All));
    input.password = Some(pdfapp_core::Secret::new("secret"));
    let ran = run(&bench, input, embedded()).unwrap();
    assert!(fs::read(&ran.files[0].1).unwrap() == photo);
    assert_close(&read_png(&ran.files[1].1).at(1, 1), RED);
}

#[test]
fn a_document_without_images_says_so() {
    let (_bench, ran) = convert(numbered(2), embedded());
    assert_eq!(ran.unwrap_err().code, ErrorCode::NoImages);
}

fn profiled(profile: &[u8], builder: &mut PdfBuilder) -> String {
    let stream = builder.stream("/N 3 /Alternate /DeviceRGB", profile);
    format!("/ColorSpace [/ICCBased {stream} 0 R] /BitsPerComponent 8")
}

/// The ICC profile in the segments of a JPEG.
fn jpeg_profile(bytes: &[u8]) -> Vec<u8> {
    let mut at = 2;
    let mut profile = Vec::new();
    while bytes[at + 1] != 0xda {
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let data = &bytes[at + 4..at + 2 + length];
        if bytes[at + 1] == 0xe2 && data.starts_with(b"ICC_PROFILE\0") {
            profile.extend(&data[14..]);
        }
        at += 2 + length;
    }
    profile
}

/// What follows the first scan marker: the pixels.
fn scan(jpeg: &[u8]) -> &[u8] {
    &jpeg[jpeg.windows(2).position(|w| w == [0xff, 0xda]).unwrap()..]
}

#[test]
fn a_profile_of_the_document_goes_into_the_jpeg() {
    // Larger than one segment holds.
    let mut wide = profile(b"RGB ");
    wide.resize(150_000, 3);
    let plain = jpeg(16, 16, ColorType::Rgb, &quarters(16, 16));
    let other = jpeg_with(16, 16, ColorType::Rgb, &quarters(16, 16), |e| {
        let mut other = profile(b"RGB ");
        other[150] = 1;
        e.add_icc_profile(&other).unwrap();
    });
    let same = jpeg_with(16, 16, ColorType::Rgb, &quarters(16, 16), |e| {
        e.add_icc_profile(&wide).unwrap();
    });
    for source in [&plain, &other, &same] {
        let mut builder = PdfBuilder::new();
        let space = profiled(&wide, &mut builder);
        let object = image(
            &mut builder,
            (16, 16),
            &format!("{space} /Filter /DCTDecode"),
            source,
        );
        let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
        let out = fs::read(ran.unwrap().only()).unwrap();
        assert!(jpeg_profile(&out) == wide);
        assert!(scan(&out) == scan(source), "the pixels were encoded again");
        if source == &same {
            assert!(out == same);
        }
    }
}

#[test]
fn a_jpeg_in_a_calibrated_space_is_converted() {
    let source = jpeg(16, 16, ColorType::Luma, &[90; 256]);
    let mut builder = PdfBuilder::new();
    let object = image(
        &mut builder,
        (16, 16),
        "/ColorSpace [/CalGray << /WhitePoint [0.95 1 1.09] /Gamma 2.2 >>] \
         /BitsPerComponent 8 /Filter /DCTDecode",
        &source,
    );
    let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
    let ran = ran.unwrap();
    assert!(fs::read(ran.only()).unwrap() != source);
}

#[test]
fn a_large_jpeg_is_copied_whatever_its_size() {
    // Over both limits for drawing an image.
    for (width, height) in [(10_000, 9_000), (17_000, 8)] {
        let data = vec![90; usize::from(width) * usize::from(height)];
        let source = jpeg(width, height, ColorType::Luma, &data);
        let mut builder = PdfBuilder::new();
        let object = image(
            &mut builder,
            (width.into(), height.into()),
            &format!("{GRAY8} /Filter /DCTDecode"),
            &source,
        );
        let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
        assert!(fs::read(ran.unwrap().only()).unwrap() == source);
    }
}

#[test]
fn damaged_pixels_are_not_written() {
    let photo = jpeg(64, 64, ColorType::Rgb, &quarters(64, 64));
    let turned = jpeg(64, 64, ColorType::Cmyk, &[9; 64 * 64 * 4]);
    let flate = format!("{RGB8} /Filter /FlateDecode");
    let dct = format!("{RGB8} /Filter /DCTDecode");
    let whole = zlib(&quarters(64, 64));
    let mut builder = PdfBuilder::new();
    let good = image(&mut builder, (64, 64), &flate, &whole);
    let bad_mask = image(
        &mut builder,
        (64, 64),
        &format!("{GRAY8} /Filter /FlateDecode"),
        b"??",
    );
    let objects = [
        good,
        image(&mut builder, (64, 64), &flate, b"garbage"),
        image(&mut builder, (64, 64), &flate, &zlib(&[1; 100])),
        image(&mut builder, (64, 64), &flate, &whole[..whole.len() / 2]),
        image(&mut builder, (64, 64), RGB8, &[1; 100]),
        image(&mut builder, (64, 64), &dct, &photo[..photo.len() * 3 / 4]),
        image(
            &mut builder,
            (64, 64),
            "/ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode",
            &turned[..turned.len() * 3 / 4],
        ),
        image(
            &mut builder,
            (64, 64),
            &format!("{RGB8} /SMask {bad_mask} 0 R"),
            &quarters(64, 64),
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.files.len(), 1);
    assert_eq!(ran.notices, [Notice::ImagesSkipped(7)]);
}

#[test]
fn nothing_readable_is_an_error() {
    let mut builder = PdfBuilder::new();
    let broken = image(
        &mut builder,
        (8, 8),
        &format!("{GRAY8} /Filter /FlateDecode"),
        b"??",
    );
    let (_bench, ran) = convert(builder.page(showing(&[broken])).build(), embedded());
    assert_eq!(ran.unwrap_err().code, ErrorCode::DamagedImage);

    // Only a stencil and a picture inside the drawing instructions.
    let mut builder = PdfBuilder::new();
    let stencil = image(
        &mut builder,
        (8, 1),
        "/ImageMask true /BitsPerComponent 1",
        &[0xf0],
    );
    let page = showing(&[stencil]).draw("BI /W 1 /H 1 /CS /G /BPC 8 ID x EI");
    let (_bench, ran) = convert(builder.page(page).build(), embedded());
    assert_eq!(ran.unwrap_err().code, ErrorCode::UnsupportedPdf);
}

#[test]
fn stencils_and_inline_images_are_counted() {
    let mut builder = PdfBuilder::new();
    let good = image(&mut builder, (1, 1), GRAY8, &[1]);
    let stencil = image(
        &mut builder,
        (8, 1),
        "/ImageMask true /BitsPerComponent 1",
        &[0xf0],
    );
    let form = builder.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
        b"q BI /W 1 /H 1 /CS /G /BPC 8 ID ) EI Q",
    );
    let page = showing(&[good, stencil, form]).draw(
        "% BI in a comment\n(BI \\) BI) Tj /BI gs \
         q BI /W 2 /H 1 /CS /G /BPC 8 ID (% EI Q q BI /W 1 /H 1 /CS /G /BPC 8 ID y EI Q",
    );
    let (_bench, ran) = convert(builder.page(page).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.files.len(), 1);
    assert_eq!(ran.notices, [Notice::ImagesSkipped(4)]);
}

/// The bit depth, color type and samples of a PNG, as written.
fn samples(path: &std::path::Path) -> (png::BitDepth, png::ColorType, Vec<u16>) {
    let file = std::io::BufReader::new(fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut data).unwrap();
    let samples = data.chunks(2).map(|s| u16::from_be_bytes([s[0], s[1]]));
    (frame.bit_depth, frame.color_type, samples.collect())
}

#[test]
fn sixteen_bits_stay_sixteen() {
    use png::BitDepth::Sixteen;
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgba};

    let bytes = |values: &[u16]| {
        values
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect::<Vec<u8>>()
    };
    let flate = "/BitsPerComponent 16 /Filter /FlateDecode";
    let gray = format!("/ColorSpace /DeviceGray {flate}");
    let mut builder = PdfBuilder::new();
    let deep_mask = image(
        &mut builder,
        (2, 1),
        &gray,
        &zlib(&bytes(&[0x0102, 0xfffe])),
    );
    let small_mask = image(&mut builder, (1, 1), GRAY8, &[128]);
    let rgb = bytes(&[1, 2, 3, 4000, 5000, 6000]);
    let objects = [
        image(
            &mut builder,
            (2, 1),
            &gray,
            &zlib(&bytes(&[0x1234, 0xabcd])),
        ),
        image(
            &mut builder,
            (2, 1),
            &format!("/ColorSpace /DeviceRGB {flate} /SMask {deep_mask} 0 R"),
            &zlib(&rgb),
        ),
        image(
            &mut builder,
            (2, 1),
            &format!("{gray} /SMask {small_mask} 0 R"),
            &zlib(&bytes(&[7, 8])),
        ),
        image(
            &mut builder,
            (2, 1),
            &format!("{gray} /Mask [8 8]"),
            &zlib(&bytes(&[7, 8])),
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    let out: Vec<_> = ran.files.iter().map(|(_, path)| samples(path)).collect();
    assert_eq!(out[0], (Sixteen, Grayscale, vec![0x1234, 0xabcd]));
    assert_eq!(
        out[1],
        (
            Sixteen,
            Rgba,
            vec![1, 2, 3, 0x0102, 4000, 5000, 6000, 0xfffe]
        )
    );
    assert_eq!(
        out[2],
        (Sixteen, GrayscaleAlpha, vec![7, 0x8080, 8, 0x8080])
    );
    assert_eq!(out[3], (Sixteen, GrayscaleAlpha, vec![7, 0xffff, 8, 0]));
}

#[test]
fn a_16_bit_png_comes_back_with_its_profile() {
    let bench = Bench::new();
    let png = Png::new(8, 8, png::ColorType::Rgb, 16)
        .pixels(|x, y| vec![x as u16 * 999, y as u16, 65535]);
    let icc = profile(b"RGB ");
    let chunk = [b"t\0\0".as_slice(), &zlib(&icc)].concat();
    let input = bench.file("a.png", with_chunk(&png.build(), b"iCCP", &chunk));
    let pdf = bench
        .run(ToolId::ImagesToPdf, &[input], Options::new())
        .unwrap();
    let ran = run(&bench, InputFile::new(pdf.only()), embedded()).unwrap();
    let (depth, _, values) = samples(ran.only());
    assert_eq!(depth, png::BitDepth::Sixteen);
    assert_eq!(&values[3..6], [999, 0, 65535]);
    let file = std::io::BufReader::new(fs::File::open(ran.only()).unwrap());
    let reader = png::Decoder::new(file).read_info().unwrap();
    assert!(reader.info().icc_profile.as_deref() == Some(icc.as_slice()));
}

#[test]
fn a_ycck_jpeg_is_converted_with_its_colors() {
    // Red ink.
    let source = jpeg(16, 16, ColorType::CmykAsYcck, &[0, 230, 230, 0].repeat(256));
    // The color transform of the Adobe marker: 2 is YCCK.
    let adobe = source.windows(5).position(|w| w == b"Adobe").unwrap();
    assert_eq!(source[adobe + 11], 2);
    let mut builder = PdfBuilder::new();
    let object = image(
        &mut builder,
        (16, 16),
        "/ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode \
         /Decode [1 0 1 0 1 0 1 0]",
        &source,
    );
    let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(extensions(&ran), ["jpg"]);
    let bench = Bench::new();
    let back = bench
        .run(
            ToolId::ImagesToPdf,
            &[InputFile::new(ran.only())],
            Options::new().with("page-size", "image"),
        )
        .unwrap();
    let pixel = pdfapp_engine::Renderer::new()
        .render(&InputFile::new(back.only()), 0, 16)
        .unwrap()
        .rgba;
    assert!(
        pixel[0] > 180 && pixel[1] < 90 && pixel[2] < 90,
        "{:?}",
        &pixel[..4]
    );
}

#[test]
fn a_damaged_document_is_told_about() {
    let mut builder = PdfBuilder::new();
    let good = image(&mut builder, (1, 1), GRAY8, &[1]);
    let mut pdf = builder.page(showing(&[good])).build();
    // It says that its table of objects is where it is not: the table has to be rebuilt.
    let end = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
    pdf.truncate(end);
    pdf.extend(b"startxref\n9\n%%EOF\n");
    for options in [Options::new(), embedded()] {
        let (_bench, ran) = convert(pdf.clone(), options);
        assert_eq!(ran.unwrap().notices, [Notice::OriginalDamaged]);
    }
}

#[test]
fn short_filter_names_are_understood() {
    let photo = jpeg(16, 16, ColorType::Rgb, &quarters(16, 16));
    let mut builder = PdfBuilder::new();
    let objects = [
        image(
            &mut builder,
            (16, 16),
            &format!("{RGB8} /Filter /Fl"),
            &zlib(&quarters(16, 16)),
        ),
        image(
            &mut builder,
            (16, 16),
            &format!("{RGB8} /Filter /DCT"),
            &photo,
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.notices, []);
    assert!(fs::read(&ran.files[1].1).unwrap() == photo);
}

#[test]
fn a_whole_jpeg_without_its_end_marker_is_accepted() {
    let photo = jpeg(64, 64, ColorType::Rgb, &quarters(64, 64));
    let mut builder = PdfBuilder::new();
    let object = image(
        &mut builder,
        (64, 64),
        &format!("{RGB8} /Filter /DCTDecode"),
        &photo[..photo.len() - 2],
    );
    let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.notices, []);
    for (actual, expected) in read_picture(ran.only()).quarters().iter().zip(QUARTERS) {
        assert_close(actual, expected);
    }
}

/// A picture as it would be seen, whatever its format.
fn read_picture(path: &std::path::Path) -> Picture {
    if path.extension().unwrap() == "png" {
        return read_png(path);
    }
    let bench = Bench::new();
    let back = bench
        .run(
            ToolId::ImagesToPdf,
            &[InputFile::new(path)],
            Options::new().with("page-size", "image"),
        )
        .unwrap();
    let (width, height, _) = jpeg_facts(path);
    let bitmap = pdfapp_engine::Renderer::new()
        .render(&InputFile::new(back.only()), 0, width.max(height))
        .unwrap();
    Picture {
        width: bitmap.width,
        height: bitmap.height,
        color: None,
        rgba: bitmap.rgba,
        dpi: None,
    }
}

/// As in a test document of pdf.js: the size in the document is not that of the JPEG.
#[test]
fn a_jpeg_of_another_size_than_declared_is_drawn() {
    let dot = jpeg(1, 1, ColorType::Rgb, &RED);
    let hex: String = dot.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut builder = PdfBuilder::new();
    let objects = [
        image(
            &mut builder,
            (20, 10),
            &format!("{RGB8} /Filter /DCTDecode"),
            &dot,
        ),
        image(
            &mut builder,
            (20, 10),
            &format!("{RGB8} /Filter [/ASCIIHexDecode /DCTDecode] /DecodeParms []"),
            format!("{hex}>").as_bytes(),
        ),
    ];
    let (_bench, ran) = convert(builder.page(showing(&objects)).build(), embedded());
    let ran = ran.unwrap();
    assert_eq!(ran.files.len(), 2);
    for (_, path) in &ran.files {
        let picture = read_picture(path);
        assert_eq!((picture.width, picture.height), (20, 10));
        assert_close(&picture.at(10, 5), RED);
    }
}

#[test]
fn the_reason_for_extracting_nothing_is_the_true_one() {
    let reason = |size, entries: &str, data: &[u8]| {
        let mut builder = PdfBuilder::new();
        let object = image(&mut builder, size, entries, data);
        let (_bench, ran) = convert(builder.page(showing(&[object])).build(), embedded());
        ran.unwrap_err().code
    };
    assert_eq!(
        reason((100_000, 100_000), GRAY8, &[0]),
        ErrorCode::OutOfMemory
    );
    let odd = "/ColorSpace /Elsewhere /BitsPerComponent 8";
    assert_eq!(reason((2, 2), odd, &[0; 4]), ErrorCode::UnsupportedPdf);
    let filter = format!("{GRAY8} /Filter /MadeUpDecode");
    assert_eq!(reason((2, 2), &filter, b"????"), ErrorCode::UnsupportedPdf);
    assert_eq!(reason((2, 2), GRAY8, &[0]), ErrorCode::DamagedImage);
}

/// Larger than what can be drawn, as the app itself makes from a large PNG.
#[test]
fn a_very_large_image_made_from_a_png_comes_back() {
    let (width, height) = (17_000, 40);
    for (color, samples) in [
        (png::ColorType::Rgba, vec![200, 10, 20, 90]),
        (png::ColorType::Grayscale, vec![77]),
    ] {
        let bench = Bench::new();
        let png = Png::new(width, height, color, 8).pixels(|x, y| {
            let mut pixel = samples.clone();
            pixel[0] = ((x + y * 3) % 251) as u16;
            pixel
        });
        let input = bench.file("a.png", png.build());
        let pdf = bench
            .run(ToolId::ImagesToPdf, &[input], Options::new())
            .unwrap();
        let ran = run(&bench, InputFile::new(pdf.only()), embedded()).unwrap();
        let picture = read_png(ran.only());
        assert_eq!((picture.width, picture.height), (width, height));
        assert_eq!(picture.color, Some(color));
        for (x, y) in [(0, 0), (16_999, 39), (1234, 17)] {
            let level = ((x + y * 3) % 251) as u8;
            let expected = if color == png::ColorType::Rgba {
                [level, 10, 20, 90]
            } else {
                [level, level, level, 255]
            };
            assert_eq!(picture.at(x, y), expected);
        }
    }
}

/// Encrypts a document, then leaves its strings in clear: page contents and pictures stay
/// encrypted. qpdf reads this protection, PDFium does not.
fn clear_strings(pdf: &[u8], params: qpdf::EncryptionParams) -> Vec<u8> {
    let source = qpdf::QPdf::read_from_memory(pdf).unwrap();
    let mut writer = source.writer();
    writer.encryption_params(params);
    let mut bytes = writer.write_to_memory().unwrap();
    // The dictionary grows by three bytes, so the position of the table after it moves too.
    let find = |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).rposition(|w| w == what);
    let at = find(&bytes, b"/StrF /StdCF").expect("qpdf names the string filter") + 6;
    bytes.splice(at..at + 6, *b"/Identity");
    let start = find(&bytes, b"startxref\n").unwrap() + 10;
    let end = start + bytes[start..].iter().position(|&b| b == b'\n').unwrap();
    let table: usize = std::str::from_utf8(&bytes[start..end])
        .unwrap()
        .parse()
        .unwrap();
    bytes.splice(start..end, (table + 3).to_string().into_bytes());
    bytes
}

fn r4(user: &str) -> qpdf::EncryptionParams {
    qpdf::EncryptionParams::R4(qpdf::EncryptionParamsR4 {
        user_password: user.into(),
        owner_password: "owner".into(),
        allow_accessibility: true,
        allow_extract: true,
        allow_assemble: true,
        allow_annotate_and_form: true,
        allow_form_filling: true,
        allow_modify_other: true,
        allow_print: qpdf::PrintPermission::Full,
        encrypt_metadata: false,
        use_aes: true,
    })
}

fn r6(user: &str) -> qpdf::EncryptionParams {
    qpdf::EncryptionParams::R6(qpdf::EncryptionParamsR6 {
        user_password: user.into(),
        owner_password: "owner".into(),
        allow_accessibility: true,
        allow_extract: true,
        allow_assemble: true,
        allow_annotate_and_form: true,
        allow_form_filling: true,
        allow_modify_other: true,
        allow_print: qpdf::PrintPermission::Full,
        encrypt_metadata: false,
    })
}

/// PDFium refuses such a protection and says that a password is wrong, or needed.
#[test]
fn a_protection_that_only_qpdf_reads_is_drawn() {
    let secret = |text| Some(pdfapp_core::Secret::new(text));
    for params in [r4, r6] {
        let bench = Bench::new();
        let mut input = bench.file("a.pdf", clear_strings(&numbered(1), params("secret")));
        let error = run(&bench, input.clone(), Options::new()).unwrap_err();
        assert_eq!(error.code, ErrorCode::PasswordRequired);
        input.password = secret("wrong");
        let error = run(&bench, input.clone(), Options::new()).unwrap_err();
        assert_eq!(error.code, ErrorCode::WrongPassword);
        input.password = secret("secret");
        let ran = run(&bench, input, Options::new()).unwrap();
        assert_eq!(ran.notices, []);
        let (width, height, _) = jpeg_facts(ran.only());
        assert_eq!((width, height), (1240, 1754));

        // Only an owner password: it opens without one.
        let bench = Bench::new();
        let input = bench.file("a.pdf", clear_strings(&numbered(1), params("")));
        assert_eq!(run(&bench, input, Options::new()).unwrap().files.len(), 1);
    }
}

#[test]
fn a_crop_box_outside_the_page_shows_the_whole_page() {
    let pdf = PdfBuilder::new()
        .page(
            Page::new("")
                .size(72, 144)
                .entry("/CropBox [72 144 200 200]")
                .draw("1 0 0 rg 0 0 72 72 re f"),
        )
        .inherited("")
        .build();
    let (_bench, ran) = convert(pdf, pages("png", "150"));
    let picture = read_png(ran.unwrap().only());
    assert_eq!((picture.width, picture.height), (150, 300));
    assert_close(&picture.at(75, 225), [255, 0, 0]);
    assert_close(&picture.at(75, 75), WHITE);
}
