//! What kind of document a file is.

use pdfapp_core::{DocInfo, InputFile, PdfError};

use crate::document::{self, Traits};
use crate::open;

pub fn inspect(input: &InputFile) -> Result<DocInfo, PdfError> {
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
        signed,
        pdfa,
        tagged,
    })
}
