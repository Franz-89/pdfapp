//! What can go wrong, as a code that interfaces can react to.

use std::{fmt, io};

use serde::{Deserialize, Serialize};

use crate::texts::{self, Lang};

macro_rules! error_codes {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)*) => {
        /// The reason of a failure. The message for people is in [`texts::error`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum ErrorCode {
            $($(#[$doc])* #[serde(rename = $name)] $variant,)*
        }

        impl ErrorCode {
            pub const ALL: &'static [ErrorCode] = &[$(ErrorCode::$variant,)*];

            /// The stable name, used in `--json` and as the key of the message.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ErrorCode::$variant => $name,)*
                }
            }
        }
    };
}

error_codes! {
    // Input files.
    FileNotFound => "file-not-found",
    /// The file exists but the system does not let us read it.
    FileNotReadable => "file-not-readable",
    /// Another program keeps the file for itself, as some do on Windows.
    FileInUse => "file-in-use",
    FileNotVisible => "file-not-visible",
    /// Another program wrote in the file, or replaced it, while it was being used.
    FileChanged => "file-changed",
    NotAPdf => "not-a-pdf",
    DamagedPdf => "damaged-pdf",
    /// A valid PDF that uses something we cannot handle, such as certificate encryption.
    UnsupportedPdf => "unsupported-pdf",
    /// The pages only say to use Adobe Reader, which makes the real ones from an XFA form.
    UnsupportedForm => "unsupported-form",
    /// The document has no pages.
    EmptyPdf => "empty-pdf",
    UnsupportedImage => "unsupported-image",
    DamagedImage => "damaged-image",
    /// The file is protected and no password was given.
    PasswordRequired => "password-required",
    WrongPassword => "wrong-password",
    /// Asked to protect a file that already has a password.
    AlreadyProtected => "already-protected",
    /// A new password that the encryption would cut.
    PasswordTooLong => "password-too-long",
    /// Only the attached files are encrypted, which cannot be handled without the password.
    AttachmentsEncrypted => "attachments-encrypted",
    /// Asked to remove a protection that is not there.
    NotProtected => "not-protected",
    /// Repair found no page to save.
    NothingToRecover => "nothing-to-recover",
    /// Asked to extract the images of a document that has none.
    NoImages => "no-images",

    // The request.
    TooFewFiles => "too-few-files",
    TooManyFiles => "too-many-files",
    /// The system does not let the worker keep so many files open.
    TooManyOpenFiles => "too-many-open-files",
    UnknownTool => "unknown-tool",
    UnknownOption => "unknown-option",
    MissingOption => "missing-option",
    InvalidOption => "invalid-option",
    /// Not a list of pages at all, such as `1,,2`.
    PageRangeSyntax => "page-range-syntax",
    /// An interval written backwards, such as `8-3`.
    PageRangeReversed => "page-range-reversed",
    /// A page that the document does not have, or page 0.
    PageOutOfRange => "page-out-of-range",
    /// The same for an object to add, with its number in the list.
    ObjectPageOutOfRange => "object-page-out-of-range",
    /// The content of a page is broken in a way that would hide what is added to it.
    PageNotEditable => "page-not-editable",
    /// A text to add has characters that the included fonts do not. They are only in the
    /// values for the message, which is for the person who wrote them: never in the detail.
    MissingCharacters => "missing-characters",
    /// Characters that are read from right to left, in a line that goes the other way. They are only in
    /// the values, as for the ones above.
    CannotWriteInLine => "cannot-write-in-line",
    /// A change of what is already on a page that would hide a letter, or move something else.
    ChangeNotPossible => "change-not-possible",

    // Writing the result.
    DestinationNotFound => "destination-not-found",
    DestinationNotWritable => "destination-not-writable",
    DestinationNotVisible => "destination-not-visible",
    DiskFull => "disk-full",
    WriteFailed => "write-failed",

    // The program itself.
    /// The tool is in the catalogue but not written yet.
    NotImplemented => "not-implemented",
    /// The worker program is missing or cannot start.
    WorkerUnavailable => "worker-unavailable",
    /// The worker died while it was working on the file.
    WorkerCrashed => "worker-crashed",
    TimedOut => "timed-out",
    /// A page that was not drawn in the time a job gives to each one.
    PageTimedOut => "page-timed-out",
    /// The PDFium library is missing or cannot be loaded.
    RendererUnavailable => "renderer-unavailable",
    /// An included font that is beside the program is missing, or is not the right file.
    FontsUnavailable => "fonts-unavailable",
    RenderFailed => "render-failed",
    OutOfMemory => "out-of-memory",
    /// A bug.
    Internal => "internal",
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A failure. People read [`PdfError::message`]; `detail` is for developers.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfError {
    pub code: ErrorCode,
    /// Technical explanation in English. It must never contain a password.
    pub detail: String,
    /// Values for the `{0}`, `{1}` in the message, such as the page that does not exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Which input file it is about, as an index in [`FileOutcome::inputs`]. For the tools that
    /// use several files together; `None` when it is about none of them or is not known.
    ///
    /// [`FileOutcome::inputs`]: crate::FileOutcome::inputs
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u32>,
}

impl PdfError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            args: Vec::new(),
            input: None,
        }
    }

    /// Adds the next value for the message.
    pub fn arg(mut self, value: impl ToString) -> Self {
        self.args.push(value.to_string());
        self
    }

    /// Tells which input file the error is about, unless it is already known.
    pub fn at_input(mut self, index: usize) -> Self {
        self.input = self.input.or(u32::try_from(index).ok());
        self
    }

    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, detail)
    }

    /// An error while opening or reading an input file.
    pub fn reading(error: &io::Error) -> Self {
        let code = match error.kind() {
            _ if too_many_open(error) => ErrorCode::TooManyOpenFiles,
            _ if in_use(error) => ErrorCode::FileInUse,
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => ErrorCode::FileNotFound,
            io::ErrorKind::OutOfMemory => ErrorCode::OutOfMemory,
            _ => ErrorCode::FileNotReadable,
        };
        Self::new(code, error.to_string())
    }

    /// An error while writing in the destination folder.
    pub fn writing(error: &io::Error) -> Self {
        let code = match error.kind() {
            _ if too_many_open(error) => ErrorCode::TooManyOpenFiles,
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
                ErrorCode::DestinationNotFound
            }
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                ErrorCode::DestinationNotWritable
            }
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => ErrorCode::DiskFull,
            _ => ErrorCode::WriteFailed,
        };
        Self::new(code, error.to_string())
    }

    /// What to tell people.
    pub fn message(&self, lang: Lang) -> String {
        texts::error(lang, self)
    }
}

