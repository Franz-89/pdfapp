//! What came out of a job, ready to be told.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use pdfapp_core::{ErrorCode, FileOutcome, Lang, ToolId};

use crate::item::display_name;
use crate::words::{counted, file_size, percent, text};

/// What came out of a job, ready to be told.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    lang: Lang,
    tool: ToolId,
    cancelled: bool,
    created: Vec<PathBuf>,
    problems: Vec<Problem>,
    notes: Vec<Note>,
    bytes_before: u64,
    bytes_after: u64,
    is_not_ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The name of the file, or how many they are.
    pub file: String,
    pub message: String,
}

/// Something to know about some results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub message: String,
    /// How many files it is about.
    pub files: usize,
}

/// How much smaller the results are.
#[derive(Clone, Debug, PartialEq)]
pub struct Saving {
    /// From 0 to 1.
    pub fraction: f64,
    /// Such as `−35%`. Never 0%, and 100% only when nothing is left.
    pub percent: String,
    /// The same for who listens: `35% smaller`.
    pub spoken: String,
    /// Such as `2 MB → 1.3 MB`.
    pub sizes: String,
}

/// The problems told one by one: with more, those left are only counted, because the files are
/// marked on the desk.
const PROBLEMS_TOLD: usize = 10;

impl Summary {
    /// `name_of` gives the name that people know for one of the inputs.
    pub fn new(
        lang: Lang,
        tool: ToolId,
        outcomes: &[FileOutcome],
        cancelled: bool,
        name_of: impl Fn(&Path) -> String,
    ) -> Summary {
        let problems = outcomes
            .iter()
            .filter_map(|outcome| {
                let error = outcome.error.as_ref()?;
                Some(Problem {
                    file: culprit(outcome)
                        .map(&name_of)
                        .unwrap_or_else(|| counted(lang, "app.files", outcome.inputs.len())),
                    message: error.message(lang),
                })
            })
            .collect();

        let mut notes: Vec<Note> = Vec::new();
        for notice in outcomes.iter().flat_map(|outcome| &outcome.notices) {
            let message = notice.message(lang);
            match notes.iter_mut().find(|note| note.message == message) {
                Some(note) => note.files += 1,
                None => notes.push(Note { message, files: 1 }),
            }
        }

        // A file left as it was would make the saving look smaller than it is.
        let written = || {
            outcomes
                .iter()
                .filter(|outcome| !outcome.outputs.is_empty())
        };
        let is_not_ready = |outcome: &FileOutcome| matches!(&outcome.error, Some(error) if error.code == ErrorCode::NotImplemented);
        Summary {
            lang,
            tool,
            cancelled,
            created: outcomes
                .iter()
                .flat_map(|outcome| outcome.outputs.iter().cloned())
                .collect(),
            problems,
            notes,
            bytes_before: written().map(|outcome| outcome.bytes_before).sum(),
            bytes_after: written().map(|outcome| outcome.bytes_after).sum(),
            is_not_ready: !outcomes.is_empty() && outcomes.iter().all(is_not_ready),
        }
    }

    pub fn tool(&self) -> ToolId {
        self.tool
    }

    /// The new files, in the order of those they come from.
    pub fn created(&self) -> &[PathBuf] {
        &self.created
    }

    /// The tool is in the list but does not work yet: there is no point in repeating it for
    /// every file.
    pub fn is_not_ready(&self) -> bool {
        self.is_not_ready
    }

    /// Every file that failed, with why.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The problems to tell, and how many more there are in words. The same one for many files,
    /// such as a password that is too long, is told once.
    pub fn told(&self) -> (Vec<Problem>, Option<String>) {
        if self.is_not_ready {
            return (Vec::new(), None);
        }
        let mut groups: Vec<(&str, &str, usize)> = Vec::new();
        for problem in &self.problems {
            match groups.iter_mut().find(|group| group.0 == problem.message) {
                Some(group) => group.2 += 1,
                None => groups.push((&problem.message, &problem.file, 1)),
            }
        }
        let more = groups.len().saturating_sub(PROBLEMS_TOLD);
        let told = groups
            .iter()
            .take(PROBLEMS_TOLD)
            .map(|&(message, file, count)| Problem {
                file: match count {
                    1 => file.to_owned(),
                    _ => counted(self.lang, "app.files", count),
                },
                message: message.to_owned(),
            })
            .collect();
        let more = (more > 0).then(|| counted(self.lang, "app.result.more-problems", more));
        (told, more)
    }

