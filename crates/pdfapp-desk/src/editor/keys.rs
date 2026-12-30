//! What each key does, on each system.

use pdfapp_page::{Motion, WordStop};

use super::{Command, Order};

/// The keys that are the same on all keyboards, and those that write something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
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
    /// The character that it would write without modifiers: only to look for shortcuts. What is
    /// written goes to [`Editor::type_text`](super::Editor::type_text).
    Character(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    /// ⌘ on the Mac, Ctrl elsewhere: it adds to a selection, and suspends the guides while
    /// something is dragged.
    pub primary: bool,
    /// ⌥ on the Mac.
    pub alt: bool,
}

/// What came of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyDone {
    /// It means nothing here: it is for somebody else, such as the menus or, for a Tab, the next
    /// thing in the window.
    Ignored,
    Done,
    /// The app has the clipboard: it calls [`Editor::copy`](super::Editor::copy) and the like.
    Copy,
    Cut,
    Paste,
}

/// The habits of a system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum System {
    Mac,
    Windows,
    Linux,
}

impl System {
    pub(crate) fn of_this_program() -> System {
        if cfg!(target_os = "macos") {
            System::Mac
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Linux
        }
    }

    pub(crate) fn word_stop(self) -> WordStop {
        match self {
            System::Windows => WordStop::NextStart,
            System::Mac | System::Linux => WordStop::End,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Meaning {
    Command(Command),
    Clipboard(KeyDone),
    /// The keys of a text.
    Go(Motion, bool),
    DeleteTo(Motion),
    Write(&'static str),
    /// Up or down, as a part of the height of the window.
    Scroll(f64),
    FirstPage,
    LastPage,
    Nothing,
}

pub(crate) fn meaning(system: System, key: Key, held: Modifiers, is_writing: bool) -> Meaning {
    if let Key::Character(c) = key {
        return shortcut(c, held);
    }
    if is_writing {
        while_writing(system, key, held)
    } else {
        on_objects(key, held)
    }
}

fn shortcut(c: char, held: Modifiers) -> Meaning {
    if !held.primary || held.alt {
        return Meaning::Nothing;
    }
    let command = match (c.to_ascii_lowercase(), held.shift) {
        ('a', false) => Command::SelectAll,
        ('c', false) => return Meaning::Clipboard(KeyDone::Copy),
        ('x', false) => return Meaning::Clipboard(KeyDone::Cut),
        ('v', _) => return Meaning::Clipboard(KeyDone::Paste),
        ('d', false) => Command::Duplicate,
        ('z', false) => Command::Undo,
        ('z', true) | ('y', false) => Command::Redo,
        ('b', false) => Command::Bold,
        ('i', false) => Command::Italic,
        ('+' | '=', _) => Command::ZoomIn,
        ('-', _) => Command::ZoomOut,
        ('0', false) => Command::ActualSize,
        ('1', false) => Command::FitPage,
        ('2', false) => Command::FitWidth,
        // Shift writes the others on many keyboards.
        (']', true) | ('}', _) => Command::Arrange(Order::Front),
        ('[', true) | ('{', _) => Command::Arrange(Order::Back),
        (']', false) => Command::Arrange(Order::Forward),
        ('[', false) => Command::Arrange(Order::Backward),
        _ => return Meaning::Nothing,
    };
    Meaning::Command(command)
}

fn while_writing(system: System, key: Key, held: Modifiers) -> Meaning {
    let is_mac = system == System::Mac;
    let by_word = if is_mac { held.alt } else { held.primary };
    let to_the_end = is_mac && held.primary;
    let motion = match key {
        Key::Left if to_the_end => Motion::LineStart,
        Key::Right if to_the_end => Motion::LineEnd,
        Key::Up if to_the_end => Motion::TextStart,
        Key::Down if to_the_end => Motion::TextEnd,
        Key::Left if by_word => Motion::WordLeft,
        Key::Right if by_word => Motion::WordRight,
        Key::Up if by_word => Motion::ParagraphStart,
        Key::Down if by_word => Motion::ParagraphEnd,
        Key::Left => Motion::Left,
        Key::Right => Motion::Right,
        Key::Up => Motion::Up,
        Key::Down => Motion::Down,
        Key::Home if held.primary => Motion::TextStart,
        Key::End if held.primary => Motion::TextEnd,
        Key::Home => Motion::LineStart,
        Key::End => Motion::LineEnd,
        Key::Backspace if to_the_end => return Meaning::DeleteTo(Motion::LineStart),
        Key::Backspace if by_word => return Meaning::DeleteTo(Motion::WordLeft),
        Key::Backspace => return Meaning::DeleteTo(Motion::Left),
        Key::Delete if by_word => return Meaning::DeleteTo(Motion::WordRight),
        Key::Delete => return Meaning::DeleteTo(Motion::Right),
        Key::Enter if held.primary => return Meaning::Command(Command::Escape),
        Key::Enter => return Meaning::Write("\n"),
        Key::Tab if held == Modifiers::default() => return Meaning::Write("\t"),
        Key::Escape => return Meaning::Command(Command::Escape),
        Key::PageUp => return Meaning::Scroll(-PAGE),
        Key::PageDown => return Meaning::Scroll(PAGE),
        Key::Tab | Key::F2 | Key::Character(_) => return Meaning::Nothing,
    };
    Meaning::Go(motion, held.shift)
}

/// Something of what was in sight stays there.
const PAGE: f64 = 0.9;

fn on_objects(key: Key, held: Modifiers) -> Meaning {
    let step = if held.shift { 10.0 } else { 1.0 };
    let arrow = |x: f64, y: f64| {
        Meaning::Command(if held.alt {
            if x == 0.0 {
                return Meaning::Nothing;
            }
            Command::Turn(x * if held.shift { 15.0 } else { 1.0 })
        } else if held.primary {
            Command::Grow(x * step, y * step)
        } else {
            Command::Nudge(x * step, y * step)
        })
    };
    Meaning::Command(match key {
        Key::Left => return arrow(-1.0, 0.0),
        Key::Right => return arrow(1.0, 0.0),
        Key::Up => return arrow(0.0, -1.0),
        Key::Down => return arrow(0.0, 1.0),
        Key::Backspace | Key::Delete => Command::Delete,
        Key::Enter | Key::F2 => Command::EditText,
        Key::Escape => Command::Escape,
        Key::Tab if held.primary || held.alt => return Meaning::Nothing,
        Key::Tab if held.shift => Command::Previous,
        Key::Tab => Command::Next,
        Key::PageUp => return Meaning::Scroll(-PAGE),
        Key::PageDown => return Meaning::Scroll(PAGE),
        Key::Home => return Meaning::FirstPage,
        Key::End => return Meaning::LastPage,
        Key::Character(_) => return Meaning::Nothing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        shift: false,
        primary: false,
        alt: false,
    };
    const PRIMARY: Modifiers = Modifiers {
        primary: true,
        ..NONE
    };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..NONE
    };

    #[test]
    fn words_and_lines_have_the_keys_of_each_system() {
        let writing = |system, key, held| meaning(system, key, held, true);
        let go = |motion| Meaning::Go(motion, false);
        let mac = System::Mac;
        assert_eq!(writing(mac, Key::Left, ALT), go(Motion::WordLeft));
        assert_eq!(writing(mac, Key::Left, PRIMARY), go(Motion::LineStart));
        for system in [System::Windows, System::Linux] {
            assert_eq!(writing(system, Key::Left, PRIMARY), go(Motion::WordLeft));
            assert_eq!(writing(system, Key::Home, PRIMARY), go(Motion::TextStart));
            let word = Meaning::DeleteTo(Motion::WordLeft);
            assert_eq!(writing(system, Key::Backspace, PRIMARY), word);
        }
        let up = Meaning::Go(Motion::Up, true);
        assert_eq!(writing(System::Linux, Key::Up, SHIFT), up);
    }

    #[test]
    fn the_same_key_moves_an_object_or_the_caret() {
        let nudge = Meaning::Command(Command::Nudge(1.0, 0.0));
        assert_eq!(meaning(System::Mac, Key::Right, NONE, false), nudge);
        let right = Meaning::Go(Motion::Right, false);
        assert_eq!(meaning(System::Mac, Key::Right, NONE, true), right);
        // A letter alone is to be written: it is not a shortcut.
        for is_writing in [true, false] {
            let letter = meaning(System::Linux, Key::Character('a'), NONE, is_writing);
            assert_eq!(letter, Meaning::Nothing);
        }
        let undo = meaning(System::Linux, Key::Character('Z'), PRIMARY, true);
        assert_eq!(undo, Meaning::Command(Command::Undo));
    }
}
