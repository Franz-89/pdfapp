//! Noticing that a file is no longer the one that was opened.

use std::fs::Metadata;
use std::path::Path;
use std::time::SystemTime;

/// What tells that a file is still the one that was opened: writing in it changes the date, and
/// another with the same name has another number, or was created at another time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    number: (u64, u64),
    pub size: u64,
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
