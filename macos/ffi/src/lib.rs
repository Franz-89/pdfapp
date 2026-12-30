//! What the Mac app uses of `pdfapp-core` and `pdfapp-desk`, as Swift sees it.
//!
//! The types here are copies of those of the core, so that the core knows nothing of UniFFI.
//! Paths cross as text: every path on macOS is valid UTF-8.
//!
//! What a window does is in [`Desk`]. The rest are the words, and what Swift gives in its turn:
//! [`Waker`] and [`PhotoReader`].

mod canvas;
mod desk;
mod photos;
mod records;
mod stay;

use pdfapp_core as core;
use pdfapp_core::texts;

pub use canvas::*;
pub use desk::{Desk, DeskApp, Picture, Waker, preview_pixels};
pub use photos::{PhotoError, PhotoReader};
pub use records::*;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------- language and texts

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Language {
    English,
    Italian,
}

impl From<Language> for core::Lang {
    fn from(language: Language) -> Self {
        match language {
            Language::English => core::Lang::En,
            Language::Italian => core::Lang::It,
        }
    }
}

/// The language for a name such as `it` or `it-IT`: English when there are no texts in it.
#[uniffi::export]
pub fn language_named(locale: String) -> Language {
    match core::Lang::from_locale(&locale) {
        Some(core::Lang::It) => Language::Italian,
        Some(core::Lang::En) | None => Language::English,
    }
}

/// The text with this key, with the values in the place of `{0}`, `{1}`. `None` when there is
/// no such text.
#[uniffi::export]
pub fn find_text(language: Language, key: String, values: Vec<String>) -> Option<String> {
    let lang = language.into();
    texts::find(lang, &key)?;
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    Some(texts::format(lang, &key, &values))
}

/// For texts that have one form for a single thing and one for more: `key.one` and `key.many`.
#[uniffi::export]
pub fn count_in_words(language: Language, key: String, count: u64) -> String {
    pdfapp_desk::counted(language.into(), &key, count as usize)
}

/// A whole number, with the thousands kept apart as the language does.
#[uniffi::export]
pub fn number_in_words(language: Language, number: u64) -> String {
    pdfapp_desk::number(language.into(), number as usize)
}

/// How much is done, from 0 to 1, such as `25%`. Rounded down: 100% must mean that nothing is
/// left.
#[uniffi::export]
pub fn progress_in_words(progress: f64) -> String {
    // A little more, or 0.29 would be 28%.
    pdfapp_desk::percent((progress * 100.0 + 1e-6).floor() / 100.0)
}

#[uniffi::export]
pub fn app_name() -> String {
    core::APP_NAME.to_owned()
}

/// Every tool, in the order in which to show them in a menu.
#[uniffi::export]
pub fn all_tools(language: Language) -> Vec<DeskTool> {
    let lang = language.into();
    let tools = core::tools().iter();
    tools.map(|spec| records::tool(lang, spec.id)).collect()
}

/// The tool that edits the pages, which only an app with a canvas has.
#[uniffi::export]
pub fn edit_tool(language: Language) -> DeskTool {
    records::tool(language.into(), core::ToolId::Edit)
}

// ---------------------------------------------------------------- pages

/// In points, or in pixels for an image.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl From<core::PageSize> for PageSize {
    fn from(size: core::PageSize) -> PageSize {
        PageSize {
            width: size.width,
            height: size.height,
        }
    }
}

/// 4 bytes per pixel, RGBA, rows from the top without padding.
#[derive(Clone, uniffi::Record)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
