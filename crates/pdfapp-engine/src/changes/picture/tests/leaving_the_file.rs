use qpdf::{QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel};

use super::*;

const ALONE: &[u8] = b"q 40 0 0 20 30 30 cm /I Do Q";
const FORM: &[u8] = b"/F Do";
const NOTHING: &[u8] = b"0 0 9 9 re f";

/// How many objects are the image that was there.
fn old_images(pdf: &QPdf) -> usize {
    let _alone = bytes::alone();
    let objects = (1..500).filter_map(|number| pdf.get_object_by_id(number, 0));
    let streams = objects.filter(|object| object.get_type() == QPdfObjectType::Stream);
    let is_it = |stream: &QPdfStream| {
        let data = stream.get_data(StreamDecodeLevel::All);
        data.is_ok_and(|data| *data.as_ref() == *COLORS.concat())
    };
    streams.map(QPdfStream::from).filter(is_it).count()
}

/// Every page lists the image, as what is above them does, and the form that draws it if one of them
/// does. The form lists it twice. The accessibility tags refer to it, too.
fn listed(pages: &[&[u8]]) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let entries = format!("{IMAGE} /ColorSpace /DeviceRGB");
    let image = raw.add_stream(&entries, &COLORS.concat());
    let list = format!("/I {image} 0 R /Other {image} 0 R");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 60 60] /Resources << /XObject << {list} >> >>"),
        b"q 30 0 0 30 15 15 cm /I Do Q 0 0 9 9 re f",
    );
    let tags = raw.add(format!(
        "<< /Type /StructTreeRoot /K << /S /Figure /K [1 << /Type /OBJR /Obj {image} 0 R >>] >> >>"
    ));
    let form = if pages.contains(&FORM) {
        format!("/F {form} 0 R")
    } else {
        String::new()
    };
    let above = format!("/Resources << /XObject << {list} >> >>");
    let entries = format!("/Resources << /XObject << {list} {form} >> >>");
    let catalog = format!("/StructTreeRoot {tags} 0 R");
    with_pages(raw, pages, &entries, [&above, &catalog])
}

#[test]
fn a_picture_that_nothing_draws_leaves_the_file() {
    let cases: [(&[&[u8]], usize); 6] = [
        (&[ALONE], 0),
        (&[ALONE, NOTHING], 0),
        (&[ALONE, ALONE], 1),
        (&[ALONE, FORM], 1),
        (&[FORM], 0),
        (&[FORM, FORM], 1),
    ];
    for (number, (pages, left)) in cases.into_iter().enumerate() {
        for what in [Do::Delete, Do::Replace] {
            let result = changed(&listed(pages), &[(0, 0, what)]);
            assert_eq!(old_images(&result), left, "case {number}, {what:?}");
        }
        let result = changed(&listed(pages), &[(0, 0, Do::Move(9.0, 9.0))]);
        assert_eq!(old_images(&result), 1, "case {number}");
    }
}

/// Nobody can tell what a broken content draws: it could be the image.
#[test]
fn a_picture_stays_for_a_content_that_cannot_be_read() {
    let left = |list_form: bool, break_page: bool| {
        let mut raw = RawPdf::new();
        let entries = format!("{IMAGE} /ColorSpace /DeviceRGB");
        let image = raw.add_stream(&entries, &COLORS.concat());
        let broken = "/Subtype /Form /BBox [0 0 9 9] /Filter /FlateDecode";
        let broken = raw.add_stream(broken, b"this is not compressed");
        let form = if list_form {
            format!("/F {broken} 0 R")
        } else {
            String::new()
        };
        let entries = format!("/Resources << /XObject << /I {image} 0 R {form} >> >>");
        let pdf = open(&with_pages(raw, &[ALONE, NOTHING], &entries, ["", ""]));
        if break_page {
            let content = pdf.get_object_by_id(broken as u32, 0).unwrap();
            pdf.get_page(1).unwrap().set("/Contents", content);
        }
        let deleted = change(&pictures(&pdf, 0)[0], Do::Delete);
        write(&pdf, vec![deleted]).unwrap();
        old_images(&open(&to_memory(&pdf).unwrap()))
    };
    assert_eq!(left(false, false), 0);
    assert_eq!(left(false, true), 1);
    assert_eq!(left(true, false), 1);
}

#[test]
fn other_pages_stay_as_they_are() {
    let pages: [&[u8]; 3] = [
        b"/F Do q 40 0 0 20 90 90 cm /I Do Q",
        b"/F Do q 1 0 0 1 90 90 cm /F Do Q",
        b"/N Do",
    ];
    let original = document(&pages, "");
    for what in [Do::Delete, Do::Replace, Do::Move(90.0, -70.0)] {
        let result = changed(&original, &[(0, 0, what), (0, 1, what)]);
        let result = to_memory(&result).unwrap();
        assert_ne!(different(&drawn(&result, 0), &drawn(&original, 0)), 0);
        for page in [1, 2] {
            let is_same = drawn(&result, page) == drawn(&original, page);
            assert!(is_same, "{what:?} changes page {page}");
        }
    }
}
