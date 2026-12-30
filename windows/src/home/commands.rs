//! What can be done from the menus and with the keys: which keys, when, and what follows.

use std::collections::BTreeSet;
use std::path::PathBuf;

use pdfapp_desk::{FileId, FileState, PageChooser, PageCommand, Stage};

use super::Home;
use super::dialogs::Dialog;
use crate::ui::{Held, Id, Shortcut, ShortcutKey, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    AddFiles,
    Undo,
    Redo,
    SelectAll,
    Open,
    ShowInFolder,
    EnterPassword,
    Retry,
    Earlier,
    Later,
    Remove,
    RotateLeft,
    RotateRight,
    Duplicate,
    DeletePages,
    InsertPages,
    ResetPages,
    /// Cuts the document before the page with the keyboard, or joins it again.
    CutPages,
    DividePages,
    LargerPages,
    SmallerPages,
    FindTool,
    Back,
    Start,
    /// The same, for the document being edited.
    Save,
    Stop,
    MainMenu,
    Shortcuts,
    About,
    Exit,
}

/// How many files can be opened at once.
const MOST_OPENED: usize = 15;

const NONE: Held = Held {
    ctrl: false,
    shift: false,
    alt: false,
};
const CTRL: Held = Held { ctrl: true, ..NONE };
const CTRL_SHIFT: Held = Held {
    shift: true,
    ..CTRL
};
const ALT: Held = Held { alt: true, ..NONE };
const ALT_SHIFT: Held = Held { shift: true, ..ALT };

/// The first keys of a command are the ones that are written. The same keys can have two commands,
/// one of which is for the pages.
const KEYS: [(Command, Held, ShortcutKey); 27] = [
    (Command::AddFiles, CTRL, ShortcutKey::Letter('O')),
    (Command::Undo, CTRL, ShortcutKey::Letter('Z')),
    (Command::Redo, CTRL, ShortcutKey::Letter('Y')),
    (Command::Redo, CTRL_SHIFT, ShortcutKey::Letter('Z')),
    (Command::SelectAll, CTRL, ShortcutKey::Letter('A')),
    (Command::Open, NONE, ShortcutKey::Enter),
    (Command::Remove, NONE, ShortcutKey::Delete),
    // As in the lists of Windows that can be put in order.
    (Command::Earlier, ALT_SHIFT, ShortcutKey::Left),
    (Command::Earlier, ALT_SHIFT, ShortcutKey::Up),
    (Command::Later, ALT_SHIFT, ShortcutKey::Right),
    (Command::Later, ALT_SHIFT, ShortcutKey::Down),
    (Command::RotateLeft, CTRL, ShortcutKey::Letter('L')),
    (Command::RotateRight, CTRL, ShortcutKey::Letter('R')),
    (Command::Duplicate, CTRL, ShortcutKey::Letter('D')),
    (Command::DeletePages, NONE, ShortcutKey::Delete),
    (Command::CutPages, CTRL, ShortcutKey::Letter('X')),
    (Command::DividePages, CTRL, ShortcutKey::Letter('K')),
    (Command::LargerPages, CTRL, ShortcutKey::Plus),
    (Command::SmallerPages, CTRL, ShortcutKey::Minus),
    (Command::FindTool, CTRL, ShortcutKey::Letter('F')),
    (Command::Back, ALT, ShortcutKey::Left),
    (Command::Start, CTRL, ShortcutKey::Enter),
    (Command::Save, CTRL, ShortcutKey::Letter('S')),
    (Command::Stop, NONE, ShortcutKey::Escape),
    (Command::MainMenu, NONE, ShortcutKey::Function(10)),
    (Command::Shortcuts, NONE, ShortcutKey::Function(1)),
    (Command::Exit, ALT, ShortcutKey::Function(4)),
];

impl Command {
    /// What it does to the pages, when it is only for them.
    fn on_pages(self) -> Option<PageCommand> {
        Some(match self {
            Command::RotateLeft => PageCommand::RotateLeft,
            Command::RotateRight => PageCommand::RotateRight,
            Command::Duplicate => PageCommand::Duplicate,
            Command::DeletePages => PageCommand::Delete,
            Command::InsertPages => PageCommand::Insert,
            Command::ResetPages => PageCommand::Reset,
            Command::DividePages => PageCommand::Divide,
            _ => return None,
        })
    }

    /// It is for the pages, and nothing else can answer to its keys while they are on screen.
    fn is_of_pages(self) -> bool {
        let zooms = matches!(self, Command::LargerPages | Command::SmallerPages);
        zooms || self == Command::CutPages || self.on_pages().is_some()
    }

