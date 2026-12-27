//! Joins PDFs and images into one PDF.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::PathBuf;

use pdfapp_core::{ErrorCode, InputFile, PageRef, PdfError, Secret, Suffix};
use qpdf::{EncryptionParams, EncryptionParamsR6, PrintPermission, QPdfWriter};

use crate::assemble::{Losses, Source, assemble, lost_protection};
use crate::run::{Produced, RunCx, Tool};
use crate::{Notice, open};

pub struct Merge;

impl Tool for Merge {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let new_password = cx.options().password("new-password");
        let total = cx.inputs().len() as u32 + 1;
        let mut sources = Vec::new();
        for (index, input) in cx.inputs().iter().enumerate() {
            // Several files can have several passwords: none of them is for the result.
            let source = open_any(input).map_err(naming(input))?.without_protection();
            match lost_protection(input, source.pdf()) {
                Some(Notice::PasswordRemoved) if new_password.is_some() => {}
                Some(notice) => cx.notice(notice),
                None => {}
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
        let temp = join(cx, &sources, &pages, |writer| {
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
fn open_any(input: &InputFile) -> Result<Source, PdfError> {
    match Source::open(input) {
        Err(error) if error.code == ErrorCode::NotAPdf && is_image(input)? => image_source(input),
        other => other,
    }
}

/// Says in the error which file it is about, for the tools that take several.
pub(super) fn naming(input: &InputFile) -> impl FnOnce(PdfError) -> PdfError {
    move |mut error| {
        let name = input.path.file_name().unwrap_or_default();
        error.detail = format!("{}: {}", name.to_string_lossy(), error.detail);
        error
    }
}

/// An image as a document with one page.
fn image_source(_image: &InputFile) -> Result<Source, PdfError> {
    Err(PdfError::new(
        ErrorCode::NotImplemented,
        "images among the files to merge",
    ))
}

fn is_image(input: &InputFile) -> Result<bool, PdfError> {
    const JPEG: &[u8] = b"\xff\xd8\xff";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    let mut start = Vec::new();
    open::file(input)?
        .take(8)
        .read_to_end(&mut start)
        .map_err(|error| PdfError::reading(&error))?;
    Ok(start.starts_with(JPEG) || start.starts_with(PNG))
}

/// Writes one document with these pages, and tells what was lost on the way.
pub(super) fn join(
    cx: &mut RunCx,
    sources: &[Source],
    pages: &[PageRef],
    configure: impl FnOnce(&mut QPdfWriter),
) -> Result<PathBuf, PdfError> {
    let result = assemble(sources, pages)?;
    let used: BTreeSet<u32> = pages.iter().map(|page| page.source).collect();
    for source in used {
        cx.notice_rebuilt(sources[source as usize].pdf());
    }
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
