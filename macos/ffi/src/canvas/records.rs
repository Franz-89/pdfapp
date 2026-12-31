//! What the editor shows around the pages, as Swift sees it: copies of the types of
//! `pdfapp_desk::editor`, with the same names after `Editor`.

use pdfapp_desk::editor as ed;
use pdfapp_page as page;

/// The same enum on the two sides, with nothing inside its cases.
macro_rules! same {
    ($(#[$about:meta])* $name:ident = $theirs:path { $($case:ident),* $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
        pub enum $name { $($case),* }

        impl From<$theirs> for $name {
            fn from(one: $theirs) -> $name {
                use $theirs as Theirs;
                match one { $(Theirs::$case => $name::$case),* }
            }
        }

        impl From<$name> for $theirs {
            fn from(one: $name) -> $theirs {
                use $theirs as Theirs;
                match one { $($name::$case => Theirs::$case),* }
            }
        }
    };
}
pub(super) use same;

same! {
    EditorTool = ed::Tool {
        Select, Text, Image, Highlight, Rectangle, Ellipse, Line, Arrow, Ink, Signature,
    }
}

same! {
    EditorProperty = ed::Property {
        Font, TextSize, Bold, Italic, Align, LineSpacing, Color, Border, Fill, Width, Opacity,
    }
}

same! { EditorOrder = ed::Order { Front, Forward, Backward, Back } }
same! { EditorFamily = page::Family { Sans, Serif, Mono } }
same! { EditorAlign = page::Align { Left, Center, Right } }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct EditorColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl From<page::Color> for EditorColor {
    fn from(page::Color(red, green, blue): page::Color) -> EditorColor {
        EditorColor { red, green, blue }
    }
}

impl From<EditorColor> for page::Color {
    fn from(color: EditorColor) -> page::Color {
        page::Color(color.red, color.green, color.blue)
    }
}

/// Something to do, for `Canvas.run`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum EditorCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Escape,
    Delete,
    Duplicate,
    Arrange { order: EditorOrder },
    Nudge { x: f64, y: f64 },
    Grow { x: f64, y: f64 },
    Turn { degrees: f64 },
    Next,
    Previous,
    EditText,
    Bold,
    Italic,
    Insert,
    ZoomIn,
    ZoomOut,
    BringBack,
    ReplaceImage,
    OtherKind,
    Zoom { zoom: f64 },
    NewSignature,
    ForgetSignature,
    ActualSize,
    FitPage,
    FitWidth,
}

/// Both ways at once, so that a case cannot be forgotten in one of them.
macro_rules! commands {
    ($($plain:ident),* $(,)?) => {
        impl From<ed::Command> for EditorCommand {
            fn from(command: ed::Command) -> EditorCommand {
                match command {
                    $(ed::Command::$plain => EditorCommand::$plain,)*
                    ed::Command::Arrange(order) => EditorCommand::Arrange { order: order.into() },
                    ed::Command::Nudge(x, y) => EditorCommand::Nudge { x, y },
                    ed::Command::Grow(x, y) => EditorCommand::Grow { x, y },
                    ed::Command::Turn(degrees) => EditorCommand::Turn { degrees },
                    ed::Command::Zoom(zoom) => EditorCommand::Zoom { zoom },
                }
            }
        }

        impl From<EditorCommand> for ed::Command {
            fn from(command: EditorCommand) -> ed::Command {
                match command {
                    $(EditorCommand::$plain => ed::Command::$plain,)*
                    EditorCommand::Arrange { order } => ed::Command::Arrange(order.into()),
                    EditorCommand::Nudge { x, y } => ed::Command::Nudge(x, y),
                    EditorCommand::Grow { x, y } => ed::Command::Grow(x, y),
                    EditorCommand::Turn { degrees } => ed::Command::Turn(degrees),
                    EditorCommand::Zoom { zoom } => ed::Command::Zoom(zoom),
                }
            }
        }
    };
}

