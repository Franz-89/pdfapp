//! The public test corpus: which files it has, and downloading them into `corpus/`.
//!
//! The files are other people's, so they stay out of the repository: `corpus.json` pins each one
//! by commit and SHA-256. They are untrusted, and nothing here looks inside them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use serde::Deserialize;

use crate::pdfium::sha256_hex;

/// Total size the corpus may have.
#[cfg(test)]
const MAX_BYTES: u64 = 150 << 20;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    /// What the file is there to cover.
    #[serde(default)]
    pub tags: Vec<String>,
    /// How many pages it has; for a damaged file, how many can be saved. `null` when it is not
    /// known.
    pub pages: Option<u32>,
    /// The public password of the test file, when it does not open without.
    pub password: Option<String>,
    /// Damaged or hostile: failing with a clear error is as good as succeeding.
    #[serde(default)]
    pub corrupt: bool,
    /// Broken so that content may be missing: inspecting it and every result made from it must
    /// say so. No healthy file may be reported that way.
    #[serde(default)]
    pub damaged: bool,
    /// The error code with which the program says that it does not support this kind of file:
    /// the right answer from every tool.
    pub unsupported: Option<String>,
    /// Something the program cannot do yet with this file. It is still tried: the harness says
    /// when it starts working.
    pub known_limit: Option<KnownLimit>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownLimit {
    pub why: String,
    /// The error codes it shows as. Any other failure is a failure.
    pub errors: Vec<String>,
    /// The limit is in drawing the pages. It shows only there, when they are looked at and when
    /// they are made into images; every other tool is checked like on any file, but without
    /// comparing pictures, and waits for a drawing are short.
    #[serde(default)]
    pub drawing: bool,
    /// The tools that manage all the same: they are checked like on any file.
    #[serde(default)]
    pub except: Vec<String>,
}

impl Entry {
    /// Whether this is the answer expected for a file of a kind that is not supported.
    pub fn declines(&self, error: &pdfapp_core::PdfError) -> bool {
        self.unsupported.as_deref() == Some(error.code.as_str())
    }

    /// Whether this is how the file is known to fail.
    /// Whether no drawing of its pages can be waited for.
    pub fn never_drawn(&self) -> bool {
        self.known_limit.as_ref().is_some_and(|limit| limit.drawing)
    }

    pub fn known_to_fail(&self, error: &pdfapp_core::PdfError) -> bool {
        self.known_limit
            .as_ref()
            .is_some_and(|limit| limit.errors.iter().any(|c| c == error.code.as_str()))
    }
}

pub fn manifest() -> Result<Vec<Entry>, String> {
    serde_json::from_str(include_str!("../corpus.json")).map_err(|e| format!("corpus.json: {e}"))
}

pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is inside the repository")
}

pub fn folder() -> PathBuf {
    root().join("corpus")
}

/// Whether the file is there with the expected content.
pub fn is_intact(path: &Path, sha256: &str) -> bool {
    fs::read(path).is_ok_and(|bytes| sha256_hex(&bytes) == sha256)
}

/// Downloads what is missing or different.
pub fn fetch() -> Result<(), String> {
    let entries = manifest()?;
    let folder = folder();
    fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let todo: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !is_intact(&folder.join(&entry.name), &entry.sha256))
        .collect();
    let total = todo.len();
    let todo = Mutex::new(todo.into_iter());
    let failed = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let Some(entry) = todo.lock().expect("no panic holds it").next() else {
                        break;
                    };
                    if let Err(error) = download(entry, &folder) {
                        failed.lock().expect("no panic holds it").push(error);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().expect("no panic holds it");
    if failed.is_empty() {
        println!(
            "{} files in {}, {total} downloaded now",
            entries.len(),
            folder.display()
        );
        Ok(())
    } else {
        Err(format!(
            "{} of {total} downloads failed:\n  {}",
            failed.len(),
            failed.join("\n  ")
        ))
    }
}

fn download(entry: &Entry, folder: &Path) -> Result<(), String> {
    let partial = folder.join(format!("{}.part", entry.name));
    let fail = |why: String| {
        let _ = fs::remove_file(&partial);
        format!("{}: {why}", entry.name)
    };
    // curl comes with macOS, Windows 10 and later, and practically every Linux.
    let status = Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--retry", "3", "--proto", "=https", "--max-filesize"])
        .arg(entry.bytes.to_string())
        .arg("--output")
        .arg(&partial)
        .arg(&entry.url)
        .status()
        .map_err(|e| fail(format!("cannot run curl: {e}")))?;
    if !status.success() {
        return Err(fail(format!("curl failed: {status}")));
    }
    if !is_intact(&partial, &entry.sha256) {
        return Err(fail("the SHA-256 is not the expected one".into()));
    }
    fs::rename(&partial, folder.join(&entry.name)).map_err(|e| fail(e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_manifest_is_pinned_and_stays_small() {
        let entries = manifest().unwrap();
        assert!((60..=130).contains(&entries.len()), "{}", entries.len());
        assert!(entries.iter().map(|e| e.bytes).sum::<u64>() <= MAX_BYTES);
        let mut names = HashSet::new();
        for entry in &entries {
            let name = &entry.name;
            assert!(names.insert(name.to_lowercase()), "{name} is there twice");
            // A name is a file in the corpus folder, never a way out of it.
            assert!(
                name.ends_with(".pdf") && !name.contains(['/', '\\']) && !name.starts_with('.'),
                "{name}"
            );
            assert!(entry.sha256.len() == 64, "{name}");
            let pinned = entry.url.starts_with("https://raw.githubusercontent.com/")
                && entry
                    .url
                    .split('/')
                    .any(|part| part.len() == 40 && part.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(pinned, "{name} is not pinned to a commit: {}", entry.url);
        }
    }

    #[test]
    fn the_manifest_covers_what_the_tools_find_difficult() {
        let entries = manifest().unwrap();
        for tag in [
            "word",
            "libreoffice",
            "latex",
            "indesign",
            "chrome",
            "forms",
            "dynamic-form",
            "signed",
            "encrypted",
            "rtl",
            "scan",
            "layers",
            "inherited",
            "many-pages",
            "odd-size",
        ] {
            assert!(
                entries.iter().any(|e| e.tags.iter().any(|t| t == tag)),
                "nothing covers {tag}"
            );
        }
        assert!(entries.iter().any(|e| e.corrupt));
        assert!(entries.iter().any(|e| e.password.is_some()));
    }

    #[test]
    fn a_changed_file_is_not_intact() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        assert!(!is_intact(&file, ""));
        fs::write(&file, "abc").unwrap();
        assert!(is_intact(&file, &sha256_hex(b"abc")));
        fs::write(&file, "abd").unwrap();
        assert!(!is_intact(&file, &sha256_hex(b"abc")));
    }
}
