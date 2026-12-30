//! The values chosen for the options of a tool.

use std::collections::BTreeMap;
use std::fmt;

use pdfapp_page::EditList;

use crate::catalog::{OptionKind, OptionSpec, ToolSpec, When};
use crate::error::{ErrorCode, PdfError};
use crate::job::Secret;
use crate::pages::{self, PageRef};

/// Not serializable on purpose: it can hold a password, which must never reach the settings.
#[derive(Clone, PartialEq)]
pub enum OptionValue {
    /// For choices, texts and page ranges.
    Text(String),
    Int(i64),
    Bool(bool),
    Password(Secret),
    Pages(Vec<PageRef>),
    Edits(EditList),
}

/// Like the derived one, without what a person wrote on the pages: this ends up in logs.
impl fmt::Debug for OptionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OptionValue::Text(text) => f.debug_tuple("Text").field(text).finish(),
            OptionValue::Int(number) => f.debug_tuple("Int").field(number).finish(),
            OptionValue::Bool(flag) => f.debug_tuple("Bool").field(flag).finish(),
            OptionValue::Password(secret) => f.debug_tuple("Password").field(secret).finish(),
            OptionValue::Pages(pages) => f.debug_tuple("Pages").field(pages).finish(),
            OptionValue::Edits(list) => write!(f, "Edits({} objects)", list.objects.len()),
        }
    }
}

macro_rules! from {
    ($($source:ty => $variant:ident,)*) => {
        $(impl From<$source> for OptionValue {
            fn from(value: $source) -> Self {
                OptionValue::$variant(value.into())
            }
        })*
    };
}

from! {
    &str => Text,
    String => Text,
    i64 => Int,
    bool => Bool,
    Secret => Password,
    Vec<PageRef> => Pages,
    EditList => Edits,
}

impl OptionKind {
    /// Reads a value typed as text, checking it.
    pub fn parse(&self, text: &str) -> Result<OptionValue, PdfError> {
        let value = match self {
            OptionKind::Choice { .. } | OptionKind::Text | OptionKind::PageRange { .. } => {
                text.into()
            }
            OptionKind::Int { .. } => match text.trim().parse::<i64>() {
                Ok(number) => number.into(),
                Err(_) => return Err(invalid(format!("not a number: {text:?}"))),
            },
            OptionKind::Bool { .. } => match text {
                "true" => true.into(),
                "false" => false.into(),
                _ => return Err(invalid(format!("not true or false: {text:?}"))),
            },
            OptionKind::Password => Secret::new(text).into(),
            OptionKind::PageList => pages::parse_page_list(text)?.into(),
            // They come with the files of the images: an interface reads them with `EditFile`.
            OptionKind::Edits => return Err(invalid("a list of edits is not typed")),
        };
        self.check(&value)?;
        Ok(value)
    }

    /// Whether the value is one that this option can have.
    pub fn accepts(&self, value: &OptionValue) -> bool {
        self.check(value).is_ok()
    }

    /// Checks a value. The error does not say which option it is: the caller knows.
    fn check(&self, value: &OptionValue) -> Result<(), PdfError> {
        match (self, value) {
            (OptionKind::Choice { values, .. }, OptionValue::Text(text)) => {
                if values.contains(&text.as_str()) {
                    Ok(())
                } else {
                    Err(invalid(format!("{text:?} is not among {values:?}")))
                }
            }
            (OptionKind::Int { min, max, .. }, OptionValue::Int(number)) => {
                if (min..=max).contains(&number) {
                    Ok(())
                } else {
                    Err(invalid(format!("{number} is not between {min} and {max}")))
                }
            }
            (OptionKind::PageRange { .. }, OptionValue::Text(text)) => pages::check_ranges(text),
            (OptionKind::PageList, OptionValue::Pages(pages)) => {
                if pages
                    .iter()
                    .all(|page| matches!(page.rotate, 0 | 90 | 180 | 270))
                {
                    Ok(())
                } else {
                    Err(invalid("a rotation is not 0, 90, 180 or 270"))
                }
            }
            (OptionKind::Edits, OptionValue::Edits(list)) => {
                list.validate().map_err(|error| invalid(error.to_string()))
            }
            (OptionKind::Bool { .. }, OptionValue::Bool(_))
            | (OptionKind::Text, OptionValue::Text(_))
            | (OptionKind::Password, OptionValue::Password(_)) => Ok(()),
            // Not the value itself: it could be a password in the wrong place.
            _ => Err(invalid("a value of the wrong type")),
        }
    }

