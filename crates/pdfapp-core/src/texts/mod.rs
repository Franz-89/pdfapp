//! Every text shown to people, in every language.
//!
//! The texts are in one JSON file per language, with the same keys. `{0}`, `{1}` stand for the
//! values of an error, a notice or a message.

use std::collections::HashMap;
use std::sync::LazyLock;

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
        static EN: LazyLock<Table> = LazyLock::new(|| table(include_str!("en.json")));
        static IT: LazyLock<Table> = LazyLock::new(|| table(include_str!("it.json")));
        match self {
            Lang::En => &EN,
            Lang::It => &IT,
        }
    }
}

type Table = HashMap<String, String>;

fn table(json: &str) -> Table {
    serde_json::from_str(json).expect("the texts are valid JSON")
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::catalog::{OptionKind, tools};
    use crate::error::ErrorCode;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|rest| rest.split_once('}'))
            .map(|(index, _)| index)
            .collect()
    }

    #[test]
    fn every_language_has_the_same_texts() {
        let english = Lang::En.table();
        for &lang in Lang::ALL {
            let table = lang.table();
            let keys = |table: &Table| table.keys().cloned().collect::<BTreeSet<_>>();
            let (ours, reference) = (keys(table), keys(english));
            assert_eq!(
                ours.symmetric_difference(&reference).collect::<Vec<_>>(),
                Vec::<&String>::new(),
                "{lang:?}"
            );
            for (key, text) in table {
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
    fn everything_in_the_catalogue_has_a_text() {
        for &lang in Lang::ALL {
            let has = |key: String| assert!(find(lang, &key).is_some(), "{lang:?} {key}");
            for spec in tools() {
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
            for spec in tools() {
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

    #[test]
    fn the_language_comes_from_the_locale() {
        assert_eq!(Lang::from_locale("it"), Some(Lang::It));
        assert_eq!(Lang::from_locale("it_IT.UTF-8"), Some(Lang::It));
        assert_eq!(Lang::from_locale("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_locale("ita"), None);
        assert_eq!(Lang::from_locale("C"), None);
    }
}
