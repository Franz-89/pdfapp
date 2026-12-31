//! Every text shown to people, in every language.
//!
//! The texts are in one JSON file per language, with the same keys. `{0}`, `{1}` stand for the
//! values of an error, a notice or a message.
//!
//! A text that names something of one system, such as the Finder, has variants for the others:
//! `app.menu.reveal@windows` and `app.menu.reveal@linux`. On that system the variant takes the
//! place of the plain text, which is that of the Mac. Who asks for a text never writes the `@`.

use std::collections::HashMap;
use std::sync::LazyLock;

use pdfapp_page::{EditList, EditsError, JsonProblem, Problem};

use crate::catalog::ToolId;
use crate::error::PdfError;
use crate::notice::Notice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    It,
}

impl Lang {
    pub const ALL: &'static [Lang] = &[Lang::En, Lang::It];

    /// The language of the system, or English when we do not have it.
    pub fn system() -> Lang {
        sys_locale::get_locale()
            .and_then(|locale| Lang::from_locale(&locale))
            .unwrap_or_default()
    }

    /// From names such as `it`, `it-IT` and `it_IT.UTF-8`.
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let code = locale.split(['-', '_', '.']).next()?;
        Lang::ALL
            .iter()
            .copied()
            .find(|lang| lang.code().eq_ignore_ascii_case(code))
    }

    pub const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::It => "it",
        }
    }

    fn table(self) -> &'static Table {
        static EN: LazyLock<Table> = LazyLock::new(|| for_system(Lang::En.written(), SYSTEM));
        static IT: LazyLock<Table> = LazyLock::new(|| for_system(Lang::It.written(), SYSTEM));
        match self {
            Lang::En => &EN,
            Lang::It => &IT,
        }
    }

    /// Everything in the file, with the variants of every system.
    fn written(self) -> Table {
        let json = match self {
            Lang::En => include_str!("en.json"),
            Lang::It => include_str!("it.json"),
        };
        serde_json::from_str(json).expect("the texts are valid JSON")
    }
}

type Table = HashMap<String, String>;

/// The system whose variants are used. The Mac has the plain texts.
const SYSTEM: Option<&str> = if cfg!(windows) {
    Some("windows")
} else if cfg!(target_os = "linux") {
    Some("linux")
} else {
    None
};

/// The texts as they are on one system: its variants replace the plain texts, and those of the
/// other systems are left out.
fn for_system(mut table: Table, system: Option<&str>) -> Table {
    let variants: Vec<(String, String)> = table.extract_if(|key, _| key.contains('@')).collect();
    for (key, text) in variants {
        if let Some((plain, of)) = key.split_once('@')
            && Some(of) == system
        {
            table.insert(plain.to_owned(), text);
        }
    }
    table
}

/// The text with this key, or `None` when there is none.
pub fn find(lang: Lang, key: &str) -> Option<&'static str> {
    lang.table().get(key).map(String::as_str)
}

/// The text with this key. A missing key shows itself instead of stopping the app; the tests
/// check that it does not happen.
pub fn get(lang: Lang, key: &str) -> &'static str {
    find(lang, key).unwrap_or_else(|| {
        debug_assert!(false, "no text for {key}");
        "?"
    })
}

/// The text with this key, with the values in the place of `{0}`, `{1}`.
pub fn format(lang: Lang, key: &str, args: &[&str]) -> String {
    fill(get(lang, key), args)
}

/// In one pass, so that a value containing `{1}` is not replaced again.
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let index = rest
            .find('}')
            .and_then(|end| Some((end, rest[1..end].parse::<usize>().ok()?)));
        match index {
            Some((end, index)) => {
                out.push_str(args.get(index).copied().unwrap_or("?"));
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn tool_name(lang: Lang, tool: ToolId) -> &'static str {
    get(lang, &format!("tool.{tool}.name"))
}

pub fn tool_description(lang: Lang, tool: ToolId) -> &'static str {
    get(lang, &format!("tool.{tool}.description"))
}

/// The word added to the name of the result: `contract-rotated.pdf`.
pub fn tool_suffix(lang: Lang, tool: ToolId) -> &'static str {
    get(lang, &format!("tool.{tool}.suffix"))
}

pub fn option_label(lang: Lang, tool: ToolId, key: &str) -> &'static str {
    get(lang, &format!("option.{tool}.{key}"))
}

/// How to fill in the option, when the label is not enough.
pub fn option_hint(lang: Lang, tool: ToolId, key: &str) -> Option<&'static str> {
    find(lang, &format!("option.{tool}.{key}.hint"))
}

pub fn choice_label(lang: Lang, tool: ToolId, key: &str, value: &str) -> &'static str {
    get(lang, &format!("option.{tool}.{key}.{value}"))
}

pub fn error(lang: Lang, error: &PdfError) -> String {
    let args: Vec<&str> = error.args.iter().map(String::as_str).collect();
    format(lang, &format!("error.{}", error.code), &args)
}

