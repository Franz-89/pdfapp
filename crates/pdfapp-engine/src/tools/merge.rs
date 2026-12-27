//! Joins PDFs and images into one PDF.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::PathBuf;

use pdfapp_core::{ErrorCode, PageRef, PdfError, Secret, Suffix};
use qpdf::{EncryptionParams, EncryptionParamsR6, PrintPermission, QPdf, QPdfWriter};

use crate::assemble::{Losses, Protection, Source, assemble};
use crate::images::{self, Layout};
use crate::run::{Produced, RunCx, Tool};

pub struct Merge;

impl Tool for Merge {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let new_password = cx.options().password("new-password");
        let result = Protection {
            password: new_password.is_some(),
            forbidden: 0,
        };
        let total = cx.inputs().len() as u32 + 1;
        let mut sources = Vec::new();
        for (index, input) in cx.inputs().iter().enumerate() {
            // Several files can have several passwords: none of them is for the result.
            let source = open_any(cx, index)?.without_protection();
            if let Some(notice) = Protection::of(input, source.pdf()).lost_in(result) {
                cx.notice(notice);
            }
            sources.push(source);
            cx.progress(index as u32 + 1, total);
        }
        let pages: Vec<PageRef> = (0..)
            .zip(&sources)
            .flat_map(|(source, file)| {
                (0..file.page_count()).map(move |page| PageRef {
                    source,
                    page,
                    rotate: 0,
                })
            })
            .collect();
        let temp = join(cx, &mut sources, &pages, |writer| {
            if let Some(password) = new_password {
                protect(writer, password);
            }
        })?;
        cx.progress(total, total);
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
        }])
    }
}

/// Opens an input as a source of pages, whether it is a PDF or an image.
fn open_any(cx: &RunCx, index: usize) -> Result<Source, PdfError> {
    match Source::open(cx, index) {
        Err(error) if error.code == ErrorCode::NotAPdf && is_image(cx, index)? => {
            image_source(cx, index)
        }
        other => other,
    }
}

/// An image as a document with one page.
fn image_source(cx: &RunCx, index: usize) -> Result<Source, PdfError> {
    let pdf = QPdf::empty();
    images::add_opened_image_page(&pdf, cx.file(index)?, &Layout::default())
        .and_then(|()| Source::new(pdf, None))
        .map_err(|error| error.at_input(index))
}

fn is_image(cx: &RunCx, index: usize) -> Result<bool, PdfError> {
    const JPEG: &[u8] = b"\xff\xd8\xff";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    let mut start = Vec::new();
    cx.file(index)?
        .take(8)
        .read_to_end(&mut start)
        .map_err(|error| PdfError::reading(&error).at_input(index))?;
    Ok(start.starts_with(JPEG) || start.starts_with(PNG))
}

/// Writes one document with these pages, and tells what was lost on the way.
pub(super) fn join(
    cx: &mut RunCx,
    sources: &mut [Source],
    pages: &[PageRef],
    configure: impl FnOnce(&mut QPdfWriter),
) -> Result<PathBuf, PdfError> {
    let used: BTreeSet<u32> = pages.iter().map(|page| page.source).collect();
    for source in used {
        if let Some(source) = sources.get(source as usize) {
            cx.notice_rebuilt(source.pdf());
        }
    }
    let result = assemble(sources, pages)?;
    let mut losses = Losses::default();
    losses.add(&result);
    let temp = cx.temp_out("pdf");
    result.save(&temp, configure)?;
    for notice in result.notices.into_iter().chain(losses.notice()) {
        cx.notice(notice);
    }
    Ok(temp)
}

fn protect(writer: &mut QPdfWriter, password: &Secret) {
    writer.preserve_encryption(false);
    writer.encryption_params(EncryptionParams::R6(EncryptionParamsR6 {
        user_password: password.reveal().into(),
        owner_password: password.reveal().into(),
        allow_accessibility: true,
        allow_extract: true,
        allow_assemble: true,
        allow_annotate_and_form: true,
        allow_form_filling: true,
        allow_modify_other: true,
        allow_print: PrintPermission::Full,
        encrypt_metadata: true,
    }));
}
