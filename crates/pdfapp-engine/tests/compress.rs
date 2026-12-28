//! Compress, checked on the results: what is left of each image, and what the pages look like.

mod common;

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use common::{Bench, Ran};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use jpeg_encoder::{ColorType, Encoder};
use pdfapp_core::{InputFile, Notice, OptionValue, Options, ToolId};
use pdfapp_testkit::{Page, PdfBuilder, Permissions, check, encrypt, labels, open};
use qpdf::{QPdfDictionary, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel};

fn compress_to_vec_zlib(data: &[u8], level: u32) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(level));
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// The same numbers at every run.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u8 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 24) as u8
    }
}

/// Smooth colours with a little noise, like a photograph.
fn photo(width: u32, height: u32, channels: u32) -> Vec<u8> {
    let mut noise = Noise(width * 31 + height);
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for channel in 0..channels {
                let base = match channel {
                    0 => x * 200 / width,
                    1 => y * 200 / height,
                    _ => (x + y) * 100 / (width + height) + 50,
                };
                pixels.push(base as u8 + noise.next() % 24);
            }
        }
    }
    pixels
}

/// Black bars on white, like a screenshot.
fn drawing(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| if (x / 40 + y / 40) % 3 == 0 { 0 } else { 255 }))
        .flat_map(|value| [value; 3])
        .collect()
}

fn jpeg(pixels: &[u8], width: u32, height: u32, channels: u32) -> Vec<u8> {
    let color = match channels {
        1 => ColorType::Luma,
        3 => ColorType::Rgb,
        _ => ColorType::Cmyk,
    };
    let mut data = Vec::new();
    Encoder::new(&mut data, 95)
        .encode(pixels, width as u16, height as u16, color)
        .unwrap();
    data
}

fn image_entries(width: u32, height: u32, rest: &str) -> String {
    format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} {rest}")
}

const RGB_JPEG: &str = "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode";
const RGB_FLATE: &str = "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode";

/// A photograph as a JPEG image of the document; returns its number.
fn add_photo(pdf: &mut PdfBuilder, width: u32, height: u32) -> usize {
    let data = jpeg(&photo(width, height, 3), width, height, 3);
    pdf.stream(&image_entries(width, height, RGB_JPEG), &data)
}

/// A page on which `operators` use the XObject `/Im` of this number.
fn page(label: &str, image: usize, operators: &str) -> Page {
    Page::new(label)
        .size(288, 288)
        .entry(&format!("/Resources << /XObject << /Im {image} 0 R >> >>"))
        .draw(operators)
}

/// The image drawn on a square of 4 inches: at 1200 pixels it is at 300 dpi.
const FOUR_INCHES: &str = "q 288 0 0 288 0 0 cm /Im Do Q";

/// One page with one photograph of 1200 pixels at 300 dpi.
fn photo_page() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    pdf.page(page("1", image, FOUR_INCHES)).build()
}

fn compress(bench: &Bench, input: InputFile, level: &str) -> Ran {
    let mut options = Options::default();
    options.set("level", OptionValue::Text(level.into()));
    bench.run(ToolId::Compress, &[input], options).unwrap()
}

/// The images of each page: width, height, filter, stored bytes, dictionary.
struct Stored {
    width: i64,
    height: i64,
    filter: String,
    data: Vec<u8>,
    dictionary: String,
    id: u32,
}

