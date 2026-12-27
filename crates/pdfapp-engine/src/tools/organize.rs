//! Builds a PDF from a list of pages, possibly of several files.

use std::collections::BTreeSet;

use pdfapp_core::{PdfError, Suffix};

use super::merge::{join, naming};
use crate::assemble::{Source, lost_protection};
use crate::run::{Produced, RunCx, Tool};

pub struct Organize;

impl Tool for Organize {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let pages = cx.options().pages("pages");
        let mut sources = Vec::new();
        for input in cx.inputs() {
            sources.push(Source::open(input).map_err(naming(input))?);
        }
        // The result has the protection of the first file it takes pages from.
        let used: BTreeSet<usize> = pages.iter().map(|page| page.source as usize).collect();
        let used: Vec<usize> = used
            .into_iter()
            .filter(|&index| index < sources.len())
            .collect();
        if let Some(&first) = used.first()
            && !sources[first].pdf().is_encrypted()
        {
            for &index in &used {
                if let Some(notice) = lost_protection(&cx.inputs()[index], sources[index].pdf()) {
                    cx.notice(notice);
                }
            }
        }
        let temp = join(cx, &sources, pages, |_| {})?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
        }])
    }
}
