//! What kind of document a file is.

use pdfapp_core::{DocInfo, InputFile, PdfError};

use crate::document::{self, Traits};
use crate::{damage, images, open};

/// An image, by its name, is a document with one page of its shape.
pub fn inspect(input: &InputFile) -> Result<DocInfo, PdfError> {
    if images::is_image(input) {
        let pdf = images::as_document(input)?;
        return Ok(DocInfo {
            pages: document::pages(&pdf)?
                .iter()
                .map(document::displayed_size)
                .collect(),
            encrypted: false,
            restricted: false,
            damaged: false,
            signed: false,
            pdfa: false,
            tagged: false,
        });
    }
    let pdf = open::pdf(input)?;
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
        damaged: damage::is_damaged(input, &pdf),
        signed,
        pdfa,
        tagged,
    })
}
