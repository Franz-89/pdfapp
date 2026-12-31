//! What a person can read or use in a window.
//!
//! The only ways to make an [`Element`] are the constructors of [`Node`](super::Node), which ask
//! for its name; the role follows from what it is. So nothing can be on the screen and be
//! missing for a screen reader. The other nodes only arrange and decorate.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use pdfapp_core::{Bitmap, Secret};
use pdfapp_desk::editor::Mark;

use super::board::{Board, Images};
use super::grid::Grid;
use super::icons::Icon;
use super::node::Align;
use super::palette::Color;

/// Says that an element is the same one from a tree to the next. It is also what tests and
/// assistive programs see as the automation id. Unique in the window.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(Arc<str>);

impl Id {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<T: Into<Arc<str>>> From<T> for Id {
    fn from(text: T) -> Id {
        Id(text.into())
    }
}

impl Id {
    /// Something in a grid, known by the key it has there.
    pub fn of_cell(grid: &Id, key: u32) -> Id {
        format!("{}/{key}", grid.as_str()).into()
    }

    /// The grid and the key, for an id made by [`of_cell`](Self::of_cell).
    pub fn as_cell(&self) -> Option<(Id, u32)> {
        let (grid, key) = self.0.rsplit_once('/')?;
        Some((grid.into(), key.parse().ok()?))
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// What an assistive program says an element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    Heading,
    Button,
    Link,
    CheckBox,
    RadioButton,
    ProgressBar,
    Slider,
    List,
    ListItem,
    Edit,
    ComboBox,
    Group,
    ScrollArea,
    /// The large pages of a document.
    Board,
    /// Takes the keyboard until it is answered.
    Dialog,
}

/// A part of the window where a screen reader can go at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landmark {
    /// What the window is about.
    Main,
    /// Where one goes from one thing to do to another.
    Navigation,
}

/// The sizes of text of Windows 11, with the height of their lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextStyle {
    Caption,
    Body,
    Strong,
    Subtitle,
    /// A number to be read from afar.
    Large,
}

impl TextStyle {
    pub const ALL: [TextStyle; 5] = [
        TextStyle::Caption,
        TextStyle::Body,
        TextStyle::Strong,
        TextStyle::Subtitle,
        TextStyle::Large,
    ];

    pub const fn font_size(self) -> f32 {
        match self {
            TextStyle::Caption => 12.0,
            TextStyle::Body | TextStyle::Strong => 14.0,
            TextStyle::Subtitle => 20.0,
            TextStyle::Large => 40.0,
        }
    }

    pub const fn line_height(self) -> f32 {
        match self {
            TextStyle::Caption => 16.0,
            TextStyle::Body | TextStyle::Strong => 20.0,
            TextStyle::Subtitle => 28.0,
            TextStyle::Large => 52.0,
        }
    }

    pub const fn is_bold(self) -> bool {
        matches!(self, TextStyle::Strong | TextStyle::Subtitle)
    }
}

/// How loud a text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Normal,
    Secondary,
    /// Something to correct.
    Problem,
    /// On a sheet, which is white in every theme.
    OnPaper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one thing to do next: filled with the green of the app.
    Primary,
    Secondary,
    /// Has no edge until the pointer is on it: for the symbols of a bar.
    Quiet,
    /// Round and small, on the corner of something in a grid. It is seen when that has the
    /// pointer or the keyboard.
    Badge,
    /// The scissors on a line between two pages. The line is there where the document is cut, and
    /// elsewhere only when the page after it has the pointer or the keyboard.
    Cut,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub kind: ButtonKind,
    pub icon: Option<Icon>,
    /// The name is written. Otherwise the symbol says it, and so does the tip.
    pub is_named: bool,
    /// Opens a menu.
    pub has_menu: bool,
    /// Stays down, when it can.
    pub is_on: Option<bool>,
    /// What a press does is to turn it on and off: an assistive program says which it is. The others
    /// that stay down say it with their name.
    pub toggles: bool,
    /// A colour to show in the place of the symbol.
    pub sample: Option<Color>,
}

