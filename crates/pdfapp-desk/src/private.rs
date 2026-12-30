//! Temporary folders for the documents that an app makes for itself.

use std::collections::BTreeSet;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use tempfile::TempDir;

const PREFIX: &str = pdfapp_core::OWN_PREFIX;
/// Locked for as long as the app that made the folder is running, even if it crashes.
const LOCK: &str = ".lock";

/// Those of this program.
static OPEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn open_folders() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A temporary folder that only this user can read, removed when nobody needs it any more.
///
/// If the app is closed by force the folder stays: [`remove_abandoned`] removes it at the next
/// launch. Making it and letting it go touch the disk: never on the thread of the interface.
#[derive(Debug)]
pub(crate) struct PrivateFolder {
    folder: Option<TempDir>,
    lock: Option<File>,
}

impl PrivateFolder {
    pub fn new() -> io::Result<PrivateFolder> {
        let mut builder = tempfile::Builder::new();
        // On Windows the place is already only for this user.
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700))
        };
        let folder = builder.prefix(PREFIX).tempdir()?;
        let lock = File::create(folder.path().join(LOCK))?;
        lock.lock()?;
        open_folders().insert(folder.path().to_owned());
        Ok(PrivateFolder {
            folder: Some(folder),
            lock: Some(lock),
        })
    }

    pub fn path(&self) -> &Path {
        self.folder.as_ref().map_or(Path::new(""), TempDir::path)
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        // Windows does not delete an open file.
        self.lock = None;
        open_folders().remove(self.path());
        self.folder = None;
    }
}

/// Removes every temporary folder of this program. To call last, when the app quits: the
/// system does not tell anybody else to let go of anything then.
pub fn remove_temporary_files() {
    for folder in std::mem::take(&mut *open_folders()) {
        let _ = fs::remove_dir_all(folder);
    }
}

/// Removes the folders left by a program that is no longer running.
pub(crate) fn remove_abandoned(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let is_ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        // Not a link: somebody else may have put it there.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_ours && is_folder && is_abandoned(&entry.path()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn is_abandoned(folder: &Path) -> bool {
    match File::open(folder.join(LOCK)) {
        // The lock goes with the file, closed here before removing the folder.
        Ok(lock) => !matches!(lock.try_lock(), Err(TryLockError::WouldBlock)),
        // It may be being made in this moment.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let made = folder.metadata().and_then(|folder| folder.modified());
            let age = made.ok().and_then(|made| made.elapsed().ok());
            age.is_some_and(|age| age > Duration::from_secs(3600))
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_goes_with_who_needs_it() {
        let folder = PrivateFolder::new().unwrap();
        let path = folder.path().to_owned();
        fs::write(path.join("a.pdf"), "x").unwrap();
        remove_abandoned(path.parent().unwrap());
        assert!(path.join("a.pdf").is_file(), "it is still needed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = path.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only for this user");
        }
        drop(folder);
        assert!(!path.exists());
        assert!(!open_folders().contains(&path));
    }

    #[test]
    fn folders_of_programs_that_are_gone_are_removed() {
        let parent = tempfile::tempdir().unwrap();
        let at = |name: &str| parent.path().join(name);
        for name in ["pdfapp-private-gone", "pdfapp-private-new", "other"] {
            fs::create_dir(at(name)).unwrap();
            fs::write(at(name).join("a.pdf"), "x").unwrap();
        }
        fs::write(at("pdfapp-private-gone").join(LOCK), "").unwrap();
        fs::write(at("other").join(LOCK), "").unwrap();
        remove_abandoned(parent.path());
        assert!(!at("pdfapp-private-gone").exists());
        assert!(at("pdfapp-private-new").exists(), "it may be being made");
        assert!(at("other").exists());
    }

    /// The Mac app once made them without a lock, with the number of its process in the name.
    #[cfg(unix)]
    #[test]
    fn folders_of_an_older_mac_app_are_removed() {
        let parent = tempfile::tempdir().unwrap();
        let old = parent.path().join("pdfapp-private-4321-6F1C2B3A");
        fs::create_dir(&old).unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(4000);
        File::open(&old).unwrap().set_modified(long_ago).unwrap();
        remove_abandoned(parent.path());
        assert!(!old.exists());
    }
}
