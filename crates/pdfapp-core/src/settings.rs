//! What the apps remember from one use to the next: the folder for the results, the options last
//! used with each tool and how large the pages are shown.
//!
//! Only habits are kept. Passwords never are, and neither are the pages chosen: they belong to
//! one document, and would be a trap with the next.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::catalog::{OptionKind, ToolId};
use crate::options::{OptionValue, Options};
use crate::protocol::wire;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The folder for the results. `None` puts them next to each original.
    pub destination: Option<PathBuf>,
    /// How wide the pages are shown in the grid, in the points of the screen. `None` until it is
    /// chosen.
    pub page_width: Option<u32>,
    options: BTreeMap<ToolId, Options>,
    /// What the file has and this version does not know, written by a newer one: it is saved again
    /// as it was.
    unknown: Map<String, Value>,
}

impl Settings {
    /// Reads the settings. What is missing, damaged or no longer valid is not used: a bad file
    /// must never stop the app.
    pub fn load(file: &Path) -> Settings {
        let content = fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let Some(Value::Object(mut content)) = content else {
            return Settings::default();
        };

        let mut settings = Settings {
            destination: content
                .remove(DESTINATION)
                .and_then(|folder| serde_json::from_value(folder).ok())
                .map(|Folder(folder)| folder),
            page_width: content
                .remove(PAGE_WIDTH)
                .and_then(|width| serde_json::from_value(width).ok()),
            ..Settings::default()
        };
        if let Some(Value::Object(mut tools)) = content.remove(OPTIONS) {
            for (tool, saved) in &mut tools {
                if let (Ok(tool), Some(saved)) = (tool.parse::<ToolId>(), saved.as_object_mut()) {
                    settings.options.insert(tool, take_habits(tool, saved));
                }
            }
            tools.retain(|_, saved| saved.as_object().is_none_or(|saved| !saved.is_empty()));
            if !tools.is_empty() {
                content.insert(OPTIONS.to_owned(), tools.into());
            }
        }
        settings
            .options
            .retain(|_, options| options.iter().next().is_some());
        settings.unknown = content;
        settings
    }

    /// Writes the settings, creating the folder if needed. The file is replaced in one step, so
    /// closing the app in the middle does not leave half of it.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut content = self.unknown.clone();
        content.insert(
            DESTINATION.to_owned(),
            serde_json::to_value(self.destination.clone().map(Folder))?,
        );
        if let Some(width) = self.page_width {
            content.insert(PAGE_WIDTH.to_owned(), width.into());
        }
        let mut tools = match content.remove(OPTIONS) {
            Some(Value::Object(tools)) => tools,
            _ => Map::new(),
        };
        for (tool, options) in &self.options {
            let saved = tools
                .entry(tool.to_string())
                .or_insert_with(|| Map::new().into());
            if let Some(saved) = saved.as_object_mut() {
                for (key, value) in options.iter() {
                    saved.extend(to_json(value).map(|value| (key.to_owned(), value)));
                }
            }
        }
        content.insert(OPTIONS.to_owned(), tools.into());

        let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        temp.write_all(format!("{:#}\n", Value::Object(content)).as_bytes())?;
        temp.persist(file)?;
        Ok(())
    }

    /// The options last used with a tool, without those never chosen.
    pub fn options(&self, tool: ToolId) -> Options {
        self.options.get(&tool).cloned().unwrap_or_default()
    }

    /// Keeps the options that are habits, and forgets the previous ones of the same tool.
    pub fn remember(&mut self, tool: ToolId, options: &Options) {
        let mut kept = Options::new();
        for (key, value) in options.iter() {
            if is_habit(tool, key) == Some(true) && accepts(tool, key, value) {
                kept.set(key, value.clone());
            }
        }
        self.options.insert(tool, kept);
    }
}

const DESTINATION: &str = "destination";
const OPTIONS: &str = "options";
const PAGE_WIDTH: &str = "page-width";