/// The images used by the resources of the pages, in page order, forms included.
fn images(path: &Path, password: Option<&str>) -> Vec<Stored> {
    fn visit(resources: &QPdfDictionary, found: &mut Vec<Stored>) {
        let Some(xobjects) = resources.get("/XObject") else {
            return;
        };
        let xobjects = QPdfDictionary::from(xobjects);
        for key in xobjects.keys() {
            let object = xobjects.get(&key).unwrap();
            assert_eq!(object.get_type(), QPdfObjectType::Stream);
            let id = object.get_id();
            let stream = QPdfStream::from(object);
            let dictionary = stream.get_dictionary();
            let text = |key| {
                dictionary
                    .get(key)
                    .map(|value| value.to_binary())
                    .unwrap_or_default()
            };
            if text("/Subtype") == "/Form" {
                if let Some(own) = dictionary.get("/Resources") {
                    visit(&own.into(), found);
                }
                continue;
            }
            found.push(Stored {
                width: text("/Width").parse().unwrap(),
                height: text("/Height").parse().unwrap(),
                filter: text("/Filter"),
                data: stream.get_data(StreamDecodeLevel::None).unwrap().to_vec(),
                dictionary: dictionary.to_string(),
                id,
            });
        }
    }
    let pdf = open(path, password);
    let mut found = Vec::new();
    for page in pdf.get_pages().unwrap() {
        visit(&page.get("/Resources").unwrap().into(), &mut found);
    }
    found
}

fn only_image(path: &Path) -> Stored {
    let mut found = images(path, None);
    assert_eq!(found.len(), 1);
    found.remove(0)
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).unwrap().len()
}

/// The mean difference between two drawings of the first page, per channel.
fn difference(before: &InputFile, after: &Path, max_px: u32) -> f64 {
    let mut renderer = pdfapp_engine::Renderer::new();
    let mut draw = |input: &InputFile| renderer.render(input, 0, max_px).unwrap();
    let a = draw(before);
    let b = draw(&InputFile::new(after));
    assert_eq!((a.width, a.height), (b.width, b.height));
    let total: u64 = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    total as f64 / a.rgba.len() as f64
}

#[test]
fn each_level_reduces_to_its_resolution() {
    let bench = Bench::new();
    let input = bench.file("photo.pdf", photo_page());
    let mut sizes = vec![size(&input.path)];
    for (level, pixels) in [("light", 880), ("recommended", 600), ("strong", 400)] {
        let ran = compress(&bench, input.clone(), level);
        let out = ran.only();
        check(out, None);
        assert_eq!(labels(out, None), ["1"]);
        let image = only_image(out);
        assert_eq!((image.width, image.height), (pixels, pixels), "{level}");
        assert_eq!(image.filter, "/DCTDecode");
        assert!(difference(&input, out, 600) < 8.0, "{level}");
        assert!(ran.notices.is_empty());
        assert_eq!(ran.progress.last(), Some(&(1, 1)));
        sizes.push(size(out));
    }
    assert!(sizes.is_sorted_by(|a, b| a > b), "{sizes:?}");
}

#[test]
fn the_largest_use_of_an_image_wins() {
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let pdf = pdf
        .page(page("1", image, "q 72 0 0 72 0 0 cm /Im Do Q"))
        // Turned by 90 degrees, on two inches.
        .page(page("2", image, "q 0 144 -144 0 144 0 cm /Im Do Q"))
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    for image in images(ran.only(), None) {
        assert_eq!((image.width, image.height), (300, 300));
    }
}

#[test]
fn forms_and_user_units_change_the_size_of_what_is_drawn() {
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    // The form draws the image on 1 unit, its matrix makes it 144, the page doubles it.
    let inner = pdf.stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Matrix [144 0 0 144 0 0] \
             /Resources << /XObject << /Im {image} 0 R >> >>"
        ),
        b"/Im Do",
    );
    // A second form without resources of its own, which takes those of the page, and draws
    // itself.
    let outer = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
        b"q 1 0 0 1 0 0 cm /Inner Do /Outer Do Q",
    );
    let resources =
        format!("/Resources << /XObject << /Outer {outer} 0 R /Inner {inner} 0 R >> >>");
    let pdf = pdf
        .page(
            Page::new("1")
                .size(144, 144)
                .entry("/UserUnit 2")
                .entry(&resources)
                .draw("q 0.5 0 0 0.5 0 0 cm 2 0 0 2 0 0 cm /Outer Do Q"),
        )
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    let found = images(ran.only(), None);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].width, found[0].height), (600, 600));
}

/// Adds another use of the image, and gives the entries and the content of the page.
type OtherUse = fn(&mut PdfBuilder, usize) -> (String, String);