    /// It means something also while a document is being edited, which has its own for the rest.
    fn is_beside_editor(self) -> bool {
        matches!(
            self,
            Command::Undo
                | Command::Redo
                | Command::Back
                | Command::Start
                | Command::Save
                | Command::MainMenu
                | Command::Shortcuts
        )
    }

    /// A field uses the same keys in its own way.
    fn is_of_field(self) -> bool {
        matches!(
            self,
            Command::Undo
                | Command::Redo
                | Command::SelectAll
                | Command::Remove
                | Command::DeletePages
                | Command::CutPages
        )
    }

    pub fn name_key(self) -> &'static str {
        match self {
            Command::AddFiles => "app.menu.add-files",
            Command::Undo => "app.menu.undo",
            Command::Redo => "app.menu.redo",
            Command::SelectAll => "app.menu.select-all",
            Command::Open => "app.menu.open",
            Command::ShowInFolder => "app.menu.reveal",
            Command::EnterPassword => "app.action.enter-password",
            Command::Retry => "app.action.retry",
            Command::Earlier => "app.action.earlier",
            Command::Later => "app.action.later",
            Command::Remove => "app.action.remove",
            Command::RotateLeft => "app.pages.rotate-left",
            Command::RotateRight => "app.pages.rotate-right",
            Command::Duplicate => "app.pages.duplicate",
            Command::DeletePages => "app.pages.delete",
            Command::InsertPages => "app.pages.insert",
            Command::ResetPages => "app.pages.reset",
            Command::CutPages => "app.pages.cut-key",
            Command::DividePages => "app.pages.divide",
            Command::LargerPages => "app.menu.zoom-in",
            Command::SmallerPages => "app.menu.zoom-out",
            Command::FindTool => "app.menu.find-tool",
            Command::Back => "app.menu.back",
            Command::Start => "app.menu.start",
            Command::Save => "app.editor.unsaved.save",
            Command::Stop => "app.menu.stop",
            Command::MainMenu => "app.menu.main",
            Command::Shortcuts => "app.menu.shortcuts",
            Command::About => "app.menu.about",
            Command::Exit => "app.menu.quit",
        }
    }
}

pub fn tip(name: &str, keys: Option<&str>) -> String {
    match keys {
        Some(keys) => format!("{name} ({keys})"),
        None => name.to_owned(),
    }
}

impl Home {
    /// The command of some keys now. Enter and Alt+F4 have their own way.
    pub(super) fn command_of(&self, shortcut: Shortcut) -> Option<Command> {
        let is_editing = self.is_editing();
        let found = |is_of_pages| {
            let mut keys = KEYS.iter();
            let is_it = |(command, held, key): &&(Command, Held, ShortcutKey)| {
                *held == shortcut.held
                    && *key == shortcut.key
                    && command.is_of_pages() == is_of_pages
                    && !(command.is_of_field() && shortcut.in_field)
                    && (!is_editing || command.is_beside_editor())
                    && (is_editing || *command != Command::Save)
                    && !matches!(command, Command::Open | Command::Exit | Command::Stop)
            };
            keys.find(is_it).map(|(command, ..)| *command)
        };
        let on_pages = self.desk.shows_pages();
        on_pages
            .then(|| found(true))
            .flatten()
            .or_else(|| found(false))
    }

    /// The same keys that move a file move the pages, also by a row.
    pub(super) fn shift_of(&self, shortcut: Shortcut) -> Option<isize> {
        (self.arranges() && shortcut.held == ALT_SHIFT)
            .then(|| self.step_of(shortcut.key))
            .flatten()
    }

    /// The commands with keys, and how the keys are written: those of the pages apart.
    pub(super) fn shortcuts(&self) -> [Vec<(String, String)>; 2] {
        let mut shown: Vec<Command> = Vec::new();
        for (command, ..) in KEYS {
            // Saving is only of a document that is being edited.
            let is_there = command != Command::Save || self.is_editing();
            if is_there && !shown.contains(&command) {
                shown.push(command);
            }
        }
        let keys = |command| self.keys_of(command).expect("has keys");
        let line = |command: Command| (self.text(command.name_key()).to_owned(), keys(command));
        let (of_pages, others): (Vec<Command>, _) =
            shown.into_iter().partition(|command| command.is_of_pages());
        let mut of_pages: Vec<_> = of_pages.into_iter().map(line).collect();
        let arrows = format!("{} ↑ ↓ →", self.written(ALT_SHIFT, ShortcutKey::Left));
        of_pages.insert(0, (self.text("app.pages.move").to_owned(), arrows));
        [others.into_iter().map(line).collect(), of_pages]
    }