commands!(
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Escape,
    Delete,
    Duplicate,
    Next,
    Previous,
    EditText,
    Bold,
    Italic,
    Insert,
    ZoomIn,
    ZoomOut,
    BringBack,
    ReplaceImage,
    OtherKind,
    NewSignature,
    ForgetSignature,
    ActualSize,
    FitPage,
    FitWidth,
);

/// A property to change, for `Canvas.change`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum EditorChange {
    Font { family: EditorFamily },
    Bold { is_on: bool },
    Italic { is_on: bool },
    TextSize { points: f64 },
    Align { align: EditorAlign },
    LineSpacing { times: f64 },
    Color { color: EditorColor },
    Border { color: Option<EditorColor> },
    Fill { color: Option<EditorColor> },
    Width { points: f64 },
    Opacity { part: f32 },
}

impl From<ed::Change> for EditorChange {
    fn from(change: ed::Change) -> EditorChange {
        match change {
            ed::Change::Font(family) => EditorChange::Font {
                family: family.into(),
            },
            ed::Change::Bold(is_on) => EditorChange::Bold { is_on },
            ed::Change::Italic(is_on) => EditorChange::Italic { is_on },
            ed::Change::TextSize(points) => EditorChange::TextSize { points },
            ed::Change::Align(align) => EditorChange::Align {
                align: align.into(),
            },
            ed::Change::LineSpacing(times) => EditorChange::LineSpacing { times },
            ed::Change::Color(color) => EditorChange::Color {
                color: color.into(),
            },
            ed::Change::Border(color) => EditorChange::Border {
                color: color.map(Into::into),
            },
            ed::Change::Fill(color) => EditorChange::Fill {
                color: color.map(Into::into),
            },
            ed::Change::Width(points) => EditorChange::Width { points },
            ed::Change::Opacity(part) => EditorChange::Opacity { part },
        }
    }
}

impl From<EditorChange> for ed::Change {
    fn from(change: EditorChange) -> ed::Change {
        match change {
            EditorChange::Font { family } => ed::Change::Font(family.into()),
            EditorChange::Bold { is_on } => ed::Change::Bold(is_on),
            EditorChange::Italic { is_on } => ed::Change::Italic(is_on),
            EditorChange::TextSize { points } => ed::Change::TextSize(points),
            EditorChange::Align { align } => ed::Change::Align(align.into()),
            EditorChange::LineSpacing { times } => ed::Change::LineSpacing(times),
            EditorChange::Color { color } => ed::Change::Color(color.into()),
            EditorChange::Border { color } => ed::Change::Border(color.map(Into::into)),
            EditorChange::Fill { color } => ed::Change::Fill(color.map(Into::into)),
            EditorChange::Width { points } => ed::Change::Width(points),
            EditorChange::Opacity { part } => ed::Change::Opacity(part),
        }
    }
}

// ----------------------------------------------------------------------------- keys and pointer

/// The keys that are the same on all keyboards, and those that write something.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EditorKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Enter,
    Escape,
    Tab,
    F2,
    /// What it would write without modifiers. Only its first character counts.
    Character {
        typed: String,
    },
}

macro_rules! keys {
    ($($plain:ident),* $(,)?) => {
        impl From<ed::Key> for EditorKey {
            fn from(key: ed::Key) -> EditorKey {
                match key {
                    $(ed::Key::$plain => EditorKey::$plain,)*
                    ed::Key::Character(typed) => EditorKey::Character { typed: typed.to_string() },
                    // No shortcut is written with it.
                    ed::Key::Digit(digit) => EditorKey::Character { typed: digit.to_string() },
                }
            }
        }

        impl EditorKey {
            /// `None` for a character that is not there.
            pub(super) fn theirs(&self) -> Option<ed::Key> {
                Some(match self {
                    $(EditorKey::$plain => ed::Key::$plain,)*
                    EditorKey::Character { typed } => ed::Key::Character(typed.chars().next()?),
                })
            }
        }
    };
}