pub fn notice(lang: Lang, notice: &Notice) -> String {
    let count = notice.count().unwrap_or(0).to_string();
    format(lang, &format!("notice.{}", notice.code()), &[&count])
}

/// Why a list of edits was refused, and where. Never repeats what is written in it.
pub fn edits(lang: Lang, error: &EditsError) -> String {
    let say = |key: &str, args: &[&dyn ToString]| {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        format(lang, &format!("edits.{key}"), &args)
    };
    match error {
        EditsError::Json {
            line,
            column,
            problem,
            ..
        } => {
            let what = match problem {
                JsonProblem::Syntax => say("syntax", &[]),
                JsonProblem::Missing(name) => say("missing", &[name]),
                JsonProblem::Unknown(names) => say("unknown", &[&names.join(", ")]),
                JsonProblem::Twice(name) => say("twice", &[name]),
                JsonProblem::NotANumber => say("number", &[]),
                JsonProblem::NotAWholeNumber => say("whole-number", &[]),
                JsonProblem::NotAText => say("text", &[]),
                JsonProblem::NotAFlag => say("flag", &[]),
                JsonProblem::NotAList => say("list", &[]),
                JsonProblem::NotAnObject(names) => say("fields", &[&names.join(", ")]),
                JsonProblem::Page => say("page", &[]),
                JsonProblem::Image => say("image", &[]),
                JsonProblem::Color => say("color", &[]),
                JsonProblem::Placement => say("placement", &[]),
                JsonProblem::Value => say("value", &[]),
            };
            say("at", &[line, column, &what])
        }
        EditsError::Version(found) => say("version", &[found, &EditList::VERSION]),
        EditsError::JsonTooLong { max } => say("json-too-long", &[max]),
        EditsError::TooManyObjects { max } => say("too-many-objects", &[max]),
        EditsError::TooManyChanges { max } => say("too-many-changes", &[max]),
        EditsError::TooMuchContent { max } => say("too-much-content", &[max]),
        EditsError::Object { index, invalid } | EditsError::Change { index, invalid } => {
            let field = &invalid.field;
            let what = match &invalid.problem {
                Problem::NotBetween { min, max } => say("between", &[field, min, max]),
                Problem::Empty => say("empty", &[field]),
                Problem::TooLong { max } => say("too-long", &[field, max]),
                Problem::AlreadyUsed => say("already-used", &[field]),
                Problem::NoSuchImage { given } => say("no-such-image", &[field, given]),
                Problem::NoInside => say("no-inside", &[field]),
                Problem::ChangedTwice => say("changed-twice", &[field]),
                Problem::OtherKind => say("other-kind", &[field]),
                // Of the pieces that the engine gives, not of what a person writes.
                Problem::NotInOrder => say("value", &[]),
                Problem::NotOneLine => say("one-line", &[field]),
            };
            let thing = match error {
                EditsError::Change { .. } => "change",
                _ => "object",
            };
            say(thing, &[&(index + 1), &what])
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::catalog::{OptionKind, all_tools};
    use crate::error::ErrorCode;
    use pdfapp_page::Invalid;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|rest| rest.split_once('}'))
            .map(|(index, _)| index)
            .collect()
    }

    /// Of a key that may have the `@` of a variant.
    fn plain(key: &str) -> &str {
        key.split('@').next().unwrap_or(key)
    }

    #[test]
    fn every_language_has_the_same_texts() {
        let english = Lang::En.written();
        for &lang in Lang::ALL {
            let table = lang.written();
            let keys = |table: &Table| table.keys().cloned().collect::<BTreeSet<_>>();
            let (ours, reference) = (keys(&table), keys(&english));
            assert_eq!(
                ours.symmetric_difference(&reference).collect::<Vec<_>>(),
                Vec::<&String>::new(),
                "{lang:?}"
            );
            for (key, text) in &table {
                assert!(!text.trim().is_empty(), "{lang:?} {key}");
                assert_eq!(
                    placeholders(text),
                    placeholders(&english[key]),
                    "{lang:?} {key}"
                );
            }
        }
    }

    #[test]
    fn a_variant_is_of_a_known_system_and_of_a_text_that_exists() {
        for &lang in Lang::ALL {
            let table = lang.written();
            for (key, text) in table.iter().filter(|(key, _)| key.contains('@')) {
                let system = key.split_once('@').unwrap().1;
                assert!(["windows", "linux"].contains(&system), "{lang:?} {key}");
                let original = table.get(plain(key));
                let original = original.unwrap_or_else(|| panic!("{lang:?} {key} has no text"));
                // It may say less, but it cannot ask for a value that nobody gives.
                assert!(
                    placeholders(text).is_subset(&placeholders(original)),
                    "{lang:?} {key}"
                );
            }
        }
    }

    #[test]
    fn a_system_has_its_own_words_and_the_mac_the_plain_ones() {
        const REVEAL: &str = "app.menu.reveal";
        for &lang in Lang::ALL {
            let written = lang.written();
            let mac = for_system(lang.written(), None);
            assert_eq!(mac[REVEAL], written[REVEAL]);
            for system in ["windows", "linux"] {
                let table = for_system(lang.written(), Some(system));
                assert_eq!(table[REVEAL], written[&format!("{REVEAL}@{system}")]);
                assert_eq!(table.len(), mac.len(), "only what is said changes");
                for (key, text) in &table {
                    assert!(!key.contains('@'), "{key}");
                    for word in ["Mac", "Finder", "⌘", "⇧", "⌥"] {
                        assert!(!text.contains(word), "{lang:?} {system} {key}: {text}");
                    }
                }
            }
        }
    }

    #[test]
    fn everything_in_the_catalogue_has_a_text() {
        for &lang in Lang::ALL {
            let has = |key: String| assert!(find(lang, &key).is_some(), "{lang:?} {key}");
            for spec in all_tools() {
                let tool = spec.id;
                for part in ["name", "description", "suffix"] {
                    has(format!("tool.{tool}.{part}"));
                }
                for option in spec.options {
                    has(format!("option.{tool}.{}", option.key));
                    if let OptionKind::Choice { values, .. } = option.kind {
                        for value in values {
                            has(format!("option.{tool}.{}.{value}", option.key));
                        }
                    }
                }
            }
            for code in ErrorCode::ALL {
                has(format!("error.{code}"));
            }
            for notice in Notice::SAMPLES {
                has(format!("notice.{}", notice.code()));
            }
        }
    }

    #[test]
    fn suffixes_can_be_part_of_a_file_name() {
        for &lang in Lang::ALL {
            for spec in all_tools() {
                let suffix = tool_suffix(lang, spec.id);
                assert!(
                    suffix.chars().all(|c| c.is_alphanumeric() || c == '-'),
                    "{lang:?} {suffix}"
                );
            }
        }
    }

    #[test]
    fn values_take_their_place_in_the_message() {
        let error = crate::pages::parse_ranges("1-999", 12).unwrap_err();
        let message = error.message(Lang::En);
        assert!(
            message.contains("999") && message.contains("12"),
            "{message}"
        );
        assert!(Notice::PagesRecovered(7).message(Lang::It).contains('7'));
        assert_eq!(fill("{1} {0} {x} {", &["{1}", "b"]), "b {1} {x} {");
        assert_eq!(fill("{0}", &[]), "?");
    }

    /// A missing text would be a `?`, and a missing value too.
    #[test]
    fn every_mistake_in_a_list_of_edits_is_told_in_every_language() {
        use JsonProblem::*;
        let name = || "size".to_owned();
        let in_json = [
            Syntax,
            Missing(name()),
            Unknown(vec![name(), name()]),
            Twice(name()),
            NotANumber,
            NotAWholeNumber,
            NotAText,
            NotAFlag,
            NotAList,
            NotAnObject(vec![name()]),
            Page,
            Image,
            Color,
            Placement,
            Value,
        ];
        let in_objects = [
            Problem::NotBetween { min: 0.0, max: 1.0 },
            Problem::Empty,
            Problem::TooLong { max: 9 },
            Problem::AlreadyUsed,
            Problem::NoSuchImage { given: 2 },
            Problem::NoInside,
            Problem::ChangedTwice,
            Problem::OtherKind,
            Problem::NotOneLine,
        ];
        let mut errors = vec![
            EditsError::Version(2.into()),
            EditsError::JsonTooLong { max: 9 },
            EditsError::TooManyObjects { max: 9 },
            EditsError::TooManyChanges { max: 9 },
            EditsError::TooMuchContent { max: 9 },
            EditsError::Change {
                index: 4,
                invalid: Invalid {
                    field: "f",
                    problem: Problem::Empty,
                },
            },
        ];
        errors.extend(in_json.map(|problem| EditsError::Json {
            line: 12,
            column: 34,
            reason: "only for developers".into(),
            problem,
        }));
        errors.extend(in_objects.map(|problem| EditsError::Object {
            index: 4,
            invalid: Invalid {
                field: "f",
                problem,
            },
        }));
        let told = |lang| -> Vec<String> { errors.iter().map(|e| edits(lang, e)).collect() };
        let (english, italian) = (told(Lang::En), told(Lang::It));
        for ((error, one), other) in errors.iter().zip(&english).zip(&italian) {
            assert_ne!(one, other, "{error:?}");
            for text in [one, other] {
                assert!(!text.contains(['?', '{']), "{text}");
                assert!(!text.contains("developers"), "{text}");
                match error {
                    EditsError::Json { .. } => {
                        assert!(text.contains("12") && text.contains("34"), "{text}");
                    }
                    EditsError::Object { .. } | EditsError::Change { .. } => {
                        assert!(text.contains('5'), "{text}")
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn the_language_comes_from_the_locale() {
        assert_eq!(Lang::from_locale("it"), Some(Lang::It));
        assert_eq!(Lang::from_locale("it_IT.UTF-8"), Some(Lang::It));
        assert_eq!(Lang::from_locale("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_locale("ita"), None);
        assert_eq!(Lang::from_locale("C"), None);
    }
}
