//! Names of the result files, and moving them into place without overwriting anything.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::ToolId;
use crate::texts::{self, Lang};

/// What distinguishes a result from its original: `contract-<suffix>.pdf`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Suffix {
    /// The word for what the tool did, such as "rotated".
    Tool,
    /// One page, counting from 1.
    Page(u32),
    /// From the first page to the last, counting from 1.
    Range(u32, u32),
    /// The n-th image found in the document, counting from 1.
    Image(u32),
    /// Used as it is, after removing what cannot be in a file name.
    Named(String),
}

/// Longest name we write, extension excluded, in bytes. Most systems stop at 255 for the whole
/// name; this leaves room for ` (2)` and the extension.
const MAX_STEM: usize = 230;

/// The names, without extension, for the results that come from one original.
pub fn result_stems(
    original: &Path,
    tool: ToolId,
    suffixes: &[Suffix],
    lang: Lang,
) -> Vec<OsString> {
    let stem = original.file_stem().unwrap_or(OsStr::new("pdf"));
    // Page 2 must come before page 10 in a folder sorted by name.
    let widest = |number: fn(&Suffix) -> Option<u32>| {
        let largest = suffixes.iter().filter_map(number).max().unwrap_or(0);
        largest.to_string().len()
    };
    let pages = widest(|suffix| match suffix {
        Suffix::Page(n) | Suffix::Range(_, n) => Some(*n),
        _ => None,
    });
    let images = widest(|suffix| match suffix {
        Suffix::Image(n) => Some(*n),
        _ => None,
    });

    suffixes
        .iter()
        .map(|suffix| {
            let word = |key| texts::get(lang, key);
            let suffix = match suffix {
                Suffix::Tool => texts::tool_suffix(lang, tool).to_owned(),
                Suffix::Page(n) => format!("{}-{n:0pages$}", word("file.page")),
                Suffix::Range(a, b) if a == b => format!("{}-{a:0pages$}", word("file.page")),
                Suffix::Range(a, b) => {
                    format!("{}-{a:0pages$}-{b:0pages$}", word("file.pages"))
                }
                Suffix::Image(n) => format!("{}-{n:0images$}", word("file.image")),
                Suffix::Named(name) => safe_name(name),
            };
            join_stem(stem, &suffix)
        })
        .collect()
}

fn join_stem(stem: &OsStr, suffix: &str) -> OsString {
    let room = MAX_STEM.saturating_sub(suffix.len() + 1);
    let mut name = if stem.len() <= room {
        stem.to_owned()
    } else {
        let text = stem.to_string_lossy();
        let mut end = room;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        OsString::from(&text[..end])
    };
    name.push("-");
    name.push(suffix);
    name
}

/// Replaces what some system refuses in a file name. The text can come from a document.
fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(60)
        .collect();
    let clean = clean.trim_matches([' ', '.']);
    if clean.is_empty() {
        "_".to_owned()
    } else {
        clean.to_owned()
    }
}

