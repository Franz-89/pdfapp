//! What a window asks of an app, and what an app asks of a window.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use pdfapp_core::{Accepts, Secret};

use super::element::Id;
use super::geometry::Size;
use super::node::Node;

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
    /// With the program that Windows has for them.
    Open(Vec<PathBuf>),
    ShowInFolder(Vec<PathBuf>),
    Menu(Vec<MenuItem>, MenuPlace),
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
