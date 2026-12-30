//! The menus: which commands are in each, and how they are called.

use pdfapp_desk::PageChooser;
use pdfapp_desk::editor::{self, Change, Property, Tool};

use super::commands::Command;
use super::{Home, under};
use crate::ui::{Id, MenuItem, MenuPlace, Task};

/// What a line of a menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    Command(Command),
    /// The results go beside the originals.
    Beside,
    /// The folder already chosen.
    SameFolder,
    ChooseFolder,
    /// Those of the document being edited.
    Edit(editor::Command),
    Tool(Tool),
    Number(Property, f64),
    Change(Change),
}

impl Home {
    pub(super) fn main_menu(&mut self) {
        if self.is_editing() {
            self.menu.clear();
            let mut items = self.editor_menus();
            for group in [&[Command::Shortcuts, Command::About][..], &[Command::Exit]] {
                items.push(MenuItem::Line);
                items.extend(self.items_of(group));
            }
            self.tasks.push(Task::Menu(items, under("desk.menu")));
            return;
        }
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
        if self.is_editing() {
            // The key, and not the mouse, which the pages take before.
            if id.is_some_and(|id| id.as_str() == super::editor::BOARD) {
                self.board_menu(None);
            }
            return;
        }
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
            items.extend(self.items_of(group));
        }
        self.tasks.push(Task::Menu(items, place));
    }

    fn items_of(&mut self, commands: &[Command]) -> Vec<MenuItem> {
        let item = |&command: &Command| {
            let name = self.name_of(command);
            let keys = self.keys_of(command);
            let is_enabled = self.can(command);
            self.item(MenuAction::Command(command), name, keys, is_enabled, None)
        };
        commands.iter().map(item).collect()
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

    pub(super) fn item(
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
            MenuAction::Edit(command) => self.command_on_board(command),
            MenuAction::Tool(tool) => self.choose_tool(tool),
            MenuAction::Number(property, value) => self.set_number(property, value),
            MenuAction::Change(change) => self.change(change),
            MenuAction::ChooseFolder => {
                let start = self.desk.folder_to_start_from();
                let button = self.text("app.destination.use").to_owned();
                self.tasks.push(Task::ChooseFolder { start, button });
            }
        }
    }
}