#[test]
fn an_image_used_in_a_way_that_is_not_measured_keeps_its_size() {
    // Also used by the look of an annotation, or by a pattern; or never drawn by a page.
    let cases: [OtherUse; 3] = [
        |pdf, image| {
            let look = pdf.stream(
                &format!(
                    "/Type /XObject /Subtype /Form /BBox [0 0 288 288] \
                     /Resources << /XObject << /Im {image} 0 R >> >>"
                ),
                b"q 288 0 0 288 0 0 cm /Im Do Q",
            );
            let note = pdf.object(format!(
                "<< /Type /Annot /Subtype /Stamp /Rect [0 0 288 288] /AP << /N {look} 0 R >> >>"
            ));
            (
                format!("/Annots [{note} 0 R]"),
                "q 72 0 0 72 0 0 cm /Im Do Q".into(),
            )
        },
        |pdf, image| {
            let pattern = pdf.stream(
                &format!(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 288 288] \
                     /XStep 288 /YStep 288 /Resources << /XObject << /Im {image} 0 R >> >>"
                ),
                b"q 288 0 0 288 0 0 cm /Im Do Q",
            );
            let user = pdf.stream(
                &format!(
                    "/Type /XObject /Subtype /Form /BBox [0 0 1 1] \
                     /Resources << /Pattern << /P {pattern} 0 R >> >>"
                ),
                b"/Pattern cs /P scn 0 0 1 1 re f",
            );
            (
                format!("/PieceInfo {user} 0 R"),
                "q 72 0 0 72 0 0 cm /Im Do Q".into(),
            )
        },
        |_, _| (String::new(), String::new()),
    ];
    for (number, case) in cases.iter().enumerate() {
        let mut pdf = PdfBuilder::new();
        let image = add_photo(&mut pdf, 1200, 1200);
        let (entries, operators) = case(&mut pdf, image);
        let pdf = pdf
            .page(page("1", image, &operators).entry(&entries))
            .build();
        let bench = Bench::new();
        let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
        let image = only_image(ran.only());
        assert_eq!((image.width, image.height), (1200, 1200), "case {number}");
    }
}

/// Compresses a page with one image next to a photograph, so that there is always a gain, and
/// gives back the image before and after.
fn beside_a_photo(entries: &str, data: &[u8]) -> (Vec<u8>, Stored) {
    let mut pdf = PdfBuilder::new();
    let image = pdf.stream(entries, data);
    let other = add_photo(&mut pdf, 900, 900);
    let resources = format!("/Resources << /XObject << /Im {image} 0 R /Other {other} 0 R >> >>");
    let pdf = pdf
        .page(
            Page::new("1")
                .size(72, 72)
                .entry(&resources)
                .draw("q 72 0 0 72 0 0 cm /Im Do /Other Do Q"),
        )
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "strong");
    // qpdf complains about a JPEG that was already broken.
    if !entries.contains("/DCTDecode") {
        check(ran.only(), None);
    }
    let mut found = images(ran.only(), None);
    assert_eq!(found[1].width, 100, "the photograph next to it");
    (data.to_vec(), found.remove(0))
}

