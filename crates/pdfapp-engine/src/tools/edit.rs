//! Adds to the pages what a person put on them: text, images, highlights, shapes, drawings.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::Read;

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};
use pdfapp_page::Fonts;

use crate::run::{Produced, RunCx, Tool};
use crate::{document, edits, save};

pub struct Edit;

impl Tool for Edit {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let list = cx.options().edits("edits");
        // The first input is the document.
        list.validate_images(cx.inputs().len() - 1)
            .map_err(|error| {
                PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits")
            })?;
        let fonts = Fonts::new();
        edits::check_characters(list, &fonts)?;

        let pdf = cx.open(0)?;
        let traits = document::traits(&pdf);
        let mut images = BTreeMap::new();
        for image in list
            .objects
            .iter()
            .filter_map(|object| object.content.image())
        {
            if let Entry::Vacant(empty) = images.entry(image) {
                let index = image.0 as usize + 1;
                let mut bytes = Vec::new();
                cx.file(index)?
                    .read_to_end(&mut bytes)
                    .map_err(|error| PdfError::reading(&error).at_input(index))?;
                empty.insert(bytes);
            }
        }
        let written = edits::write(&pdf, list, &fonts, &images, &mut |done, total| {
            cx.progress(done, total);
        })?;

        cx.notice_changed(&pdf);
        if written.is_changed {
            if traits.pdfa {
                cx.notice(Notice::PdfaLost);
            }
            if traits.tagged {
                cx.notice(Notice::AddedNotDescribed);
            }
        }
        if written.covered > 0 {
            cx.notice(Notice::ObjectsCovered(written.covered));
        }

        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            writer.minimum_pdf_version(written.version);
        })?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
        }])
    }
}