/// Moves `temp` to `folder/stem.ext`, or `stem (2).ext`, `stem (3).ext` and so on when the
/// name is taken. It never replaces an existing file, not even one that appears meanwhile.
/// `temp` must be on the same disk.
pub fn publish(temp: &Path, folder: &Path, stem: &OsStr, ext: &str) -> io::Result<PathBuf> {
    for number in 1..=9999 {
        let mut name = stem.to_owned();
        if number > 1 {
            name.push(format!(" ({number})"));
        }
        name.push(".");
        name.push(ext);
        let target = folder.join(name);
        match move_to_new(temp, &target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            // Windows answers "access denied" when a folder has that name.
            Err(_) if target.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn move_to_new(temp: &Path, target: &Path) -> io::Result<()> {
    // A hard link fails if the name is taken, in one step. `rename` would replace the file.
    match fs::hard_link(temp, target) {
        Ok(()) => {
            // The temporary folder is about to be removed anyway.
            let _ = fs::remove_file(temp);
            return Ok(());
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        // exFAT and some network disks have no hard links.
        Err(_) => {}
    }
    move_over_placeholder(temp, target)
}

/// Takes the name with an empty file, which also fails if the name is taken, and then replaces
/// that file, which is ours.
fn move_over_placeholder(temp: &Path, target: &Path) -> io::Result<()> {
    drop(File::create_new(target)?);
    fs::rename(temp, target).inspect_err(|_| {
        let _ = fs::remove_file(target);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stems(suffixes: &[Suffix], lang: Lang) -> Vec<String> {
        result_stems(
            Path::new("/x/contratto.pdf"),
            ToolId::Rotate,
            suffixes,
            lang,
        )
        .into_iter()
        .map(|stem| stem.into_string().unwrap())
        .collect()
    }

    #[test]
    fn suffixes_follow_the_language() {
        let all = [Suffix::Tool, Suffix::Page(3), Suffix::Range(1, 2)];
        assert_eq!(
            stems(&all, Lang::En),
            [
                "contratto-rotated",
                "contratto-page-3",
                "contratto-pages-1-2"
            ]
        );
        let italian = stems(&all, Lang::It);
        assert_eq!(italian[0], "contratto-ruotato");
        assert_eq!(italian[1], "contratto-pagina-3");
    }

    #[test]
    fn numbers_sort_like_names() {
        assert_eq!(
            stems(&[Suffix::Page(2), Suffix::Page(10)], Lang::En),
            ["contratto-page-02", "contratto-page-10"]
        );
        assert_eq!(
            stems(&[Suffix::Range(1, 9), Suffix::Range(10, 120)], Lang::En),
            ["contratto-pages-001-009", "contratto-pages-010-120"]
        );
        assert_eq!(
            stems(&[Suffix::Range(4, 4)], Lang::En),
            ["contratto-page-4"]
        );
    }

    #[test]
    fn a_name_from_a_document_cannot_leave_the_folder() {
        let name = |text: &str| stems(&[Suffix::Named(text.into())], Lang::En).remove(0);
        assert_eq!(name("../../etc/passwd"), "contratto-_.._etc_passwd");
        assert_eq!(name("a\0b\nc"), "contratto-a_b_c");
        assert_eq!(name(" .. "), "contratto-_");
    }

    #[test]
    fn a_long_name_is_shortened() {
        let original = PathBuf::from(format!("{}.pdf", "è".repeat(127)));
        let stem = &result_stems(&original, ToolId::Rotate, &[Suffix::Tool], Lang::En)[0];
        assert!(stem.len() <= MAX_STEM);
        assert!(stem.to_str().unwrap().ends_with("è-rotated"));
    }

    fn write(path: &Path, text: &str) -> PathBuf {
        fs::write(path, text).unwrap();
        path.to_owned()
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        write(&at("a.pdf"), "original");
        fs::create_dir(at("a (2).pdf")).unwrap();
        let temp = write(&at("temp"), "result");

        let target = publish(&temp, folder.path(), OsStr::new("a"), "pdf").unwrap();

        assert_eq!(target, at("a (3).pdf"));
        assert_eq!(fs::read_to_string(target).unwrap(), "result");
        assert_eq!(fs::read_to_string(at("a.pdf")).unwrap(), "original");
        assert!(!temp.exists());
    }

    #[test]
    fn disks_without_hard_links_do_not_overwrite_either() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        write(&at("a.pdf"), "original");
        let temp = write(&at("temp"), "result");

        let error = move_over_placeholder(&temp, &at("a.pdf")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(at("a.pdf")).unwrap(), "original");

        move_over_placeholder(&temp, &at("b.pdf")).unwrap();
        assert_eq!(fs::read_to_string(at("b.pdf")).unwrap(), "result");
    }

    #[test]
    fn many_results_at_once_never_take_the_same_name() {
        let folder = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for n in 0..16 {
                let folder = folder.path();
                scope.spawn(move || {
                    let temp = write(&folder.join(format!("temp{n}")), &n.to_string());
                    publish(&temp, folder, OsStr::new("a"), "pdf").unwrap();
                });
            }
        });
        let mut contents: Vec<u32> = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .map(|text| text.parse().unwrap())
            .collect();
        contents.sort();
        assert_eq!(contents, (0..16).collect::<Vec<_>>());
    }
}
