//! What each key does, on each system.

use pdfapp_core::Lang;
use pdfapp_page::{Motion, WordStop};

use super::offers::command_name;
use super::{Command, Order, Tool};
use crate::words::text;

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
    /// The key at the place of this digit in the row above the letters, from 0 to 9, whatever it writes. On a
    /// French keyboard it writes a digit only with Shift. See [`Editor::key_at`](super::Editor::key_at).
    Digit(u8),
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

/// What came of a key or of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    /// It means nothing here: it is for somebody else, such as the menus or, for a Tab, the next
    /// thing in the window.
    Ignored,
    Done,
    /// The app has the clipboard: now it does what the documentation of the [module](super) says
    /// under "The clipboard". When it finds nothing to copy the picture may be on its way: see
    /// [`Event::Answer`](super::Event::Answer).
    Copy,
    Cut,
    Paste,
}

impl Answer {
    /// Something was done, or the app has to do it.
    pub fn is_for_us(self) -> bool {
        self != Answer::Ignored
    }
}

/// The key of a command. A menu bar that takes the keys by itself has them here; the other apps show
/// only the words, and give every key to [`Editor::key`](super::Editor::key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub key: Key,
    pub held: Modifiers,
    /// As people write it on this system, such as "⇧⌘Z" or "Ctrl+Shift+Z".
    pub words: String,
}

impl Shortcut {
    /// With the words.
    pub(super) fn in_words(mut self, lang: Lang, system: System) -> Shortcut {
        self.words = keys_in_words(lang, system, self.held, &[self.key]);
        self
    }
}

/// Such as "Ctrl+Z", or "Shift+←↑→↓" for some keys that do the same in four ways.
fn keys_in_words(lang: Lang, system: System, held: Modifiers, keys: &[Key]) -> String {
    let is_mac = system == System::Mac;
    let text = |key: &str| text(lang, key, &[]);
    let one = |key: &Key| match key {
        Key::Character(' ') => text("app.key.space"),
        Key::Character(c) => c.to_uppercase().to_string(),
        Key::Digit(digit) => digit.to_string(),
        Key::Delete if !is_mac => text("app.key.delete"),
        Key::Enter if !is_mac => text("app.key.enter"),
        Key::Backspace | Key::Delete => "⌫".to_owned(),
        Key::Enter => "↩".to_owned(),
        Key::Escape => "Esc".to_owned(),
        Key::PageUp if is_mac => "⇞".to_owned(),
        Key::PageDown if is_mac => "⇟".to_owned(),
        Key::PageUp => text("app.key.page-up"),
        Key::PageDown => text("app.key.page-down"),
        Key::Home if is_mac => "↖".to_owned(),
        Key::End if is_mac => "↘".to_owned(),
        Key::Home => text("app.key.home"),
        Key::End => text("app.key.end"),
        Key::Tab if is_mac => "⇥".to_owned(),
        Key::Tab => text("app.key.tab"),
        Key::Left => "←".to_owned(),
        Key::Up => "↑".to_owned(),
        Key::Right => "→".to_owned(),
        Key::Down => "↓".to_owned(),
        Key::F2 => "F2".to_owned(),
    };
    let key: String = keys.iter().map(one).collect();
    if is_mac {
        let signs = [(held.alt, "⌥"), (held.shift, "⇧"), (held.primary, "⌘")];
        let signs = signs.iter().filter(|(is_held, _)| *is_held);
        signs.map(|(_, sign)| *sign).collect::<String>() + &key
    } else {
        let names = [
            (held.primary, "Ctrl".to_owned()),
            (held.alt, "Alt".to_owned()),
            (held.shift, text("app.key.shift")),
        ];
        let names = names.into_iter().filter(|(is_held, _)| *is_held);
        let all: Vec<String> = names.map(|(_, name)| name).chain([key]).collect();
        all.join("+")
    }
}

/// Some keys that belong together. See [`Desk::editor_shortcuts`](crate::Desk::editor_shortcuts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyGroup {
    pub title: String,
    pub rows: Vec<KeyRow>,
}

/// What can be done with some keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub label: String,
    /// Each does it, such as "Enter" and "F2". In "Ctrl+←↑→↓" it is any of the arrows.
    pub keys: Vec<String>,
}

/// The keys of a row: each way with what is held.
type Ways = Vec<(Modifiers, Vec<Key>)>;

/// The key of the text of a title, and the rows below it with that of their labels.
type Rows = (&'static str, Vec<(&'static str, Ways)>);

const ARROWS: [Key; 4] = [Key::Left, Key::Up, Key::Right, Key::Down];

