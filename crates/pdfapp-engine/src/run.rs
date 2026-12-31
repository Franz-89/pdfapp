//! Running a tool on behalf of the core.

use std::cell::RefCell;
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;

use pdfapp_core::protocol::{ProducedFile, RunRequest};
use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Suffix};
use qpdf::QPdf;

use crate::document::{self, Traits};
use crate::render::{self, Reading};
use crate::{open, tools};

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
    /// How many pages a PDF must have after what was asked: [`run`] counts them in the file.
    pub pages: Option<u32>,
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
        let opened = open::whole(input).map_err(|error| error.at_input(index))?;
        if opened.damaged {
            self.notice(Notice::OriginalDamaged);
        }
        Ok(opened.pdf)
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
    run_tool(tools::get(request.tool), request, on_progress)
}

fn run_tool(
    tool: &dyn Tool,
    request: &RunRequest,
    on_progress: &mut dyn FnMut(u32, u32),
) -> Result<Outcome, PdfError> {
    let mut cx = RunCx {
        request,
        on_progress,
        notices: RefCell::default(),
        outputs: 0,
    };
    let files = tool.run(&mut cx)?;
    let mut protected = 0;
    for file in &files {
        if protected < MOST_PROTECTED {
            protected += u32::from(check_pages(request, file)?);
        }
    }
    Ok(Outcome {
        files,
        notices: cx.notices.into_inner(),
    })
}

/// Checking a password is slow on purpose: of a protected document divided in more parts than these,
/// the others are not read back.
const MOST_PROTECTED: u32 = 10;

/// Fails for a result that has not the pages it should have: nobody would look for a missing one.
/// Tells whether it is protected.
fn check_pages(request: &RunRequest, file: &Produced) -> Result<bool, PdfError> {
    let Some(expected) = file.pages else {
        return Ok(false);
    };
    let result = InputFile::new(&file.temp);
    // The new password, or the one of an original, which a result can keep.
    let old = request.inputs.iter().map(|input| &input.password);
    let mut passwords = request
        .options
        .password("new-password")
        .into_iter()
        .chain(old.flatten())
        .map(|password| result.clone().with_password(password.reveal()));
    let mut opened = passwords.next().unwrap_or(result.clone());
    let mut found = open::listed_pages(&opened);
    for other in passwords {
        let is_wrong = |error: &PdfError| error.code == ErrorCode::WrongPassword;
        if !found.as_ref().is_err_and(is_wrong) {
            break;
        }
        found = open::listed_pages(&other);
        opened = other;
    }
    match found {
        Ok((Some(pages), protected)) if pages == expected => Ok(protected),
        Ok((Some(pages), _)) => {
            let detail = format!("the result has {pages} pages, not {expected}");
            Err(PdfError::new(ErrorCode::Internal, detail))
        }
        // What only qpdf does not like is not refused: the person would have nothing.
        _ if shown_pages(&opened) == Some(expected) => Ok(false),
        Ok((None, _)) => {
            let detail = format!("not every program finds {expected} pages in the result");
            Err(PdfError::new(ErrorCode::Internal, detail))
        }
        Err(error) => Err(error),
    }
}

