//! Runs a tool the way a worker does, but in this process.
#![allow(dead_code, reason = "each test file uses a part of it")]

pub mod read;

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use pdfapp_core::protocol::RunRequest;
use pdfapp_core::{InputFile, Notice, Options, PdfError, Suffix, ToolId};
use tempfile::TempDir;

/// The pixels of a page, 300 on the longest side.
pub fn draw(file: &InputFile, page: u32) -> Vec<u8> {
    let bitmap = pdfapp_engine::Renderer::new().render(file, page, 300);
    bitmap.unwrap().rgba
}

/// A folder with the input files, and one for the results.
pub struct Bench {
    folder: TempDir,
    results: TempDir,
}

/// What a tool did.
#[derive(Debug)]
pub struct Ran {
    pub files: Vec<(Suffix, PathBuf)>,
    pub notices: Vec<Notice>,
    pub progress: Vec<(u32, u32)>,
}

impl Ran {
    /// The path of the only result.
    #[track_caller]
    pub fn only(&self) -> &Path {
        assert_eq!(self.files.len(), 1, "{:?}", self.files);
        &self.files[0].1
    }
}

impl Bench {
    pub fn new() -> Bench {
        Bench {
            folder: tempfile::tempdir().unwrap(),
            results: tempfile::tempdir().unwrap(),
        }
    }

    /// Writes an input file.
    pub fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> InputFile {
        let path = self.folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        InputFile::new(path)
    }

    /// Runs a tool, checking the options first like the core does.
    pub fn run(
        &self,
        tool: ToolId,
        inputs: &[InputFile],
        options: Options,
    ) -> Result<Ran, PdfError> {
        self.run_span(tool, inputs, options, None)
    }

    /// Like [`Bench::run`], as if the pages were divided among several workers.
    pub fn run_span(
        &self,
        tool: ToolId,
        inputs: &[InputFile],
        options: Options,
        pages: Option<Range<u32>>,
    ) -> Result<Ran, PdfError> {
        let originals: Vec<_> = inputs
            .iter()
            .map(|file| fs::read(&file.path).ok())
            .collect();
        // Results of different runs do not mix.
        let runs = fs::read_dir(self.results.path()).unwrap().count();
        let temp_dir = self.results.path().join(runs.to_string());
        fs::create_dir(&temp_dir).unwrap();
        let request = RunRequest {
            tool,
            inputs: inputs.to_vec(),
            options: options.validated(tool.spec())?,
            pages,
            temp_dir: temp_dir.clone(),
            temp_prefix: "0-".into(),
        };

        let mut progress = Vec::new();
        let result = pdfapp_engine::run(&request, &mut |done, total| progress.push((done, total)));

        for (file, original) in inputs.iter().zip(originals) {
            assert_eq!(fs::read(&file.path).ok(), original, "the original changed");
        }
        let outcome = result?;
        for file in &outcome.files {
            assert_eq!(file.temp.parent(), Some(temp_dir.as_path()));
            assert!(file.temp.is_file(), "{file:?} was not written");
        }
        assert!(progress.iter().all(|(done, total)| done <= total));
        Ok(Ran {
            files: outcome
                .files
                .into_iter()
                .map(|file| (file.suffix, file.temp))
                .collect(),
            notices: outcome.notices,
            progress,
        })
    }
}
