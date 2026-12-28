//! What can be done from the menus and with the keys.

use std::path::PathBuf;

use pdfapp_desk::{FileState, Stage};

use super::dialogs::Dialog;
use super::{Home, under};
use crate::ui::{Held, Id, MenuItem, MenuPlace, Shortcut, ShortcutKey, Task};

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
    FindTool,
    Back,
    Start,
    Stop,
    MainMenu,
    Shortcuts,
    About,
    Exit,
}

/// How many files can be opened at once.
const MOST_OPENED: usize = 15;

/// What a line of a menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Command(Command),
    /// The results go beside the originals.
    Beside,
    /// The folder already chosen.
    SameFolder,
    ChooseFolder,
}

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

/// The first keys of a command are the ones that are written.
const KEYS: [(Command, Held, ShortcutKey); 18] = [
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
    (Command::FindTool, CTRL, ShortcutKey::Letter('F')),
    (Command::Back, ALT, ShortcutKey::Left),
    (Command::Start, CTRL, ShortcutKey::Enter),
    (Command::Stop, NONE, ShortcutKey::Escape),
    (Command::MainMenu, NONE, ShortcutKey::Function(10)),
    (Command::Shortcuts, NONE, ShortcutKey::Function(1)),
    (Command::Exit, ALT, ShortcutKey::Function(4)),
];

impl Command {
    /// The command of some keys. A field keeps for itself those that it uses, and Enter and
    /// Alt+F4 have their own way.
    pub fn of(shortcut: Shortcut) -> Option<Command> {
        let is_it = |(_, held, key): &&(Command, Held, ShortcutKey)| {
            *held == shortcut.held && *key == shortcut.key
        };
        let (command, ..) = KEYS.iter().find(is_it)?;
        let is_of_field = matches!(
            command,
            Command::Undo | Command::Redo | Command::SelectAll | Command::Remove
        );
        let is_elsewhere = matches!(command, Command::Open | Command::Exit | Command::Stop);
        (!is_elsewhere && !(is_of_field && shortcut.in_field)).then_some(*command)
    }

    fn name_key(self) -> &'static str {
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
            Command::FindTool => "app.menu.find-tool",
            Command::Back => "app.menu.back",
            Command::Start => "app.menu.start",
            Command::Stop => "app.menu.stop",
            Command::MainMenu => "app.menu.main",
            Command::Shortcuts => "app.menu.shortcuts",
            Command::About => "app.menu.about",
            Command::Exit => "app.menu.quit",
        }
    }
}

impl Home {
    /// The commands with keys, and how the keys are written.
    pub(super) fn shortcuts(&self) -> Vec<(String, String)> {
        let mut shown: Vec<Command> = Vec::new();
        for (command, ..) in KEYS {
            if !shown.contains(&command) {
                shown.push(command);
            }
        }
        let keys = |command| self.keys_of(command).expect("has keys");
        let lines = shown.into_iter();
        lines
            .map(|command| (self.text(command.name_key()).to_owned(), keys(command)))
            .collect()
    }

