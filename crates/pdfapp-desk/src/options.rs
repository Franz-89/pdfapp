//! The options of a tool while they are being filled in.

use std::collections::HashMap;

use pdfapp_core::{
    EditList, Lang, OptionKind, OptionSpec, OptionValue, Options, PdfError, Secret, ToolId,
    ToolSpec, pages, texts,
};

use crate::words::text;

/// The options of a tool while they are being filled in. It knows nothing of the single tools:
/// everything comes from the catalogue.
#[derive(Clone, Debug)]
pub struct OptionsForm {
    tool: &'static ToolSpec,
    values: HashMap<&'static str, OptionValue>,
}

/// An option as a panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionView {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: OptionKind,
    /// The choices with their names, when it is a choice.
    pub choices: Vec<ChoiceView>,
    pub value: OptionValue,
    /// What to write in the field while it is empty.
    pub placeholder: Option<&'static str>,
    /// What to correct. It takes the place of the hint.
    pub problem: Option<String>,
    /// How to fill it in.
    pub hint: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChoiceView {
    pub value: &'static str,
    pub label: &'static str,
}

impl OptionsForm {
    /// `saved` are the options of the last time. Those that the tool does not have are ignored.
    pub fn new(tool: ToolId, saved: &Options) -> OptionsForm {
        let tool = tool.spec();
        let values = tool
            .options
            .iter()
            .map(|option| {
                let saved = saved.get(option.key).filter(|v| option.kind.accepts(v));
                let value = saved.cloned().unwrap_or_else(|| initial(option.kind));
                (option.key, value)
            })
            .collect();
        OptionsForm { tool, values }
    }