#[test]
fn images_that_are_not_plain_rgb_or_gray_are_not_touched() {
    let rgb = photo(400, 400, 3);
    let flate_rgb = compress_to_vec_zlib(&rgb, 6);
    let gray = compress_to_vec_zlib(&photo(400, 400, 1), 6);
    let cmyk = jpeg(&photo(400, 400, 4), 400, 400, 4);
    let bits = compress_to_vec_zlib(&photo(50, 400, 1), 0);
    let palette: String = (0..=255)
        .map(|n: u32| format!("{n:02x}{n:02x}{n:02x}"))
        .collect();
    let indexed = format!(
        "/ColorSpace [/Indexed /DeviceRGB 255 <{palette}>] /BitsPerComponent 8 /Filter /FlateDecode"
    );
    let cases: [(&str, &[u8]); 9] = [
        (
            "/ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode",
            &cmyk,
        ),
        (
            "/ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /FlateDecode",
            &bits,
        ),
        (
            "/ImageMask true /BitsPerComponent 1 /Filter /FlateDecode",
            &bits,
        ),
        (
            "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /JPXDecode",
            &rgb,
        ),
        (
            "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask [0 5 0 5 0 5] /Filter /FlateDecode",
            &flate_rgb,
        ),
        (
            "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Decode [1 0 1 0 1 0] /Filter /FlateDecode",
            &flate_rgb,
        ),
        (&indexed, &gray),
        // A JPEG that is cut short, and one whose size is not the one declared.
        (RGB_JPEG, &jpeg(&rgb, 400, 400, 3)[..9000]),
        (RGB_JPEG, &jpeg(&photo(200, 800, 3), 200, 800, 3)),
    ];
    for (rest, data) in cases {
        let (before, after) = beside_a_photo(&image_entries(400, 400, rest), data);
        assert_eq!((after.width, after.height), (400, 400), "{rest}");
        // Lossless data may be compressed harder, but says the same.
        if after.data != before {
            let unpack = |data: &[u8]| {
                let mut out = Vec::new();
                ZlibDecoder::new(data).read_to_end(&mut out).unwrap();
                out
            };
            assert_eq!(after.filter, "/FlateDecode", "{rest}");
            assert_eq!(unpack(&after.data), unpack(&before), "{rest}");
        }
    }
}

#[test]
fn a_soft_mask_stays_and_its_image_is_reduced() {
    let mask_data = compress_to_vec_zlib(&photo(1200, 1200, 1), 6);
    let gray = "/ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode";
    for (matte, expected) in [("", 600), ("/Matte [0 0 0]", 1200)] {
        let mut pdf = PdfBuilder::new();
        let mask = pdf.stream(
            &image_entries(1200, 1200, &format!("{gray} {matte}")),
            &mask_data,
        );
        let data = jpeg(&photo(1200, 1200, 3), 1200, 1200, 3);
        let image = pdf.stream(
            &image_entries(1200, 1200, &format!("{RGB_JPEG} /SMask {mask} 0 R")),
            &data,
        );
        // A second photograph, so that there is a gain in both cases.
        let other = add_photo(&mut pdf, 900, 900);
        let resources = format!("/Resources << /XObject << /Im {image} 0 R /O {other} 0 R >> >>");
        let pdf = pdf
            .page(
                Page::new("1")
                    .size(288, 288)
                    .entry(&resources)
                    .draw("q 288 0 0 288 0 0 cm /O Do /Im Do Q"),
            )
            .build();
        let bench = Bench::new();
        let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
        let found = images(ran.only(), None);
        assert_eq!(found[0].width, expected, "{matte}");
        let out = open(ran.only(), None);
        let after = out.get_object_by_id(found[0].id, 0).unwrap();
        let mask = QPdfStream::from(after)
            .get_dictionary()
            .get("/SMask")
            .unwrap();
        let mask = QPdfStream::from(mask);
        assert_eq!(
            mask.get_dictionary().get("/Width").unwrap().to_binary(),
            "1200"
        );
        let data = mask.get_data(StreamDecodeLevel::Generalized).unwrap();
        assert_eq!(data.as_ref(), photo(1200, 1200, 1));
    }
}

#[test]
fn the_colour_profile_and_gray_stay() {
    let mut pdf = PdfBuilder::new();
    let profile = pdf.stream("/N 3", b"not really a profile, but kept as it is");
    let data = jpeg(&photo(1200, 1200, 3), 1200, 1200, 3);
    let colour =
        format!("/ColorSpace [/ICCBased {profile} 0 R] /BitsPerComponent 8 /Filter /DCTDecode");
    let image = pdf.stream(&image_entries(1200, 1200, &colour), &data);
    let gray_data = jpeg(&photo(1200, 1200, 1), 1200, 1200, 1);
    let gray = pdf.stream(
        &image_entries(
            1200,
            1200,
            "/ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode",
        ),
        &gray_data,
    );
    let pdf = pdf
        .page(page("1", image, FOUR_INCHES))
        .page(page("2", gray, FOUR_INCHES))
        .build();
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf);
    let ran = compress(&bench, input.clone(), "recommended");
    let found = images(ran.only(), None);
    assert!(
        found[0].dictionary.contains("/ICCBased"),
        "{}",
        found[0].dictionary
    );
    assert!(found[1].dictionary.contains("/DeviceGray"));
    assert_eq!((found[0].width, found[1].width), (600, 600));
    // One component in the JPEG too.
    let mut decoder = zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(
        found[1].data.clone(),
    ));
    decoder.decode_headers().unwrap();
    assert_eq!(decoder.info().unwrap().components, 1);
}