fn rows(system: System) -> Vec<Rows> {
    let plain = Modifiers::default();
    let shift = Modifiers {
        shift: true,
        ..plain
    };
    let with = |held: Modifiers, primary: bool, alt: bool| Modifiers {
        primary,
        alt,
        ..held
    };
    let command = |command: Command| {
        let keys = shortcut_of(command, system).expect("a command with a key");
        (command_name(command), vec![(keys.held, vec![keys.key])])
    };
    let one = |label, held, keys: &[Key]| (label, vec![(held, keys.to_vec())]);
    let across = [Key::Left, Key::Right];
    vec![
        (
            "app.menu.edit",
            [
                Command::Undo,
                Command::Redo,
                Command::Cut,
                Command::Copy,
                Command::Paste,
                Command::Duplicate,
                Command::Delete,
                Command::SelectAll,
            ]
            .map(command)
            .to_vec(),
        ),
        (
            "app.editor.keys.objects",
            vec![
                one("app.editor.command.next", plain, &[Key::Tab]),
                one("app.editor.command.previous", shift, &[Key::Tab]),
                command(Command::OtherKind),
                one("app.editor.keys.move", plain, &ARROWS),
                one("app.editor.keys.move-more", shift, &ARROWS),
                one("app.editor.keys.resize", with(plain, true, false), &ARROWS),
                one(
                    "app.editor.keys.resize-more",
                    with(shift, true, false),
                    &ARROWS,
                ),
                one("app.editor.keys.turn", with(plain, false, true), &across),
                one(
                    "app.editor.keys.turn-more",
                    with(shift, false, true),
                    &across,
                ),
                command(Command::Arrange(Order::Front)),
                command(Command::Arrange(Order::Forward)),
                command(Command::Arrange(Order::Backward)),
                command(Command::Arrange(Order::Back)),
                (
                    "app.editor.command.edit-text",
                    vec![(plain, vec![Key::Enter]), (plain, vec![Key::F2])],
                ),
                one("app.editor.keys.deselect", plain, &[Key::Escape]),
            ],
        ),
        (
            "app.editor.tool.text",
            vec![
                command(Command::Bold),
                command(Command::Italic),
                (
                    "app.editor.command.finish",
                    vec![
                        (plain, vec![Key::Escape]),
                        (with(plain, true, false), vec![Key::Enter]),
                    ],
                ),
            ],
        ),
        (
            "app.editor.menu.view",
            vec![
                command(Command::ZoomIn),
                command(Command::ZoomOut),
                command(Command::ActualSize),
                command(Command::FitPage),
                command(Command::FitWidth),
                one("app.editor.keys.scroll", plain, &ARROWS),
                one("app.editor.keys.scroll-more", shift, &ARROWS),
                (
                    "app.editor.keys.screen-down",
                    vec![
                        (plain, vec![Key::Character(' ')]),
                        (plain, vec![Key::PageDown]),
                    ],
                ),
                (
                    "app.editor.keys.screen-up",
                    vec![
                        (shift, vec![Key::Character(' ')]),
                        (plain, vec![Key::PageUp]),
                    ],
                ),
                one("app.editor.keys.first-page", plain, &[Key::Home]),
                one("app.editor.keys.last-page", plain, &[Key::End]),
            ],
        ),
    ]
}

/// Those of a tool that is not here are left out, and so is a group with nothing left.
pub(crate) fn key_groups(lang: Lang, system: System, tools: &[Tool]) -> Vec<KeyGroup> {
    let is_here = |label: &str| {
        let of_text = [
            Command::EditText,
            Command::Bold,
            Command::Italic,
            Command::Escape,
        ];
        tools.contains(&Tool::Text) || !of_text.map(command_name).contains(&label)
    };
    let row = |(label, ways): (&str, Ways)| KeyRow {
        label: text(lang, label, &[]),
        keys: ways
            .iter()
            .map(|(held, keys)| keys_in_words(lang, system, *held, keys))
            .collect(),
    };
    let groups = rows(system).into_iter();
    groups
        .map(|(title, rows)| KeyGroup {
            title: text(lang, title, &[]),
            rows: rows
                .into_iter()
                .filter(|(label, _)| is_here(label))
                .map(row)
                .collect(),
        })
        .filter(|group: &KeyGroup| !group.rows.is_empty())
        .collect()
}