    pub fn tool(&self) -> &'static ToolSpec {
        self.tool
    }

    /// The options to show now, in order: some depend on the value of another.
    pub fn visible(&self) -> impl Iterator<Item = &'static OptionSpec> {
        self.tool.options.iter().filter(|option| {
            option.when.is_none_or(|when| {
                matches!(self.value(when.key), Some(OptionValue::Text(value)) if value == when.value)
            })
        })
    }

    pub fn value(&self, key: &str) -> Option<&OptionValue> {
        self.values.get(key)
    }

    /// The value of a choice, a text or a range of pages, or nothing.
    pub fn text(&self, key: &str) -> &str {
        match self.value(key) {
            Some(OptionValue::Text(text)) => text,
            _ => "",
        }
    }

    /// Returns whether it was another value. What the tool does not have is ignored.
    pub fn set(&mut self, key: &str, value: impl Into<OptionValue>) -> bool {
        let value = value.into();
        match self.values.get_mut(key) {
            Some(current) if *current != value => {
                *current = value;
                true
            }
            _ => false,
        }
    }

    /// What was typed in the field of an option, whatever its kind. A number that cannot be is
    /// kept as it was typed, so that the job does not start with one that nobody wrote.
    pub fn type_text(&mut self, key: &str, typed: &str) -> bool {
        let Some(option) = self.tool.option(key) else {
            return false;
        };
        match option.kind {
            OptionKind::Password => self.set(key, Secret::new(typed)),
            OptionKind::Int { .. } => match option.kind.parse(typed) {
                Ok(number) => self.set(key, number),
                Err(_) => self.set(key, typed),
            },
            _ => self.set(key, typed),
        }
    }

    fn is_blank(&self, option: &OptionSpec) -> bool {
        match self.value(option.key) {
            None => true,
            // An empty number is a mistake to correct: it has a default, so it is never just
            // missing.
            Some(OptionValue::Text(_)) if matches!(option.kind, OptionKind::Int { .. }) => false,
            Some(OptionValue::Text(text)) => text.trim().is_empty(),
            Some(OptionValue::Password(password)) => password.reveal().is_empty(),
            Some(OptionValue::Pages(pages)) => pages.is_empty(),
            Some(OptionValue::Int(_) | OptionValue::Bool(_) | OptionValue::Edits(_)) => false,
        }
    }

    /// What to correct in what was typed. An empty field is not a mistake yet. With a page
    /// count, a page that does not exist is one too.
    pub fn problem(
        &self,
        lang: Lang,
        option: &OptionSpec,
        page_count: Option<u32>,
    ) -> Option<String> {
        let Some(OptionValue::Text(typed)) = self.value(option.key) else {
            return None;
        };
        if self.is_blank(option) {
            return None;
        }
        let checked: Result<(), PdfError> = match (option.kind, page_count) {
            (OptionKind::PageRange { .. }, Some(count)) => {
                pages::parse_groups(typed, count).map(drop)
            }
            (OptionKind::PageRange { .. }, None) => pages::check_ranges(typed),
            (OptionKind::PageList, _) => pages::parse_page_list(typed).map(drop),
            // A good number is kept as a number: this is what was typed in its place.
            (OptionKind::Int { min, max, .. }, _) => {
                let (min, max) = (min.to_string(), max.to_string());
                return Some(text(lang, "app.number.range", &[&min, &max]));
            }
            _ => Ok(()),
        };
        checked.err().map(|error| error.message(lang))
    }

    /// The first option shown that has to be filled in and is still empty. A list of pages is
    /// not one: it is not written, but made with the pages.
    pub(crate) fn missing(&self) -> Option<&'static OptionSpec> {
        self.visible().find(|option| {
            option.required && option.kind != OptionKind::PageList && self.is_blank(option)
        })
    }

    /// Nothing is missing and nothing is wrong.
    pub fn is_ready(&self, page_count: Option<u32>) -> bool {
        // The language only changes the words of the problem.
        self.visible().all(|option| {
            !(option.required && self.is_blank(option))
                && self.problem(Lang::En, option, page_count).is_none()
        })
    }

    /// The values for the engine: only the options shown, and not those left empty.
    pub fn request(&self) -> Options {
        let mut options = Options::new();
        for option in self.visible().filter(|option| !self.is_blank(option)) {
            match (option.kind, self.value(option.key)) {
                (OptionKind::PageList, Some(OptionValue::Text(typed))) => {
                    if let Ok(pages) = pages::parse_page_list(typed) {
                        options.set(option.key, pages);
                    }
                }
                (_, Some(value)) => options.set(option.key, value.clone()),
                (_, None) => {}
            }
        }
        options
    }

    /// The new password, when the tool sets one: the results open only with it.
    pub fn new_password(&self) -> Option<&Secret> {
        self.visible()
            .find_map(|option| match self.value(option.key) {
                Some(OptionValue::Password(password)) if !self.is_blank(option) => Some(password),
                _ => None,
            })
    }

    /// How much the pages will turn, clockwise: 0 for the tools that do not turn them.
    pub(crate) fn angle(&self) -> u16 {
        if self.tool.id != ToolId::Rotate {
            return 0;
        }
        self.text("angle").parse().unwrap_or(0)
    }

    /// The options to draw. A list of pages is not among them: it is made with the pages.
    pub(crate) fn view(&self, lang: Lang, page_count: Option<u32>) -> Vec<OptionView> {
        self.visible()
            .filter(|option| option.kind != OptionKind::PageList)
            .filter_map(|option| Some((option, self.value(option.key)?)))
            .map(|(option, value)| {
                let tool = self.tool.id;
                let is_all_pages =
                    matches!(option.kind, OptionKind::PageRange { default: Some(_) });
                OptionView {
                    key: option.key,
                    label: texts::option_label(lang, tool, option.key),
                    kind: option.kind,
                    choices: match option.kind {
                        OptionKind::Choice { values, .. } => values
                            .iter()
                            .map(|&value| ChoiceView {
                                value,
                                label: texts::choice_label(lang, tool, option.key, value),
                            })
                            .collect(),
                        _ => Vec::new(),
                    },
                    value: value.clone(),
                    placeholder: is_all_pages.then(|| texts::get(lang, "app.pages.all")),
                    problem: self.problem(lang, option, page_count),
                    hint: if is_all_pages {
                        Some(texts::get(lang, "app.pages.all.hint"))
                    } else {
                        texts::option_hint(lang, tool, option.key)
                    },
                }
            })
            .collect()
    }
}

/// Left empty also when it has a default range: the core puts it in.
fn initial(kind: OptionKind) -> OptionValue {
    match kind {
        OptionKind::Choice { default, .. } => default.into(),
        OptionKind::Int { default, .. } => default.into(),
        OptionKind::Bool { default } => default.into(),
        OptionKind::PageRange { .. } | OptionKind::Text | OptionKind::PageList => "".into(),
        OptionKind::Password => Secret::new("").into(),
        OptionKind::Edits => EditList::default().into(),
    }
}

#[cfg(test)]
mod tests {
    use pdfapp_core::PageRef;

    use super::*;

    fn form(tool: ToolId) -> OptionsForm {
        OptionsForm::new(tool, &Options::new())
    }

    fn keys(form: &OptionsForm) -> Vec<&str> {
        form.visible().map(|option| option.key).collect()
    }

    fn sent(form: &OptionsForm) -> Vec<String> {
        form.request()
            .iter()
            .map(|(key, _)| key.to_owned())
            .collect()
    }

    fn problem(form: &OptionsForm, key: &str, page_count: Option<u32>) -> Option<String> {
        form.problem(Lang::En, form.tool().option(key).unwrap(), page_count)
    }

