//! What the Mac app uses of `pdfapp-core` and `pdfapp-desk`, as Swift sees it.
//!
//! The types here are copies of those of the core, so that the core knows nothing of UniFFI.
//! Paths cross as text: every path on macOS is valid UTF-8.
//!
//! [`Engine::inspect`], [`Engine::render`] and [`SettingsStore::save`] block, so Swift calls them
//! away from the main thread. Everything else returns at once.

mod desk;
mod photos;
mod records;
mod stay;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use pdfapp_core as core;
use pdfapp_core::{ErrorCode, texts};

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

#[uniffi::export]
pub fn app_name() -> String {
    core::APP_NAME.to_owned()
}

// ---------------------------------------------------------------- catalogue

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Tool {
    /// The stable name, such as `images-to-pdf`.
    pub id: String,
    pub name: String,
    pub description: String,
    pub accepts_pdf: bool,
    pub accepts_images: bool,
    pub min_files: u32,
    pub max_files: Option<u32>,
    /// All the files make one result, so their order matters.
    pub together: bool,
    pub options: Vec<ToolOption>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ToolOption {
    pub key: String,
    pub label: String,
    pub hint: Option<String>,
    pub kind: OptionKind,
    pub required: bool,
    /// The option is there only when another one has a certain value.
    pub when: Option<Condition>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Condition {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum OptionKind {
    Choice {
        choices: Vec<Choice>,
        initial: String,
    },
    Number {
        min: i64,
        max: i64,
        initial: i64,
    },
    Flag {
        initial: bool,
    },
    Text,
    Password,
    PageRange {
        initial: Option<String>,
    },
    PageList,
}

/// Every tool, in the order in which to show them.
#[uniffi::export]
pub fn tools(language: Language) -> Vec<Tool> {
    let lang = language.into();
    core::tools()
        .iter()
        .map(|spec| Tool {
            id: spec.id.to_string(),
            name: texts::tool_name(lang, spec.id).to_owned(),
            description: texts::tool_description(lang, spec.id).to_owned(),
            accepts_pdf: spec.accepts.pdf,
            accepts_images: spec.accepts.images,
            min_files: spec.min_files as u32,
            max_files: spec.max_files.map(|max| max as u32),
            together: spec.grouping == core::Grouping::Together,
            options: spec
                .options
                .iter()
                .map(|option| tool_option(lang, spec.id, option))
                .collect(),
        })
        .collect()
}

fn tool_option(lang: core::Lang, tool: core::ToolId, option: &core::OptionSpec) -> ToolOption {
    let kind = match option.kind {
        core::OptionKind::Choice { values, default } => OptionKind::Choice {
            choices: values
                .iter()
                .map(|value| Choice {
                    value: (*value).to_owned(),
                    label: texts::choice_label(lang, tool, option.key, value).to_owned(),
                })
                .collect(),
            initial: default.to_owned(),
        },
        core::OptionKind::Int { min, max, default } => OptionKind::Number {
            min,
            max,
            initial: default,
        },
        core::OptionKind::Bool { default } => OptionKind::Flag { initial: default },
        core::OptionKind::Text => OptionKind::Text,
        core::OptionKind::Password => OptionKind::Password,
        core::OptionKind::PageRange { default } => OptionKind::PageRange {
            initial: default.map(str::to_owned),
        },
        core::OptionKind::PageList => OptionKind::PageList,
    };
    ToolOption {
        key: option.key.to_owned(),
        label: texts::option_label(lang, tool, option.key).to_owned(),
        hint: texts::option_hint(lang, tool, option.key).map(str::to_owned),
        kind,
        required: option.required,
        when: option.when.map(|when| Condition {
            key: when.key.to_owned(),
            value: when.value.to_owned(),
        }),
    }
}

/// Whether the tool works on this file, judging by its name.
#[uniffi::export]
pub fn tool_accepts(tool: String, path: String) -> bool {
    tool.parse::<core::ToolId>()
        .is_ok_and(|tool| tool.spec().accepts.path(Path::new(&path)))
}

// ---------------------------------------------------------------- errors

/// The failures to which the app reacts, besides showing the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FailureKind {
    PasswordRequired,
    WrongPassword,
    /// The tool is in the catalogue but does not work yet.
    NotReady,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Failure {
    pub kind: FailureKind,
    /// The stable name of the error, for the log.
    pub code: String,
    /// What to tell people.
    pub message: String,
}

#[derive(Clone, Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("{}: {}", failure.code, failure.message)]
    Failed { failure: Failure },
}

fn failure(lang: core::Lang, error: &core::PdfError) -> Failure {
    Failure {
        kind: match error.code {
            ErrorCode::PasswordRequired => FailureKind::PasswordRequired,
            ErrorCode::WrongPassword => FailureKind::WrongPassword,
            ErrorCode::NotImplemented => FailureKind::NotReady,
            _ => FailureKind::Other,
        },
        code: error.code.to_string(),
        message: error.message(lang),
    }
}

fn thrown(lang: core::Lang) -> impl Fn(core::PdfError) -> CoreError {
    move |error| CoreError::Failed {
        failure: failure(lang, &error),
    }
}

// ---------------------------------------------------------------- options

#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum OptionValue {
    /// For choices, texts and page ranges.
    Text {
        text: String,
    },
    Number {
        number: i64,
    },
    Flag {
        flag: bool,
    },
    Password {
        password: String,
    },
    Pages {
        pages: Vec<PageRef>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageRef {
    /// Which of the files, from 0.
    pub source: u32,
    /// Which page of that file, from 0.
    pub page: u32,
    /// Clockwise degrees to add: 0, 90, 180 or 270.
    pub rotate: u16,
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NamedValue {
    pub key: String,
    pub value: OptionValue,
}

fn options(values: Vec<NamedValue>) -> core::Options {
    let mut options = core::Options::new();
    for NamedValue { key, value } in values {
        let value: core::OptionValue = match value {
            OptionValue::Text { text } => text.into(),
            OptionValue::Number { number } => number.into(),
            OptionValue::Flag { flag } => flag.into(),
            OptionValue::Password { password } => core::Secret::new(password).into(),
            OptionValue::Pages { pages } => pages
                .into_iter()
                .map(|page| core::PageRef {
                    source: page.source,
                    page: page.page,
                    rotate: page.rotate,
                })
                .collect::<Vec<_>>()
                .into(),
        };
        options.set(key, value);
    }
    options
}

/// The pages written as `1-3, 5, 8-`, from 0 and in the order written. Without a page count,
/// only the writing is checked and the list is empty.
#[uniffi::export]
pub fn read_page_ranges(
    language: Language,
    text: String,
    page_count: Option<u32>,
) -> Result<Vec<u32>, CoreError> {
    match page_count {
        Some(count) => core::pages::parse_ranges(&text, count),
        None => core::pages::check_ranges(&text).map(|()| Vec::new()),
    }
    .map_err(thrown(language.into()))
}

/// Pages next to each other, from 0, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageSpan {
    pub first: u32,
    pub last: u32,
}

/// Like [`read_page_ranges`], but keeps apart what the commas separate.
#[uniffi::export]
pub fn read_page_groups(
    language: Language,
    text: String,
    page_count: u32,
) -> Result<Vec<PageSpan>, CoreError> {
    let groups = core::pages::parse_groups(&text, page_count).map_err(thrown(language.into()))?;
    Ok(groups
        .into_iter()
        .map(|group| PageSpan {
            first: *group.start(),
            last: *group.end(),
        })
        .collect())
}

/// The pages of a new document written as `3, 1-2r90, 2:1`.
#[uniffi::export]
pub fn read_page_list(language: Language, text: String) -> Result<Vec<PageRef>, CoreError> {
    let pages = core::pages::parse_page_list(&text).map_err(thrown(language.into()))?;
    Ok(pages
        .into_iter()
        .map(|page| PageRef {
            source: page.source,
            page: page.page,
            rotate: page.rotate,
        })
        .collect())
}

// ---------------------------------------------------------------- documents and jobs

/// No `Debug`: it holds a password.
#[derive(Clone, uniffi::Record)]
pub struct SourceFile {
    pub path: String,
    pub password: Option<String>,
}

impl From<SourceFile> for core::InputFile {
    fn from(file: SourceFile) -> Self {
        let input = core::InputFile::new(file.path);
        match file.password {
            Some(password) => input.with_password(password),
            None => input,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Document {
    /// The size of each page as displayed, in points. Never empty.
    pub pages: Vec<PageSize>,
    /// Protected in any way, even if it opens without a password.
    pub encrypted: bool,
    pub restricted: bool,
    pub signed: bool,
    /// Something is broken and was repaired while reading: pages or content may be missing.
    pub damaged: bool,
}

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

#[derive(Clone, uniffi::Record)]
pub struct JobRequest {
    pub tool: String,
    pub files: Vec<SourceFile>,
    pub options: Vec<NamedValue>,
    /// The folder for the results. `None` puts them next to each original.
    pub destination: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Outcome {
    pub inputs: Vec<String>,
    /// Empty when it failed, and when there was nothing to do.
    pub outputs: Vec<String>,
    pub failure: Option<Failure>,
    /// Which of the inputs the failure is about, when it is known.
    pub failed_input: Option<u32>,
    /// What to tell people about the result.
    pub notices: Vec<String>,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// Called from a thread of the engine, one call at a time. It must return quickly.
#[uniffi::export(with_foreign)]
pub trait JobListener: Send + Sync {
    /// `done` only grows, `total` never changes.
    fn progress(&self, done: u32, total: u32);
    fn file_done(&self, outcome: Outcome);
    /// Always the last call, and it always arrives. `cancelled`: some file was left out.
    fn finished(&self, cancelled: bool);
}

/// A job in progress. Letting it go does not stop the job.
#[derive(uniffi::Object)]
pub struct Job(core::JobHandle);

#[uniffi::export]
impl Job {
    /// Stops the job and returns at once. The job is over when `finished` arrives.
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

#[derive(uniffi::Object)]
pub struct Engine {
    engine: core::Engine,
    lang: core::Lang,
}

#[uniffi::export]
impl Engine {
    /// `worker` is the path of the program that opens the PDFs.
    #[uniffi::constructor]
    pub fn new(worker: String, language: Language) -> Result<Arc<Engine>, CoreError> {
        let lang = language.into();
        let mut config = core::EngineConfig::new(worker);
        config.lang = lang;
        let engine = core::Engine::new(config).map_err(thrown(lang))?;
        Ok(Arc::new(Engine { engine, lang }))
    }

    /// What kind of document it is. Blocks.
    pub fn inspect(&self, file: SourceFile) -> Result<Document, CoreError> {
        let info = self
            .engine
            .inspect(&file.into())
            .map_err(thrown(self.lang))?;
        Ok(Document {
            pages: info.pages.iter().map(|&page| page.into()).collect(),
            encrypted: info.encrypted,
            restricted: info.restricted,
            signed: info.signed,
            damaged: info.damaged,
        })
    }

    /// Draws a page, from 0, with the longest side of `max_pixels`. Blocks.
    pub fn render(
        &self,
        file: SourceFile,
        page: u32,
        max_pixels: u32,
    ) -> Result<Bitmap, CoreError> {
        let bitmap = self
            .engine
            .render(&file.into(), page, max_pixels)
            .map_err(thrown(self.lang))?;
        Ok(Bitmap {
            width: bitmap.width,
            height: bitmap.height,
            rgba: bitmap.rgba,
        })
    }

    /// Closes a file that was drawn, so that it can be moved or its disk ejected.
    pub fn release(&self, path: String) {
        self.engine.release(Path::new(&path));
    }

    /// Starts a job and returns at once. A mistake in the request is an error here; what
    /// happens to each file is told to the listener.
    pub fn submit(
        &self,
        request: JobRequest,
        listener: Arc<dyn JobListener>,
    ) -> Result<Arc<Job>, CoreError> {
        let lang = self.lang;
        let spec = core::JobSpec {
            tool: request.tool.parse().map_err(thrown(lang))?,
            inputs: request.files.into_iter().map(Into::into).collect(),
            options: options(request.options),
            dest: request.destination.map(PathBuf::from),
        };
        let handle = self
            .engine
            .submit(spec, move |event| match event {
                core::JobEvent::Progress { done, total } => listener.progress(done, total),
                core::JobEvent::File(file) => listener.file_done(outcome(lang, file)),
                core::JobEvent::Finished { cancelled } => listener.finished(cancelled),
            })
            .map_err(thrown(lang))?;
        Ok(Arc::new(Job(handle)))
    }
}

fn outcome(lang: core::Lang, file: core::FileOutcome) -> Outcome {
    let names = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    };
    Outcome {
        inputs: names(&file.inputs),
        outputs: names(&file.outputs),
        failure: file.error.as_ref().map(|error| failure(lang, error)),
        failed_input: file.error.as_ref().and_then(|error| error.input),
        notices: file.notices.iter().map(|n| n.message(lang)).collect(),
        bytes_before: file.bytes_before,
        bytes_after: file.bytes_after,
    }
}

// ---------------------------------------------------------------- settings

/// The folder for the results and the options last used, kept in a file.
#[derive(uniffi::Object)]
pub struct SettingsStore {
    file: PathBuf,
    settings: Mutex<core::Settings>,
}

impl SettingsStore {
    fn lock(&self) -> MutexGuard<'_, core::Settings> {
        self.settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[uniffi::export]
impl SettingsStore {
    /// Reads the file. A missing or damaged one gives the defaults.
    #[uniffi::constructor]
    pub fn new(file: String) -> Arc<SettingsStore> {
        let file = PathBuf::from(file);
        Arc::new(SettingsStore {
            settings: Mutex::new(core::Settings::load(&file)),
            file,
        })
    }

    pub fn destination(&self) -> Option<String> {
        let settings = self.lock();
        let folder = settings.destination.as_ref()?;
        Some(folder.to_string_lossy().into_owned())
    }

    pub fn set_destination(&self, folder: Option<String>) {
        self.lock().destination = folder.map(PathBuf::from);
    }

    /// The options last used with a tool. Never passwords or pages.
    pub fn options(&self, tool: String) -> Vec<NamedValue> {
        let Ok(tool) = tool.parse() else {
            return Vec::new();
        };
        self.lock()
            .options(tool)
            .iter()
            .filter_map(|(key, value)| {
                let value = match value {
                    core::OptionValue::Text(text) => OptionValue::Text { text: text.clone() },
                    core::OptionValue::Int(number) => OptionValue::Number { number: *number },
                    core::OptionValue::Bool(flag) => OptionValue::Flag { flag: *flag },
                    core::OptionValue::Password(_) | core::OptionValue::Pages(_) => return None,
                };
                Some(NamedValue {
                    key: key.to_owned(),
                    value,
                })
            })
            .collect()
    }

    /// Keeps the options for the next time, leaving out passwords and pages.
    pub fn remember(&self, tool: String, values: Vec<NamedValue>) {
        if let Ok(tool) = tool.parse() {
            self.lock().remember(tool, &options(values));
        }
    }

    /// Writes the file. Blocks. Returns false when it cannot: losing a habit is not worth
    /// disturbing anyone.
    pub fn save(&self) -> bool {
        let settings = self.lock().clone();
        settings.save(&self.file).is_ok()
    }
}
