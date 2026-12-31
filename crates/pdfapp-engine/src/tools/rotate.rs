//! Turns pages clockwise.

use std::collections::BTreeSet;

use pdfapp_core::{PdfError, Suffix, pages};

use crate::run::{Produced, RunCx, Tool};
use crate::{document, save};

pub struct Rotate;

impl Tool for Rotate {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let options = cx.options();
        let angle: u16 = options
            .text("angle")
            .parse()
            .expect("the catalogue has only numbers");

        let pdf = cx.open(0)?;
        let all = document::pages(&pdf)?;
        // A page written twice, as in "1-3,2", turns once.
        let chosen: BTreeSet<u32> = pages::parse_ranges(options.text("pages"), all.len() as u32)?
            .into_iter()
            .collect();
        let total = chosen.len() as u32;
        for (done, page) in (1..).zip(chosen) {
            document::rotate(&pdf, &all[page as usize], angle);
            cx.progress(done, total);
        }
        cx.notice_changed(&pdf);

        let temp = cx.temp_out("pdf");
        save::save(&pdf, &temp)?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(all.len() as u32),
        }])
    }
}
