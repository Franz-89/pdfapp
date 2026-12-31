//! Writing on the pages of a document what a person added to them.
//!
//! The content that is already there is never rewritten: a stream goes before it and one after it,
//! so that the state it leaves does not reach what is added. See [`ending`].

mod canvas;
pub(crate) mod ending;
mod font;
mod look_back;
pub(crate) mod place;
#[cfg(test)]
mod reading;

use std::collections::{BTreeMap, BTreeSet};

use pdfapp_core::{ErrorCode, PageSize, PdfError};
use pdfapp_page::{
    Content, EditList, Fonts, ImageRef, Matrix, Object, PageKey, Size, covered, draw, off_page,
};
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};
use unicode_normalization::char::is_combining_mark;

pub use look_back::{Shown, check};
pub use place::boxes_above;

use crate::changes;
use crate::document::{self, array, dict};
use canvas::Canvas;
pub(crate) use canvas::{Resources, Shared, decimal, matrix, own};

/// What came of writing the edits.
pub struct Written {
    /// The pages where something that was there is another way, from 0.
    pub changed: Vec<u32>,
    /// How many images that were deleted or replaced are still in the file.
    pub staying: u32,
    /// How long the contents that changed are, unpacked.
    pub read: usize,
    /// Those to which something was added, from 0, and what a reader must find at their end: for [`check`].
    pub pages: Vec<(u32, Vec<Shown>)>,
    /// How many objects are under a form field or an annotation.
    pub covered: u32,
    /// How many are wholly out of their page.
    pub off_page: u32,
    /// How many texts go out of their page.
    pub cut_texts: u32,
    /// The first version of the format with all that was used.
    pub version: &'static str,
}

/// Refuses a list with a text that the fonts cannot write whole. What was written goes only in the
/// values for the message: see [`ErrorCode::MissingCharacters`].
pub fn check_characters(list: &EditList, fonts: &Fonts) -> Result<(), PdfError> {
    for (index, object) in list.objects.iter().enumerate() {
        let Content::Text(text) = &object.content else {
            continue;
        };
        text.font_id().check()?;
        let missing = fonts.missing(text.font_id(), &text.text);
        if missing.is_empty() {
            continue;
        }
        return Err(missing_characters(&missing, index + 1));
    }
    Ok(())
}

/// `number` is that of the object, or of the change, in its list.
pub(crate) fn missing_characters(missing: &[char], number: usize) -> PdfError {
    let count = missing.len();
    let detail = format!("the text {number} has {count} characters that are not in its font");
    PdfError::new(ErrorCode::MissingCharacters, detail)
        .arg(listed(missing))
        .arg(number)
}

/// Characters that go from right to left, where the others do not.
pub(crate) fn wrong_way(characters: &[char], number: usize) -> PdfError {
    let count = characters.len();
    let detail = format!("the text {number} has {count} characters that go the other way");
    PdfError::new(ErrorCode::CannotWriteInLine, detail)
        .arg(listed(characters))
        .arg(number)
}

fn listed(characters: &[char]) -> String {
    const SHOWN: usize = 20;
    let shown = characters.iter().take(SHOWN).map(|&c| {
        if c.is_control() || is_combining_mark(c) {
            format!("U+{:04X}", u32::from(c))
        } else {
            c.to_string()
        }
    });
    let mut shown = shown.collect::<Vec<_>>().join(" ");
    if characters.len() > SHOWN {
        shown.push_str(" …");
    }
    shown
}

pub(crate) fn not_editable(page: u32, why: &str) -> PdfError {
    let number = u64::from(page) + 1;
    let detail = format!("the content of page {number}: {why}");
    PdfError::new(ErrorCode::PageNotEditable, detail).arg(number)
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
    let is_missing = |object: &Object| object.page.0 as usize >= pages.len();
    if let Some(index) = list.objects.iter().position(is_missing) {
        let (page, count) = (u64::from(list.objects[index].page.0) + 1, pages.len());
        let detail = format!("object {} is on page {page} of {count}", index + 1);
        return Err(PdfError::new(ErrorCode::ObjectPageOutOfRange, detail)
            .arg(page)
            .arg(count)
            .arg(index + 1));
    }

    let mut shared = Shared::new(pdf, fonts, images);
    let before = pdf.new_stream(b"q\n");
    let count =
        |pages: &mut dyn Iterator<Item = PageKey>| pages.collect::<BTreeSet<_>>().len() as u32;
    let to_change = count(&mut list.changes.iter().map(|change| change.piece.page));
    let total = to_change + by_page.len() as u32;
    let applied = changes::apply(&mut shared, &list.changes, &mut |done| {
        progress(done, total)
    })?;
    let mut written = Written {
        changed: applied.pages,
        staying: applied.staying,
        read: applied.read,
        pages: Vec::new(),
        covered: 0,
        off_page: 0,
        cut_texts: 0,
        version: shared.version,
    };
    for (done, (key, objects)) in (to_change + 1..).zip(by_page) {
        let page = &pages[key.0 as usize];
        let resources = document::inherited(page, "/Resources").and_then(dict);
        let mut canvas = Canvas::new(&mut shared, Resources::copy_of(pdf, resources));
        for object in objects {
            canvas.draw(&draw(object, fonts))?;
        }
        let (content, resources, mut shown) = canvas.finish();
        if !content.is_empty() {
            page.set("/Resources", resources.dictionary());
            add_content(pdf, page, &before, place::to_page(page), &content)
                .map_err(|why| not_editable(key.0, &why))?;
            let to_page = place::to_page(page);
            for one in &mut shown {
                one.place = one.place.and_then(|around| {
                    Some(look_back::Around {
                        most: place::around(to_page, around.most)?,
                        least: place::around(to_page, around.least)?,
                    })
                });
            }
            written.pages.push((key.0, shown));
            let PageSize { width, height } = document::displayed_size(page);
            let size = Size::new(width.into(), height.into());
            let off = off_page(&list.objects, key, size, fonts);
            written.off_page += off.whole.len() as u32;
            written.cut_texts += off.cut_texts.len() as u32;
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

/// Puts a content after the one of a page. `before` is a stream that saves the state. `units` are those
/// of what is added, to the page as it is written.
pub(crate) fn add_content(
    pdf: &QPdf,
    page: &QPdfDictionary,
    before: &QPdfStream,
    units: Matrix,
    added: &str,
) -> Result<(), String> {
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
                .map_err(|error| error.to_string())?;
            whole.extend_from_slice(data.as_ref());
        }
        whole.push(b'\n');
        ends.push(whole.len());
    }
    let ending = ending::of(&whole);
    if ending.takes_what_follows {
        return Err("an image inside it has too few bytes".into());
    }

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
    after.extend_from_slice(matrix(units).as_bytes());
    after.extend_from_slice(b" cm\n");
    after.extend_from_slice(added.as_bytes());
    after.extend_from_slice(b"Q\n");
    contents.push(pdf.new_stream(&after));
    page.set("/Contents", &contents);
    Ok(())
}
