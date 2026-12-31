//! What is written for what the pieces ask.

use std::collections::BTreeMap;

use pdfapp_page::{Fonts, Rect};
use pdfapp_testkit::RawPdf;
use qpdf::{QPdf, QPdfDictionary, QPdfObjectLike, QPdfStream, StreamDecodeLevel};

use super::uses::Uses;
use super::{Out, write};
use crate::content::{ContentReader, PageContent};
use crate::document::{self, dict};
use crate::edits::Shared;

/// Changes the first page as `ask` says.
fn changed(pdf: &QPdf, ask: impl FnOnce(&PageContent, &mut Out)) {
    let (fonts, files) = (Fonts::new(), BTreeMap::new());
    let mut shared = Shared::new(pdf, &fonts, &files);
    let content = ContentReader::new(pdf).unwrap().page(0).unwrap();
    let mut out = Out::new(&mut shared, &content);
    ask(&content, &mut out);
    let page = &document::pages(pdf).unwrap()[0];
    write::page(pdf, page, &content, out, &mut Uses::default()).unwrap();
}

/// The contents of the first page, each without its outer spaces.
fn contents(pdf: &QPdf) -> Vec<(u32, String)> {
    let page = pdf.get_page(0).unwrap();
    let all = document::array(page.get("/Contents").unwrap()).unwrap();
    let text = |one: qpdf::QPdfObject| (one.get_id(), text(one));
    all.iter().map(text).collect()
}

fn text(stream: qpdf::QPdfObject) -> String {
    let data = QPdfStream::from(stream).get_data(StreamDecodeLevel::All);
    let text = String::from_utf8(data.unwrap().to_vec()).unwrap();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The place of the first of these words in the content of a run.
fn place(page: &PageContent, run: u32, words: &str) -> std::ops::Range<usize> {
    let bytes = &page.stream_of(run).bytes;
    let mut windows = bytes.windows(words.len());
    let start = windows.position(|some| some == words.as_bytes()).unwrap();
    start..start + words.len()
}

/// A page with these contents, one object each. `raw` can have others already, from 1.
fn page(mut raw: RawPdf, contents: &[&str], entries: &str) -> QPdf {
    let numbers: Vec<String> = contents
        .iter()
        .map(|content| format!("{} 0 R", raw.add_stream("", content.as_bytes())))
        .collect();
    let tree = raw.reserve();
    let page = raw.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 100 100] /Contents [{}] {entries} >>",
        numbers.join(" ")
    ));
    let kids = format!("<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>");
    raw.set(tree, kids);
    let root = raw.add(format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    QPdf::read_from_memory(raw.finish(root)).unwrap()
}

#[test]
fn only_the_objects_that_change_are_new() {
    let parts = ["1 w", "2 w 3", "w 4 w", "5 w"];
    let pdf = page(RawPdf::new(), &parts, "");
    changed(&pdf, |page, out| {
        // An operation that starts in one object and ends in another.
        out.splice(0, place(page, 0, "3\nw"), "9 w");
        let end = page.stream_of(0).bytes.len();
        out.splice(0, end..end, "7 w");
        out.splice(0, end..end, "8 w");
    });
    let after = contents(&pdf);
    let texts: Vec<&str> = after.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts, ["1 w", "2 w 9 w 4 w", "5 w 7 w 8 w"]);
    assert_eq!(after[0].0, 1);
}

#[test]
fn a_closed_content_leaves_nothing_to_what_follows() {
    let pdf = page(RawPdf::new(), &["Q q 1 w", "BT Q Q 2 w q"], "");
    changed(&pdf, |page, out| {
        out.close(0);
        out.close(0);
        out.splice(0, 0..0, "3 w");
        let end = page.stream_of(0).bytes.len();
        out.splice(0, end..end, "4 w");
        out.draw_after("5 w");
    });
    let all: Vec<String> = contents(&pdf).into_iter().map(|(_, text)| text).collect();
    let all = all.join(" ");
    let start = "q q 3 w q 1 w BT Q 2 w q 4 w";
    assert!(all.starts_with(start), "{all}");
    assert_eq!(all.matches("Q").count(), all.matches('q').count(), "{all}");
    assert!(all.ends_with("q 5 w Q Q"), "{all}");
}