impl From<pdfapp_page::FontUnavailable> for PdfError {
    fn from(error: pdfapp_page::FontUnavailable) -> Self {
        Self::new(ErrorCode::FontsUnavailable, error.to_string())
    }
}

/// Like the derived one, without the letters that a person wrote on a page: this ends up in logs.
impl fmt::Debug for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("PdfError");
        shown
            .field("code", &self.code)
            .field("detail", &self.detail);
        let has_text = [ErrorCode::MissingCharacters, ErrorCode::CannotWriteInLine];
        if !has_text.contains(&self.code) {
            shown.field("args", &self.args);
        }
        shown.field("input", &self.input).finish()
    }
}

/// The standard library has no name for this error.
fn too_many_open(error: &io::Error) -> bool {
    // Of this process, or of the whole system. The numbers are the same on every Unix we use.
    const UNIX: [i32; 2] = [24, 23];
    const WINDOWS: [i32; 1] = [4];
    error.raw_os_error().is_some_and(|code| {
        if cfg!(windows) {
            WINDOWS.contains(&code)
        } else {
            UNIX.contains(&code)
        }
    })
}

/// Windows lets a program keep a file, or a part of it, for itself.
fn in_use(error: &io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    let code = error.raw_os_error();
    cfg!(windows) && matches!(code, Some(SHARING_VIOLATION | LOCK_VIOLATION))
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for PdfError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_errors_say_what_is_wrong_with_the_destination() {
        for (kind, code) in [
            (
                io::ErrorKind::PermissionDenied,
                ErrorCode::DestinationNotWritable,
            ),
            (
                io::ErrorKind::ReadOnlyFilesystem,
                ErrorCode::DestinationNotWritable,
            ),
            (io::ErrorKind::NotFound, ErrorCode::DestinationNotFound),
            (io::ErrorKind::StorageFull, ErrorCode::DiskFull),
            (io::ErrorKind::QuotaExceeded, ErrorCode::DiskFull),
            (io::ErrorKind::Other, ErrorCode::WriteFailed),
        ] {
            assert_eq!(PdfError::writing(&kind.into()).code, code, "{kind:?}");
        }
    }

    #[test]
    fn too_many_open_files_are_not_a_missing_permission() {
        let error = io::Error::from_raw_os_error(if cfg!(windows) { 4 } else { 24 });
        assert_eq!(PdfError::reading(&error).code, ErrorCode::TooManyOpenFiles);
        assert_eq!(PdfError::writing(&error).code, ErrorCode::TooManyOpenFiles);
    }

    #[test]
    fn a_file_kept_by_another_program_is_not_a_missing_permission() {
        for number in [32, 33] {
            let code = PdfError::reading(&io::Error::from_raw_os_error(number)).code;
            assert_eq!(
                code == ErrorCode::FileInUse,
                cfg!(windows),
                "{number}: {code}"
            );
        }
    }

    #[test]
    fn code_names_survive_json() {
        for &code in ErrorCode::ALL {
            let json = serde_json::to_string(&code).unwrap();
            assert_eq!(json, format!("\"{code}\""));
            assert_eq!(serde_json::from_str::<ErrorCode>(&json).unwrap(), code);
        }
    }
}
