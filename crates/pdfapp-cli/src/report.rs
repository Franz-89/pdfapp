//! What the command prints.

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

use pdfapp_core::{ErrorCode, FileOutcome, Lang, PdfError, ToolId, texts};
use serde::Serialize;

/// The whole output with `--json`.
#[derive(Serialize)]
struct Report<'a> {
    tool: ToolId,
    cancelled: bool,
    files: Vec<File<'a>>,
}

#[derive(Serialize)]
struct File<'a> {
    inputs: Vec<String>,
    outputs: Vec<String>,
    /// The bytes of the names, when one of them is not UTF-8 and the name above is not exact.
    #[serde(skip_serializing_if = "Option::is_none")]
    inputs_percent: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outputs_percent: Option<Vec<String>>,
    error: Option<Problem<'a>>,
    notices: Vec<Note>,
    bytes_before: u64,
    bytes_after: u64,
}

#[derive(Serialize)]
struct Problem<'a> {
    code: ErrorCode,
    /// The input file it is about, when it is known and there are several.
    #[serde(skip_serializing_if = "Option::is_none")]
    input: Option<String>,
    message: String,
    detail: &'a str,
}

#[derive(Serialize)]
struct Note {
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    message: String,
}

fn problem<'a>(lang: Lang, error: &'a PdfError, inputs: &[PathBuf]) -> Problem<'a> {
    Problem {
        input: culprit(error, inputs).map(|path| path.display().to_string()),
        code: error.code,
        message: error.message(lang),
        detail: &error.detail,
    }
}

/// The file an error is about, when there are several.
fn culprit<'a>(error: &PdfError, inputs: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let index = error.input.filter(|_| inputs.len() > 1)?;
    inputs.get(index as usize)
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

/// Every name with the bytes that are not plain ASCII, and `%`, written as `%XX`: only when a
/// name cannot be written as text.
fn exact(paths: &[PathBuf]) -> Option<Vec<String>> {
    if paths.iter().all(|path| path.to_str().is_some()) {
        return None;
    }
    let escape = |byte: &u8| match byte {
        b' '..=b'~' if *byte != b'%' => char::from(*byte).to_string(),
        _ => format!("%{byte:02X}"),
    };
    let name = |path: &PathBuf| {
        path.as_os_str()
            .as_encoded_bytes()
            .iter()
            .map(escape)
            .collect()
    };
    Some(paths.iter().map(name).collect())
}

pub fn json(lang: Lang, tool: ToolId, cancelled: bool, outcomes: &[FileOutcome]) -> String {
    let files = outcomes
        .iter()
        .map(|outcome| File {
            inputs: names(&outcome.inputs),
            outputs: names(&outcome.outputs),
            inputs_percent: exact(&outcome.inputs),
            outputs_percent: exact(&outcome.outputs),
            error: outcome
                .error
                .as_ref()
                .map(|error| problem(lang, error, &outcome.inputs)),
            notices: outcome
                .notices
                .iter()
                .map(|notice| Note {
                    code: notice.code(),
                    count: notice.count(),
                    message: notice.message(lang),
                })
                .collect(),
            bytes_before: outcome.bytes_before,
            bytes_after: outcome.bytes_after,
        })
        .collect();
    let report = Report {
        tool,
        cancelled,
        files,
    };
    serde_json::to_string_pretty(&report).expect("the report has only texts and numbers")
}

/// An error that stops the command before any file, with `--json`.
pub fn json_error(lang: Lang, error: &PdfError) -> String {
    serde_json::to_string_pretty(&serde_json::json!({ "error": problem(lang, error, &[]) }))
        .expect("the report has only texts and numbers")
}

/// A mistake in the command, with `--json`.
pub fn json_mistake(message: &str, detail: &str) -> String {
    let error = serde_json::json!({ "code": "usage", "message": message, "detail": detail });
    serde_json::to_string_pretty(&serde_json::json!({ "error": error }))
        .expect("the report has only texts")
}

/// The lines about a file for people: results on the standard output, errors on the other.
pub fn text(lang: Lang, tool: ToolId, outcome: &FileOutcome) -> (String, String) {
    let (mut out, mut err) = (String::new(), String::new());
    let inputs = match &outcome.inputs[..] {
        [first, _, _, _, ..] => {
            format!("{} + {}", first.display(), outcome.inputs.len() - 1)
        }
        few => names(few).join(" + "),
    };
    if let Some(error) = &outcome.error {
        let about = culprit(error, &outcome.inputs)
            .map_or_else(|| inputs.clone(), |path| path.display().to_string());
        err = format!("{about}: {}\n", failure(lang, error));
    }
    for output in &outcome.outputs {
        out += &format!("{inputs} -> {}", output.display());
        if tool == ToolId::Compress {
            out += &format!(
                " ({} -> {})",
                size(outcome.bytes_before),
                size(outcome.bytes_after)
            );
        }
        out.push('\n');
    }
    for notice in &outcome.notices {
        let note = texts::get(lang, "cli.note");
        out += &format!("{inputs}: {note}: {}\n", notice.message(lang));
    }
    (out, err)
}