    fn default_value(&self) -> Option<OptionValue> {
        match *self {
            OptionKind::Choice { default, .. } => Some(default.into()),
            OptionKind::Int { default, .. } => Some(default.into()),
            OptionKind::Bool { default } => Some(default.into()),
            OptionKind::PageRange { default } => default.map(Into::into),
            OptionKind::Text | OptionKind::Password | OptionKind::PageList | OptionKind::Edits => {
                None
            }
        }
    }
}

fn invalid(detail: impl Into<String>) -> PdfError {
    PdfError::new(ErrorCode::InvalidOption, detail)
}

/// The options of a job, by key.
///
/// The typed getters are for tools, which always receive [validated](Options::validated)
/// options. Asking for a key that is not in the catalogue, or with the wrong type, is a bug
/// and panics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options(BTreeMap<String, OptionValue>);

impl Options {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<OptionValue>) {
        self.0.insert(key.into(), value.into());
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<OptionValue>) -> Self {
        self.set(key, value);
        self
    }

    pub fn get(&self, key: &str) -> Option<&OptionValue> {
        self.0.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &OptionValue)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// Checks the values against the catalogue and fills in the defaults. Options that do not
    /// apply (see [`OptionSpec::when`]) and empty texts are left out.
    pub fn validated(&self, tool: &ToolSpec) -> Result<Options, PdfError> {
        if let Some(key) = self.0.keys().find(|key| tool.option(key).is_none()) {
            return Err(PdfError::new(
                ErrorCode::UnknownOption,
                format!("{} has no option {key}", tool.id),
            )
            .arg(key));
        }

        let mut valid = Options::new();
        // Choices first: the others may depend on them.
        let (choices, others): (Vec<&OptionSpec>, Vec<_>) = tool
            .options
            .iter()
            .partition(|option| matches!(option.kind, OptionKind::Choice { .. }));
        for option in choices.into_iter().chain(others) {
            if option.when.is_some_and(|when| !valid.holds(when)) {
                continue;
            }
            let given = self.get(option.key).filter(|value| !is_blank(value));
            if let Some(value) = given {
                option.kind.check(value).map_err(|error| {
                    // Page ranges have their own messages, which already say what to fix.
                    match error.code {
                        ErrorCode::InvalidOption => error.arg(option.key),
                        _ => error,
                    }
                })?;
                valid.set(option.key, value.clone());
            } else if let Some(default) = option.kind.default_value() {
                valid.set(option.key, default);
            } else if option.required {
                return Err(PdfError::new(
                    ErrorCode::MissingOption,
                    format!("{} needs {}", tool.id, option.key),
                )
                .arg(option.key));
            }
        }
        Ok(valid)
    }

    pub fn holds(&self, when: When) -> bool {
        matches!(self.get(when.key), Some(OptionValue::Text(value)) if value == when.value)
    }

    /// The value of a choice, a text or a page range.
    #[track_caller]
    pub fn text(&self, key: &str) -> &str {
        self.optional_text(key)
            .unwrap_or_else(|| panic!("option {key} is missing"))
    }

    #[track_caller]
    pub fn optional_text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            OptionValue::Text(text) => Some(text),
            _ => panic!("option {key} is not a text"),
        }
    }

    #[track_caller]
    pub fn int(&self, key: &str) -> i64 {
        match self.get(key) {
            Some(OptionValue::Int(number)) => *number,
            _ => panic!("option {key} is not a number"),
        }
    }

    #[track_caller]
    pub fn flag(&self, key: &str) -> bool {
        match self.get(key) {
            Some(OptionValue::Bool(flag)) => *flag,
            _ => panic!("option {key} is not a yes or no"),
        }
    }

    #[track_caller]
    pub fn password(&self, key: &str) -> Option<&Secret> {
        match self.get(key)? {
            OptionValue::Password(secret) => Some(secret),
            _ => panic!("option {key} is not a password"),
        }
    }

    #[track_caller]
    pub fn pages(&self, key: &str) -> &[PageRef] {
        match self.get(key) {
            Some(OptionValue::Pages(pages)) => pages,
            _ => panic!("option {key} is not a list of pages"),
        }
    }

    #[track_caller]
    pub fn edits(&self, key: &str) -> &EditList {
        match self.get(key) {
            Some(OptionValue::Edits(list)) => list,
            _ => panic!("option {key} is not a list of edits"),
        }
    }
}