impl Button {
    pub const fn new(kind: ButtonKind) -> Button {
        Button {
            kind,
            icon: None,
            is_named: true,
            has_menu: false,
            is_on: None,
            toggles: false,
            sample: None,
        }
    }
}

/// Drawings that say nothing that is not also written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picture {
    /// The three sheets of paper of the empty desk. They open when something is held above.
    Papers {
        is_open: bool,
    },
    Icon(Icon, Mood),
    /// How large the new files are compared with the old ones, from 0 to 1.
    Share(f32),
}

/// What the colour of a symbol says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Quiet,
    /// The green of the app.
    Own,
    Warning,
    /// Something to correct.
    Problem,
}

/// The colour behind a part of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Desk,
    Panel,
    Separator,
    /// A quiet box for something to know.
    Note,
    /// A passing message, above the rest.
    Toast,
    Dialog,
    /// Over the window while a dialog is open.
    Shade,
    /// Around the place where what is dragged can be left.
    DropFrame,
}

/// A picture that many places show: it is the same one when it is in the same place in memory.
#[derive(Clone)]
pub struct Shared(pub Arc<Bitmap>);

impl PartialEq for Shared {
    fn eq(&self, other: &Shared) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A sheet of paper with a page on it, as it will be when it is turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// Of the page as it is in the file.
    pub height_for_width: f32,
    /// Clockwise.
    pub angle: u16,
    pub picture: Option<Shared>,
    /// In the middle of a page that cannot be drawn.
    pub symbol: Option<Icon>,
    /// What was added to the page, over its picture.
    pub marks: Option<Marks>,
}

/// What was added to a page, in points of the page, and how wide this is.
#[derive(Clone, Debug, PartialEq)]
pub struct Marks {
    pub marks: Rc<Vec<Mark>>,
    pub images: Images,
    pub width: f32,
}

impl Sheet {
    /// Height for width, once turned.
    pub fn aspect(&self) -> f32 {
        if self.angle % 180 == 90 {
            1.0 / self.height_for_width
        } else {
            self.height_for_width
        }
    }
}

/// Something in a grid: a sheet with what is written under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub sheet: Sheet,
    pub title: String,
    /// Smaller, under the title.
    pub lines: Vec<String>,
    /// The position, when it matters.
    pub number: Option<String>,
    /// On the corner of the sheet.
    pub mark: Option<(Icon, Mood)>,
    pub is_selected: bool,
    /// There is a button under the first line: the title has only one.
    pub has_button: bool,
}

/// A page among the others of its document.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub sheet: Sheet,
    pub number: String,
    /// Smaller, under the number.
    pub detail: Option<String>,
    /// There is room for a detail, also when this page has none.
    pub has_details: bool,
    /// Which colour is beside the detail: it tells apart files next to each other.
    pub tint: Option<usize>,
    pub is_selected: bool,
    /// Being selected is not drawn: something else says it better.
    pub hides_selection: bool,
    /// It will be in no result.
    pub is_left_out: bool,
}

/// A quantity that is chosen by eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub value: f32,
    pub least: f32,
    pub most: f32,
}

impl Slider {
    /// How much an arrow changes it.
    pub fn step(&self) -> f32 {
        (self.most - self.least) / 20.0
    }

    /// From 0 to 1.
    pub fn share(&self) -> f32 {
        ((self.value - self.least) / (self.most - self.least).max(f32::EPSILON)).clamp(0.0, 1.0)
    }

