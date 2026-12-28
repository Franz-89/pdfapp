//! The files inside what was dropped on the desk.

use std::cmp::Ordering;
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};

use crate::catalogue::plain;

/// A file gives itself, a folder the files inside it, in the order in which a file manager
/// shows them. Blocks. `is_over` is asked now and then, to stop.
pub(crate) fn files_in(paths: &[PathBuf], is_over: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut inside = Vec::new();
            look_inside(path, &mut inside, is_over);
            inside.sort_by_cached_key(|file| Place::new(file.strip_prefix(path).unwrap_or(file)));
            found.append(&mut inside);
        } else {
            // Also one that is not there: opening it will tell why.
            found.push(path.clone());
        }
    }
    found
}

fn look_inside(folder: &Path, found: &mut Vec<PathBuf>, is_over: &dyn Fn() -> bool) {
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
                // Not through a link: it may lead back here.
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(_) if path.is_file() => found.push(path),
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
        std::os::unix::fs::symlink(folder.path(), at("inner/again")).unwrap();

        let given = [at("missing.pdf"), folder.path().to_owned()];
        let found = files_in(&given, &|| false);
        let names: Vec<PathBuf> = [
            "missing.pdf",
            "Èlan.pdf",
            "inner/z.png",
            "page 2.pdf",
            "page 002b.pdf",
            "Page 10.pdf",
        ]
        .iter()
        .map(|name| at(name))
        .collect();
        assert_eq!(found, names);
        assert!(files_in(&given[1..], &|| true).is_empty());
    }
}