    /// The folders where the results are, in order.
    pub fn folders(&self) -> Vec<&Path> {
        let mut seen = HashSet::new();
        self.created
            .iter()
            .filter_map(|file| file.parent())
            .filter(|folder| seen.insert(*folder))
            .collect()
    }

    /// Where the results are, in words.
    pub fn place(&self) -> Option<String> {
        let folders = self.folders();
        Some(match folders.as_slice() {
            [] => return None,
            [folder] => text(self.lang, "app.result.folder", &[&display_name(folder)]),
            many => text(self.lang, "app.result.folders", &[&many.len().to_string()]),
        })
    }

    /// How much smaller the results are. Only for the tool that exists for this.
    pub fn saving(&self) -> Option<Saving> {
        if self.tool != ToolId::Compress
            || self.created.is_empty()
            || self.bytes_after >= self.bytes_before
        {
            return None;
        }
        let fraction = 1.0 - self.bytes_after as f64 / self.bytes_before as f64;
        let size = |bytes| file_size(self.lang, bytes);
        // Something was saved, and something is left: never 0% nor 100%.
        let most = if self.bytes_after == 0 { 1.0 } else { 0.99 };
        let told = percent(fraction.clamp(0.01, most));
        Some(Saving {
            fraction,
            percent: format!("\u{2212}{told}"),
            spoken: text(self.lang, "app.result.smaller", &[&told]),
            sizes: text(
                self.lang,
                "app.result.sizes",
                &[&size(self.bytes_before), &size(self.bytes_after)],
            ),
        })
    }

    pub fn title(&self) -> String {
        let key = if self.is_not_ready {
            "app.result.not-ready"
        } else if self.cancelled {
            "app.result.stopped"
        } else if self.created.is_empty() {
            "app.result.nothing"
        } else if self.problems.is_empty() {
            "app.result.done"
        } else {
            "app.result.partly"
        };
        text(self.lang, key, &[])
    }

    /// How many files were made.
    pub fn detail(&self) -> String {
        if self.is_not_ready {
            text(self.lang, "app.result.not-ready.detail", &[])
        } else if self.created.is_empty() {
            text(self.lang, "app.result.nothing.detail", &[])
        } else {
            counted(self.lang, "app.result.created", self.created.len())
        }
    }
}

/// The file that made it fail, when it is known.
pub(crate) fn culprit(outcome: &FileOutcome) -> Option<&Path> {
    let error = outcome.error.as_ref()?;
    let index = match outcome.inputs.len() {
        1 => 0,
        _ => error.input? as usize,
    };
    outcome.inputs.get(index).map(PathBuf::as_path)
}

#[cfg(test)]
mod tests {
    use pdfapp_core::{Notice, PdfError};

    use super::*;

    fn outcome(input: &str, outputs: &[&str]) -> FileOutcome {
        FileOutcome {
            inputs: vec![input.into()],
            outputs: outputs.iter().map(PathBuf::from).collect(),
            error: None,
            notices: Vec::new(),
            bytes_before: 0,
            bytes_after: 0,
        }
    }

    fn sized(mut outcome: FileOutcome, before: u64, after: u64) -> FileOutcome {
        outcome.bytes_before = before;
        outcome.bytes_after = after;
        outcome
    }

    fn failed(input: &str, code: ErrorCode) -> FileOutcome {
        FileOutcome {
            error: Some(PdfError::new(code, "")),
            ..outcome(input, &[])
        }
    }