    pub fn at(&self, share: f32) -> f32 {
        self.least + (self.most - self.least) * share.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text {
        style: TextStyle,
        tone: Tone,
        align: Align,
        /// Ends with dots where there is no more room, instead of going on below.
        is_one_line: bool,
    },
    Button(Button),
    CheckBox {
        checked: bool,
    },
    Radio {
        selected: bool,
    },
    /// A line of a list. Its name is its text.
    Row {
        detail: Option<String>,
        /// `None` when the list is made of things to do and not of things to choose.
        selected: Option<bool>,
        icon: Option<Icon>,
    },
    Progress {
        /// From 0 to 1, or `None` when it is not known.
        done: Option<f32>,
    },
    Slider(Slider),
    /// A colour among others, as a radio button. `None` is no colour at all.
    Swatch {
        color: Option<Color>,
        selected: bool,
    },
    /// Windows' own field, in a frame drawn here. The text is what the app has.
    Edit {
        text: String,
        hint: String,
        icon: Option<Icon>,
        /// The arrows up and down change it.
        is_number: bool,
    },
    /// Windows' own password field. What it holds cannot be read from another program, unless the
    /// person has asked to see it.
    Password {
        text: Secret,
        hint: String,
        /// Written as it is, as in any other field.
        is_shown: bool,
    },
    /// Windows' own drop-down list.
    Combo {
        choices: Vec<String>,
        selected: Option<usize>,
    },
    List,
    /// Of radio buttons.
    Choice,
    Group,
    Scroll,
    Dialog,
    /// A grid that scrolls, of which only what is visible is made.
    Grid(Grid),
    Cell(Box<Cell>),
    Page(Box<Page>),
    /// A sheet to draw on, with what has been drawn, and some words while it is empty.
    Pad {
        marks: Option<Marks>,
    },
    /// The large pages of a document being edited: see [`Board`].
    Board(Board),
    /// One of the pages of a board, with what was added to it.
    Leaf,
    /// Something added to a page of a board. The board draws it, and has the keyboard for it.
    Object {
        selected: bool,
        /// It is a text, and it is being written.
        is_writing: bool,
        /// It was already on the page: what was added is over it, wherever it is among the others.
        is_of_page: bool,
    },
}

/// Something with a name and a role. Made only by the constructors of [`Node`].
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub(super) id: Id,
    pub(super) name: String,
    pub(super) help: Option<String>,
    pub(super) tip: Option<String>,
    /// What is written, when it is not what is said.
    pub(super) written: Option<String>,
    /// The keys that do the same from anywhere.
    pub(super) keys: Option<String>,
    /// Its place among the titles of the window: 1 is the title of a page.
    pub(super) level: Option<u8>,
    pub(super) landmark: Option<Landmark>,
    pub(super) enabled: bool,
    pub(super) content: Content,
    /// Tab does not stop here: there is another way with the keyboard.
    pub(super) is_aside: bool,
    /// The mouse uses it and leaves the keyboard on the board, where the work is.
    pub(super) is_shy: bool,
    /// Gets the keyboard when what had it is gone.
    pub(super) is_entrance: bool,
    /// Keeps the keyboard while it is disabled, because that is only for a moment.
    pub(super) is_patient: bool,
    /// Is said together with something else, and would only be heard twice.
    pub(super) is_silent: bool,
    /// What is in the field must be corrected.
    pub(super) is_wrong: bool,
    /// Is said when it appears or changes, wherever the person is.
    pub(super) is_told: bool,
    pub(super) shown_as: Option<Look>,
}

/// How an element looks at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub hovered: bool,
    pub pressed: bool,
    /// Has the keyboard, and it must be visible.
    pub focused: bool,
}

impl Element {
    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// All that a sighted person reads here: the name, and the second line of a row.
    pub fn spoken(&self) -> String {
        match &self.content {
            Content::Row {
                detail: Some(detail),
                ..
            } => format!("{}, {detail}", self.name),
            _ => self.name.clone(),
        }
    }

    /// The text that is drawn.
    pub fn written(&self) -> &str {
        self.written.as_deref().unwrap_or(&self.name)
    }

    pub fn keys(&self) -> Option<&str> {
        self.keys.as_deref()
    }

    pub fn level(&self) -> Option<u8> {
        self.level
    }

    pub fn landmark(&self) -> Option<Landmark> {
        self.landmark
    }

    pub fn is_silent(&self) -> bool {
        self.is_silent
    }

    pub fn is_wrong(&self) -> bool {
        self.is_wrong
    }

