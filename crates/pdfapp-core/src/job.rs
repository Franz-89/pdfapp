//! What goes into a job and what comes out of it.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::catalog::ToolId;
use crate::error::PdfError;
use crate::notice::Notice;
use crate::options::Options;

/// A password. It cannot be printed or serialized by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The password itself. Never log it or put it in an error.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputFile {
    pub path: PathBuf,
    /// Only for protected files. It is ignored when the file opens without one.
    pub password: Option<Secret>,
}

impl InputFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            password: None,
        }
    }

    pub fn with_password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(Secret::new(password));
        self
    }
}

#[derive(Clone, Debug)]
pub struct JobSpec {
    pub tool: ToolId,
    pub inputs: Vec<InputFile>,
    pub options: Options,
    /// The folder for the results. Without it, they go next to each original.
    pub dest: Option<PathBuf>,
}

/// Events arrive one at a time, from a thread of the engine. `Finished` is always the last,
/// and always arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobEvent {
    /// How far the whole job is. `done` only grows, `total` never changes.
    Progress { done: u32, total: u32 },
    /// A file is done, or has failed. Files left out by a cancellation have no outcome.
    File(FileOutcome),
    /// `cancelled` is true when some file was left out.
    Finished { cancelled: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileOutcome {
    pub inputs: Vec<PathBuf>,
    /// Empty when it failed, and when there was nothing to do (see [`Notice::AlreadySmall`]).
    pub outputs: Vec<PathBuf>,
    pub error: Option<PdfError>,
    pub notices: Vec<Notice>,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// What can be known about a PDF without processing it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocInfo {
    /// The size of each page as displayed, so after its rotation. Never empty.
    pub pages: Vec<PageSize>,
    /// Protected in any way, even if it opens without a password.
    pub encrypted: bool,
    /// Printing, copying or changing is not allowed without the owner password.
    pub restricted: bool,
    /// Something is broken and was repaired while reading: pages or content may be missing.
    pub damaged: bool,
    pub signed: bool,
    /// Declares itself PDF/A.
    pub pdfa: bool,
    /// Has accessibility tags.
    pub tagged: bool,
    /// A form whose pages only Adobe Acrobat makes: what is in the file is a sheet that says so. The tools
    /// that take its pages refuse it with [`ErrorCode::UnsupportedForm`](crate::ErrorCode::UnsupportedForm).
    #[serde(default)]
    pub needs_adobe: bool,
}

impl DocInfo {
    pub fn page_count(&self) -> u32 {
        self.pages.len() as u32
    }
}

/// In points, 1/72 of an inch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// An image with 4 bytes per pixel, RGBA, rows from the top without padding.
#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitmap({}x{})", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_can_be_logged_without_its_passwords() {
        let spec = JobSpec {
            tool: ToolId::Protect,
            inputs: vec![InputFile::new("a.pdf").with_password("old-secret")],
            options: Options::new().with("new-password", Secret::new("new-secret")),
            dest: None,
        };
        let logged = format!("{spec:?}");
        assert!(
            logged.contains("***") && !logged.contains("secret\""),
            "{logged}"
        );
        assert!(!logged.contains("old-secret") && !logged.contains("new-secret"));
    }
}
