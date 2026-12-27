//! Divides a PDF into several files.

use std::ops::RangeInclusive;

use pdfapp_core::{PdfError, Suffix, pages};

use super::extract::write_parts;
use crate::assemble::Source;
use crate::run::{Produced, RunCx, Tool};

pub struct Split;

impl Tool for Split {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let source = Source::open(cx.input())?;
        let count = source.page_count();
        let options = cx.options();
        let parts: Vec<RangeInclusive<u32>> = match options.text("mode") {
            "every" => {
                let size = options.int("every") as u32;
                (0..count)
                    .step_by(size as usize)
                    .map(|first| first..=first.saturating_add(size - 1).min(count - 1))
                    .collect()
            }
            _ => pages::parse_groups(options.text("ranges"), count)?,
        };
        let parts = parts
            .into_iter()
            .map(|part| {
                let suffix = Suffix::Range(part.start() + 1, part.end() + 1);
                (part.collect(), suffix)
            })
            .collect();
        write_parts(cx, source, parts)
    }
}
