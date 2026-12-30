//! What a window draws, as Swift sees it: copies of the readings of `pdfapp-desk`, with the words
//! already in the language of the person.
//!
//! Files and pages are told apart by number. A number is never used again for another file of the
//! same desk; those of the pages start again in every [`PageSet`].

use std::path::Path;

use pdfapp_core::{Accepts, OptionKind, OptionValue, ToolId};
use pdfapp_desk as desk;

use crate::PageSize;

pub(crate) fn path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What to draw again. See the constants of [`desk::Changes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Changes {
    pub stage: bool,
    pub files: bool,
    pub details: bool,
    pub options: bool,
    pub progress: bool,
    pub tools: bool,
    pub pages: bool,
    pub previews: bool,
    pub destination: bool,
    pub editor: bool,
    pub question: bool,
}

impl From<desk::Changes> for Changes {
    fn from(changes: desk::Changes) -> Changes {
        let has = |one| changes.contains(one);
        Changes {
            stage: has(desk::Changes::STAGE),
            files: has(desk::Changes::FILES),
            details: has(desk::Changes::DETAILS),
            options: has(desk::Changes::OPTIONS),
            progress: has(desk::Changes::PROGRESS),
            tools: has(desk::Changes::TOOLS),
            pages: has(desk::Changes::PAGES),
            previews: has(desk::Changes::PREVIEWS),
            destination: has(desk::Changes::DESTINATION),
            editor: has(desk::Changes::EDITOR),
            question: has(desk::Changes::QUESTION),
        }
    }
}

/// What the interface must ask or tell, once.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DeskEvent {
    Skipped {
        message: String,
    },
    /// To answer with `unlock` or `give_up_password`. The question may go away by itself: see
    /// `password_asked_for`.
    PasswordNeeded {
        file: u32,
        title: String,
    },
    /// When it is not right the question stays open.
    PasswordTried {
        file: u32,
        is_right: bool,
    },
    /// The answer to `close`.
    CanClose,
}

impl From<desk::DeskEvent> for DeskEvent {
    fn from(event: desk::DeskEvent) -> DeskEvent {
        match event {
            desk::DeskEvent::Skipped { message } => DeskEvent::Skipped { message },
            desk::DeskEvent::PasswordNeeded { file, title } => DeskEvent::PasswordNeeded {
                file: file.0,
                title,
            },
            desk::DeskEvent::PasswordTried { file, is_right } => DeskEvent::PasswordTried {
                file: file.0,
                is_right,
            },
            desk::DeskEvent::CanClose => DeskEvent::CanClose,
        }
    }
}

/// Everything that is new since the last time.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct News {
    pub changes: Changes,
    pub events: Vec<DeskEvent>,
    /// The pictures that are ready.
    pub drawn: Vec<PreviewRequest>,
    /// Those that could not be drawn, and will not be until their file changes.
    pub not_drawn: Vec<PreviewRequest>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Stage {
    Tools,
    Options,
    Running,
    Results,
}

impl From<desk::Stage> for Stage {
    fn from(stage: desk::Stage) -> Stage {
        match stage {
            desk::Stage::Tools => Stage::Tools,
            desk::Stage::Options => Stage::Options,
            desk::Stage::Running => Stage::Running,
            desk::Stage::Results => Stage::Results,
        }
    }
}

// -------------------------------------------------------------------------------------- the tools

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeskTool {
    /// The stable name, such as `images-to-pdf`.
    pub id: String,
    pub name: String,
    pub description: String,
}

impl From<desk::ToolView> for DeskTool {
    fn from(tool: desk::ToolView) -> DeskTool {
        DeskTool {
            id: tool.id.to_string(),
            name: tool.name.to_owned(),
            description: tool.description.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeskToolGroup {
    /// `None` for what was found by searching: one list, the best first.
    pub title: Option<String>,
    pub tools: Vec<DeskTool>,
}

impl From<desk::ToolGroup> for DeskToolGroup {
    fn from(group: desk::ToolGroup) -> DeskToolGroup {
        DeskToolGroup {
            title: group.title.map(str::to_owned),
            tools: group.tools.into_iter().map(Into::into).collect(),
        }
    }
}

/// The kinds of file that can be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FileKinds {
    pub pdf: bool,
    /// Also the photos, when the app reads them.
    pub images: bool,
}

impl From<Accepts> for FileKinds {
    fn from(accepts: Accepts) -> FileKinds {
        FileKinds {
            pdf: accepts.pdf,
            images: accepts.images,
        }
    }
}

// ------------------------------------------------------------------------------------ the options

/// No `Debug`: it can hold a password.
#[derive(Clone, PartialEq, uniffi::Record)]
pub struct DeskOption {
    pub key: String,
    pub label: String,
    pub control: OptionControl,
    /// What to write in the field while it is empty.
    pub placeholder: Option<String>,
    /// What to correct. It takes the place of the hint.
    pub problem: Option<String>,
    pub hint: Option<String>,
}

/// How to show an option, with its value. `typed` is what is in the field: to be given back with
/// `type_option`.
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum OptionControl {
    /// To be given back with `choose_option`.
    Choice {
        choices: Vec<OptionChoice>,
        chosen: String,
    },
    /// It can be out of the limits, or not even a number, while it is being typed.
    Number {
        min: i64,
        max: i64,
        typed: String,
    },
    /// To be given back with `switch_option`.
    Flag {
        is_on: bool,
    },
    Text {
        typed: String,
    },
    Password {
        typed: String,
    },
    /// A range such as `1-3, 5`. It also changes when the pages are chosen in the grid.
    Pages {
        typed: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OptionChoice {
    pub value: String,
    pub label: String,
}

impl From<desk::OptionView> for DeskOption {
    fn from(option: desk::OptionView) -> DeskOption {
        let typed = match &option.value {
            OptionValue::Text(text) => text.clone(),
            OptionValue::Int(number) => number.to_string(),
            OptionValue::Password(password) => password.reveal().to_owned(),
            OptionValue::Bool(_) | OptionValue::Pages(_) | OptionValue::Edits(_) => String::new(),
        };
        let choices = option.choices.iter().map(|choice| OptionChoice {
            value: choice.value.to_owned(),
            label: choice.label.to_owned(),
        });
        DeskOption {
            key: option.key.to_owned(),
            label: option.label.to_owned(),
            control: match option.kind {
                OptionKind::Choice { .. } => OptionControl::Choice {
                    choices: choices.collect(),
                    chosen: typed,
                },
                OptionKind::Int { min, max, .. } => OptionControl::Number { min, max, typed },
                OptionKind::Bool { .. } => OptionControl::Flag {
                    is_on: option.value == OptionValue::Bool(true),
                },
                OptionKind::Text => OptionControl::Text { typed },
                OptionKind::Password => OptionControl::Password { typed },
                OptionKind::PageRange { .. } | OptionKind::PageList | OptionKind::Edits => {
                    OptionControl::Pages { typed }
                }
            },
            placeholder: option.placeholder.map(str::to_owned),
            problem: option.problem,
            hint: option.hint.map(str::to_owned),
        }
    }
}

/// Something to know before starting.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Advice {
    pub kind: AdviceKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AdviceKind {
    /// It goes with a button for `retry`.
    Failed,
    /// It goes with a button for `ask_passwords`.
    Locked,
    Damaged,
    Signed,
    PasswordLost,
    NotStarted,
}

impl From<desk::Advice> for Advice {
    fn from(advice: desk::Advice) -> Advice {
        Advice {
            kind: match advice.kind {
                desk::AdviceKind::Failed => AdviceKind::Failed,
                desk::AdviceKind::Locked => AdviceKind::Locked,
                desk::AdviceKind::Damaged => AdviceKind::Damaged,
                desk::AdviceKind::Signed => AdviceKind::Signed,
                desk::AdviceKind::PasswordLost => AdviceKind::PasswordLost,
                desk::AdviceKind::NotStarted => AdviceKind::NotStarted,
            },
            message: advice.message,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Destination {
    pub folder: String,
    pub is_missing: bool,
}

impl From<desk::Destination> for Destination {
    fn from(destination: desk::Destination) -> Destination {
        Destination {
            folder: path(&destination.folder),
            is_missing: destination.is_missing,
        }
    }
}

// -------------------------------------------------------------------------------------- the files

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FileState {
    Checking,
    Ready,
    Locked,
    Failed,
}

/// A file on the desk: one that was added, or a result.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeskFile {
    pub id: u32,
    pub name: String,
    pub path: String,
    pub state: FileState,
    /// The line under the name: why it failed, or how large it is.
    pub caption: String,
    /// What to know about it in a word, such as that it is signed.
    pub mark: Option<String>,
    pub is_signed: bool,
    pub has_warning: bool,
    /// Its place in the result, from 1, when the order matters.
    pub number: Option<u32>,
    /// How far to turn the sheet, clockwise, to show what the tool will do.
    pub angle: u16,
    /// The size of the first page.
    pub size: Option<PageSize>,
    /// Everything above for who listens.
    pub label: String,
}

impl From<desk::FileView> for DeskFile {
    fn from(file: desk::FileView) -> DeskFile {
        DeskFile {
            id: file.id.0,
            name: file.name,
            path: path(&file.path),
            state: match file.state {
                desk::FileState::Checking => FileState::Checking,
                desk::FileState::Ready => FileState::Ready,
                desk::FileState::Locked => FileState::Locked,
                desk::FileState::Failed => FileState::Failed,
            },
            caption: file.caption,
            mark: file.mark,
            is_signed: file.is_signed,
            has_warning: file.has_warning,
            number: file.number.map(|number| number as u32),
            angle: file.angle,
            size: file.size.map(Into::into),
            label: file.label,
        }
    }
}

/// The words for the title of the window.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Title {
    pub title: String,
    pub detail: Option<String>,
}

// -------------------------------------------------------------------------------------- the pages

/// Which pages are in the grid. The numbers of the pages are only good for the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PageSet {
    /// A document being put together.
    Arranged { number: u32 },
    /// The pages of a file, to choose some.
    Chosen { file: u32 },
}

/// The pages on screen in the place of the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageGrid {
    pub set: PageSet,
    /// The pages can be selected now.
    pub is_open: bool,
    /// Those selected are what the tool works on. Not with "every so many pages": then there is
    /// nothing to choose, and the pages selected only show what will be done.
    pub is_chosen_by_hand: bool,
    /// Each part of what is chosen is a file.
    pub is_splitting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct PageTile {
    pub id: u32,
    pub file: u32,
    /// From 0, in its file.
    pub page: u32,
}

impl From<desk::PageTile> for PageTile {
    fn from(tile: desk::PageTile) -> PageTile {
        PageTile {
            id: tile.id.0,
            file: tile.file.0,
            page: tile.page,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageCut {
    /// The document is cut here. Otherwise it could be.
    pub is_made: bool,
    /// It can be cut or joined here now, with `toggle_cut`.
    pub can_change: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeskPage {
    pub tile: PageTile,
    pub size: Option<PageSize>,
    /// Its place in the grid, from 1.
    pub number: u32,
    /// How far to turn it, clockwise.
    pub angle: u16,
    /// The line under the number, such as the file it comes from.
    pub detail: Option<String>,
    /// Which color tells it from the others.
    pub tint: Option<u32>,
    pub is_left_out: bool,
    /// What there is between this page and the one before, when splitting.
    pub cut: Option<PageCut>,
    /// Everything above for who listens.
    pub label: String,
}

impl From<desk::PageView> for DeskPage {
    fn from(page: desk::PageView) -> DeskPage {
        DeskPage {
            tile: page.tile.into(),
            size: page.size.map(Into::into),
            number: page.number as u32,
            angle: page.angle,
            detail: page.detail,
            tint: page.tint.map(|tint| tint as u32),
            is_left_out: page.is_left_out,
            cut: page.cut.map(|cut| PageCut {
                is_made: cut.is_made,
                can_change: cut.can_change,
            }),
            label: page.label,
        }
    }
}

/// What to do with some pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PageCommand {
    RotateLeft,
    RotateRight,
    Duplicate,
    Delete,
    Earlier,
    Later,
    /// The interface asks which files, and calls `add`.
    Insert,
    /// Undo everything.
    Reset,
    /// Make a file of some pages, when splitting.
    Divide,
}

impl From<PageCommand> for desk::PageCommand {
    fn from(command: PageCommand) -> desk::PageCommand {
        match command {
            PageCommand::RotateLeft => desk::PageCommand::RotateLeft,
            PageCommand::RotateRight => desk::PageCommand::RotateRight,
            PageCommand::Duplicate => desk::PageCommand::Duplicate,
            PageCommand::Delete => desk::PageCommand::Delete,
            PageCommand::Earlier => desk::PageCommand::Earlier,
            PageCommand::Later => desk::PageCommand::Later,
            PageCommand::Insert => desk::PageCommand::Insert,
            PageCommand::Reset => desk::PageCommand::Reset,
            PageCommand::Divide => desk::PageCommand::Divide,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct PreviewRequest {
    pub file: u32,
    /// From 0.
    pub page: u32,
    /// The longest side: one of those that `preview_pixels` gives.
    pub pixels: u32,
}

impl From<PreviewRequest> for desk::PreviewRequest {
    fn from(request: PreviewRequest) -> desk::PreviewRequest {
        desk::PreviewRequest {
            file: desk::FileId(request.file),
            page: request.page,
            pixels: request.pixels,
        }
    }
}

impl From<desk::PreviewRequest> for PreviewRequest {
    fn from(request: desk::PreviewRequest) -> PreviewRequest {
        PreviewRequest {
            file: request.file.0,
            page: request.page,
            pixels: request.pixels,
        }
    }
}

// ------------------------------------------------------------------------------------ the results

/// What came out of a job, ready to be told.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct JobSummary {
    pub tool: DeskTool,
    pub title: String,
    pub detail: String,
    /// The new files, in the order of those they come from.
    pub created: Vec<String>,
    /// The folders where they are, in order.
    pub folders: Vec<String>,
    pub saving: Option<JobSaving>,
    /// The problems to tell, and how many more there are in words.
    pub problems: Vec<JobProblem>,
    pub more_problems: Option<String>,
    pub notes: Vec<JobNote>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JobProblem {
    /// The name of the file, or how many they are.
    pub file: String,
    pub message: String,
}

/// Something to know about some results.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JobNote {
    /// How many files it is about, when they are more than one.
    pub files: Option<String>,
    pub message: String,
}

/// How much smaller the results are.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct JobSaving {
    /// From 0 to 1.
    pub fraction: f64,
    /// Such as `−35%`.
    pub percent: String,
    /// The same for who listens.
    pub spoken: String,
    /// Such as `2 MB → 1.3 MB`.
    pub sizes: String,
}

pub(crate) fn summary(
    lang: pdfapp_core::Lang,
    tool: DeskTool,
    summary: &desk::Summary,
) -> JobSummary {
    let (problems, more_problems) = summary.told();
    let paths = |paths: &mut dyn Iterator<Item = &Path>| paths.map(path).collect();
    JobSummary {
        tool,
        title: summary.title(),
        detail: summary.detail(),
        created: paths(&mut summary.created().iter().map(|file| file.as_path())),
        folders: paths(&mut summary.folders().into_iter()),
        saving: summary.saving().map(|saving| JobSaving {
            fraction: saving.fraction,
            percent: saving.percent,
            spoken: saving.spoken,
            sizes: saving.sizes,
        }),
        problems: problems
            .into_iter()
            .map(|problem| JobProblem {
                file: problem.file,
                message: problem.message,
            })
            .collect(),
        more_problems,
        notes: summary
            .notes()
            .iter()
            .map(|note| JobNote {
                files: (note.files > 1).then(|| desk::counted(lang, "app.files", note.files)),
                message: note.message.clone(),
            })
            .collect(),
    }
}

pub(crate) fn tool(lang: pdfapp_core::Lang, id: ToolId) -> DeskTool {
    DeskTool {
        id: id.to_string(),
        name: pdfapp_core::texts::tool_name(lang, id).to_owned(),
        description: pdfapp_core::texts::tool_description(lang, id).to_owned(),
    }
}
