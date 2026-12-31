//! Makes a PDF smaller: identical streams are shared, big images are resampled and encoded
//! again, the structure is written with object streams.
//!
//! Every step keeps the original bytes unless the new ones are smaller, and a result that is
//! not smaller than the file it comes from is thrown away.

pub(crate) mod content;
mod decode;
mod graph;
mod images;
mod jpeg;
mod usage;

use std::fs;

use pdfapp_core::{Notice, PdfError};
use qpdf::ObjectStreamMode;

use crate::run::{Produced, RunCx, Tool};
use crate::{document, save};
use jpeg::JpegWriter;

pub struct Compress;

/// How much to give up for a smaller file.
#[derive(Clone, Copy)]
struct Level {
    /// Images are not reduced below this, at the size at which they are drawn.
    dpi: f64,
    jpeg: &'static dyn JpegWriter,
}

impl Level {
    fn from_option(name: &str) -> Level {
        // Speed comes first, except when the smallest file is what was asked. The quality 67
        // of the slow encoder looks like the 55 of the fast one, as measured with SSIM.
        let (dpi, jpeg): (f64, &'static dyn JpegWriter) = match name {
            "light" => (220.0, &jpeg::Fast(85)),
            "strong" => (100.0, &jpeg::Smallest(67)),
            _ => (150.0, &jpeg::Fast(75)),
        };
        Level { dpi, jpeg }
    }
}

impl Tool for Compress {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let level = Level::from_option(cx.options().text("level"));
        let pdf = cx.open(0)?;
        let pages = document::page_count(&pdf)?;

        // Sharing comes first: a shared image is encoded once, for the largest of its uses.
        graph::share_identical_streams(&pdf)?;
        let streams = graph::streams(&pdf)?;
        let drawn = usage::drawn_sizes(&pdf)?;
        let images = images::recompress(&pdf, &streams, &drawn, level, &mut |done, total| {
            cx.progress(done, total)
        });
        images::deflate_again(&pdf, &streams, &images.replaced);
        if images.too_large > 0 {
            cx.notice(Notice::ImagesSkipped(images.too_large));
        }

        let traits = document::traits(&pdf);
        let temp = cx.temp_out("pdf");
        save::save_with(&pdf, &temp, |writer| {
            // The first PDF/A standard forbids object streams: leave such a file as it is.
            writer.object_stream_mode(if traits.pdfa {
                ObjectStreamMode::Preserve
            } else {
                ObjectStreamMode::Generate
            });
        })?;

        let size = |path| fs::metadata(path).map(|data| data.len());
        let before = size(&cx.input().path).map_err(|error| PdfError::reading(&error))?;
        let after = size(&temp).map_err(|error| PdfError::writing(&error))?;
        if after >= before {
            fs::remove_file(&temp).map_err(|error| PdfError::writing(&error))?;
            cx.notice(Notice::AlreadySmall);
            return Ok(Vec::new());
        }
        cx.notice_changed(&pdf);
        Ok(vec![Produced {
            temp,
            suffix: pdfapp_core::Suffix::Tool,
            ext: "pdf",
            pages: Some(pages),
        }])
    }
}