    fn summary(tool: ToolId, outcomes: &[FileOutcome]) -> Summary {
        Summary::new(Lang::En, tool, outcomes, false, display_name)
    }

    fn message(key: &str) -> String {
        text(Lang::En, key, &[])
    }

    #[test]
    fn the_saving_counts_only_the_files_written() {
        let mut same = sized(outcome("/b.pdf", &[]), 5000, 5000);
        same.notices.push(Notice::AlreadySmall);
        let small = sized(outcome("/a.pdf", &["/a-compressed.pdf"]), 1000, 250);
        let summary = summary(ToolId::Compress, &[small, same]);
        let saving = summary.saving().unwrap();
        assert_eq!(
            (saving.fraction, saving.percent.as_str()),
            (0.75, "\u{2212}75%")
        );
        assert_eq!(summary.title(), message("app.result.done"));
    }

    #[test]
    fn a_saving_is_never_nothing_nor_everything() {
        for (before, after, expected) in [
            (963_000, 3_000, "99%"),
            (1_000_000, 999_999, "1%"),
            (1000, 14, "99%"),
            (1000, 987, "1%"),
            (1000, 500, "50%"),
            (1000, 0, "100%"),
        ] {
            let one = [sized(outcome("/a.pdf", &["/b.pdf"]), before, after)];
            let saving = summary(ToolId::Compress, &one).saving().unwrap();
            assert_eq!(saving.percent, format!("\u{2212}{expected}"), "{after}");
            assert_eq!(saving.spoken, format!("{expected} smaller"));
        }
    }

    #[test]
    fn no_saving_without_a_smaller_file_or_for_other_tools() {
        let one = [sized(outcome("/a.pdf", &["/b.pdf"]), 1000, 250)];
        assert_eq!(summary(ToolId::Rotate, &one).saving(), None);
        let same = [sized(outcome("/a.pdf", &[]), 9, 9)];
        let nothing = summary(ToolId::Compress, &same);
        assert_eq!(nothing.saving(), None);
        assert_eq!(nothing.title(), message("app.result.nothing"));
        assert_eq!(nothing.place(), None);
    }

    #[test]
    fn the_same_problem_is_told_once() {
        let outcomes = [
            failed("/a.pdf", ErrorCode::PasswordTooLong),
            failed("/b.pdf", ErrorCode::DamagedPdf),
            failed("/c.pdf", ErrorCode::PasswordTooLong),
        ];
        let summary = summary(ToolId::Protect, &outcomes);
        let (told, more) = summary.told();
        let why = |code: ErrorCode| text(Lang::En, &format!("error.{code}"), &[]);
        let problem = |file: &str, code| Problem {
            file: file.to_owned(),
            message: why(code),
        };
        assert_eq!(
            told,
            [
                problem("2 files", ErrorCode::PasswordTooLong),
                problem("b.pdf", ErrorCode::DamagedPdf)
            ]
        );
        assert_eq!(more, None);
    }

    #[test]
    fn many_different_problems_are_not_all_told() {
        let outcomes: Vec<FileOutcome> = (1..=12)
            .map(|page| FileOutcome {
                error: Some(pdfapp_core::pages::out_of_range(page + 5, page)),
                ..outcome("/a.pdf", &[])
            })
            .collect();
        let (told, more) = summary(ToolId::Extract, &outcomes).told();
        assert_eq!(told.len(), 10);
        assert_eq!(more, Some(counted(Lang::En, "app.result.more-problems", 2)));
    }

    #[test]
    fn the_folders_of_the_results_are_told_once() {
        let outputs = ["/x/1.jpg", "/x/2.jpg", "/y/3.jpg", "/x/4.jpg"];
        let summary = summary(ToolId::PdfToImages, &[outcome("/a.pdf", &outputs)]);
        assert_eq!(summary.folders(), [Path::new("/x"), Path::new("/y")]);
        assert_eq!(summary.place().unwrap(), "Saved in 2 folders");
    }
}
