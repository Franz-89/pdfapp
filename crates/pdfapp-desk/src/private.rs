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
        if !is_ours || !is_folder {
            continue;
        }
        #[cfg(target_os = "macos")]
        let is_abandoned = |folder: &Path| match process_in(&entry.file_name()) {
            Some(process) => !is_running(process),
            None => is_abandoned(folder),
        };
        if is_abandoned(&entry.path()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The Mac app once made these folders without a lock, with the number of its process in the name:
/// `pdfapp-private-4321-6F1C…`. One of those may still be open beside this program.
#[cfg(target_os = "macos")]
fn process_in(name: &std::ffi::OsStr) -> Option<rustix::process::Pid> {
    let (process, _) = name.to_str()?.strip_prefix(PREFIX)?.split_once('-')?;
    rustix::process::Pid::from_raw(process.parse().ok()?)
}

#[cfg(target_os = "macos")]
fn is_running(process: rustix::process::Pid) -> bool {
    // Any other answer, such as that it belongs to somebody else, means that it is there.
    rustix::process::test_kill_process(process) != Err(rustix::io::Errno::SRCH)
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

    /// They have no lock, and may be of a program that is still open.
    #[cfg(target_os = "macos")]
    #[test]
    fn folders_of_an_older_mac_app_are_removed_when_it_has_ended() {
        let parent = tempfile::tempdir().unwrap();
        let make = |process: u32, age: u64| {
            let name = format!("pdfapp-private-{process}-6F1C2B3A-{age}");
            let folder = parent.path().join(name);
            fs::create_dir(&folder).unwrap();
            let made = std::time::SystemTime::now() - Duration::from_secs(age);
            File::open(&folder).unwrap().set_modified(made).unwrap();
            folder
        };
        let mut other = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let (of_other, recent) = (make(other.id(), 9000), make(other.id(), 1));
        let of_the_system = make(1, 9000);
        // No process has a number this high.
        let of_nobody = [make(99_999_999, 9000), make(99_999_999, 1)];
        remove_abandoned(parent.path());
        assert!(
            of_other.exists() && recent.exists(),
            "it may have a document open"
        );
        assert!(of_the_system.exists(), "somebody else's is there too");
        assert!(of_nobody.iter().all(|folder| !folder.exists()));

        other.kill().unwrap();
        other.wait().unwrap();
        remove_abandoned(parent.path());
        assert!(!of_other.exists() && !recent.exists());
        assert!(of_the_system.exists());
    }
}
