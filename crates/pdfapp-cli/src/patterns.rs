//! The shell of Windows passes `*.pdf` as it is written: it is the program that expands it.

use std::ffi::OsString;

use glob::{MatchOptions, Pattern};

/// Only `*` and `?` make a pattern: they cannot be part of a name there, while `[` and `]` can,
/// and `report[1].pdf` must stay that file. A pattern that matches nothing stays as it is.
pub fn expand(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut args = args.into_iter();
    // The name of the program is not a file to look for.
    let mut expanded: Vec<OsString> = args.next().into_iter().collect();
    for arg in args {
        let found = matches(&arg);
        if found.is_empty() {
            expanded.push(arg);
        } else {
            expanded.extend(found);
        }
    }
    expanded
}

fn matches(arg: &OsString) -> Vec<OsString> {
    let Some(text) = arg.to_str().filter(|text| text.contains(['*', '?'])) else {
        return Vec::new();
    };
    let literal: String = text
        .chars()
        .map(|c| match c {
            '[' | ']' => Pattern::escape(&c.to_string()),
            c => c.to_string(),
        })
        .collect();
    let options = MatchOptions {
        case_sensitive: false,
        ..MatchOptions::new()
    };
    let found = glob::glob_with(&literal, options).into_iter().flatten();
    found.flatten().map(Into::into).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn stars_are_patterns_and_brackets_are_names() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["report1.pdf", "report[1].pdf", "other.txt"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        let at = |name: &str| folder.path().join(name).into_os_string();
        let of = |name: &str| expand(["program".into(), at(name)])[1..].to_vec();
        assert_eq!(of("*.PDF"), [at("report1.pdf"), at("report[1].pdf")]);
        assert_eq!(of("report[1].pdf"), [at("report[1].pdf")]);
        assert_eq!(of("report[1]*"), [at("report[1].pdf")]);
        assert_eq!(of("none*.pdf"), [at("none*.pdf")]);
        assert_eq!(expand(["*".into()]), ["*"]);
    }
}
