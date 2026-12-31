//! What a window asks of an app, and what an app asks of a window.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{Accepts, Secret};
use pdfapp_desk::editor::{Clip, Cursor, Editor, Key, Picture};

use super::board::{Hand, Seen};
use super::element::Id;
use super::geometry::{Point, Rect, Size};
use super::node::Node;
use super::palette::Color;

/// What a person did.
#[derive(Clone, Debug)]
pub enum Event {
    /// A button, a link or a row was used.
    Pressed(Id),
    /// A check box was used: the app decides whether it changes.
    Toggled(Id),
    /// A radio button or a row that can be chosen.
    Selected(Id),
    Edited(Id, String),
    PasswordEdited(Id, Secret),
    /// Enter in a field.
    Submitted(Id),
    /// The arrows up and down in a field: true for up, which in a number is more.
    Stepped(Id, bool),
    /// Another line of a drop-down list.
    Picked(Id, usize),
    /// These, by their keys, are now the ones selected in a grid.
    Chosen(Id, BTreeSet<u32>),
    /// The same while a rectangle goes over them, as one thing done by the person.
    Swept(Id, Sweep),
    /// Enter or a double click on something in a grid.
    Opened(Id),
    /// Some things of a grid were dragged.
    Moved(Id, Moved),
    /// A slider was moved here.
    Slid(Id, f32),
    /// The same on a board, at a point of the window.
    DroppedAt(Vec<PathBuf>, Point),
    /// Letters for the text that is being written on a board.
    Typed(Typed),
    /// An assistive program selects a part of that text, in bytes.
    TextSelected(Range<usize>),
    /// The pointer moved on the board, with the button down, through all these places in this order.
    Traced(Vec<pdfapp_desk::editor::Pointer>),
    /// An image is taking long to be read.
    StillReading,
    /// The answer to [`Task::Copy`]: what is cut is removed only now, and only when it is safe.
    Copied {
        cuts: bool,
        how: Put,
    },
    /// The answer to [`Task::Paste`].
    Pasted(Pasted),
    /// The keyboard has left a field.
    Left(Id),
    /// Something was done on a board.
    Board(Hand),
    /// Something was drawn on a [`Node::pad`]: where, from its corner.
    Pen(Id, Pen),
    /// The keyboard is wanted on something that is on a board.
    Reached(Id),
    /// The answer to [`Task::ChooseColor`].
    ColorChosen(Color),
    /// The wheel was turned with Ctrl on a grid of pages: so many steps, more than none to see
    /// them larger.
    Zoomed(Id, f32),
    /// The menu was asked for, on an element or where there is none.
    MenuAsked(Option<Id>, MenuPlace),
    /// Something was picked in a menu given with [`Task::Menu`].
    MenuPicked(u32),
    Pressing(Shortcut),
    /// Files from another program, and the position in the grid when it matters.
    Dropped(Vec<PathBuf>, Option<usize>),
    /// The answers of the dialogs of Windows. Nothing comes when the person gives up.
    FilesChosen(Vec<PathBuf>),
    FolderChosen(PathBuf),
    /// The answer of Windows to [`Task::Open`] and [`Task::ShowInFolder`], when it is no.
    CouldNotOpen,
    CouldNotShow,
    /// There were more folders than can be opened at once.
    ShownOnly(usize),
    /// Files of a program that was started again.
    Handed(Vec<PathBuf>),
    /// The time asked with [`Task::Wait`] has gone.
    TimeIsUp,
    /// The window came to the front.
    CameToFront,
}

/// What a pen does on a sheet, or what is used in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Down(Point),
    Moves(Point),
    Up,
}

/// What comes from the keyboard, or from an input method of Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Letters(String),
    /// Not yet decided: they take the place of those of before. The caret is so many units of UTF-16
    /// after the start.
    Composing(String, usize),
    /// Nothing is left of what was not decided.
    GivenUp,
    /// The keyboard goes elsewhere: what is not decided stays as it is.
    Kept,
}

/// What was in the clipboard.
#[derive(Clone, Debug)]
pub enum Pasted {
    /// Copied by this same program.
    Clip(Clip),
    /// The same, by another one like it.
    Objects(Vec<u8>),
    /// A PNG or a JPEG.
    Image(Vec<u8>),
    Files(Vec<PathBuf>),
    Text(String),
}