#[test]
fn a_drawing_stays_lossless_and_a_photograph_becomes_a_jpeg() {
    // Stored with little effort, as some programs do.
    let lines = compress_to_vec_zlib(&drawing(1200, 1200), 1);
    let photograph = compress_to_vec_zlib(&photo(600, 600, 3), 6);
    let mut pdf = PdfBuilder::new();
    let first = pdf.stream(&image_entries(1200, 1200, RGB_FLATE), &lines);
    let second = pdf.stream(&image_entries(600, 600, RGB_FLATE), &photograph);
    let pdf = pdf
        .page(page("1", first, FOUR_INCHES))
        .page(page("2", second, FOUR_INCHES))
        .build();
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf);
    let ran = compress(&bench, input.clone(), "light");
    let found = images(ran.only(), None);
    assert_eq!(found[0].filter, "/FlateDecode");
    assert!(found[0].data.len() < lines.len());
    assert_eq!(found[1].filter, "/DCTDecode");
    // At 150 dpi already: the same size, without loss turned into a JPEG.
    assert_eq!(found[1].width, 600);
    // The noise is not the same pixel by pixel, the picture is.
    assert!(difference(&input, ran.only(), 600) < 6.0);
}

#[test]
fn identical_streams_are_stored_once() {
    let data = jpeg(&photo(300, 300, 3), 300, 300, 3);
    let gray = compress_to_vec_zlib(&photo(300, 300, 1), 6);
    let mut pdf = PdfBuilder::new();
    let mut pages = Vec::new();
    for label in ["1", "2", "3"] {
        // Three copies of an image, each with its own copy of the same mask.
        let mask = pdf.stream(
            &image_entries(
                300,
                300,
                "/ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
            ),
            &gray,
        );
        let image = pdf.stream(
            &image_entries(300, 300, &format!("{RGB_JPEG} /SMask {mask} 0 R")),
            &data,
        );
        pages.push(page(label, image, FOUR_INCHES));
    }
    for page in pages {
        pdf = pdf.page(page);
    }
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf.build());
    let ran = compress(&bench, input.clone(), "light");
    let out = ran.only();
    check(out, None);
    assert_eq!(labels(out, None), ["1", "2", "3"]);
    let found = images(out, None);
    assert_eq!(found[0].id, found[1].id);
    assert_eq!(found[0].id, found[2].id);
    assert!(size(out) < size(&input.path) / 2);
}

#[test]
fn the_structure_is_written_in_object_streams() {
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdfapp_testkit::numbered(50));
    let ran = compress(&bench, input.clone(), "recommended");
    check(ran.only(), None);
    assert_eq!(labels(ran.only(), None).len(), 50);
    assert!(size(ran.only()) < size(&input.path));
    let bytes = fs::read(ran.only()).unwrap();
    assert!(bytes.windows(7).any(|w| w == b"/ObjStm"));
}

#[test]
fn a_file_that_cannot_get_smaller_gives_no_result() {
    let bench = Bench::new();
    let first = compress(&bench, bench.file("a.pdf", photo_page()), "strong");
    let again = bench.file("b.pdf", fs::read(first.only()).unwrap());
    let ran = compress(&bench, again, "strong");
    assert!(ran.files.is_empty(), "{:?}", ran.files);
    assert_eq!(ran.notices, [Notice::AlreadySmall]);
}

