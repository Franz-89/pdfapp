use super::*;

/// A page with some words about a picture, in its content and in the accessibility tags, where they
/// are also about other things.
fn described(content: &str) -> Vec<u8> {
    let mut raw = RawPdf::new();
    let entries = format!("{IMAGE} /ColorSpace /DeviceRGB");
    let image = raw.add_stream(&entries, &COLORS.concat());
    let (tags, around) = (raw.reserve(), raw.reserve());
    let figure = raw.add(format!(
        "<< /S /Figure /P {around} 0 R /Alt (tagged) /ActualText (tagged) /K [1] >>"
    ));
    let other = raw.add(format!("<< /S /P /P {around} 0 R /Alt (another) /K 0 >>"));
    raw.set(
        around,
        format!("<< /S /Sect /P {tags} 0 R /Alt (both) /K [{other} 0 R {figure} 0 R] >>"),
    );
    raw.set(
        tags,
        format!(
            "<< /Type /StructTreeRoot /K {around} 0 R /ParentTree << /Kids [<< /Limits [0 3] \
             /Nums [] >> << /Limits [4 9] /Nums [4 [{other} 0 R {figure} 0 R]] >>] >> >>"
        ),
    );
    let said = if content.contains("/Says") {
        "/Properties << /Says << /MCID 1 /Alt (written) >> >>"
    } else {
        ""
    };
    let entries = format!("/StructParents 4 /Resources << /XObject << /I {image} 0 R >> {said} >>");
    let catalog = format!("/StructTreeRoot {tags} 0 R");
    with_pages(raw, &[content.as_bytes()], &entries, ["", &catalog])
}

/// Which words the document still has.
fn said(pdf: &QPdf) -> Vec<&'static str> {
    // The contents are compressed.
    let whole = [to_memory(pdf).unwrap(), content(pdf, 0).into_bytes()].concat();
    let has = |word: &&str| {
        let mut all = whole.windows(word.len());
        all.any(|some| some == word.as_bytes())
    };
    let words = ["(another)", "(both)", "(tagged)", "(written)"];
    words.into_iter().filter(has).collect()
}

const INLINE: &str = "/Figure << /MCID 1 /Lang (it) /Alt (written) >> BDC";
const PICTURE: &str = "q 40 0 0 20 30 30 cm /I Do Q";

#[test]
fn the_words_about_a_picture_go_with_it() {
    for start in [INLINE, "/Figure /Says BDC"] {
        let pdf = described(&format!("{start} {PICTURE} EMC"));
        for what in [Do::Delete, Do::Replace] {
            let result = changed(&pdf, &[(0, 0, what)]);
            assert_eq!(said(&result), ["(another)", "(both)"], "{start} {what:?}");
            let page = ContentReader::new(&result).unwrap().page(0).unwrap();
            assert_eq!(page.marks.len(), 1);
        }
        let result = changed(&pdf, &[(0, 0, Do::Move(5.0, 5.0))]);
        assert_eq!(said(&result).len(), 4);
    }
    // The rest that the mark says stays.
    let pdf = described(&format!("{INLINE} {PICTURE} EMC"));
    let words = content(&changed(&pdf, &[(0, 0, Do::Delete)]), 0);
    let is_there = |word| words.contains(word);
    assert!(is_there("/MCID 1") && is_there("/Lang"), "{words}");
}

#[test]
fn words_about_something_else_too_stay() {
    let pdf = described(&format!("{INLINE} {PICTURE} 0 0 9 9 re f EMC"));
    let result = changed(&pdf, &[(0, 0, Do::Delete)]);
    assert_eq!(said(&result).len(), 4);
}

/// A form that two pages draw is copied for the one that changes: the tags are about the other.
#[test]
fn the_words_about_a_shared_form_stay() {
    let mut raw = RawPdf::new();
    let entries = format!("{IMAGE} /ColorSpace /DeviceRGB");
    let image = raw.add_stream(&entries, &COLORS.concat());
    let list = format!("/Resources << /XObject << /I {image} 0 R >> >>");
    let form = raw.add_stream(
        &format!("/Subtype /Form /BBox [0 0 200 200] /StructParents 0 {list}"),
        format!("/Figure << /MCID 0 /Alt (written) >> BDC {PICTURE} EMC").as_bytes(),
    );
    let tags = raw.reserve();
    let mark = format!("<< /Type /MCR /Stm {form} 0 R /MCID 0 >>");
    let figure = raw.add(format!(
        "<< /S /Figure /P {tags} 0 R /Alt (tagged) /K {mark} >>"
    ));
    raw.set(
        tags,
        format!(
            "<< /Type /StructTreeRoot /K {figure} 0 R /ParentTree << /Nums [0 [{figure} 0 R]] >> >>"
        ),
    );
    let entries = format!("/Resources << /XObject << /F {form} 0 R >> >>");
    let catalog = format!("/StructTreeRoot {tags} 0 R");
    let pdf = |pages: &[&[u8]]| with_pages(raw.clone(), pages, &entries, ["", &catalog]);
    let has_tag = |pdf: &QPdf| said(pdf).contains(&"(tagged)");
    let twice = changed(&pdf(&[b"/F Do", b"/F Do"]), &[(0, 0, Do::Delete)]);
    assert!(has_tag(&twice));
    let once = changed(&pdf(&[b"/F Do", b"0 0 9 9 re f"]), &[(0, 0, Do::Delete)]);
    assert!(!has_tag(&once));
}
