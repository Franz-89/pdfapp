//! What kind of document a file is.

use pdfapp_core::{DocInfo, InputFile, PageBoxes, PdfError};

use crate::document::{self, Traits};
use crate::{assemble, damage, edits, images, open};

/// An image, by its name, is a document with one page of its shape.
pub fn inspect(input: &InputFile) -> Result<DocInfo, PdfError> {
    if images::is_image(input) {
        return Ok(DocInfo {
            pages: vec![images::size_as_document(input)?],
            encrypted: false,
            restricted: false,
            damaged: false,
            signed: false,
            pdfa: false,
            tagged: false,
            needs_adobe: false,
        });
    }
    let (pdf, bytes) = open::pdf_and_bytes(input)?;
    let Traits {
        signed,
        pdfa,
        tagged,
    } = document::traits(&pdf);
    Ok(DocInfo {
        pages: document::pages(&pdf)?
            .iter()
            .map(document::displayed_size)
            .collect(),
        encrypted: pdf.is_encrypted(),
        restricted: document::is_restricted(&pdf),
        damaged: damage::is_damaged(input, bytes.as_deref(), &pdf),
        signed,
        pdfa,
        tagged,
        needs_adobe: assemble::needs_adobe(&pdf),
    })
}

/// More of them than a person could look at: the rest of a hostile document is left out.
const MOST_BOXES: usize = 100_000;

/// What hides what is added to the pages, for the pages where there is something.
pub fn boxes_above(input: &InputFile) -> Result<Vec<PageBoxes>, PdfError> {
    let pdf = open::pdf(input)?;
    let mut left = MOST_BOXES;
    let mut found = Vec::new();
    for (page, dictionary) in (0..).zip(document::pages(&pdf)?) {
        let mut boxes = edits::boxes_above(&dictionary);
        boxes.truncate(left);
        left -= boxes.len();
        if !boxes.is_empty() {
            found.push(PageBoxes { page, boxes });
        }
    }
    Ok(found)
}