    pub(super) fn keys_of(&self, command: Command) -> Option<String> {
        let (_, held, key) = KEYS.iter().find(|(other, ..)| *other == command)?;
        Some(self.written(*held, *key))
    }

    fn written(&self, held: Held, key: ShortcutKey) -> String {
        let mut words = Vec::new();
        if held.ctrl {
            words.push("Ctrl".to_owned());
        }
        if held.alt {
            words.push("Alt".to_owned());
        }
        if held.shift {
            words.push(self.text("app.key.shift").to_owned());
        }
        words.push(match key {
            ShortcutKey::Letter(letter) => letter.to_string(),
            ShortcutKey::Function(number) => format!("F{number}"),
            ShortcutKey::Delete => self.text("app.key.delete").to_owned(),
            ShortcutKey::Enter => self.text("app.key.enter").to_owned(),
            ShortcutKey::Escape => "Esc".to_owned(),
            ShortcutKey::Left => "←".to_owned(),
            ShortcutKey::Right => "→".to_owned(),
            ShortcutKey::Up => "↑".to_owned(),
            ShortcutKey::Down => "↓".to_owned(),
            ShortcutKey::Plus => "+".to_owned(),
            ShortcutKey::Minus => "−".to_owned(),
            // They only go with the arrows.
            ShortcutKey::PageUp | ShortcutKey::PageDown | ShortcutKey::Home | ShortcutKey::End => {
                String::new()
            }
        });
        words.join("+")
    }

    /// What appears near the pointer: "Add files (Ctrl+O)".
    pub(super) fn with_keys(&self, name: &str, command: Command) -> String {
        tip(name, self.keys_of(command).as_deref())
    }

    /// The files that a command is about: with the pages on screen, the only document there is.
    fn target(&self) -> BTreeSet<FileId> {
        if !self.desk.shows_pages() {
            return self.selected_files();
        }
        let chooser = self.desk.page_chooser();
        chooser.map(PageChooser::file).into_iter().collect()
    }

    pub(super) fn can(&self, command: Command) -> bool {
        let on_pages = self.desk.shows_pages();
        let has_pages = self.has_selected_pages();
        if let Some(command) = command.on_pages() {
            return self.desk.can_do_with_pages(command, has_pages);
        }
        let selected = || self.selected_files();
        let has = |state: FileState| {
            let mut files = self.selected.iter();
            files.any(|key| {
                let file = self.desk.file(pdfapp_desk::FileId(*key));
                file.is_some_and(|file| file.state == state)
            })
        };
        let can_edit = self.desk.can_edit_files() && !on_pages;
        match command {
            Command::AddFiles => self.desk.can_add_files(),
            Command::Undo => self.desk.undo_name().is_some(),
            Command::Redo => self.desk.redo_name().is_some(),
            Command::SelectAll if on_pages => {
                let chooser = self.desk.page_chooser();
                chooser.is_none_or(PageChooser::is_open)
            }
            Command::SelectAll => !self.keys.is_empty(),
            // As in the file manager: more windows than these are never what is wanted.
            Command::Open => (1..=MOST_OPENED).contains(&self.target().len()),
            Command::ShowInFolder => !self.target().is_empty(),
            Command::Remove => can_edit && !selected().is_empty(),
            Command::EnterPassword => can_edit && has(FileState::Locked),
            Command::Retry => can_edit && has(FileState::Failed),
            Command::Earlier if on_pages => {
                self.desk.can_do_with_pages(PageCommand::Earlier, has_pages)
            }
            Command::Later if on_pages => {
                self.desk.can_do_with_pages(PageCommand::Later, has_pages)
            }
            Command::Earlier | Command::Later => {
                self.desk.can_order_files() && !selected().is_empty()
            }
            Command::CutPages => self.page_to_cut().is_some(),
            Command::LargerPages | Command::SmallerPages => on_pages,
            Command::Back => self.desk.can_go_back(),
            Command::Start | Command::Save if self.is_editing() => self.can_save(),
            Command::Start => self.desk.can_run(),
            Command::Save => false,
            Command::Stop => self.desk.stage() == Stage::Running,
            // Above, with what they do.
            Command::RotateLeft
            | Command::RotateRight
            | Command::Duplicate
            | Command::DeletePages
            | Command::InsertPages
            | Command::ResetPages
            | Command::DividePages => false,
            Command::FindTool
            | Command::MainMenu
            | Command::Shortcuts
            | Command::About
            | Command::Exit => true,
        }
    }

