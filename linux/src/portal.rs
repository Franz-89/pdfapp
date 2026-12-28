//! Paths of the document portal turned back into real ones.
//!
//! Inside Flatpak the file chooser, drag and drop and "Open with" may give a file as
//! `/run/user/<uid>/doc/<id>/<name>`: a folder with that file alone, where no result can be
//! written. The portal tells where the file really is (`GetHostPaths`), and when the app can
//! reach it there that path is used. Otherwise the path stays as it was, and the person has to
//! say where to save.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use pdfapp_core::Sandbox;

/// The longest wait for the portal, and then for the disks, in milliseconds. The portal is on
/// this computer, and answers at once.
const PATIENCE: i32 = 2000;

/// Whether this is a path of the document portal, whose folder is not the one of the file.
pub fn is_document(path: &Path) -> bool {
    document(path, &glib::user_runtime_dir()).is_some()
}

/// The same files where they really are, for those the app can reach there. It asks nobody when
/// all of them are ordinary paths.
pub async fn real_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let runtime = glib::user_runtime_dir();
    let documents: Vec<_> = paths.iter().map(|path| document(path, &runtime)).collect();
    let mut ids: Vec<String> = documents
        .iter()
        .flatten()
        .map(|one| one.id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return paths;
    }
    let hosts = host_paths(ids).await.unwrap_or_default();
    let candidates: Vec<(PathBuf, Option<PathBuf>)> = paths
        .into_iter()
        .zip(documents)
        .map(|(path, document)| {
            let real = document.and_then(|one| Some(resolve(hosts.get(&one.id)?, &one.rest)));
            (path, real)
        })
        .collect();
    let pairs = candidates
        .iter()
        .filter_map(|(path, real)| Some((path.clone(), real.clone()?)));
    let reachable = reachable(pairs).await;
    candidates
        .into_iter()
        .map(|(path, real)| real.filter(|_| reachable.contains(&path)).unwrap_or(path))
        .collect()
}

/// Which of the portal's paths, the first of each pair, are the same file as the second, the
/// real one. Looking at a disk may take for ever, so the folders are looked at together, each on
/// its own, and one that does not answer in time counts as out of reach.
async fn reachable(pairs: impl Iterator<Item = (PathBuf, PathBuf)>) -> HashSet<PathBuf> {
    let mut folders: HashMap<Option<PathBuf>, Vec<(PathBuf, PathBuf)>> = HashMap::new();
    for (shown, real) in pairs {
        let folder = real.parent().map(Path::to_owned);
        folders.entry(folder).or_default().push((shown, real));
    }
    let looks: Vec<_> = folders
        .into_values()
        .map(|mut pairs| {
            gio::spawn_blocking(move || {
                let sandbox = Sandbox::of_this_program();
                pairs.retain(|(shown, real)| !sandbox.hides(real) && is_same_file(shown, real));
                pairs
            })
        })
        .collect();
    let end = Instant::now() + Duration::from_millis(PATIENCE as u64);
    let mut found = HashSet::new();
    for look in looks {
        let left = end.saturating_duration_since(Instant::now());
        if let Ok(Ok(pairs)) = glib::future_with_timeout(left, look).await {
            found.extend(pairs.into_iter().map(|(shown, _)| shown));
        }
    }
    found
}

/// Whether what the app sees at `real` is what the portal shows: something else may have the
/// same path. The portal gives the files numbers of its own, so size and time count too.
fn is_same_file(shown: &Path, real: &Path) -> bool {
    let (Ok(shown), Ok(real)) = (shown.metadata(), real.metadata()) else {
        return false;
    };
    let is_the_file = shown.dev() == real.dev() && shown.ino() == real.ino();
    let looks_like_it = shown.len() == real.len()
        && shown.mtime() == real.mtime()
        && shown.mtime_nsec() == real.mtime_nsec();
    shown.is_dir() == real.is_dir() && (is_the_file || looks_like_it)
}

struct Document {
    id: String,
    /// The path inside the document: its first part is the name of the file or folder given.
    rest: PathBuf,
}

/// `None` for any other path. The portal is seen in `/run/flatpak/doc` by the app and in
/// `/run/user/<uid>/doc` by the others, also through `by-app/<app>/`.
fn document(path: &Path, runtime: &Path) -> Option<Document> {
    let inside = path
        .strip_prefix("/run/flatpak/doc")
        .or_else(|_| path.strip_prefix(runtime.join("doc")))
        .ok()
        .or_else(|| {
            let mut parts = path.strip_prefix("/run/user").ok()?.components();
            let uid = parts.next()?.as_os_str().as_bytes();
            let is_doc = parts.next()?.as_os_str() == "doc";
            (is_doc && uid.iter().all(u8::is_ascii_digit)).then_some(parts.as_path())
        })?;
    let mut parts = inside.components().map(|part| match part {
        Component::Normal(name) => Some(name),
        _ => None,
    });
    let mut id = parts.next()??;
    if id == "by-app" {
        parts.next()??;
        id = parts.next()??;
    }
    let rest = parts.collect::<Option<PathBuf>>()?;
    let id = id.to_str()?.to_owned();
    (rest.components().next().is_some()).then_some(Document { id, rest })
}

