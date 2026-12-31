//! Builds a PDF from a list of pages, possibly of several files.

use std::collections::BTreeSet;

use pdfapp_core::{PdfError, Suffix};

use super::merge::join;
use crate::assemble::{Protection, Source};
use crate::run::{Produced, RunCx, Tool};

pub struct Organize;

impl Tool for Organize {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let pages = cx.options().pages("pages");
        let mut sources = Vec::new();
        for index in 0..cx.inputs().len() {
            sources.push(Source::open(cx, index)?);
        }
        // The result has the protection of the first file it takes pages from.
        let used: BTreeSet<usize> = pages.iter().map(|page| page.source as usize).collect();
        let used: Vec<usize> = used
            .into_iter()
            .filter(|&index| index < sources.len())
            .collect();
        let protections: Vec<Protection> = used
            .iter()
            .map(|&index| Protection::of(&cx.inputs()[index], sources[index].pdf()))
            .collect();
        for protection in &protections {
            if let Some(notice) = protection.lost_in(protections[0]) {
                cx.notice(notice);
            }
        }
        let temp = join(cx, &mut sources, pages, |_| {})?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(pages.len() as u32),
        }])
    }
}
