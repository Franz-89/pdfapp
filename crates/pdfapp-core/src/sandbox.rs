//! What a sandbox such as Flatpak keeps to itself.
//!
//! A program in a Flatpak sees the files of the person, but some folders, such as `/dev/shm`, are
//! its own: what is written there never reaches the computer, and what is read there is not what
//! the person has at that path.

use std::path::{Component, Path, PathBuf};

/// Flatpak puts this in every sandbox, with the permissions of the app.
const INFO: &str = "/.flatpak-info";

/// The folders a sandbox replaces with its own.
const PRIVATE: &[&str] = &[
    "/app", "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/root", "/run",
    "/sbin", "/sys", "/tmp", "/usr", "/var",
];
/// Folders inside those that are still the ones of the computer: other disks, and homes on the
/// systems that keep them under `/var`.
const SHARED: &[&str] = &["/run/media", "/run/flatpak/doc", "/var/home", "/var/mnt"];

/// How the folders start that an app makes in the temporary folder for documents of its own.
/// They are not results for the person: it writes there also when nobody else would see them.
pub const OWN_PREFIX: &str = concat!("pdfapp", "-private-");

/// Which folders do not reach the computer. Without a sandbox there are none.
#[derive(Clone, Debug, Default)]
pub struct Sandbox {
    private: Vec<PathBuf>,
    shared: Vec<PathBuf>,
    /// Where the app's own folders are made.
    temporary: Option<PathBuf>,
}

impl Sandbox {
    /// `shared` are folders inside the private ones that are the same as outside.
    pub fn new(private: Vec<PathBuf>, shared: Vec<PathBuf>) -> Sandbox {
        Sandbox {
            private,
            shared,
            temporary: None,
        }
    }

    /// The one this program runs in, if any. Reads a file.
    pub fn of_this_program() -> Sandbox {
        let Ok(info) = std::fs::read_to_string(INFO) else {
            return Sandbox::default();
        };
        let mut shared: Vec<PathBuf> = SHARED.iter().map(PathBuf::from).collect();
        // The document portal writes in the real folders.
        let runtime = std::env::var_os("XDG_RUNTIME_DIR");
        shared.extend(runtime.map(|folder| Path::new(&folder).join("doc")));
        shared.extend(granted(&info));
        Sandbox::new(PRIVATE.iter().map(PathBuf::from).collect(), shared)
            .with_own_folders_in(std::env::temp_dir())
    }

    /// The app's folders, named with [`OWN_PREFIX`], are made in `temporary`.
    pub fn with_own_folders_in(self, temporary: PathBuf) -> Sandbox {
        Sandbox {
            temporary: Some(temporary),
            ..self
        }
    }

    /// Whether this file or folder is one the sandbox keeps to itself, also through links.
    /// It looks at the disk: never on the thread of an interface.
    pub fn hides(&self, path: &Path) -> bool {
        if self.private.is_empty() {
            return false;
        }
        let path = real(path);
        if self.is_own(&path) {
            return false;
        }
        let deepest = |folders: &[PathBuf]| {
            let inside = folders.iter().filter(|folder| path.starts_with(folder));
            inside.map(|folder| folder.components().count()).max()
        };
        deepest(&self.private) > deepest(&self.shared)
    }

    fn is_own(&self, path: &Path) -> bool {
        let Some(temporary) = &self.temporary else {
            return false;
        };
        let inside = path.strip_prefix(real(temporary)).ok();
        let first = inside.and_then(|inside| inside.components().next());
        first.is_some_and(|first| {
            let name = first.as_os_str().to_string_lossy();
            name.starts_with(OWN_PREFIX)
        })
    }
}

/// The folders the permissions name by their path, such as `/tmp:ro`.
fn granted(info: &str) -> impl Iterator<Item = PathBuf> {
    info.lines()
        .filter_map(|line| line.strip_prefix("filesystems="))
        .flat_map(|list| list.split(';'))
        .filter(|one| one.starts_with('/'))
        .map(|one| {
            let folder = [":ro", ":rw", ":create"]
                .iter()
                .find_map(|end| one.strip_suffix(end));
            PathBuf::from(folder.unwrap_or(one))
        })
}

/// The absolute path without links, `.` or `..`, also when its end does not exist yet. An empty
/// path is the current folder.
fn real(path: &Path) -> PathBuf {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut real = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                real.pop();
            }
            part => {
                real.push(part);
                if let Ok(target) = real.canonicalize() {
                    real = target;
                }
            }
        }
    }
    real
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that stands for the computer, with the private folders given inside it.
    fn sandbox(root: &Path, private: &[&str], shared: &[&str]) -> Sandbox {
        let inside = |names: &[&str]| names.iter().map(|name| root.join(name)).collect();
        Sandbox::new(inside(private), inside(shared))
    }

    #[test]
    fn hides_what_is_in_a_private_folder_but_not_what_is_shared_in_it() {
        let folder = tempfile::tempdir().unwrap();
        // Without links in the way, such as that of the temporary folder of macOS.
        let root = folder.path().canonicalize().unwrap();
        let sandbox = sandbox(&root, &["tmp", "run"], &["run/media"]);
        for (path, is_hidden) in [
            ("tmp", true),
            ("tmp/new/a.pdf", true),
            ("tmpfiles/a.pdf", false),
            ("home/a.pdf", false),
            ("run/user", true),
            ("run/media/disk/a.pdf", false),
            ("home/../tmp/a.pdf", true),
        ] {
            assert_eq!(sandbox.hides(&root.join(path)), is_hidden, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_hide_where_it_goes() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("tmp")).unwrap();
        std::os::unix::fs::symlink(root.join("tmp"), root.join("link")).unwrap();
        let sandbox = sandbox(&root, &["tmp"], &[]);
        assert!(sandbox.hides(&root.join("link/a.pdf")));
    }

    #[test]
    fn the_apps_own_temporary_folders_are_always_written() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let sandbox = sandbox(&root, &["tmp"], &[]).with_own_folders_in(root.join("tmp"));
        let own = root.join("tmp").join(format!("{OWN_PREFIX}x/a.pdf"));
        assert!(!sandbox.hides(&own));
        assert!(sandbox.hides(&root.join("tmp/a.pdf")));
    }

    #[test]
    fn without_a_sandbox_nothing_is_hidden() {
        assert!(!Sandbox::default().hides(Path::new("/tmp/a.pdf")));
    }

    #[test]
    fn folders_granted_by_path_are_read_from_the_permissions() {
        let info = "[Context]\nshared=ipc;\nfilesystems=host;/tmp;/var/tmp:ro;xdg-run/x;!/srv;\n";
        let found: Vec<_> = granted(info).collect();
        assert_eq!(found, [Path::new("/tmp"), Path::new("/var/tmp")]);
    }
}