/// How it went to put something in the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Done,
    /// Another program has the clipboard, and does not give it back.
    Busy,
    /// It came late, and something else was copied meanwhile, which is not to be lost.
    Overtaken,
}

/// What goes in the clipboard.
#[derive(Clone, Debug, Default)]
pub struct Copied {
    /// For this program.
    pub clip: Option<Clip>,
    pub text: String,
    /// For the others, when it is only an image.
    pub picture: Option<Arc<Picture>>,
}

impl PartialEq for Copied {
    fn eq(&self, other: &Copied) -> bool {
        let number = |copied: &Copied| copied.picture.as_ref().map(|picture| picture.id);
        self.text == other.text && number(self) == number(other)
    }
}

/// What a rectangle that selects does, from when the button of the mouse goes down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sweep {
    /// These are now the ones selected.
    Goes(BTreeSet<u32>),
    /// The button went up: they stay selected.
    Ends,
    /// The person gave up: these were selected before.
    GivenUp(BTreeSet<u32>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub keys: BTreeSet<u32>,
    /// Before the one that is now at this position.
    pub to: usize,
    /// They stay where they were, and copies of them go.
    pub is_copy: bool,
}

/// What can be seen of a grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub seen: Range<usize>,
    /// Those that come next by scrolling a little.
    pub near: Range<usize>,
    pub columns: usize,
    /// Whole ones, and never less than one.
    pub rows: usize,
    /// How many pixels of the screen the longest side of a sheet has.
    pub pixels: f64,
}

/// A key held with others. Letters are capital.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub key: ShortcutKey,
    pub held: Held,
    /// The keyboard is in a field, which has its own use for some.
    pub in_field: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutKey {
    Letter(char),
    Function(u8),
    Delete,
    Escape,
    Enter,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// Also those of the numbers.
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Where a menu opens.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuPlace {
    Pointer,
    /// With its corner at a point of the window.
    Point(Point),
    /// Under an element, or on it when it is something in a grid.
    At(Id),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Command {
        /// Comes back with [`Event::MenuPicked`].
        number: u32,
        name: String,
        /// Written on the right.
        keys: Option<String>,
        is_enabled: bool,
        /// One of a few, with a sign beside the one that is chosen.
        is_checked: Option<bool>,
    },
    /// Another menu, that opens beside.
    Menu {
        name: String,
        items: Vec<MenuItem>,
    },
    Line,
}

/// What an app wants from the window, done as soon as nothing is in progress.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    ChooseFiles(Accepts),
    ChooseFolder {
        start: Option<PathBuf>,
        /// What the button that chooses says.
        button: String,
    },
    /// Any colour, in the dialog of Windows that starts from this one.
    ChooseColor(Option<Color>),
    /// With the program that Windows has for them.
    Open(Vec<PathBuf>),
    ShowInFolder(Vec<PathBuf>),
    Menu(Vec<MenuItem>, MenuPlace),
    /// What was asked to be copied is still to come: whatever others copy from here on is newer.
    WillCopy,
    /// Then [`Event::Copied`], when it is to be cut or has failed.
    Copy {
        copied: Copied,
        cuts: bool,
        /// It is what [`Task::WillCopy`] was about.
        is_late: bool,
    },
    /// Then [`Event::Pasted`]. While a text is written it takes only texts.
    Paste {
        only_text: bool,
    },
    /// Gives the keyboard to an element, and scrolls to it.
    Focus(Id),
    /// Gives the keyboard to the first thing to do in what has just appeared: see
    /// [`Node::entrance`].
    Enter,
    /// Scrolls to something in a grid, and gives it the keyboard if the grid has it.
    Show(Id),
    /// What is in a grid is another thing, also when the keys are the same: nothing that the
    /// window remembers of it is good any more.
    StartAgain(Id),
    /// For who listens, at once.
    Say(String),
    /// For who listens, when what is being said has ended.
    Mention(String),
    /// What was to be mentioned is no longer true.
    Unmention,
    /// Then [`Event::TimeIsUp`]. Another one takes its place.
    Wait(Duration),
    /// The window can be destroyed.
    Leave,
}

/// How the window is, for an app that arranges things differently when there is little room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub size: Size,
    /// How much larger the person wants the texts.
    pub text_scale: f32,
}