#[test]
fn protection_is_kept() {
    let bench = Bench::new();
    for (user, permissions) in [("", Permissions::None), ("secret", Permissions::All)] {
        let pdf = encrypt(&photo_page(), user, "owner", permissions);
        let mut input = bench.file("a.pdf", pdf);
        if !user.is_empty() {
            input.password = Some(pdfapp_core::Secret::new(user));
        }
        let password = (!user.is_empty()).then_some(user);
        let ran = compress(&bench, input, "recommended");
        check(ran.only(), password);
        let out = open(ran.only(), password);
        assert!(out.is_encrypted());
        assert_eq!(images(ran.only(), password)[0].width, 600);
        assert_eq!(
            pdfapp_engine::document::is_restricted(&out),
            permissions == Permissions::None
        );
    }
}

#[test]
fn a_signed_document_says_that_the_signature_is_lost() {
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let pdf = pdf
        .catalog("/AcroForm << /SigFlags 3 /Fields [] >>")
        .page(page("1", image, FOUR_INCHES))
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    assert_eq!(ran.notices, [Notice::SignatureInvalidated]);
}

#[test]
fn a_pdfa_document_gets_no_object_streams() {
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let metadata = pdf.stream("/Type /Metadata /Subtype /XML", b"<x pdfaid:part='1'/>");
    let pdf = pdf
        .catalog(&format!("/Metadata {metadata} 0 R"))
        .page(page("1", image, FOUR_INCHES))
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    let bytes = fs::read(ran.only()).unwrap();
    assert!(!bytes.windows(7).any(|w| w == b"/ObjStm"));
    assert!(bytes.windows(11).any(|w| w == b"pdfaid:part"));
}

#[test]
fn a_size_that_can_be_read_in_two_ways_reduces_nothing() {
    let big = "q 288 0 0 288 6 6 cm /Im Do Q";
    for operators in [
        // Readers repair these numbers; dropping the operator would leave a size of 1 point.
        "q 288 0.00-1 0 288 6 6 cm /Im Do Q".to_owned(),
        "q 288 --288 0 288 6 6 cm /Im Do Q".to_owned(),
        "q 288 0 0 288 6 --6 cm /Im Do Q".to_owned(),
        "q 288 0 0 288 cm /Im Do Q".to_owned(),
        // An inline image whose bytes hold an `EI`.
        format!("BI /W 8 /H 1 /CS /G /BPC 8 ID ab EI (x EI Q {big}"),
        // A `Q` too many, and then a drawing.
        format!("q 0.5 0 0 0.5 0 0 cm Q Q {big}"),
    ] {
        let mut pdf = PdfBuilder::new();
        let image = add_photo(&mut pdf, 1200, 1200);
        let pdf = pdf
            .page(page("1", image, "q 144 0 0 144 0 0 cm /Im Do Q"))
            .page(page("2", image, &operators))
            .build();
        let bench = Bench::new();
        let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
        for file in &ran.files {
            for image in images(&file.1, None) {
                assert_eq!(image.width, 1200, "{operators}");
            }
        }
    }
    // One `Q` too many at the very end changes nothing that is drawn.
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let pdf = pdf.page(page("1", image, &format!("{big} Q"))).build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    assert_eq!(only_image(ran.only()).width, 600);
}

#[test]
fn an_implausibly_small_size_does_not_ruin_an_image() {
    // 20 points for 1200 pixels would ask for 42 pixels.
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let pdf = pdf
        .page(page("1", image, "q 20 0 0 20 0 0 cm /Im Do Q"))
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "recommended");
    assert_eq!(only_image(ran.only()).width, 1200);
}

/// PDF's text form of binary data.
fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(4) {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        let mut value = u32::from_be_bytes(word);
        let mut digits = [0; 5];
        for digit in digits.iter_mut().rev() {
            *digit = b'!' + (value % 85) as u8;
            value /= 85;
        }
        out.extend(&digits[..chunk.len() + 1]);
    }
    out.extend(b"~>");
    out
}