/// How many pages PDFium finds. `None` when it cannot open the file, or is not there.
fn shown_pages(input: &InputFile) -> Option<u32> {
    let document = render::load(input, Reading::AsItIs).ok()?;
    Some(document.pages().len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_core::ToolId;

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

    #[test]
    fn a_result_without_one_of_its_pages_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let temp = folder.path().join("0.pdf");
        let secret = pdfapp_testkit::encrypt(
            &pdfapp_testkit::numbered(3),
            "user",
            "owner",
            pdfapp_testkit::Permissions::All,
        );
        let request = |password: Option<&str>| {
            let input = InputFile::new(folder.path().join("a.pdf"));
            RunRequest {
                tool: ToolId::Rotate,
                inputs: vec![match password {
                    Some(password) => input.with_password(password),
                    None => input,
                }],
                options: Options::new(),
                pages: None,
                temp_dir: folder.path().to_owned(),
                temp_prefix: String::new(),
            }
        };
        let checked = |bytes: &[u8], pages, password| {
            std::fs::write(&temp, bytes).unwrap();
            let file = Produced {
                temp: temp.clone(),
                suffix: Suffix::Tool,
                ext: "pdf",
                pages,
            };
            check_pages(&request(password), &file).map_err(|error| error.code)
        };
        let three = pdfapp_testkit::numbered(3);
        assert_eq!(checked(&three, Some(3), None), Ok(false));
        assert_eq!(checked(&three, Some(4), None), Err(ErrorCode::Internal));
        assert_eq!(checked(&three, Some(2), None), Err(ErrorCode::Internal));
        assert_eq!(checked(b"a picture", None, None), Ok(false));
        assert_eq!(checked(&secret, Some(3), Some("user")), Ok(true));
        assert_eq!(
            checked(&secret, Some(4), Some("user")),
            Err(ErrorCode::Internal)
        );
        // Other programs would show two pages.
        let text = String::from_utf8_lossy(&three).replace("/Count 3", "/Count 2");
        assert_eq!(
            checked(text.as_bytes(), Some(3), None),
            Err(ErrorCode::Internal)
        );
    }

    /// A tool that says how many pages its results must have, and writes these.
    struct Writes(Vec<(Vec<u8>, u32)>);

    impl Tool for Writes {
        fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
            let write = |(bytes, pages): &(Vec<u8>, u32)| {
                let temp = cx.temp_out("pdf");
                std::fs::write(&temp, bytes).unwrap();
                Produced {
                    temp,
                    suffix: Suffix::Tool,
                    ext: "pdf",
                    pages: Some(*pages),
                }
            };
            Ok(self.0.iter().map(write).collect())
        }
    }

    #[test]
    fn every_result_of_a_tool_is_counted() {
        let folder = tempfile::tempdir().unwrap();
        let ran = |results: Vec<(Vec<u8>, u32)>, passwords: &[Option<&str>]| {
            let input = |password: &Option<&str>| {
                let input = InputFile::new(folder.path().join("a.pdf"));
                match password {
                    Some(password) => input.with_password(*password),
                    None => input,
                }
            };
            let request = RunRequest {
                tool: ToolId::Merge,
                inputs: passwords.iter().map(input).collect(),
                options: Options::new(),
                pages: None,
                temp_dir: folder.path().to_owned(),
                temp_prefix: String::new(),
            };
            let outcome = run_tool(&Writes(results), &request, &mut |_, _| {});
            outcome.map(drop).map_err(|error| error.code)
        };
        let two = || pdfapp_testkit::numbered(2);
        let secret = || {
            let all = pdfapp_testkit::Permissions::All;
            pdfapp_testkit::encrypt(&two(), "user", "owner", all)
        };
        let wrong = Err(ErrorCode::Internal);
        assert_eq!(ran(vec![(two(), 2), (two(), 2)], &[None]), Ok(()));
        assert_eq!(ran(vec![(two(), 2), (two(), 3)], &[None]), wrong);
        let known = [Some("user")];
        assert_eq!(ran(vec![(secret(), 2), (secret(), 2)], &known), Ok(()));
        assert_eq!(ran(vec![(secret(), 2), (secret(), 3)], &known), wrong);
        // The result has the protection of any of the originals.
        let several = [None, Some("other"), Some("owner")];
        assert_eq!(ran(vec![(secret(), 2)], &several), Ok(()));
        assert_eq!(ran(vec![(secret(), 3)], &several), wrong);
        assert_eq!(
            ran(vec![(secret(), 2)], &[None]),
            Err(ErrorCode::PasswordRequired)
        );
    }

    /// The person would have nothing, and there is nothing wrong.
    #[test]
    fn a_result_that_only_qpdf_refuses_is_good() {
        let folder = tempfile::tempdir().unwrap();
        let mut raw = pdfapp_testkit::RawPdf::new();
        let mut node = raw.add("<< /Type /Page /MediaBox [0 0 200 200] >>");
        for _ in 0..150 {
            node = raw.add(format!("<< /Type /Pages /Kids [{node} 0 R] /Count 1 >>"));
        }
        let root = raw.add(format!("<< /Type /Catalog /Pages {node} 0 R >>"));
        let request = RunRequest {
            tool: ToolId::Rotate,
            inputs: vec![InputFile::new(folder.path().join("a.pdf"))],
            options: Options::new(),
            pages: None,
            temp_dir: folder.path().to_owned(),
            temp_prefix: String::new(),
        };
        let run = |pages| {
            let tool = Writes(vec![(raw.finish(root), pages)]);
            run_tool(&tool, &request, &mut |_, _| {}).map_err(|error| error.code)
        };
        assert!(run(1).is_ok());
        assert_eq!(run(2).unwrap_err(), ErrorCode::DamagedPdf);
    }
}
