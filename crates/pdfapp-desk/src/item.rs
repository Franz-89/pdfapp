//! The files on the desk: what is known of each, and how it is found out.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use pdfapp_core::{DocInfo, ErrorCode, InputFile, Lang, PageSize, PdfError, Secret};

use crate::private::PrivateFolder;
use crate::service::Service;
use crate::words::{counted, file_size, text};

/// A file on the desk: one that was added, or a result. It is never used again for another, and
/// the same file added twice has two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub u32);

/// How far the reading of a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Being opened for the first time.
    Checking,
    Ready,
    /// It needs its password.
    Locked,
    /// It could not be opened: [`FileView::caption`](crate::FileView) says why.
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum State {
    Checking,
    Pdf(Arc<DocInfo>),
    Image(PageSize),
    Locked,
    Failed(PdfError),
}

#[derive(Debug)]
pub(crate) struct Item {
    pub path: PathBuf,
    pub is_image: bool,
    pub bytes: u64,
    /// The image this document was made from, when the app made it to take its page.
    pub origin: Option<PathBuf>,
    /// Where that document is, for as long as it is needed.
    pub folder: Option<Arc<PrivateFolder>>,
    pub password: Option<Secret>,
    pub state: State,
    /// How the file was when it was opened.
    pub stamp: Option<Stamp>,
    /// Grows when the pictures drawn before are no longer to be shown.
    pub version: u32,
    /// Grows when an answer still to come is about something that is no longer so: the
    /// password was forgotten, or the file is being opened again.
    pub generation: u32,
    /// Why the last job failed on this file.
    pub job_failure: Option<String>,
}

impl Item {
    pub fn new(path: PathBuf, password: Option<Secret>) -> Item {
        Item {
            is_image: !is_pdf(&path),
            path,
            bytes: 0,
            origin: None,
            folder: None,
            password,
            state: State::Checking,
            stamp: None,
            version: 0,
            generation: 0,
            job_failure: None,
        }
    }

    pub fn input(&self) -> InputFile {
        InputFile {
            path: self.path.clone(),
            password: self.password.clone(),
        }
    }

    /// The name that people know. Only to be shown: it may not be exact.
    pub fn name(&self) -> String {
        display_name(self.origin.as_deref().unwrap_or(&self.path))
    }

    pub fn document(&self) -> Option<&DocInfo> {
        match &self.state {
            State::Pdf(document) => Some(document),
            _ => None,
        }
    }

    pub fn page_count(&self) -> Option<u32> {
        match &self.state {
            State::Pdf(document) => Some(document.page_count()),
            State::Image(_) => Some(1),
            _ => None,
        }
    }

    pub fn page_size(&self, page: u32) -> Option<PageSize> {
        match &self.state {
            State::Pdf(document) => document.pages.get(page as usize).copied(),
            State::Image(size) => (page == 0).then_some(*size),
            _ => None,
        }
    }

    pub fn is_failed(&self) -> bool {
        matches!(self.state, State::Failed(_))
    }

    /// What to know about it before working on it, in a word.
    pub fn mark(&self, lang: Lang) -> Option<String> {
        let document = self.document()?;
        let marks = [
            (document.damaged, "app.file.damaged"),
            (document.signed, "app.file.signed"),
        ];
        let words: Vec<String> = marks
            .iter()
            .filter(|(is_so, _)| *is_so)
            .map(|(_, key)| text(lang, key, &[]))
            .collect();
        (!words.is_empty()).then(|| words.join(" · "))
    }

    /// The line under the name. Empty while there is nothing to say.
    pub fn caption(&self, lang: Lang) -> String {
        match &self.state {
            State::Checking => String::new(),
            State::Locked => text(lang, "app.file.locked", &[]),
            State::Failed(error) => error.message(lang),
            State::Image(_) => file_size(lang, self.bytes),
            State::Pdf(document) => format!(
                "{} · {}",
                counted(lang, "app.pages", document.pages.len()),
                file_size(lang, self.bytes)
            ),
        }
    }
}

pub(crate) fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// The last part of a path, to be shown: it may not be exact. A whole disk has no last part.
pub(crate) fn display_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// What tells that a file is still the one that was opened: writing in it changes the date, and
/// another with the same name has another number, or was created at another time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    number: (u64, u64),
    size: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl Stamp {
    /// `None` when there is no file. Blocks.
    pub fn of(path: &Path) -> Option<Stamp> {
        path.metadata().ok().map(|file| Stamp::new(&file))
    }

    fn new(file: &Metadata) -> Stamp {
        #[cfg(unix)]
        let (number, created) = {
            use std::os::unix::fs::MetadataExt;
            ((file.dev(), file.ino()), None)
        };
        #[cfg(not(unix))]
        let (number, created) = ((0, 0), file.created().ok());
        Stamp {
            number,
            size: file.len(),
            modified: file.modified().ok(),
            created,
        }
    }
}

/// What is found by opening a file.
#[derive(Debug)]
pub(crate) struct Opened {
    pub stamp: Option<Stamp>,
    pub bytes: u64,
    pub state: State,
}

impl Opened {
    /// Opens the file to know what it is. Blocks.
    pub fn new(service: &dyn Service, input: &InputFile) -> Opened {
        // Before reading: a change during the reading must be noticed later.
        let stamp = Stamp::of(&input.path);
        let found = guarded(|| service.inspect(input));
        Opened {
            stamp,
            bytes: stamp.map_or(0, |stamp| stamp.size),
            state: match found {
                Ok(document) if is_pdf(&input.path) => State::Pdf(Arc::new(document)),
                Ok(document) => match document.pages.first() {
                    Some(&page) => State::Image(page),
                    None => State::Failed(PdfError::internal("an image without a page")),
                },
                Err(error) if is_about_password(&error) => State::Locked,
                Err(error) => State::Failed(error),
            },
        }
    }

    /// It could not even be tried.
    pub fn failed(error: PdfError) -> Opened {
        Opened {
            stamp: None,
            bytes: 0,
            state: State::Failed(error),
        }
    }
}

fn is_about_password(error: &PdfError) -> bool {
    matches!(
        error.code,
        ErrorCode::PasswordRequired | ErrorCode::WrongPassword
    )
}

/// A mistake of ours must not leave the desk waiting for ever for an answer.
pub(crate) fn guarded<T>(work: impl FnOnce() -> Result<T, PdfError>) -> Result<T, PdfError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(PdfError::internal("a panic away from the interface")))
}