    pub fn is_told(&self) -> bool {
        self.is_told
    }

    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }

    /// What appears near the pointer when it stays on the element.
    pub fn tip(&self) -> Option<&str> {
        self.tip.as_deref()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn role(&self) -> Role {
        match &self.content {
            Content::Text { .. } if self.level.is_some() => Role::Heading,
            Content::Text { .. } => Role::Text,
            Content::Button(button) if button.kind == ButtonKind::Link => Role::Link,
            Content::Button(_) => Role::Button,
            Content::CheckBox { .. } => Role::CheckBox,
            Content::Radio { .. } | Content::Swatch { .. } => Role::RadioButton,
            Content::Object {
                is_writing: true, ..
            } => Role::Edit,
            Content::Row { .. } | Content::Cell(_) | Content::Page(_) | Content::Object { .. } => {
                Role::ListItem
            }
            Content::Slider(_) => Role::Slider,
            Content::Progress { .. } => Role::ProgressBar,
            Content::Edit { .. } | Content::Password { .. } => Role::Edit,
            Content::Combo { .. } => Role::ComboBox,
            Content::List | Content::Grid(_) | Content::Leaf => Role::List,
            Content::Board(_) => Role::Board,
            Content::Choice | Content::Group | Content::Pad { .. } => Role::Group,
            Content::Scroll => Role::ScrollArea,
            Content::Dialog => Role::Dialog,
        }
    }

    /// Looks as it is, and not as an example of a state.
    pub fn is_live(&self) -> bool {
        self.shown_as.is_none()
    }

    /// Is a control of Windows, hosted among the elements drawn here.
    pub fn is_native(&self) -> bool {
        matches!(
            self.content,
            Content::Edit { .. } | Content::Password { .. } | Content::Combo { .. }
        )
    }

    /// Can be used with the mouse and the keyboard.
    pub fn is_control(&self) -> bool {
        self.is_native()
            || matches!(
                self.content,
                Content::Button(_)
                    | Content::CheckBox { .. }
                    | Content::Radio { .. }
                    | Content::Swatch { .. }
                    | Content::Board(_)
                    | Content::Row { .. }
                    | Content::Cell(_)
                    | Content::Page(_)
                    | Content::Slider(_)
            )
    }

    /// Is entered once with Tab, and then the arrows move inside.
    pub fn is_roving(&self) -> bool {
        matches!(self.content, Content::List | Content::Choice)
    }

    /// Chosen among its neighbours, when it is of the kind that can be.
    pub fn is_selected(&self) -> Option<bool> {
        match self.content {
            Content::Radio { selected }
            | Content::Swatch { selected, .. }
            | Content::Object {
                selected,
                is_writing: false,
                ..
            } => Some(selected),
            Content::Row { selected, .. } => selected,
            Content::Cell(ref cell) => Some(cell.is_selected),
            Content::Page(ref page) => Some(page.is_selected),
            _ => None,
        }
    }

    /// Its content moves when it is taller than its room.
    pub fn scrolls(&self) -> bool {
        matches!(
            self.content,
            Content::Scroll | Content::Grid(_) | Content::Board(_)
        )
    }

    pub fn as_grid(&self) -> Option<&Grid> {
        match &self.content {
            Content::Grid(grid) => Some(grid),
            _ => None,
        }
    }

    /// The text that is being written on a board.
    pub fn is_writing(&self) -> bool {
        matches!(
            self.content,
            Content::Object {
                is_writing: true,
                ..
            }
        )
    }

    pub fn as_board(&self) -> Option<&Board> {
        match &self.content {
            Content::Board(board) => Some(board),
            _ => None,
        }
    }

    /// Is a part of a board, which answers to the pointer in its place.
    pub fn is_on_board(&self) -> bool {
        matches!(self.content, Content::Leaf | Content::Object { .. })
    }

    /// The sheet of something in a grid.
    pub fn as_sheet(&self) -> Option<&Sheet> {
        match &self.content {
            Content::Cell(cell) => Some(&cell.sheet),
            Content::Page(page) => Some(&page.sheet),
            _ => None,
        }
    }

    pub fn as_slider(&self) -> Option<&Slider> {
        match &self.content {
            Content::Slider(slider) => Some(slider),
            _ => None,
        }
    }

    /// A button that opens a menu.
    pub fn has_menu(&self) -> bool {
        self.as_button().is_some_and(|button| button.has_menu)
    }

    pub fn as_button(&self) -> Option<&Button> {
        match &self.content {
            Content::Button(button) => Some(button),
            _ => None,
        }
    }
}
