//! Takes some pages out of a PDF.

use pdfapp_core::{PageRef, PdfError, Suffix, pages};

use crate::Notice;
use crate::assemble::{Losses, Source, assemble};
use crate::run::{Produced, RunCx, Tool};

pub struct Extract;

impl Tool for Extract {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let source = Source::open(cx, 0)?;
        let options = cx.options();
        let chosen = pages::parse_ranges(options.text("pages"), source.page_count())?;
        let parts = if options.flag("separate") {
            chosen
                .into_iter()
                .map(|page| (vec![page], Suffix::Page(page + 1)))
                .collect()
        } else {
            vec![(chosen, Suffix::Tool)]
        };
        write_parts(cx, source, parts)
    }
}

/// Writes one file for each list of pages of the same document. They have its protection.
pub(super) fn write_parts(
    cx: &mut RunCx,
    mut source: Source,
    parts: Vec<(Vec<u32>, Suffix)>,
) -> Result<Vec<Produced>, PdfError> {
    cx.notice_rebuilt(source.pdf());
    // They belong to the whole document, and may tell what is on the other pages.
    let attachments = source.leave_attachments();
    if attachments > 0 {
        cx.notice(Notice::AttachmentsRemoved(attachments));
    }
    let mut sources = [source];
    let total = parts.len() as u32;
    let mut losses = Losses::default();
    let mut files = Vec::with_capacity(parts.len());
    for (done, (pages, suffix)) in (1..).zip(parts) {
        let pages: Vec<PageRef> = pages
            .into_iter()
            .map(|page| PageRef {
                source: 0,
                page,
                rotate: 0,
            })
            .collect();
        let result = assemble(&mut sources, &pages)?;
        losses.add(&result);
        let temp = cx.temp_out("pdf");
        result.save(&temp, |_| {})?;
        for notice in result.notices {
            cx.notice(notice);
        }
        files.push(Produced {
            temp,
            suffix,
            ext: "pdf",
            pages: Some(pages.len() as u32),
        });
        cx.progress(done, total);
    }
    if let Some(notice) = losses.notice() {
        cx.notice(notice);
    }
    Ok(files)
}
