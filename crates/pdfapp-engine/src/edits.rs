//! Writing on the pages of a document what a person added to them.
//!
//! The content that is already there is never rewritten: a stream goes before it and one after it,
//! so that the state it leaves does not reach what is added. See [`ending`].

mod canvas;
mod ending;
mod font;
mod place;
#[cfg(test)]
mod reading;

use std::collections::BTreeMap;

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Content, EditList, Fonts, ImageRef, Object, PageKey, covered, draw};
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};
use unicode_normalization::char::is_combining_mark;

pub use place::boxes_above;

use crate::document::{self, array, dict};
use canvas::{Canvas, Resources, Shared, matrix};

/// What came of writing the edits.
pub struct Written {
    /// Whether anything can be seen of them.
    pub is_changed: bool,
    /// How many objects are under a form field or an annotation.
    pub covered: u32,
    /// The first version of the format with all that was used.
    pub version: &'static str,
}

/// Refuses a list with a text that the fonts cannot write whole. What was written goes only in the
/// values for the message: see [`ErrorCode::MissingCharacters`].
pub fn check_characters(list: &EditList, fonts: &Fonts) -> Result<(), PdfError> {
    const SHOWN: usize = 20;
    for (index, object) in list.objects.iter().enumerate() {
        let Content::Text(text) = &object.content else {
            continue;
        };
        let missing = fonts.missing(text.font_id(), &text.text);
        if missing.is_empty() {
            continue;
        }
        let shown = missing.iter().take(SHOWN).map(|&c| {
            if c.is_control() || is_combining_mark(c) {
                format!("U+{:04X}", u32::from(c))
            } else {
                c.to_string()
            }
        });
        let mut shown = shown.collect::<Vec<_>>().join(" ");
        if missing.len() > SHOWN {
            shown.push_str(" …");
        }
        let (count, number) = (missing.len(), index + 1);
        let detail = format!("object {number} has {count} characters that are not in its font");
        return Err(PdfError::new(ErrorCode::MissingCharacters, detail)
            .arg(shown)
            .arg(number));
    }
    Ok(())
}

/// Writes every object on its page. `images` are the files of those that they use.
pub fn write(
    pdf: &QPdf,
    list: &EditList,
    fonts: &Fonts,
    images: &BTreeMap<ImageRef, Vec<u8>>,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<Written, PdfError> {
    let pages = document::pages(pdf)?;
    let mut by_page: BTreeMap<PageKey, Vec<&Object>> = BTreeMap::new();
    for object in &list.objects {
        by_page.entry(object.page).or_default().push(object);
    }
    if let Some((last, _)) = by_page.last_key_value()
        && last.0 as usize >= pages.len()
    {
        let number = u64::from(last.0) + 1;
        return Err(PdfError::new(
            ErrorCode::PageOutOfRange,
            format!("page {number} of {}", pages.len()),
        )
        .arg(number)
        .arg(pages.len()));
    }

    let mut shared = Shared::new(pdf, fonts, images);
    let before = pdf.new_stream(b"q\n");
    let mut written = Written {
        is_changed: false,
        covered: 0,
        version: shared.version,
    };
    let total = by_page.len() as u32;
    for (done, (key, objects)) in (1..).zip(by_page) {
        let page = &pages[key.0 as usize];
        let resources = document::inherited(page, "/Resources").and_then(dict);
        let mut canvas = Canvas::new(&mut shared, Resources::copy_of(pdf, resources));
        for object in objects {
            canvas.draw(&draw(object, fonts))?;
        }
        let (content, resources) = canvas.finish();
        if !content.is_empty() {
            page.set("/Resources", resources.dictionary());
            add_content(pdf, page, &before, &content)?;
            written.is_changed = true;
            let above = boxes_above(page);
            if !above.is_empty() {
                written.covered += covered(&list.objects, key, &above, fonts).len() as u32;
            }
        }
        progress(done, total);
    }
    shared.finish()?;
    written.version = shared.version;
    Ok(written)
}

/// Puts a content after the one of a page. `before` is a stream that saves the state.
fn add_content(
    pdf: &QPdf,
    page: &QPdfDictionary,
    before: &QPdfStream,
    added: &str,
) -> Result<(), PdfError> {
    let damaged = |why| PdfError::new(ErrorCode::DamagedPdf, format!("a content: {why}"));
    let original: Vec<QPdfObject> = match page.get("/Contents") {
        Some(one) if one.get_type() == QPdfObjectType::Stream => vec![one],
        Some(many) => array(many).map_or_else(Vec::new, |many| many.iter().collect()),
        None => Vec::new(),
    };
    // Read as one, as a page is, with a space where one ends and the next one starts.
    let mut whole = Vec::new();
    let mut ends = Vec::new();
    for part in &original {
        if part.get_type() == QPdfObjectType::Stream {
            let stream = QPdfStream::from(part.clone());
            // Some readers go on where this fails. Without knowing what they find there, what is
            // added could be out of place or hidden, and nobody would know.
            let data = stream
                .get_data(StreamDecodeLevel::All)
                .map_err(|error| damaged(error.to_string()))?;
            whole.extend_from_slice(data.as_ref());
        }
        whole.push(b'\n');
        ends.push(whole.len());
    }
    let ending = ending::of(&whole);

    let contents = pdf.new_array();
    contents.push(before);
    let mut unmatched = ending.unmatched.iter().copied().peekable();
    let mut start = 0;
    for (part, end) in original.iter().zip(ends) {
        // Only a part that has them is divided, where they are.
        let mut cut = start;
        while let Some(at) = unmatched.next_if(|&at| at < end) {
            if at > cut {
                contents.push(pdf.new_stream(&whole[cut..at]));
            }
            contents.push(before);
            cut = at;
        }
        if cut == start {
            contents.push(part);
        } else {
            contents.push(pdf.new_stream(&whole[cut..end - 1]));
        }
        start = end;
    }

    let mut after = b"\n".to_vec();
    after.extend_from_slice(&ending.closing);
    after.extend_from_slice(b"\nQ\nq ");
    after.extend_from_slice(matrix(place::to_page(page)).as_bytes());
    after.extend_from_slice(b" cm\n");
    after.extend_from_slice(added.as_bytes());
    after.extend_from_slice(b"Q\n");
    contents.push(pdf.new_stream(&after));
    page.set("/Contents", &contents);
    Ok(())
}
