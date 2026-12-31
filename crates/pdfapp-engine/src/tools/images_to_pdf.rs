//! One PDF with a page for each image, in the order given.

use pdfapp_core::{PdfError, Suffix};
use qpdf::{QPdf, StreamDataMode};

use crate::images::{self, Layout};
use crate::run::{Produced, RunCx, Tool};
use crate::save;

pub struct ImagesToPdf;

impl Tool for ImagesToPdf {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let layout = Layout::from_options(cx.options());
        let inputs = cx.inputs();
        let total = inputs.len() as u32;
        let pdf = QPdf::empty();
        for index in 0..inputs.len() {
            images::add_opened_image_page(&pdf, cx.file(index)?, &layout)
                .map_err(|error| error.at_input(index))?;
            cx.progress(index as u32 + 1, total);
        }
        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            // The pixels are already compressed; 16 bits and transparency need 1.5.
            writer
                .stream_data_mode(StreamDataMode::Preserve)
                .minimum_pdf_version("1.5");
        })?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
            pages: Some(total),
        }])
    }
}
