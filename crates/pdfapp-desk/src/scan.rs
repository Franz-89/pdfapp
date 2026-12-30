//! The files inside what was dropped on the desk.

use std::cmp::Ordering;
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};

use crate::catalogue::plain;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub files: Vec<PathBuf>,
    /// The folders that were not opened.
    pub left_out: usize,
}

/// A file gives itself, a folder the files inside it, in the order in which a file manager
/// shows them. Links to other folders inside it are left out: what they lead to was not given,
/// and may be the folder itself. Blocks. `is_over` is asked now and then, to stop.
pub(crate) fn files_in(paths: &[PathBuf], is_over: &dyn Fn() -> bool) -> Found {
    let mut found = Found::default();
    for path in paths {
        if path.is_dir() {
            let mut inside = Found::default();
            look_inside(path, &mut inside, is_over);
            let place = |file: &PathBuf| Place::new(file.strip_prefix(path).unwrap_or(file));
            inside.files.sort_by_cached_key(place);
            found.files.append(&mut inside.files);
            found.left_out += inside.left_out;
        } else {
            // Also one that is not there: opening it will tell why.
            found.files.push(path.clone());
        }
    }
    found
}

/// The same for files that somebody else has already found inside the folders: no folder is
/// opened. Blocks.
pub(crate) fn only_files(paths: Vec<PathBuf>, is_over: &dyn Fn() -> bool) -> Found {
    let mut found = Found::default();
    for path in paths {
        if is_over() {
            break;
        }
        if path.is_dir() {
            found.left_out += 1;
        } else {
            found.files.push(path);
        }
    }
    found
}

fn look_inside(folder: &Path, found: &mut Found, is_over: &dyn Fn() -> bool) {
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        if is_over() {
            return;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten().filter(|entry| !is_hidden(entry)) {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(_) if path.is_file() => found.files.push(path),
                Ok(kind) if kind.is_symlink() && path.is_dir() => found.left_out += 1,
                _ => {}
            }
        }
    }
}

fn is_hidden(entry: &DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 2;
        if entry
            .metadata()
            .is_ok_and(|file| file.file_attributes() & HIDDEN != 0)
        {
            return true;
        }
    }
    entry.file_name().as_encoded_bytes().starts_with(b".")
}

/// Where a file goes among the others: `page 2` before `page 10`, whatever the capitals.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Place(Vec<Vec<Piece>>, PathBuf);

#[derive(PartialEq, Eq)]
enum Piece {
    /// Without the zeros before: a number can be as long as a name.
    Number(String),
    Text(String),
}

impl PartialOrd for Piece {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Piece {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Piece::Number(a), Piece::Number(b)) => (a.len(), a).cmp(&(b.len(), b)),
            (Piece::Number(_), Piece::Text(_)) => Ordering::Less,
            (Piece::Text(_), Piece::Number(_)) => Ordering::Greater,
            (Piece::Text(a), Piece::Text(b)) => a.cmp(b),
        }
    }
}

impl Place {
    fn new(path: &Path) -> Place {
        let names = path
            .components()
            .map(|name| pieces(&plain(&name.as_os_str().to_string_lossy())))
            .collect();
        // The path itself tells apart what looks the same.
        Place(names, path.to_owned())
    }
}

fn pieces(name: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let is_number = first.is_ascii_digit();
        let end = rest
            .find(|letter: char| letter.is_ascii_digit() != is_number)
            .unwrap_or(rest.len());
        let (piece, after) = rest.split_at(end);
        pieces.push(if is_number {
            Piece::Number(piece.trim_start_matches('0').to_owned())
        } else {
            Piece::Text(piece.to_owned())
        });
        rest = after;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_its_files_as_people_would_order_them() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        fs::create_dir(at("inner")).unwrap();
        fs::create_dir(at(".git")).unwrap();
        let names = [
            "Page 10.pdf",
            "page 2.pdf",
            "page 002b.pdf",
            ".hidden.pdf",
            "Èlan.pdf",
            "inner/z.png",
            ".git/x.pdf",
        ];
        for name in names {
            fs::write(at(name), "").unwrap();
        }
        #[cfg(unix)]
        {
            let link = std::os::unix::fs::symlink::<PathBuf, PathBuf>;
            // To the parent, to a file, to nothing, and one whose name looks like a file.
            link(folder.path().to_owned(), at("inner/again")).unwrap();
            link(at("inner"), at("folder.pdf")).unwrap();
            link(at("inner/z.png"), at("zz.png")).unwrap();
            link(at("nothing"), at("nothing.pdf")).unwrap();
        }

        let given = [at("missing.pdf"), folder.path().to_owned()];
        let found = files_in(&given, &|| false);
        let names: Vec<PathBuf> = [
            "missing.pdf",
            "Èlan.pdf",
            "inner/z.png",
            "page 2.pdf",
            "page 002b.pdf",
            "Page 10.pdf",
            #[cfg(unix)]
            "zz.png",
        ]
        .iter()
        .map(|name| at(name))
        .collect();
        assert_eq!(found.files, names);
        assert_eq!(found.left_out, if cfg!(unix) { 2 } else { 0 });
        assert_eq!(files_in(&given[1..], &|| true), Found::default());

        let given = vec![at("page 2.pdf"), at("inner"), at("missing.pdf")];
        let found = only_files(given, &|| false);
        assert_eq!(found.files, [at("page 2.pdf"), at("missing.pdf")]);
        assert_eq!(found.left_out, 1);
    }
}
