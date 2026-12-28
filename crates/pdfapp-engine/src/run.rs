//! Running a tool on behalf of the core.

use std::cell::RefCell;
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;

use pdfapp_core::protocol::{ProducedFile, RunRequest};
use pdfapp_core::{InputFile, Notice, Options, PdfError, Suffix};
use qpdf::QPdf;

use crate::document::{self, Traits};
use crate::{damage, open, tools};

/// One of the tools of the catalogue.
pub trait Tool: Sync {
    /// Reads the inputs and writes the results in files from [`RunCx::temp_out`]. The core
    /// gives them their final names, or removes them after an error.
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError>;
}

/// A result file, still with its temporary name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Produced {
    pub temp: PathBuf,
    pub suffix: Suffix,
    /// Without the dot.
    pub ext: &'static str,
}

/// What a tool has to work with.
pub struct RunCx<'a> {
    request: &'a RunRequest,
    on_progress: &'a mut dyn FnMut(u32, u32),
    /// In a cell, so that reading an input does not need the whole context for itself.
    notices: RefCell<Vec<Notice>>,
    outputs: u32,
}

impl<'a> RunCx<'a> {
    /// The files, in the order chosen. There is exactly one when the tool is `PerFile`.
    pub fn inputs(&self) -> &'a [InputFile] {
        &self.request.inputs
    }

    /// The only file of a `PerFile` tool.
    pub fn input(&self) -> &'a InputFile {
        &self.request.inputs[0]
    }

    /// The options, already checked and with their defaults.
    pub fn options(&self) -> &'a Options {
        &self.request.options
    }

    /// The pages to work on, 0-based, when the document is divided among several workers; the
    /// others do the rest. `None` means the whole document. Only for tools with
    /// `parallel_pages` in the catalogue. Progress counts these pages only.
    pub fn page_span(&self) -> Option<Range<u32>> {
        self.request.pages.clone()
    }

    /// A new path for a result. The file does not exist yet. `ext` has no dot.
    pub fn temp_out(&mut self, ext: &str) -> PathBuf {
        let name = format!("{}{}.{ext}", self.request.temp_prefix, self.outputs);
        self.outputs += 1;
        self.request.temp_dir.join(name)
    }

    /// Tells how far the work is. Cheap enough to call for every page.
    pub fn progress(&mut self, done: u32, total: u32) {
        (self.on_progress)(done, total);
    }

    /// Tells the person something about the result. See [`Notice`].
    pub fn notice(&self, notice: Notice) {
        notice.merge_into(&mut self.notices.borrow_mut());
    }

    /// Opens an input as a document that can be changed. If it is damaged the person is told.
    /// An error says which input it is about.
    pub fn open(&self, index: usize) -> Result<QPdf, PdfError> {
        let input = &self.request.inputs[index];
        let opened = open::pdf_and_bytes(input).map_err(|error| error.at_input(index));
        let (pdf, bytes) = opened?;
        if damage::is_damaged(input, bytes.as_deref(), &pdf) {
            self.notice(Notice::OriginalDamaged);
        }
        Ok(pdf)
    }

    /// Opens an input that is not a PDF, for reading. For an error found later in its content,
    /// use [`PdfError::at_input`].
    pub fn file(&self, index: usize) -> Result<File, PdfError> {
        open::file(&self.request.inputs[index]).map_err(|error| error.at_input(index))
    }

    /// The notices for a tool that keeps the whole document and changes only a part of it: a
    /// signature stops being valid, the rest survives.
    pub fn notice_changed(&self, original: &QPdf) {
        let Traits { signed, .. } = document::traits(original);
        if signed {
            self.notice(Notice::SignatureInvalidated);
        }
    }

    /// The notices for a tool that builds a new document with pages of others.
    pub fn notice_rebuilt(&self, original: &QPdf) {
        let Traits { pdfa, tagged, .. } = document::traits(original);
        self.notice_changed(original);
        if pdfa {
            self.notice(Notice::PdfaLost);
        }
        if tagged {
            self.notice(Notice::TagsLost);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub files: Vec<Produced>,
    pub notices: Vec<Notice>,
}

impl Outcome {
    /// As the core wants them: with names instead of paths.
    pub fn produced_files(&self) -> Vec<ProducedFile> {
        self.files
            .iter()
            .map(|file| ProducedFile {
                temp_name: file
                    .temp
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                suffix: file.suffix.clone(),
                ext: file.ext.to_owned(),
            })
            .collect()
    }
}

/// Runs the tool of the request. The core makes sure that the files are the same before and
/// after: they are read more than once.
pub fn run(
    request: &RunRequest,
    on_progress: &mut dyn FnMut(u32, u32),
) -> Result<Outcome, PdfError> {
    let mut cx = RunCx {
        request,
        on_progress,
        notices: RefCell::default(),
        outputs: 0,
    };
    let files = tools::get(request.tool).run(&mut cx)?;
    Ok(Outcome {
        files,
        notices: cx.notices.into_inner(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_core::{ErrorCode, ToolId};

    #[test]
    fn an_error_says_which_input_it_is_about() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            InputFile::new(path)
        };
        let request = RunRequest {
            tool: ToolId::Merge,
            inputs: vec![
                file("a.pdf", &pdfapp_testkit::numbered(1)),
                file("b.pdf", b"not a pdf"),
                InputFile::new(folder.path().join("missing.png")),
            ],
            options: Options::new(),
            pages: None,
            temp_dir: folder.path().to_owned(),
            temp_prefix: String::new(),
        };
        let cx = RunCx {
            request: &request,
            on_progress: &mut |_, _| {},
            notices: RefCell::default(),
            outputs: 0,
        };
        assert!(cx.open(0).is_ok());
        let error = cx.open(1).unwrap_err();
        assert_eq!((error.code, error.input), (ErrorCode::NotAPdf, Some(1)));
        let error = cx.file(2).unwrap_err();
        assert_eq!(
            (error.code, error.input),
            (ErrorCode::FileNotFound, Some(2))
        );
        assert_eq!(error.at_input(0).input, Some(2), "the first answer stays");
    }
}