/// `host` is the file or folder that was given, whose name is the first part of `rest`.
fn resolve(host: &Path, rest: &Path) -> PathBuf {
    let inside = rest.components().skip(1);
    inside.fold(host.to_owned(), |path, part| path.join(part))
}

async fn host_paths(ids: Vec<String>) -> Option<HashMap<String, PathBuf>> {
    let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let answer = bus
        .call_future(
            Some("org.freedesktop.portal.Documents"),
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
            "GetHostPaths",
            Some(&(ids,).to_variant()),
            Some(glib::VariantTy::new("(a{say})").ok()?),
            gio::DBusCallFlags::NONE,
            PATIENCE,
        )
        .await
        .ok()?;
    Some(read_answer(&answer))
}

fn read_answer(answer: &glib::Variant) -> HashMap<String, PathBuf> {
    answer
        .child_value(0)
        .iter()
        .filter_map(|entry| {
            let id = entry.child_value(0).str()?.to_owned();
            let path = entry.child_value(1);
            let path = path.fixed_array::<u8>().ok()?;
            // It ends with a zero, and it may not be UTF-8.
            let path = path.strip_suffix(&[0]).unwrap_or(path);
            (!path.is_empty()).then(|| (id, PathBuf::from(OsStr::from_bytes(path))))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(path: &str) -> Option<(String, PathBuf)> {
        document(Path::new(path), Path::new("/tmp/runtime")).map(|one| (one.id, one.rest))
    }

    #[test]
    fn the_places_of_the_portal_are_known() {
        for (path, id, rest) in [
            ("/run/flatpak/doc/ab12/a.pdf", "ab12", "a.pdf"),
            ("/run/user/1000/doc/ab12/a.pdf", "ab12", "a.pdf"),
            ("/tmp/runtime/doc/ab12/a.pdf", "ab12", "a.pdf"),
            (
                "/run/user/1000/doc/by-app/x.Y/ab12/d/a.pdf",
                "ab12",
                "d/a.pdf",
            ),
        ] {
            assert_eq!(parts(path), Some((id.into(), rest.into())), "{path}");
        }
    }

    #[test]
    fn other_paths_are_left_alone() {
        for path in [
            "/home/me/doc/ab12/a.pdf",
            "/run/flatpak/doc",
            "/run/flatpak/doc/ab12",
            "/run/user/me/doc/ab12/a.pdf",
            "/run/user/1000/docs/ab12/a.pdf",
            "/run/user/1000/doc/ab12/../../a.pdf",
        ] {
            assert_eq!(parts(path), None, "{path}");
        }
    }

    #[test]
    fn the_answer_may_hold_any_name() {
        let entry = |id: &str, path: &[u8]| (id.to_owned(), path.to_vec());
        let map: HashMap<String, Vec<u8>> =
            HashMap::from([entry("a", b"/home/me/caff\xe8.pdf\0"), entry("b", b"\0")]);
        let hosts = read_answer(&(map,).to_variant());
        assert_eq!(hosts.len(), 1);
        let real = resolve(&hosts["a"], Path::new("shown.pdf"));
        assert_eq!(real.as_os_str().as_bytes(), b"/home/me/caff\xe8.pdf");
        let inside = resolve(Path::new("/home/me/scans"), Path::new("scans/a/b.pdf"));
        assert_eq!(inside, Path::new("/home/me/scans/a/b.pdf"));
    }

    #[test]
    fn another_file_at_the_same_path_is_not_the_one_shown() {
        let folder = tempfile::tempdir().unwrap();
        let [shown, other, linked, copy] =
            ["shown", "other", "linked", "copy"].map(|name| folder.path().join(name));
        std::fs::write(&shown, "the file").unwrap();
        std::fs::write(&other, "an earlier result").unwrap();
        std::fs::hard_link(&shown, &linked).unwrap();
        // As the portal shows it: another number, the same size and time.
        std::fs::write(&copy, "the file").unwrap();
        let time = std::fs::metadata(&shown).unwrap().modified().unwrap();
        let file = std::fs::File::options().write(true).open(&copy).unwrap();
        file.set_modified(time).unwrap();
        assert!(is_same_file(&shown, &linked));
        assert!(is_same_file(&shown, &copy));
        assert!(!is_same_file(&shown, &other));
        assert!(!is_same_file(&shown, &folder.path().join("nothing")));
    }
}
