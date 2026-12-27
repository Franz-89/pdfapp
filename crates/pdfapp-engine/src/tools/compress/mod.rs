//! Makes a PDF smaller: identical streams are shared, big images are resampled and encoded
//! again, the structure is written with object streams.
//!
//! Every step keeps the original bytes unless the new ones are smaller, and a result that is
//! not smaller than the file it comes from is thrown away.

mod content;
mod decode;
mod graph;
mod images;
mod usage;

use std::fs;

use pdfapp_core::{Notice, PdfError};
use qpdf::ObjectStreamMode;

use crate::run::{Produced, RunCx, Tool};
use crate::{document, save};

pub struct Compress;

/// How much to give up for a smaller file.
#[derive(Clone, Copy)]
struct Level {
    /// Images are not reduced below this, at the size at which they are drawn.
    dpi: f64,
    jpeg_quality: u8,
}

impl Level {
    fn from_option(name: &str) -> Level {
        // The design names the qualities 85, 75 and 55 of a common JPEG encoder. These are
        // the settings of ours that look the same, as measured with SSIM and SSIMULACRA2.
        let (dpi, jpeg_quality) = match name {
            "light" => (220.0, 88),
            "strong" => (100.0, 65),
            _ => (150.0, 80),
        };
        Level { dpi, jpeg_quality }
    }
}

impl Tool for Compress {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let level = Level::from_option(cx.options().text("level"));
        let pdf = cx.open(0)?;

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
        }])
    }
}