/// An empty field in a form means "not given".
fn is_blank(value: &OptionValue) -> bool {
    match value {
        OptionValue::Text(text) => text.trim().is_empty(),
        OptionValue::Password(secret) => secret.reveal().is_empty(),
        OptionValue::Pages(pages) => pages.is_empty(),
        // A list without objects says to change nothing, which can be done.
        OptionValue::Int(_) | OptionValue::Bool(_) | OptionValue::Edits(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ToolId;

    fn error(tool: ToolId, options: Options) -> (ErrorCode, Vec<String>) {
        let error = options.validated(tool.spec()).unwrap_err();
        (error.code, error.args)
    }

    #[test]
    fn defaults_are_filled_in() {
        let options = Options::new().validated(ToolId::Rotate.spec()).unwrap();
        assert_eq!(options.text("angle"), "90");
        assert_eq!(options.text("pages"), "1-");

        let options = Options::new().validated(ToolId::Merge.spec()).unwrap();
        assert_eq!(options.password("new-password"), None);
    }

    #[test]
    fn wrong_options_are_refused_by_name() {
        use ErrorCode::*;
        let one = |key: &str| vec![key.to_owned()];
        assert_eq!(
            error(ToolId::Rotate, Options::new().with("angel", "90")),
            (UnknownOption, one("angel"))
        );
        assert_eq!(
            error(ToolId::Rotate, Options::new().with("angle", "45")),
            (InvalidOption, one("angle"))
        );
        assert_eq!(
            error(ToolId::Rotate, Options::new().with("angle", 90i64)),
            (InvalidOption, one("angle"))
        );
        assert_eq!(
            error(
                ToolId::Split,
                Options::new().with("mode", "every").with("every", 0i64)
            ),
            (InvalidOption, one("every"))
        );
        assert_eq!(
            error(ToolId::Protect, Options::new()),
            (MissingOption, one("new-password"))
        );
        assert_eq!(
            error(
                ToolId::Protect,
                Options::new().with("new-password", Secret::new(""))
            ),
            (MissingOption, one("new-password"))
        );
        assert_eq!(
            error(ToolId::Rotate, Options::new().with("pages", "8-3")).0,
            PageRangeReversed
        );
    }

    #[test]
    fn options_that_do_not_apply_are_left_out() {
        let split = ToolId::Split.spec();
        let options = Options::new()
            .with("mode", "every")
            .with("every", 2i64)
            .with("ranges", "8-3")
            .validated(split)
            .unwrap();
        assert_eq!(options.int("every"), 2);
        assert_eq!(options.get("ranges"), None);
        assert_eq!(
            error(ToolId::Split, Options::new()),
            (ErrorCode::MissingOption, vec!["ranges".to_owned()])
        );
    }

    #[test]
    fn an_error_never_shows_a_password() {
        let options = Options::new().with("angle", Secret::new("hunter2"));
        let error = options.validated(ToolId::Rotate.spec()).unwrap_err();
        assert!(!format!("{error:?} {options:?}").contains("hunter2"));
    }

    #[test]
    fn edits_are_checked_and_what_they_say_is_never_shown() {
        use pdfapp_page::{Content, Object, ObjectId, PageKey, Placement, Point, Size, TextBox};
        let written = Object {
            id: ObjectId(1),
            page: PageKey(0),
            placement: Placement {
                center: Point::new(50.0, 50.0),
                size: Size::new(90.0, 20.0),
                angle: 0.0,
            },
            opacity: 1.0,
            content: Content::Text(TextBox::new("hunter2")),
        };
        let mut wrong = written.clone();
        wrong.placement.angle = f64::NAN;
        let with = |object| Options::new().with("edits", EditList::new(vec![object]));

        let valid = with(written).validated(ToolId::Edit.spec()).unwrap();
        assert_eq!(valid.edits("edits").objects.len(), 1);
        assert!(!format!("{valid:?}").contains("hunter2"));

        let error = with(wrong).validated(ToolId::Edit.spec()).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidOption);
        assert!(error.detail.contains("placement.angle"), "{error}");
        assert!(!format!("{error:?}").contains("hunter2"));
        assert_eq!(
            self::error(ToolId::Edit, Options::new()),
            (ErrorCode::MissingOption, vec!["edits".to_owned()])
        );
    }

    #[test]
    fn typed_text_becomes_a_value() {
        let kind = |tool: ToolId, key| tool.spec().option(key).unwrap().kind;
        assert_eq!(
            kind(ToolId::Split, "every").parse("3").unwrap(),
            OptionValue::Int(3)
        );
        assert!(kind(ToolId::Split, "every").parse("three").is_err());
        assert!(kind(ToolId::Rotate, "angle").parse("45").is_err());
        assert!(matches!(
            kind(ToolId::Organize, "pages").parse("2,1").unwrap(),
            OptionValue::Pages(pages) if pages.len() == 2
        ));
    }
}