pub(super) fn shortcut_of(command: Command, system: System) -> Option<Shortcut> {
    let is_mac = system == System::Mac;
    let plain = Modifiers::default();
    let primary = Modifiers {
        primary: true,
        ..plain
    };
    let both = Modifiers {
        shift: true,
        ..primary
    };
    let (key, held) = match command {
        Command::Undo => (Key::Character('z'), primary),
        Command::Redo if system == System::Windows => (Key::Character('y'), primary),
        Command::Redo => (Key::Character('z'), both),
        Command::Cut => (Key::Character('x'), primary),
        Command::Copy => (Key::Character('c'), primary),
        Command::Paste => (Key::Character('v'), primary),
        Command::SelectAll => (Key::Character('a'), primary),
        Command::Duplicate => (Key::Character('d'), primary),
        Command::OtherKind => (Key::Character('j'), primary),
        Command::Delete if is_mac => (Key::Backspace, plain),
        Command::Delete => (Key::Delete, plain),
        Command::EditText => (Key::Enter, plain),
        Command::Escape => (Key::Escape, plain),
        Command::Bold => (Key::Character('b'), primary),
        Command::Italic => (Key::Character('i'), primary),
        Command::ZoomIn => (Key::Character('+'), primary),
        Command::ZoomOut => (Key::Character('-'), primary),
        Command::ActualSize => (Key::Character('0'), primary),
        Command::FitPage => (Key::Character('1'), primary),
        Command::FitWidth => (Key::Character('2'), primary),
        // The brackets of other programs are not on every keyboard.
        Command::Arrange(Order::Forward) => (Key::PageUp, primary),
        Command::Arrange(Order::Backward) => (Key::PageDown, primary),
        Command::Arrange(Order::Front) => (Key::PageUp, both),
        Command::Arrange(Order::Back) => (Key::PageDown, both),
        _ => return None,
    };
    Some(Shortcut {
        key,
        held,
        words: String::new(),
    })
}

/// Who gets the keys that are not shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    Text,
    Objects,
    /// Nothing is selected.
    Pages,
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
    /// The keys of a text.
    Go(Motion, bool),
    DeleteTo(Motion),
    Write(&'static str),
    /// Up or down, as a part of the height of the window.
    Scroll(f64),
    /// In units of the window.
    ScrollBy(f64, f64),
    FirstPage,
    LastPage,
    /// Nothing is to be done, and nobody else may do anything with it.
    Ours,
    /// It is for somebody else.
    Nothing,
}

pub(crate) fn meaning(system: System, key: Key, held: Modifiers, focus: Focus) -> Meaning {
    match (key, focus) {
        (Key::Character(' '), Focus::Objects | Focus::Pages) if !held.primary && !held.alt => {
            Meaning::Scroll(if held.shift { -PAGE } else { PAGE })
        }
        (Key::Character(c), _) => shortcut(c, held),
        (Key::Digit(digit), _) => {
            let digit = char::from_digit(digit.into(), 10);
            digit.map_or(Meaning::Nothing, |digit| shortcut(digit, held))
        }
        (_, Focus::Text) => while_writing(system, key, held),
        // Elsewhere they go back and forward, and here they turn what is selected: who has nothing
        // selected may have wanted that, and must not find themselves somewhere else.
        (Key::Left | Key::Right, Focus::Pages)
            if system != System::Mac && held.alt && !held.primary =>
        {
            Meaning::Ours
        }
        (Key::Left | Key::Right | Key::Up | Key::Down, Focus::Pages) => {
            if held.primary || held.alt {
                return Meaning::Nothing;
            }
            let step = if held.shift { 5.0 * LINE } else { LINE };
            match key {
                Key::Left => Meaning::ScrollBy(-step, 0.0),
                Key::Right => Meaning::ScrollBy(step, 0.0),
                Key::Up => Meaning::ScrollBy(0.0, -step),
                _ => Meaning::ScrollBy(0.0, step),
            }
        }
        _ => on_objects(key, held),
    }
}

fn shortcut(c: char, held: Modifiers) -> Meaning {
    if !held.primary || held.alt {
        return Meaning::Nothing;
    }
    let command = match (c.to_ascii_lowercase(), held.shift) {
        ('a', false) => Command::SelectAll,
        ('c', false) => Command::Copy,
        ('x', false) => Command::Cut,
        ('v', _) => Command::Paste,
        ('d', false) => Command::Duplicate,
        ('j', false) => Command::OtherKind,
        ('z', false) => Command::Undo,
        ('z', true) | ('y', false) => Command::Redo,
        ('b', false) => Command::Bold,
        ('i', false) => Command::Italic,
        ('+' | '=', _) => Command::ZoomIn,
        ('-', _) => Command::ZoomOut,
        // Shift writes the digits on some keyboards, and the others on many.
        ('0', _) => Command::ActualSize,
        ('1', _) => Command::FitPage,
        ('2', _) => Command::FitWidth,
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
        Key::Tab | Key::F2 | Key::Character(_) | Key::Digit(_) => return Meaning::Nothing,
    };
    Meaning::Go(motion, held.shift)
}