#[test]
fn images_behind_a_predictor_or_a_text_encoding_are_reduced() {
    let pixels = photo(600, 600, 3);
    // Each row of a PNG predictor starts with the kind of prediction; 0 is none.
    let rows: Vec<u8> = pixels
        .chunks(1800)
        .flat_map(|row| [&[0][..], row].concat())
        .collect();
    let predicted = format!("{RGB_FLATE} /DecodeParms << /Predictor 15 /Colors 3 /Columns 600 >>");
    let text = "/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter [/ASCII85Decode /FlateDecode]";
    for (entries, data) in [
        (predicted.as_str(), compress_to_vec_zlib(&rows, 6)),
        (text, ascii85(&compress_to_vec_zlib(&pixels, 6))),
    ] {
        let mut pdf = PdfBuilder::new();
        let image = pdf.stream(&image_entries(600, 600, entries), &data);
        let pdf = pdf
            .page(page("1", image, "q 144 0 0 144 0 0 cm /Im Do Q"))
            .build();
        let bench = Bench::new();
        let input = bench.file("a.pdf", pdf);
        let ran = compress(&bench, input.clone(), "recommended");
        check(ran.only(), None);
        let image = only_image(ran.only());
        assert_eq!(
            (image.width, image.filter.as_str()),
            (300, "/DCTDecode"),
            "{entries}"
        );
        assert!(difference(&input, ran.only(), 300) < 8.0, "{entries}");
    }
}

#[test]
fn what_unpacks_into_far_more_than_it_declares_is_left_alone() {
    let zeros = compress_to_vec_zlib(&vec![0; 64 << 20], 9);
    let mut pdf = PdfBuilder::new();
    let bomb = pdf.stream(&image_entries(10, 10, RGB_FLATE), &zeros);
    let other = add_photo(&mut pdf, 900, 900);
    let resources = format!("/Resources << /XObject << /Im {bomb} 0 R /O {other} 0 R >> >>");
    let pdf = pdf
        .page(
            Page::new("1")
                .size(72, 72)
                .entry(&resources)
                .draw("q 72 0 0 72 0 0 cm /Im Do /O Do Q"),
        )
        .build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "strong");
    let found = images(ran.only(), None);
    assert!(found[0].data == zeros);
    assert_eq!(found[1].width, 100);
}

#[test]
fn an_image_too_large_to_work_on_is_said() {
    // 588 million bytes of pixels. Its bytes are never read as an image.
    let huge = image_entries(14_000, 14_000, RGB_JPEG);
    for (with_photo, level) in [(true, "recommended"), (false, "strong")] {
        let mut pdf = PdfBuilder::new();
        let image = pdf.stream(&huge, &photo(80, 80, 1));
        let mut operators = "q 288 0 0 288 0 0 cm /Im Do Q".to_owned();
        let mut resources = format!("/Im {image} 0 R");
        if with_photo {
            let other = add_photo(&mut pdf, 900, 900);
            resources.push_str(&format!(" /O {other} 0 R"));
            operators.push_str(" q 72 0 0 72 0 0 cm /O Do Q");
        }
        let pdf = pdf
            .page(
                Page::new("1")
                    .entry(&format!("/Resources << /XObject << {resources} >> >>"))
                    .draw(&operators),
            )
            .build();
        let bench = Bench::new();
        let ran = compress(&bench, bench.file("a.pdf", pdf), level);
        assert!(
            ran.notices.contains(&Notice::ImagesSkipped(1)),
            "{:?}",
            ran.notices
        );
        assert_eq!(
            ran.files.len(),
            usize::from(with_photo),
            "{:?}",
            ran.notices
        );
    }
}