    #[test]
    fn an_option_appears_only_when_it_applies() {
        let mut form = form(ToolId::Split);
        assert_eq!(keys(&form), ["mode", "ranges"]);
        form.set("ranges", "1-2");
        form.set("mode", "every");
        assert_eq!(keys(&form), ["mode", "every"]);
        // What is not shown is not sent, even if it had been filled in.
        assert_eq!(sent(&form), ["every", "mode"]);
    }

    #[test]
    fn a_required_option_blocks_without_being_a_mistake() {
        let mut form = form(ToolId::Split);
        assert!(!form.is_ready(None));
        assert_eq!(problem(&form, "ranges", None), None);
        form.set("ranges", "   ");
        assert!(!form.is_ready(None));
        form.set("ranges", "1-3, 5");
        assert!(form.is_ready(None));
    }

    #[test]
    fn wrong_pages_say_what_to_correct() {
        let mut form = form(ToolId::Extract);
        for wrong in ["8-3", "1,,2", "0", "abc"] {
            form.type_text("pages", wrong);
            assert!(problem(&form, "pages", None).is_some(), "{wrong}");
            assert!(!form.is_ready(None), "{wrong}");
        }
        form.type_text("pages", "1-40");
        assert_eq!(problem(&form, "pages", None), None);
        assert!(problem(&form, "pages", Some(12)).is_some());
        assert!(!form.is_ready(Some(12)));
    }

    #[test]
    fn pages_with_a_default_can_stay_empty() {
        let form = form(ToolId::Rotate);
        assert_eq!(form.text("pages"), "");
        assert!(form.is_ready(Some(3)));
        assert_eq!(sent(&form), ["angle"]);
        let view = &form.view(Lang::En, Some(3))[1];
        assert_eq!(view.placeholder, Some("All pages"));
        assert_eq!(view.hint, Some(texts::get(Lang::En, "app.pages.all.hint")));
    }

    #[test]
    fn habits_are_used_and_strangers_ignored() {
        let saved = Options::new()
            .with("angle", "270")
            .with("colour", "red")
            .with("pages", 7i64);
        let mut form = OptionsForm::new(ToolId::Rotate, &saved);
        assert_eq!(form.text("angle"), "270");
        assert_eq!(form.value("colour"), None);
        assert_eq!(form.text("pages"), "", "not even one of another kind");
        assert!(!form.set("colour", "red"));
    }

    #[test]
    fn the_typed_list_of_pages_becomes_pages() {
        let page = |page, rotate| PageRef {
            source: 0,
            page,
            rotate,
        };
        let mut form = form(ToolId::Organize);
        form.type_text("pages", "2, 1r90");
        let expected = Options::new().with("pages", vec![page(1, 0), page(0, 90)]);
        assert_eq!(form.request(), expected);
        // A grid with the pages gives them directly.
        form.set("pages", vec![page(4, 0)]);
        assert!(form.is_ready(None));
        form.set("pages", Vec::<PageRef>::new());
        assert!(!form.is_ready(None));
        assert!(form.view(Lang::En, None).is_empty(), "it is not written");
    }

    #[test]
    fn the_new_password_is_known_only_when_there_is_one() {
        let mut form = form(ToolId::Merge);
        assert_eq!(form.new_password(), None);
        form.type_text("new-password", "x");
        assert_eq!(form.new_password(), Some(&Secret::new("x")));
        assert!(!format!("{form:?}").contains("\"x\""));
    }

    #[test]
    fn a_change_is_told_only_when_there_is_one() {
        let mut form = form(ToolId::Rotate);
        assert!(!form.set("angle", "90"));
        assert!(form.set("angle", "180"));
    }

    #[test]
    fn an_impossible_number_is_told() {
        let mut form = form(ToolId::Split);
        form.set("mode", "every");
        let expected = text(Lang::En, "app.number.range", &["1", "100000"]);
        for (typed, is_good) in [
            ("7", true),
            ("0", false),
            ("many", false),
            ("", false),
            ("-3", false),
            (" 12 ", true),
        ] {
            form.type_text("every", typed);
            assert_eq!(form.is_ready(None), is_good, "{typed:?}");
            let told = (!is_good).then(|| expected.clone());
            assert_eq!(problem(&form, "every", None), told, "{typed:?}");
        }
        assert_eq!(form.value("every"), Some(&OptionValue::Int(12)));
        // The mistake of an option that is no longer shown stops nothing.
        form.type_text("every", "0");
        form.type_text("ranges", "1");
        form.set("mode", "ranges");
        assert!(form.is_ready(None));
    }

    #[test]
    fn every_option_of_the_catalogue_can_be_drawn() {
        for &lang in Lang::ALL {
            for tool in pdfapp_core::tools() {
                for option in form(tool.id).view(lang, None) {
                    assert!(!option.label.is_empty());
                    let is_choice = matches!(option.kind, OptionKind::Choice { .. });
                    assert_eq!(option.choices.len() > 1, is_choice);
                }
            }
        }
    }
}