    fn keys_of(&self, command: Command) -> Option<String> {
        let (_, held, key) = KEYS.iter().find(|(other, ..)| *other == command)?;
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
        });
        Some(words.join("+"))
    }

    /// What appears near the pointer: "Add files (Ctrl+O)".
    pub(super) fn with_keys(&self, name: &str, command: Command) -> String {
        match self.keys_of(command) {
            Some(keys) => format!("{name} ({keys})"),
            None => name.to_owned(),
        }
    }

    fn can(&self, command: Command) -> bool {
        let selected = || self.selected_files();
        let has = |state: FileState| {
            let mut files = self.selected.iter();
            files.any(|key| {
                let file = self.desk.file(pdfapp_desk::FileId(*key));
                file.is_some_and(|file| file.state == state)
            })
        };
        let can_edit = self.desk.can_edit_files();
        match command {
            Command::AddFiles => self.desk.can_add_files(),
            Command::Undo => self.desk.undo_name().is_some(),
            Command::Redo => self.desk.redo_name().is_some(),
            Command::SelectAll => !self.keys.is_empty(),
            // As in the file manager: more windows than these are never what is wanted.
            Command::Open => (1..=MOST_OPENED).contains(&selected().len()),
            Command::ShowInFolder => !selected().is_empty(),
            Command::Remove => can_edit && !selected().is_empty(),
            Command::EnterPassword => can_edit && has(FileState::Locked),
            Command::Retry => can_edit && has(FileState::Failed),
            Command::Earlier | Command::Later => {
                self.desk.can_order_files() && !selected().is_empty()
            }
            Command::Back => self.desk.can_go_back(),
            Command::Start => self.desk.can_run(),
            Command::Stop => self.desk.stage() == Stage::Running,
            Command::FindTool
            | Command::MainMenu
            | Command::Shortcuts
            | Command::About
            | Command::Exit => true,
        }
    }

    pub(super) fn run(&mut self, command: Command) {
        if !self.can(command) {
            return;
        }
        match command {
            Command::AddFiles => {
                let kinds = self.desk.accepted_kinds();
                self.tasks.push(Task::ChooseFiles(kinds));
            }
            Command::Undo => self.desk.undo(),
            Command::Redo => self.desk.redo(),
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
            Command::Back => self.desk.go_back(),
            Command::Start => self.desk.start(),
            Command::Stop => self.desk.stop(),
            Command::MainMenu => self.main_menu(),
            Command::Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            Command::About => self.dialog = Some(Dialog::About),
            Command::Exit => {
                crate::ui::App::close(self);
            }
        }
    }

    /// In the order of the desk.
    fn selected_paths(&self) -> Vec<PathBuf> {
        let selected = self.selected_files();
        let shown = self.desk.shown().iter();
        shown
            .filter(|id| selected.contains(id))
            .filter_map(|id| Some(self.desk.file(*id)?.path))
            .collect()
    }

    // The menus.

    pub(super) fn main_menu(&mut self) {
        let groups: [&[Command]; 4] = [
            &[Command::AddFiles],
            &[
                Command::Undo,
                Command::Redo,
                Command::SelectAll,
                Command::Remove,
            ],
            &[Command::FindTool, Command::Shortcuts, Command::About],
            &[Command::Exit],
        ];
        self.open_menu(&groups, under("desk.menu"));
    }

    pub(super) fn context_menu(&mut self, id: Option<Id>, place: MenuPlace) {
        if self.dialog.is_some() {
            return;
        }
        let is_file = id.as_ref().is_some_and(|id| id.as_cell().is_some());
        let mut about = Vec::new();
        if self.can(Command::EnterPassword) {
            about.push(Command::EnterPassword);
        }
        if self.can(Command::Retry) {
            about.push(Command::Retry);
        }
        if self.desk.can_order_files() {
            about.extend([Command::Earlier, Command::Later]);
        }
        if self.desk.can_edit_files() {
            about.push(Command::Remove);
        }
        if is_file {
            let open = [Command::Open, Command::ShowInFolder];
            self.open_menu(&[&open, &about], place);
        } else if id.is_none() {
            let groups: [&[Command]; 2] = [
                &[Command::AddFiles],
                &[Command::Undo, Command::Redo, Command::SelectAll],
            ];
            self.open_menu(&groups, place);
        }
    }

    fn open_menu(&mut self, groups: &[&[Command]], place: MenuPlace) {
        self.menu.clear();
        let mut items = Vec::new();
        for group in groups.iter().filter(|group| !group.is_empty()) {
            if !items.is_empty() {
                items.push(MenuItem::Line);
            }
            for &command in *group {
                let name = self.name_of(command);
                let keys = self.keys_of(command);
                let is_enabled = self.can(command);
                items.push(self.item(MenuAction::Command(command), name, keys, is_enabled, None));
            }
        }
        self.tasks.push(Task::Menu(items, place));
    }

    /// Undo and redo say what they are about.
    fn name_of(&self, command: Command) -> String {
        let name = self.text(command.name_key());
        let more = match command {
            Command::Undo => self.desk.undo_name(),
            Command::Redo => self.desk.redo_name(),
            Command::About => return self.format("app.menu.about", &[pdfapp_core::APP_NAME]),
            _ => None,
        };
        match more {
            Some(more) => format!("{name}: {}", decapitalized(&more)),
            None => name.to_owned(),
        }
    }

    fn item(
        &mut self,
        action: MenuAction,
        name: String,
        keys: Option<String>,
        is_enabled: bool,
        is_checked: Option<bool>,
    ) -> MenuItem {
        self.menu.push(action);
        MenuItem::Command {
            // Zero is "nothing" for Windows.
            number: self.menu.len() as u32,
            name,
            keys,
            is_enabled,
            is_checked,
        }
    }

    /// Where the results go.
    pub(super) fn destination_menu(&mut self) {
        self.menu.clear();
        let chosen = self.desk.destination();
        let beside = self.text("app.destination.beside").to_owned();
        let is_beside = Some(chosen.is_none());
        let mut items = vec![self.item(MenuAction::Beside, beside, None, true, is_beside)];
        if let Some(folder) = chosen {
            let name = folder.name;
            items.push(self.item(MenuAction::SameFolder, name, None, true, Some(true)));
        }
        items.push(MenuItem::Line);
        let choose = self.text("app.destination.choose").to_owned();
        items.push(self.item(MenuAction::ChooseFolder, choose, None, true, None));
        self.tasks
            .push(Task::Menu(items, under("destination.choose")));
    }

    pub(super) fn menu_picked(&mut self, number: u32) {
        let action = (number as usize).checked_sub(1);
        let Some(action) = action.and_then(|index| self.menu.get(index).cloned()) else {
            return;
        };
        match action {
            MenuAction::Command(command) => self.run(command),
            MenuAction::Beside => self.desk.set_destination(None),
            MenuAction::SameFolder => {}
            MenuAction::ChooseFolder => {
                let start = self.desk.folder_to_start_from();
                let button = self.text("app.destination.use").to_owned();
                self.tasks.push(Task::ChooseFolder { start, button });
            }
        }
    }
}

/// In the middle of a line both languages use a small letter.
fn decapitalized(name: &str) -> String {
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_lowercase().chain(letters).collect(),
        None => String::new(),
    }
}