keys!(
    Left, Right, Up, Down, Home, End, PageUp, PageDown, Backspace, Delete, Enter, Escape, Tab, F2,
);

/// The keys held: `primary` is ⌘, `alt` is ⌥.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, uniffi::Record)]
pub struct EditorHeld {
    pub shift: bool,
    pub primary: bool,
    pub alt: bool,
}

impl From<EditorHeld> for ed::Modifiers {
    fn from(held: EditorHeld) -> ed::Modifiers {
        ed::Modifiers {
            shift: held.shift,
            primary: held.primary,
            alt: held.alt,
        }
    }
}

impl From<ed::Modifiers> for EditorHeld {
    fn from(held: ed::Modifiers) -> EditorHeld {
        EditorHeld {
            shift: held.shift,
            primary: held.primary,
            alt: held.alt,
        }
    }
}

same! { EditorAnswer = ed::Answer { Ignored, Done, Copy, Cut, Paste } }

same! {
    /// What an element of a page is. The last three are of the document itself.
    EditorObjectKind = ed::ObjectKind {
        Text, Image, Shape, Drawing, Highlight, Signature, Line, Picture, PagePicture,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum EditorCursor {
    Arrow,
    Move,
    Text,
    Cross,
    /// In degrees, clockwise from the horizontal.
    Resize {
        angle: f64,
    },
    Rotate,
}

impl From<ed::Cursor> for EditorCursor {
    fn from(cursor: ed::Cursor) -> EditorCursor {
        match cursor {
            ed::Cursor::Arrow => EditorCursor::Arrow,
            ed::Cursor::Move => EditorCursor::Move,
            ed::Cursor::Text => EditorCursor::Text,
            ed::Cursor::Cross => EditorCursor::Cross,
            ed::Cursor::Resize(angle) => EditorCursor::Resize { angle },
            ed::Cursor::Rotate => EditorCursor::Rotate,
        }
    }
}

/// What the app must do or tell, once.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EditorEvent {
    /// Only for who listens to a screen reader.
    Say {
        words: String,
    },
    /// For everybody: a passing message.
    Tell {
        words: String,
    },
    ChooseImages,
    MakeSignature,
    /// To a command that had to wait: `Copy` or `Cut`.
    Answer {
        answer: EditorAnswer,
    },
}

impl From<ed::Event> for EditorEvent {
    fn from(event: ed::Event) -> EditorEvent {
        match event {
            ed::Event::Say(words) => EditorEvent::Say { words },
            ed::Event::Tell(words) => EditorEvent::Tell { words },
            ed::Event::ChooseImages => EditorEvent::ChooseImages,
            ed::Event::MakeSignature => EditorEvent::MakeSignature,
            ed::Event::Answer(answer) => EditorEvent::Answer {
                answer: answer.into(),
            },
        }
    }
}

// ------------------------------------------------------------------------- tools, menus, panel

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorToolGroup {
    /// `None` for a tool by itself.
    pub label: Option<String>,
    pub tools: Vec<EditorToolItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorToolItem {
    pub tool: EditorTool,
    pub label: String,
    pub hint: String,
    pub is_chosen: bool,
}

impl From<ed::ToolGroup> for EditorToolGroup {
    fn from(group: ed::ToolGroup) -> EditorToolGroup {
        let tools = group.tools.into_iter().map(|item| EditorToolItem {
            tool: item.tool.into(),
            label: item.label,
            hint: item.hint,
            is_chosen: item.is_chosen,
        });
        EditorToolGroup {
            label: group.label,
            tools: tools.collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorItem {
    pub command: EditorCommand,
    pub label: String,
    pub shortcut: Option<EditorShortcut>,
    pub is_enabled: bool,
    pub is_checked: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorShortcut {
    pub key: EditorKey,
    pub held: EditorHeld,
    /// Such as "⇧⌘Z".
    pub words: String,
}

impl From<ed::Item> for EditorItem {
    fn from(item: ed::Item) -> EditorItem {
        EditorItem {
            command: item.command.into(),
            label: item.label,
            shortcut: item.shortcut.map(|shortcut| EditorShortcut {
                key: shortcut.key.into(),
                held: shortcut.held.into(),
                words: shortcut.words,
            }),
            is_enabled: item.is_enabled,
            is_checked: item.is_checked,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorMenu {
    pub label: String,
    /// `None` is a line between two groups.
    pub entries: Vec<Option<EditorItem>>,
}

pub(super) fn entries(entries: Vec<ed::Entry>) -> Vec<Option<EditorItem>> {
    let entry = |entry| match entry {
        ed::Entry::Item(item) => Some(item.into()),
        ed::Entry::Line => None,
    };
    entries.into_iter().map(entry).collect()
}

impl From<ed::Menu> for EditorMenu {
    fn from(menu: ed::Menu) -> EditorMenu {
        EditorMenu {
            label: menu.label,
            entries: entries(menu.entries),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorPanel {
    pub name: String,
    pub title: String,
    pub notes: Vec<String>,
    pub fields: Vec<EditorField>,
    pub buttons: Vec<EditorItem>,
    pub mixed: String,
    pub other_color: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorField {
    pub property: EditorProperty,
    pub label: String,
    pub control: EditorControl,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EditorControl {
    Choices {
        choices: Vec<EditorChoice>,
    },
    /// `None` when some have it and others do not.
    Toggle {
        is_on: Option<bool>,
        press: EditorChange,
    },
    Number {
        number: EditorNumber,
    },
    Color {
        /// `None` is no colour at all, or different ones when `is_mixed`.
        color: Option<EditorColor>,
        is_mixed: bool,
        choices: Vec<EditorColorChoice>,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorChoice {
    pub label: String,
    pub is_chosen: bool,
    pub change: EditorChange,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorColorChoice {
    pub label: String,
    pub color: Option<EditorColor>,
    pub is_chosen: bool,
    pub change: EditorChange,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorNumber {
    pub value: Option<f64>,
    pub words: String,
    pub least: f64,
    pub most: f64,
    pub step: f64,
    /// As they are written, with their unit.
    pub usual_words: Vec<String>,
}

impl From<ed::Panel> for EditorPanel {
    fn from(panel: ed::Panel) -> EditorPanel {
        EditorPanel {
            name: panel.name,
            title: panel.title,
            notes: panel.notes,
            fields: panel.fields.into_iter().map(Into::into).collect(),
            buttons: panel.buttons.into_iter().map(Into::into).collect(),
            mixed: panel.mixed,
            other_color: panel.other_color,
        }
    }
}

impl From<ed::Field> for EditorField {
    fn from(field: ed::Field) -> EditorField {
        let choice = |choice: ed::Choice| EditorChoice {
            label: choice.label,
            is_chosen: choice.is_chosen,
            change: choice.change.into(),
        };
        let color = |choice: ed::ColorChoice| EditorColorChoice {
            label: choice.label,
            color: choice.color.map(Into::into),
            is_chosen: choice.is_chosen,
            change: choice.change.into(),
        };
        let control = match field.control {
            ed::Control::Choices(choices) => EditorControl::Choices {
                choices: choices.into_iter().map(choice).collect(),
            },
            ed::Control::Switch { is_on, press } => EditorControl::Toggle {
                is_on,
                press: press.into(),
            },
            ed::Control::Number(number) => EditorControl::Number {
                number: EditorNumber {
                    value: number.value,
                    words: number.words,
                    least: number.least,
                    most: number.most,
                    step: number.step,
                    usual_words: number.usual_words,
                },
            },
            ed::Control::Color { value, choices } => EditorControl::Color {
                color: value.same().flatten().map(Into::into),
                is_mixed: value == ed::Shared::Mixed,
                choices: choices.into_iter().map(color).collect(),
            },
        };
        EditorField {
            property: field.property.into(),
            label: field.label,
            control,
        }
    }
}