#[test]
fn a_damaged_stream_is_not_rewritten_as_a_whole_one() {
    let commands: Vec<u8> = (0..4000)
        .flat_map(|n| format!("{} {} 5 5 re f\n", n * 7 % 290, n * 13 % 290).into_bytes())
        .collect();
    let whole = compress_to_vec_zlib(&commands, 1);
    let cut = whole[..whole.len() * 2 / 3].to_vec();
    let mut pdf = PdfBuilder::new();
    let image = add_photo(&mut pdf, 1200, 1200);
    let form = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 288 288] /Filter /FlateDecode",
        &cut,
    );
    let resources = format!("/Resources << /XObject << /Im {image} 0 R /F {form} 0 R >> >>");
    let pdf = pdf
        .page(
            Page::new("1")
                .size(288, 288)
                .entry(&resources)
                .draw("q 144 0 0 144 0 0 cm /Im Do Q /F Do"),
        )
        .build();
    let bench = Bench::new();
    let input = bench.file("a.pdf", pdf);
    let ran = compress(&bench, input, "recommended");
    let out = open(ran.only(), None);
    let page = &out.get_pages().unwrap()[0];
    let resources = QPdfDictionary::from(page.get("/Resources").unwrap());
    let xobjects = QPdfDictionary::from(resources.get("/XObject").unwrap());
    let form = QPdfStream::from(xobjects.get("/F").unwrap());
    let stored = form.get_data(StreamDecodeLevel::None).unwrap();
    assert!(stored.as_ref() == cut.as_slice());
    // What it draws is not known: the image next to it keeps its size.
    let image = QPdfStream::from(xobjects.get("/Im").unwrap());
    let width = image.get_dictionary().get("/Width").unwrap();
    assert_eq!(width.to_binary(), "1200");
}

#[test]
fn pictures_of_unusual_shapes_are_encoded_right() {
    // Sides that are not multiples of the blocks of a JPEG, and a very wide strip.
    for (width, height, channels) in [(1001, 999, 3), (1003, 997, 1), (30_000, 9, 3), (9, 4097, 1)]
    {
        let space = if channels == 1 {
            "/DeviceGray"
        } else {
            "/DeviceRGB"
        };
        let entries = format!("/ColorSpace {space} /BitsPerComponent 8 /Filter /FlateDecode");
        let data = compress_to_vec_zlib(&photo(width, height, channels), 6);
        let mut pdf = PdfBuilder::new();
        let image = pdf.stream(&image_entries(width, height, &entries), &data);
        let pdf = pdf.page(page("1", image, FOUR_INCHES)).build();
        let bench = Bench::new();
        let input = bench.file("a.pdf", pdf);
        let ran = compress(&bench, input.clone(), "light");
        check(ran.only(), None);
        let after = only_image(ran.only());
        assert_eq!(after.filter, "/DCTDecode", "{width}x{height}");
        assert!(
            difference(&input, ran.only(), 600) < 6.0,
            "{width}x{height}"
        );
    }
}

#[test]
fn an_image_too_large_to_reduce_is_still_compressed_without_loss() {
    // 420 million bytes of pixels of one colour, stored with little effort.
    let (width, height) = (14_000_u32, 10_000_u32);
    let row = vec![200_u8; width as usize * 3];
    let mut weak = ZlibEncoder::new(Vec::new(), Compression::new(1));
    for _ in 0..height {
        weak.write_all(&row).unwrap();
    }
    let stored = weak.finish().unwrap();
    let mut pdf = PdfBuilder::new();
    let image = pdf.stream(&image_entries(width, height, RGB_FLATE), &stored);
    let pdf = pdf.page(page("1", image, FOUR_INCHES)).build();
    let bench = Bench::new();
    let ran = compress(&bench, bench.file("a.pdf", pdf), "strong");
    assert_eq!(ran.notices, [Notice::ImagesSkipped(1)]);
    let after = only_image(ran.only());
    assert_eq!(
        (after.width, after.filter.as_str()),
        (14_000, "/FlateDecode")
    );
    assert!(after.data.len() < stored.len());
}

#[test]
fn a_side_longer_than_a_jpeg_can_be_read_with_keeps_the_image_as_it_is() {
    // libjpeg, which most readers use, refuses more than 65500 pixels: the image would be blank.
    for (width, height) in [(65_535, 9), (9, 65_501)] {
        let data = compress_to_vec_zlib(&photo(width, height, 3), 6);
        let entries = image_entries(width, height, RGB_FLATE);
        let (before, after) = beside_a_photo(&entries, &data);
        assert_eq!(after.filter, "/FlateDecode", "{width}x{height}");
        assert_eq!((after.width, after.height), (width.into(), height.into()));
        assert!(after.data.len() <= before.len());
    }
}