#[test]
#[should_panic(expected = "two changes of the same bytes")]
fn what_two_changes_share_is_never_written() {
    let pdf = page(RawPdf::new(), &["1 w 2 w"], "");
    changed(&pdf, |page, out| {
        out.splice(0, place(page, 0, "1 w"), "a");
        out.splice(0, place(page, 0, "w 2"), "b");
    });
}

/// A form in a form, and what the page draws of the outer one.
fn nested(content: &str, other_use: &str) -> QPdf {
    let mut raw = RawPdf::new();
    let inner = raw.add_stream("/Subtype /Form /BBox [0 0 9 9] /StructParents 7", b"1 w");
    let outer = raw.add_stream(
        &format!("/Subtype /Form /Resources << /XObject << /I {inner} 0 R >> >>"),
        b"/I Do 2 w",
    );
    let entries = format!(
        "/Resources << /XObject << /O {outer} 0 R >> /ExtGState << /A << /ca 1 >> /B << /ca 1 >> \
         >> >> {}",
        other_use.replace("OUTER", &format!("{outer} 0 R"))
    );
    page(raw, &[content], &entries)
}

/// What a name draws in the resources of a page or of a form.
fn drawn(from: &QPdfDictionary, name: &str) -> QPdfStream {
    let resources = from.get("/Resources").and_then(dict).unwrap();
    let drawings = resources.get("/XObject").and_then(dict).unwrap();
    drawings.get(name).unwrap().into()
}

#[test]
fn a_form_used_once_changes_where_it_is() {
    let pdf = nested("/O Do", "");
    changed(&pdf, |page, out| {
        out.splice(2, place(page, 2, "1"), "8");
        out.widen(2, Rect::new(-1.0, 0.0, 5.0, 5.0));
        out.widen(2, Rect::new(0.0, 0.0, 12.5, 9.0));
    });
    let page = pdf.get_page(0).unwrap();
    let outer = drawn(&page, "/O");
    let inner = drawn(&outer.get_dictionary(), "/I");
    assert_eq!(
        (outer.as_object().get_id(), inner.as_object().get_id()),
        (2, 1)
    );
    assert_eq!(text(inner.as_object().clone()), "8 w");
    let entries = inner.get_dictionary();
    assert_eq!(
        entries.get("/StructParents").and_then(document::number),
        Some(7.0)
    );
    let sides = crate::content::resources::numbers::<4>(&entries, "/BBox").unwrap();
    assert_eq!(sides, [-1.0, 0.0, 12.5, 9.0]);
}

#[test]
fn a_form_used_twice_changes_only_where_it_is_asked() {
    // Twice on the page, or once more elsewhere in the document.
    for (content, other) in [("/O Do 5 w /O Do", ""), ("/O Do", "/Other OUTER")] {
        let pdf = nested(content, other);
        changed(&pdf, |page, out| {
            out.splice(2, place(page, 2, "1"), "8");
        });
        let page = pdf.get_page(0).unwrap();
        let after = &contents(&pdf)[0].1;
        let rest = content.strip_prefix("/O Do").unwrap();
        assert_eq!(*after, format!("/Added1 Do{rest}"));
        let copy = drawn(&page, "/Added1");
        assert_eq!(text(copy.as_object().clone()), "/Added1 Do 2 w");
        let inner = drawn(&copy.get_dictionary(), "/Added1");
        assert_eq!(text(inner.as_object().clone()), "8 w");
        // The place in the accessibility tags is of the original.
        assert!(!inner.get_dictionary().has("/StructParents"));
        // The original is as it was.
        let original = drawn(&drawn(&page, "/O").get_dictionary(), "/I");
        assert_eq!(text(original.as_object().clone()), "1 w");
    }
}

#[test]
fn a_name_leaves_only_when_nothing_uses_it() {
    let pdf = nested("/A gs /B gs /O Do", "");
    changed(&pdf, |page, out| {
        out.splice(0, place(page, 0, "/A gs"), "");
        out.drop_name(0, "/ExtGState", "/A");
        out.drop_name(0, "/ExtGState", "/B");
    });
    let resources = pdf.get_page(0).unwrap().get("/Resources").and_then(dict);
    let states = resources.unwrap().get("/ExtGState").and_then(dict).unwrap();
    assert_eq!(states.keys(), ["/B"]);
}
