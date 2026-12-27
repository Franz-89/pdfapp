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
    assert_eq!(ran.progress, [(1, 3), (2, 3), (3, 3)]);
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
fn a_huge_page_is_drawn_less_sharp() {
    // 200 inches: 30000 pixels at 150 dpi.
    let pdf = PdfBuilder::new()
        .page(Page::new("big").size(14_400, 14_400))
        .build();
    let (_bench, ran) = convert(pdf, pages("jpg", "150"));
    let (width, height, dpi) = jpeg_facts(ran.unwrap().only());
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
    assert_eq!(ran.notices, []);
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
