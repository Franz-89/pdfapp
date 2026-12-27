//! What the apps remember from one use to the next: the folder for the results and the options
//! last used with each tool.
//!
//! Only habits are kept. Passwords never are, and neither are the pages chosen: they belong to
//! one document, and would be a trap with the next.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::catalog::{OptionKind, ToolId};
use crate::options::{OptionValue, Options};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The folder for the results. `None` puts them next to each original.
    pub destination: Option<PathBuf>,
    options: BTreeMap<ToolId, Options>,
}

impl Settings {
    /// Reads the settings. What is missing, damaged or no longer valid is left out: a bad file
    /// must never stop the app.
    pub fn load(file: &Path) -> Settings {
        let content: Value = fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();

        let mut settings = Settings {
            destination: content["destination"].as_str().map(PathBuf::from),
            ..Settings::default()
        };
        for (tool, saved) in content["options"].as_object().into_iter().flatten() {
            let (Ok(tool), Some(saved)) = (tool.parse::<ToolId>(), saved.as_object()) else {
                continue;
            };
            let mut options = Options::new();
            for (key, value) in saved {
                match value {
                    Value::String(text) => options.set(key.as_str(), text.as_str()),
                    Value::Bool(flag) => options.set(key.as_str(), *flag),
                    Value::Number(number) => {
                        if let Some(number) = number.as_i64() {
                            options.set(key.as_str(), number);
                        }
                    }
                    _ => {}
                }
            }
            settings.remember(tool, &options);
        }
        settings
    }

    /// Writes the settings, creating the folder if needed. The file is replaced in one step, so
    /// closing the app in the middle does not leave half of it.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let options: Map<String, Value> = self
            .options
            .iter()
            .map(|(tool, options)| {
                let saved: Map<String, Value> = options
                    .iter()
                    .filter_map(|(key, value)| Some((key.to_owned(), to_json(value)?)))
                    .collect();
                (tool.to_string(), saved.into())
            })
            .collect();
        let content = json!({
            "destination": self.destination.as_deref().and_then(Path::to_str),
            "options": options,
        });

        let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        temp.write_all(format!("{content:#}\n").as_bytes())?;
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
            let kind = tool.spec().option(key).map(|option| option.kind);
            let is_habit = match kind {
                Some(
                    OptionKind::Choice { .. } | OptionKind::Int { .. } | OptionKind::Bool { .. },
                ) => kind.is_some_and(|kind| kind.accepts(value)),
                _ => false,
            };
            if is_habit {
                kept.set(key, value.clone());
            }
        }
        self.options.insert(tool, kept);
    }
}

fn to_json(value: &OptionValue) -> Option<Value> {
    match value {
        OptionValue::Text(text) => Some(text.as_str().into()),
        OptionValue::Int(number) => Some((*number).into()),
        OptionValue::Bool(flag) => Some((*flag).into()),
        // `remember` never keeps these.
        OptionValue::Password(_) | OptionValue::Pages(_) => None,
    }
}

#[cfg(test)]
mod tests {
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
        for content in ["", "{", "[]", "null", "\u{0}", r#"{"options": 3}"#] {
            assert_eq!(loaded_from(content), Settings::default(), "{content:?}");
        }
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