/// How much of the window has to be shown again, from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum News {
    /// As when time passes under a hand that is still.
    #[default]
    None,
    /// What is on the board. What is around it can be different too, and be shown a little later, when
    /// nothing moves.
    Board,
    All,
}

/// Whether what is happening lets Windows close the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    CanEnd,
    /// Why not yet.
    Busy(String),
}

/// What a window shows and how it answers. The window calls `view` after every event.
///
/// Everything runs on the thread that draws. Nothing here may wait, nor open a window that
/// waits, such as a dialog: Windows would call back while it is running. What needs that is a
/// [`Task`].
pub trait App {
    fn title(&self) -> String;
    fn view(&self) -> Node;
    fn handle(&mut self, event: Event);

    /// Something of a grid, by its position. Asked only for what is visible, and for what a
    /// screen reader wants to know about.
    fn cell(&self, _grid: &Id, _index: usize) -> Option<Node> {
        None
    }

    /// What can be seen of a grid now. Returns whether what it shows would be different now that
    /// it is known.
    fn in_sight(&mut self, _grid: &Id, _sight: &Sight) -> bool {
        false
    }

    /// Which element has the keyboard: called before the events that may depend on it.
    fn keyboard_on(&mut self, _id: Option<Id>) {}

    /// What has the keyboard in a new window, before the person does anything.
    fn first_focus(&self) -> Option<Id> {
        None
    }

    /// Called before `view` when the window changes.
    fn fit(&mut self, _room: Room) {}

    /// Where the board is in the window, on whole pixels, and how many of them are in a point.
    /// Returns whether what the window shows would be different now that it is known.
    fn fit_board(&mut self, _place: Rect, _scale: f32) -> bool {
        false
    }

    /// What is on the board now.
    fn board(&self) -> Option<Seen> {
        None
    }

    /// How much of the window is different since the last time this was asked.
    fn take_news(&mut self) -> News {
        News::All
    }

    /// A key, while the board has the keyboard. Returns whether it did something.
    fn board_key(&mut self, _key: Key, _held: Held) -> bool {
        false
    }

    /// The same for the row of the digits, with the digit that is there: on some keyboards the row writes
    /// digits only with Shift.
    fn board_digit(&mut self, _character: char, _digit: u8, _held: Held) -> bool {
        false
    }

    /// The document on the board: for what Windows and who listens ask about the text being written.
    fn editor(&self) -> Option<&Editor> {
        None
    }

    /// The input method has been told to finish: see [`Editor::must_finish_input_method`].
    fn input_has_finished(&mut self) {}

    /// How the pointer looks at a point of the window, which is on the board.
    fn board_cursor(&self, _at: Point) -> Cursor {
        Cursor::Arrow
    }

    fn take_tasks(&mut self) -> Vec<Task> {
        Vec::new()
    }

    /// The work in the background has something to say. Returns whether to draw again.
    fn pump(&mut self) -> bool {
        false
    }

    /// Files from a program started again can still be taken: not while the window closes.
    fn takes_files(&self) -> bool {
        true
    }

    /// Whether this key does something: then it comes as [`Event::Pressing`].
    fn takes(&self, _shortcut: Shortcut) -> bool {
        false
    }

    /// Whether some files over the window could be left here, and whether where matters.
    fn could_drop(&self, _paths: &[PathBuf]) -> Option<DropKind> {
        None
    }

    /// Something is being dragged over the window, or has left.
    fn dragged_over(&mut self, _is_over: bool) {}

    /// These files are held here, or no longer over the large pages. Returns whether to show the window again.
    fn dragged_to(&mut self, _files: &[PathBuf], _at: Option<Point>) -> bool {
        false
    }

    /// How far the work in progress is, for the task bar.
    fn progress(&self) -> Option<f64> {
        None
    }

    /// The person closes the window. Returns whether it can go at once; otherwise the app says
    /// it later, with [`Task::Leave`], or never.
    fn close(&mut self) -> bool {
        true
    }

    /// Windows wants to close every program.
    fn ending(&mut self) -> Ending {
        Ending::CanEnd
    }

    /// The program is closing whatever happens: stops everything. Returns whether it is done;
    /// until then it is called again, for a few seconds.
    fn stop_now(&mut self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    Anywhere,
    /// Between two things of the grid.
    Between,
}