/// Something of what was in sight stays there.
const PAGE: f64 = 0.9;
/// What an arrow scrolls, in units of the window.
const LINE: f64 = 40.0;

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
        Key::PageUp if held.primary && held.shift => Command::Arrange(Order::Front),
        Key::PageDown if held.primary && held.shift => Command::Arrange(Order::Back),
        Key::PageUp if held.primary => Command::Arrange(Order::Forward),
        Key::PageDown if held.primary => Command::Arrange(Order::Backward),
        Key::PageUp => return Meaning::Scroll(-PAGE),
        Key::PageDown => return Meaning::Scroll(PAGE),
        Key::Home => return Meaning::FirstPage,
        Key::End => return Meaning::LastPage,
        Key::Character(_) | Key::Digit(_) => return Meaning::Nothing,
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
        let writing = |system, key, held| meaning(system, key, held, Focus::Text);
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
        assert_eq!(
            meaning(System::Mac, Key::Right, NONE, Focus::Objects),
            nudge
        );
        let right = Meaning::Go(Motion::Right, false);
        assert_eq!(meaning(System::Mac, Key::Right, NONE, Focus::Text), right);
        // A letter alone is to be written: it is not a shortcut.
        for focus in [Focus::Text, Focus::Objects, Focus::Pages] {
            let letter = meaning(System::Linux, Key::Character('a'), NONE, focus);
            assert_eq!(letter, Meaning::Nothing);
        }
        let undo = meaning(System::Linux, Key::Character('Z'), PRIMARY, Focus::Text);
        assert_eq!(undo, Meaning::Command(Command::Undo));
    }

    /// What a menu shows is what the key does.
    #[test]
    fn the_shortcuts_shown_do_what_they_say() {
        let commands = [
            Command::Undo,
            Command::Redo,
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::SelectAll,
            Command::Duplicate,
            Command::OtherKind,
            Command::Delete,
            Command::EditText,
            Command::Escape,
            Command::Bold,
            Command::Italic,
            Command::ZoomIn,
            Command::ZoomOut,
            Command::ActualSize,
            Command::FitPage,
            Command::FitWidth,
            Command::Arrange(Order::Front),
            Command::Arrange(Order::Forward),
            Command::Arrange(Order::Backward),
            Command::Arrange(Order::Back),
        ];
        for system in [System::Mac, System::Windows, System::Linux] {
            for command in commands {
                let Shortcut { key, held, .. } = shortcut_of(command, system).unwrap();
                let found = meaning(system, key, held, Focus::Objects);
                assert_eq!(found, Meaning::Command(command), "{system:?}");
            }
        }
    }

    /// Each key of the list does something where it is said, and all that a key does is in the list.
    #[test]
    fn the_list_has_all_the_keys_and_only_those() {
        use std::collections::HashSet;
        let kind = |meaning| match meaning {
            Meaning::Command(command) => match command {
                // Two rows each: by a little and by more.
                Command::Nudge(x, y) => format!("move {}", x.abs().max(y.abs())),
                Command::Grow(x, y) => format!("resize {}", x.abs().max(y.abs())),
                Command::Turn(by) => format!("turn {}", by.abs()),
                other => format!("{other:?}"),
            },
            Meaning::ScrollBy(x, y) => format!("scroll {}", x.abs().max(y.abs())),
            other => format!("{other:?}"),
        };
        let mut all = vec![
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Backspace,
            Key::Delete,
            Key::Enter,
            Key::Escape,
            Key::Tab,
            Key::F2,
        ];
        all.extend(('!'..='~').map(Key::Character));
        all.push(Key::Character(' '));
        for system in [System::Mac, System::Windows, System::Linux] {
            let mut listed = HashSet::new();
            for (title, rows) in rows(system) {
                let focuses = match title {
                    "app.editor.tool.text" => vec![Focus::Text],
                    "app.editor.menu.view" => vec![Focus::Pages],
                    _ => vec![Focus::Objects],
                };
                for (label, ways) in rows {
                    let mut meanings = HashSet::new();
                    for (held, keys) in ways {
                        for key in keys {
                            for &focus in &focuses {
                                let found = meaning(system, key, held, focus);
                                assert_ne!(found, Meaning::Nothing, "{label}: {key:?}");
                                meanings.insert(kind(found));
                            }
                        }
                    }
                    assert_eq!(meanings.len(), 1, "{label}: {meanings:?}");
                    listed.extend(meanings);
                }
            }
            for &key in &all {
                for bits in 0..8 {
                    let held = Modifiers {
                        shift: bits & 1 > 0,
                        primary: bits & 2 > 0,
                        alt: bits & 4 > 0,
                    };
                    for focus in [Focus::Objects, Focus::Pages] {
                        let found = meaning(system, key, held, focus);
                        if !matches!(found, Meaning::Nothing | Meaning::Ours) {
                            let kind = kind(found);
                            assert!(listed.contains(&kind), "{kind}: {key:?}, {held:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_keys_are_written_as_people_do() {
        let words = |lang, system, key: &str| {
            // Each system writes the labels in its own way.
            let label = text(lang, key, &[]);
            let rows = key_groups(lang, system, &Tool::ALL)
                .into_iter()
                .flat_map(|group| group.rows);
            let mut rows = rows.filter(|row| row.label == label);
            rows.next().expect(key).keys
        };
        let (mac, windows, linux) = (System::Mac, System::Windows, System::Linux);
        assert_eq!(
            words(Lang::En, mac, "app.editor.keys.resize-more"),
            ["⇧⌘←↑→↓"]
        );
        assert_eq!(
            words(Lang::It, windows, "app.editor.keys.turn-more"),
            ["Alt+Maiusc+←→"]
        );
        assert_eq!(
            words(Lang::En, linux, "app.editor.command.edit-text"),
            ["Enter", "F2"]
        );
        assert_eq!(
            words(Lang::It, linux, "app.editor.keys.screen-down"),
            ["Spazio", "Pag giù"]
        );
        assert_eq!(words(Lang::En, mac, "app.editor.command.previous"), ["⇧⇥"]);
    }

    /// On a French keyboard "1" needs Shift, and without it the key writes "&".
    #[test]
    fn the_digits_are_found_on_every_keyboard() {
        let expected = [
            ('0', 0, Command::ActualSize),
            ('1', 1, Command::FitPage),
            ('2', 2, Command::FitWidth),
        ];
        let with_shift = Modifiers {
            shift: true,
            ..PRIMARY
        };
        for (character, digit, command) in expected {
            for focus in [Focus::Objects, Focus::Pages, Focus::Text] {
                for held in [PRIMARY, with_shift] {
                    for key in [Key::Character(character), Key::Digit(digit)] {
                        let found = meaning(System::Linux, key, held, focus);
                        assert_eq!(found, Meaning::Command(command), "{key:?}, {held:?}");
                    }
                }
                let alone = meaning(System::Linux, Key::Digit(digit), NONE, focus);
                assert_eq!(alone, Meaning::Nothing);
            }
        }
        let other = meaning(System::Linux, Key::Digit(200), PRIMARY, Focus::Pages);
        assert_eq!(other, Meaning::Nothing);
    }

    /// Elsewhere on Windows and Linux they go back and forward.
    #[test]
    fn alt_and_an_arrow_never_go_back_from_the_pages() {
        for key in [Key::Left, Key::Right] {
            for system in [System::Windows, System::Linux] {
                assert_eq!(meaning(system, key, ALT, Focus::Pages), Meaning::Ours);
                assert_ne!(meaning(system, key, ALT, Focus::Text), Meaning::Nothing);
            }
            assert_eq!(
                meaning(System::Mac, key, ALT, Focus::Pages),
                Meaning::Nothing
            );
            let turns = meaning(System::Windows, key, ALT, Focus::Objects);
            assert!(matches!(turns, Meaning::Command(Command::Turn(_))));
        }
    }

    #[test]
    fn with_nothing_selected_the_keys_scroll() {
        let on_pages = |key, held| meaning(System::Windows, key, held, Focus::Pages);
        assert_eq!(on_pages(Key::Down, NONE), Meaning::ScrollBy(0.0, 40.0));
        assert_eq!(on_pages(Key::Left, SHIFT), Meaning::ScrollBy(-200.0, 0.0));
        assert_eq!(on_pages(Key::Character(' '), NONE), Meaning::Scroll(0.9));
        assert_eq!(on_pages(Key::Character(' '), SHIFT), Meaning::Scroll(-0.9));
        assert_eq!(on_pages(Key::PageDown, NONE), Meaning::Scroll(0.9));
        assert_eq!(on_pages(Key::End, NONE), Meaning::LastPage);
        // It is a letter of a text.
        let space = meaning(System::Mac, Key::Character(' '), NONE, Focus::Text);
        assert_eq!(space, Meaning::Nothing);
    }
}