/// As text, or as numbers when the name is not valid Unicode: the results must not go to another
/// place because the folder has an old name.
#[derive(Serialize, Deserialize)]
struct Folder(#[serde(with = "wire::path")] PathBuf);

/// Whether an option is worth remembering, or `None` when the tool does not have it.
fn is_habit(tool: ToolId, key: &str) -> Option<bool> {
    let kind = tool.spec().option(key)?.kind;
    Some(matches!(
        kind,
        OptionKind::Choice { .. } | OptionKind::Int { .. } | OptionKind::Bool { .. }
    ))
}

fn accepts(tool: ToolId, key: &str, value: &OptionValue) -> bool {
    tool.spec()
        .option(key)
        .is_some_and(|option| option.kind.accepts(value))
}

/// Takes the values this version understands, and leaves those it does not. What must never be
/// in the file, such as a password, is dropped.
fn take_habits(tool: ToolId, saved: &mut Map<String, Value>) -> Options {
    let mut habits = Options::new();
    saved.retain(|key, value| match is_habit(tool, key) {
        None => true,
        Some(false) => false,
        Some(true) => match from_json(value).filter(|value| accepts(tool, key, value)) {
            Some(value) => {
                habits.set(key.as_str(), value);
                false
            }
            None => true,
        },
    });
    habits
}

fn from_json(value: &Value) -> Option<OptionValue> {
    match value {
        Value::String(text) => Some(text.as_str().into()),
        Value::Bool(flag) => Some((*flag).into()),
        Value::Number(number) => number.as_i64().map(Into::into),
        _ => None,
    }
}

fn to_json(value: &OptionValue) -> Option<Value> {
    match value {
        OptionValue::Text(text) => Some(text.as_str().into()),
        OptionValue::Int(number) => Some((*number).into()),
        OptionValue::Bool(flag) => Some((*flag).into()),
        // `remember` never keeps these.
        OptionValue::Password(_) | OptionValue::Pages(_) | OptionValue::Edits(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::job::Secret;

    fn reloaded(settings: &Settings) -> (Settings, String) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new folder/settings.json");
        settings.save(&file).unwrap();
        // Saving again must replace the file, not fail because it exists.
        settings.save(&file).unwrap();
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        (Settings::load(&file), fs::read_to_string(&file).unwrap())
    }

    fn loaded_from(content: &str) -> Settings {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        fs::write(&file, content).unwrap();
        Settings::load(&file)
    }

    #[test]
    fn habits_come_back() {
        let mut settings = Settings {
            destination: Some("/tmp/Risultati è 結果".into()),
            page_width: Some(180),
            ..Settings::default()
        };
        settings.remember(ToolId::Rotate, &Options::new().with("angle", "180"));
        settings.remember(
            ToolId::Split,
            &Options::new().with("mode", "every").with("every", 4i64),
        );
        settings.remember(ToolId::Extract, &Options::new().with("separate", true));

        let (again, _) = reloaded(&settings);
        assert_eq!(again, settings);
        assert_eq!(again.options(ToolId::Split).int("every"), 4);
        assert_eq!(again.options(ToolId::Compress), Options::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_whose_name_is_not_unicode_comes_back() {
        use std::os::unix::ffi::OsStringExt;
        let folder = PathBuf::from(std::ffi::OsString::from_vec(b"/r\xe9sultats".to_vec()));
        let settings = Settings {
            destination: Some(folder.clone()),
            ..Settings::default()
        };
        assert_eq!(reloaded(&settings).0.destination, Some(folder));
    }

    #[test]
    fn passwords_and_pages_are_never_kept() {
        let mut settings = Settings::default();
        let secret = Options::new().with("new-password", Secret::new("hunter2"));
        settings.remember(ToolId::Protect, &secret);
        settings.remember(ToolId::Merge, &secret);
        // Also when it arrives as an ordinary text.
        settings.remember(
            ToolId::Protect,
            &Options::new().with("new-password", "hunter2"),
        );
        settings.remember(
            ToolId::Rotate,
            &Options::new().with("angle", "90").with("pages", "3-5"),
        );
        assert_eq!(
            settings.options(ToolId::Rotate),
            Options::new().with("angle", "90")
        );

        let (_, content) = reloaded(&settings);
        assert!(!content.contains("hunter2") && !content.contains("password"));
        assert!(!content.contains("3-5"));
    }

    #[test]
    fn a_missing_or_damaged_file_gives_the_defaults() {
        assert_eq!(
            Settings::load(Path::new("/no/such/settings.json")),
            Settings::default()
        );
        for content in [
            "",
            "{",
            "[]",
            "null",
            "\u{0}",
            r#"{"options": 3}"#,
            r#"{"page-width": -1}"#,
        ] {
            assert_eq!(loaded_from(content), Settings::default(), "{content:?}");
        }
    }

    /// Going back to an older version, even for a moment, must not cost the habits of the newer.
    #[test]
    fn what_a_newer_version_wrote_is_saved_again() {
        let mut settings = loaded_from(
            r#"{
                "destination": "/tmp",
                "theme": {"accent": [1, 2]},
                "options": {
                    "translate": {"language": "it"},
                    "compress": {"level": "extreme", "grey": true},
                    "rotate": {"angle": "270", "flip": "vertical"},
                    "protect": {"new-password": "hunter2"}
                }
            }"#,
        );
        assert_eq!(settings.options(ToolId::Rotate).text("angle"), "270");
        settings.destination = None;
        settings.remember(ToolId::Rotate, &Options::new().with("angle", "180"));

        let (again, written) = reloaded(&settings);
        assert_eq!(again, settings);
        let written: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(
            written,
            json!({
                "destination": null,
                "theme": {"accent": [1, 2]},
                "options": {
                    "translate": {"language": "it"},
                    "compress": {"level": "extreme", "grey": true},
                    "rotate": {"angle": "180", "flip": "vertical"},
                }
            })
        );
        // Choosing a level that this version knows takes the place of the other.
        settings.remember(ToolId::Compress, &Options::new().with("level", "light"));
        let (again, _) = reloaded(&settings);
        assert_eq!(again.options(ToolId::Compress).text("level"), "light");
    }

    #[test]
    fn values_no_longer_valid_are_left_out_one_by_one() {
        let settings = loaded_from(
            r#"{
                "destination": 7,
                "options": {
                    "explode": {"angle": "90"},
                    "compress": {"level": "enormous"},
                    "split": {"mode": "every", "every": 0, "color": "red"},
                    "extract": {"separate": "yes"}
                }
            }"#,
        );
        assert_eq!(settings.destination, None);
        assert_eq!(settings.options(ToolId::Compress), Options::new());
        assert_eq!(settings.options(ToolId::Extract), Options::new());
        assert_eq!(
            settings.options(ToolId::Split),
            Options::new().with("mode", "every")
        );
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error_and_not_a_crash() {
        let folder = tempfile::tempdir().unwrap();
        let blocked = folder.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(
            Settings::default()
                .save(&blocked.join("settings.json"))
                .is_err()
        );
    }
}
