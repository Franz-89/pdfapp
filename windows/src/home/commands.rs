//! What can be done from the menus and with the keys.

use std::collections::BTreeSet;
use std::path::PathBuf;

use pdfapp_desk::{FileId, FileState, PageChooser, PageCommand, Stage};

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
    Stop,
    MainMenu,
    Shortcuts,
    About,
    Exit,
}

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

/// The first keys of a command are the ones that are written. The same keys can have two commands,
/// one of which is for the pages.
const KEYS: [(Command, Held, ShortcutKey); 26] = [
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
            Command::Stop => "app.menu.stop",
            Command::MainMenu => "app.menu.main",
            Command::Shortcuts => "app.menu.shortcuts",
            Command::About => "app.menu.about",
            Command::Exit => "app.menu.quit",
        }
    }
}

impl Home {
    /// The command of some keys now. Enter and Alt+F4 have their own way.
    pub(super) fn command_of(&self, shortcut: Shortcut) -> Option<Command> {
        let found = |is_of_pages| {
            let mut keys = KEYS.iter();
            let is_it = |(command, held, key): &&(Command, Held, ShortcutKey)| {
                *held == shortcut.held
                    && *key == shortcut.key
                    && command.is_of_pages() == is_of_pages
                    && !(command.is_of_field() && shortcut.in_field)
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
            if !shown.contains(&command) {
                shown.push(command);
            }
        }
        let keys = |command| self.keys_of(command).expect("has keys");
        let line = |command: Command| (self.text(command.name_key()).to_owned(), keys(command));
        let (of_pages, others): (Vec<Command>, _) =
            shown.into_iter().partition(|command| command.is_of_pages());
        let mut of_pages: Vec<_> = of_pages.into_iter().map(line).collect();
        let arrows = [ShortcutKey::Left, ShortcutKey::Down].map(|key| self.written(ALT_SHIFT, key));
        let arrows = format!("{} … {}", arrows[0], self.written(NONE, ShortcutKey::Down));
        of_pages.insert(0, (self.text("app.pages.move").to_owned(), arrows));
        [others.into_iter().map(line).collect(), of_pages]
    }

    fn keys_of(&self, command: Command) -> Option<String> {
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
        match self.keys_of(command) {
            Some(keys) => format!("{name} ({keys})"),
            None => name.to_owned(),
        }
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
            Command::Open | Command::ShowInFolder => !self.target().is_empty(),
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
            Command::Start => self.desk.can_run(),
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
        let target = self.target();
        let shown = self.desk.shown().iter();
        shown
            .filter(|id| target.contains(id))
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
                if self.arranges() {
                    Command::DeletePages
                } else {
                    Command::Remove
                },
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
        if self.desk.shows_pages() && is_file {
            self.pages_menu(place);
            return;
        }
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

    fn pages_menu(&mut self, place: MenuPlace) {
        let splits = self
            .desk
            .page_chooser()
            .is_some_and(PageChooser::is_splitting);
        if self.arranges() {
            self.open_menu(
                &[
                    &[Command::RotateLeft, Command::RotateRight],
                    &[
                        Command::Earlier,
                        Command::Later,
                        Command::Duplicate,
                        Command::InsertPages,
                    ],
                    &[Command::DeletePages],
                ],
                place,
            );
        } else if splits {
            self.open_menu(&[&[Command::CutPages, Command::DividePages]], place);
        } else {
            self.open_menu(
                &[
                    &[Command::SelectAll],
                    &[Command::Open, Command::ShowInFolder],
                ],
                place,
            );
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

    /// Undo and redo say what they are about. In the middle of a line both languages use small
    /// letters.
    pub(super) fn name_of(&self, command: Command) -> String {
        let name = self.text(command.name_key());
        let more = match command {
            Command::Undo => self.desk.undo_name(),
            Command::Redo => self.desk.redo_name(),
            Command::About => return self.format("app.menu.about", &[pdfapp_core::APP_NAME]),
            _ => None,
        };
        match more {
            Some(more) => format!("{name}: {}", more.to_lowercase()),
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