    pub(super) fn run(&mut self, command: Command) {
        if !self.can(command) {
            if matches!(command, Command::Start | Command::Save) {
                self.say_what_is_missing();
            }
            return;
        }
        let on_pages = self.desk.shows_pages();
        match command {
            Command::AddFiles | Command::InsertPages => {
                let kinds = self.desk.accepted_kinds();
                self.tasks.push(Task::ChooseFiles(kinds));
            }
            Command::Undo | Command::Redo => {
                if on_pages {
                    // Nothing else says it to who listens.
                    self.tasks.push(Task::Say(self.name_of(command)));
                }
                if command == Command::Undo {
                    self.desk.undo();
                } else {
                    self.desk.redo();
                }
            }
            Command::RotateLeft => self.do_with_pages(PageCommand::RotateLeft),
            Command::RotateRight => self.do_with_pages(PageCommand::RotateRight),
            Command::Duplicate => self.do_with_pages(PageCommand::Duplicate),
            Command::DeletePages => self.do_with_pages(PageCommand::Delete),
            Command::ResetPages => self.do_with_pages(PageCommand::Reset),
            Command::DividePages => self.do_with_pages(PageCommand::Divide),
            Command::CutPages => {
                if let Some(page) = self.page_to_cut() {
                    self.toggle_cut(page);
                }
            }
            Command::LargerPages => self.zoom_by_key(1),
            Command::SmallerPages => self.zoom_by_key(-1),
            Command::SelectAll if on_pages => self.select_all_pages(),
            Command::Earlier if on_pages => self.do_with_pages(PageCommand::Earlier),
            Command::Later if on_pages => self.do_with_pages(PageCommand::Later),
            Command::SelectAll => {
                self.selected = std::rc::Rc::new(self.keys.list().iter().copied().collect());
            }
            Command::Open => {
                let files = self.selected_paths();
                self.tasks.push(Task::Open(files));
            }
            Command::ShowInFolder => {
                let files = self.selected_paths();
                self.tasks.push(Task::ShowInFolder(files));
            }
            Command::Remove => self.desk.remove(&self.selected_files()),
            Command::EnterPassword => {
                let files = self.selected_files();
                let locked = files.into_iter().find(|id| {
                    let file = self.desk.file(*id);
                    file.is_some_and(|file| file.state == FileState::Locked)
                });
                if let Some(file) = locked {
                    self.desk.ask_password(file);
                }
            }
            Command::Retry => {
                for file in self.selected_files() {
                    self.desk.retry_file(file);
                }
            }
            Command::Earlier | Command::Later => {
                let is_later = command == Command::Later;
                let told = self.desk.shift(&self.selected_files(), is_later);
                self.tasks.extend(told.map(Task::Say));
            }
            Command::FindTool => self.tasks.push(Task::Focus("search".into())),
            Command::Back if self.is_editing() => self.leave_editor(),
            Command::Back => self.desk.go_back(),
            Command::Start | Command::Save => self.desk.start(),
            Command::Stop => self.desk.stop(),
            Command::MainMenu => self.main_menu(),
            Command::Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            Command::About => self.dialog = Some(Dialog::About),
            Command::Exit => {
                crate::ui::App::close(self);
            }
        }
    }

    /// The keys that start a job do nothing: why is near the button, which Tab does not reach.
    fn say_what_is_missing(&mut self) {
        if self.desk.stage() != Stage::Options {
            return;
        }
        let options = self.desk.options().into_iter();
        let wrong = options.filter_map(|option| Some((option.key, option.label, option.problem?)));
        let why = match wrong.into_iter().next() {
            Some((key, label, problem)) => {
                let field = Id::from(format!("option.{key}"));
                if self.keyboard.as_ref() == Some(&field) {
                    Some(format!("{label}: {problem}"))
                } else {
                    // The field says the same, when the keyboard comes to it.
                    self.tasks.push(Task::Focus(field));
                    None
                }
            }
            None => self.desk.what_is_missing(),
        };
        self.tasks.extend(why.map(Task::Say));
    }

    /// In the order of the desk.
    fn selected_paths(&self) -> Vec<PathBuf> {
        let target = self.target();
        let shown = self.desk.shown().iter();
        shown
            .filter(|id| target.contains(id))
            .filter_map(|id| Some(self.desk.file(*id)?.path))
            .collect()
    }
}
