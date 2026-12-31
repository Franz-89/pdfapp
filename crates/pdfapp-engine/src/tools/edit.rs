//! Adds to the pages what a person put on them: text, images, highlights, shapes, drawings.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};
use pdfapp_page::Fonts;

use crate::run::{Produced, RunCx, Tool};
use crate::{assemble, document, edits, images, save};

pub struct Edit;

impl Tool for Edit {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let list = cx.options().edits("edits");
        // The first input is the document.
        list.validate_images(cx.inputs().len() - 1)
            .map_err(|error| {
                PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits")
            })?;
        if !list.changes.is_empty() {
            // Better than a file without them, which would look saved.
            let detail = "changes to what is already on a page cannot be written yet";
            return Err(PdfError::new(ErrorCode::InvalidOption, detail).arg("edits"));
        }
        let fonts = Fonts::new();
        edits::check_characters(list, &fonts)?;

        let pdf = cx.open(0)?;
        let pages = document::page_count(&pdf)?;
        assemble::check_real_pages(&pdf)?;
        let traits = document::traits(&pdf);
        let mut files = BTreeMap::new();
        for image in list
            .objects
            .iter()
            .filter_map(|object| object.content.image())
        {
            if let Entry::Vacant(empty) = files.entry(image) {
                let index = image.0 as usize + 1;
                let bytes = images::read(cx.file(index)?);
                empty.insert(bytes.map_err(|error| error.at_input(index))?);
            }
        }
        let written = edits::write(&pdf, list, &fonts, &files, &mut |done, total| {
            cx.progress(done, total);
        })?;

        cx.notice_changed(&pdf);
        if !written.pages.is_empty() {
            if traits.pdfa {
                cx.notice(Notice::PdfaLost);
            }
            if traits.tagged {
                cx.notice(Notice::AddedNotDescribed);
            }
        }
        for (count, notice) in [
            (written.covered, Notice::ObjectsCovered as fn(u32) -> Notice),
            (written.off_page, Notice::ObjectsOffPage),
            (written.cut_texts, Notice::TextsCut),
        ] {
            if count > 0 {
                cx.notice(notice(count));
            }
        }

        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            writer.minimum_pdf_version(written.version);
        })?;
        let uncertain = edits::check(&temp, cx.input(), &written.pages)?;
        if uncertain > 0 {
            cx.notice(Notice::AddedUncertain(uncertain));
        }
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(pages),
        }])
    }
}