/// "error: ...", with the technical part when the message alone does not help to solve it.
pub fn failure(lang: Lang, error: &PdfError) -> String {
    let message = error.message(lang);
    let word = texts::get(lang, "cli.error");
    match error.code {
        ErrorCode::Internal
        | ErrorCode::WorkerUnavailable
        | ErrorCode::WorkerCrashed
        | ErrorCode::RendererUnavailable
        | ErrorCode::FontsUnavailable
        | ErrorCode::WriteFailed
        | ErrorCode::FileNotReadable => format!("{word}: {message} ({})", error.detail),
        _ => format!("{word}: {message}"),
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

/// A percentage that rewrites itself, only when someone is looking.
pub struct Progress {
    shown: Option<u32>,
    enabled: bool,
}

impl Progress {
    pub fn new() -> Progress {
        Progress {
            shown: None,
            enabled: io::stderr().is_terminal(),
        }
    }

    pub fn show(&mut self, done: u32, total: u32) {
        let percent = (u64::from(done) * 100 / u64::from(total.max(1))) as u32;
        if self.enabled && self.shown != Some(percent) {
            self.shown = Some(percent);
            eprint!("\r{percent:3}%");
            let _ = io::stderr().flush();
        }
    }

    /// Removes the percentage, to print something else.
    pub fn clear(&mut self) {
        if self.shown.take().is_some() {
            eprint!("\r    \r");
            let _ = io::stderr().flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_core::Notice;

    fn outcome() -> FileOutcome {
        FileOutcome {
            inputs: vec!["a.pdf".into()],
            outputs: vec!["a-compressed.pdf".into()],
            error: None,
            notices: vec![Notice::PagesRecovered(3)],
            bytes_before: 2_400_000,
            bytes_after: 310_000,
        }
    }

    #[test]
    fn results_for_people() {
        let (out, err) = text(Lang::En, ToolId::Compress, &outcome());
        assert_eq!(
            out,
            "a.pdf -> a-compressed.pdf (2.4 MB -> 310 KB)\na.pdf: note: Pages recovered: 3.\n"
        );
        assert_eq!(err, "");
    }

    #[test]
    fn errors_for_people() {
        let mut outcome = outcome();
        outcome.outputs.clear();
        outcome.notices.clear();
        outcome.error = Some(PdfError::new(ErrorCode::NotAPdf, "no header"));
        let (out, err) = text(Lang::En, ToolId::Merge, &outcome);
        assert_eq!(
            (out.as_str(), err.as_str()),
            ("", "a.pdf: error: This is not a PDF.\n")
        );
    }

    #[test]
    fn an_error_names_the_file_among_many() {
        let mut outcome = outcome();
        outcome.inputs = vec!["a.pdf".into(), "b.pdf".into(), "c.pdf".into()];
        outcome.outputs.clear();
        outcome.notices.clear();
        let error = PdfError::new(ErrorCode::NotAPdf, "no header");
        outcome.error = Some(error.clone().at_input(1));
        let (_, err) = text(Lang::En, ToolId::Merge, &outcome);
        assert_eq!(err, "b.pdf: error: This is not a PDF.\n");
        let json = json(Lang::En, ToolId::Merge, false, &[outcome.clone()]);
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["files"][0]["error"]["input"], "b.pdf");

        // Not known, or nonsense from a worker.
        for error in [error.clone(), error.at_input(9)] {
            outcome.error = Some(error);
            let (_, err) = text(Lang::En, ToolId::Merge, &outcome);
            assert!(err.starts_with("a.pdf + b.pdf + c.pdf: "), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_keeps_its_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let mut outcome = outcome();
        outcome.inputs = vec![std::ffi::OsString::from_vec(b"100%\xff.pdf".to_vec()).into()];
        let json: serde_json::Value =
            serde_json::from_str(&json(Lang::En, ToolId::Compress, false, &[outcome])).unwrap();
        assert_eq!(json["files"][0]["inputs_percent"][0], "100%25%FF.pdf");
        assert_eq!(json["files"][0]["outputs_percent"], serde_json::Value::Null);
    }

    #[test]
    fn results_for_programs() {
        let json: serde_json::Value =
            serde_json::from_str(&json(Lang::En, ToolId::Compress, false, &[outcome()])).unwrap();
        assert_eq!(json["tool"], "compress");
        assert_eq!(json["files"][0]["outputs"][0], "a-compressed.pdf");
        assert_eq!(json["files"][0]["notices"][0]["code"], "pages-recovered");
        assert_eq!(json["files"][0]["notices"][0]["count"], 3);
        assert_eq!(json["files"][0]["error"], serde_json::Value::Null);
    }
}
