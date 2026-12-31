//! The left of the window: the documents, or an invitation to bring some.

use std::rc::Rc;

use pdfapp_core::PageSize;
use pdfapp_desk::{FileId, FileState, FileView, PreviewRequest, preview_pixels};

use super::commands::Command;
use super::{FILES, Home};
use crate::ui::{
    Align, ButtonKind, Cell, Dragging, Grid, Icon, Id, Landmark, Length, Mood, Node, Picture,
    Shared, Sheet, Sheets, Slot, Surface, Task, TextStyle,
};

/// Of a page that is not known yet.
const UPRIGHT: f32 = 1.414;

/// A page with its picture, once there is one, or with a symbol.
pub fn paper(
    size: Option<PageSize>,
    picture: Option<Shared>,
    angle: u16,
    symbol: Option<Icon>,
) -> Sheet {
    let known = size.filter(|size| size.width > 0.0 && size.height > 0.0);
    let drawn = picture.as_ref().map(|picture| &picture.0);
    let height_for_width = known
        .map(|size| size.height / size.width)
        .or(drawn.map(|page| page.height as f32 / page.width.max(1) as f32))
        .unwrap_or(UPRIGHT);
    Sheet {
        height_for_width: height_for_width.clamp(0.1, 10.0),
        // One that cannot be seen has no way up.
        angle: known.map_or(0, |_| angle),
        symbol: symbol.filter(|_| picture.is_none()),
        picture,
        marks: None,
    }
}

/// How a file looks.
pub fn sheet(file: &FileView, picture: Option<Shared>) -> Sheet {
    let symbol = match file.state {
        FileState::Locked => Some(Icon::Lock),
        FileState::Failed => Some(Icon::Question),
        FileState::Checking | FileState::Ready => None,
    };
    paper(file.size, picture, file.angle, symbol)
}

impl Home {
    pub(super) fn desk_view(&self) -> Node {
        let mut children = vec![self.header()];
        if self.desk.shows_pages() {
            children.extend([self.pages_view(), self.pages_bar()]);
        } else if self.keys.is_empty() {
            children.push(self.empty_desk());
        } else {
            let grid = Grid {
                keys: Rc::clone(&self.keys),
                selected: Rc::clone(&self.selected),
                sheets: Sheets::Fit {
                    aspect: self.aspect,
                },
                dragging: if self.desk.can_order_files() {
                    Dragging::Moves
                } else {
                    Dragging::Nothing
                },
                plain_selects: true,
            };
            // The part of the window around it is already called "Documents".
            let grid = Node::grid(FILES, self.desk.title().0, grid);
            children.push(self.if_called(FILES, grid));
        }
        let body = Node::column(children)
            .width(Length::Fill)
            .height(Length::Fill);
        let passing = self.toast_view().or_else(|| self.adding_view());
        let layers = [self.drop_frame(), Some(body), passing];
        let layers = Node::layers(layers.into_iter().flatten().collect());
        Node::group("desk", self.text("app.desk"), vec![layers])
            .width(Length::Fill)
            .height(Length::Fill)
            .landmark(Landmark::Main)
            .on(Surface::Desk)
    }

    /// What is on the desk, and the commands for all of it.
    fn header(&self) -> Node {
        const SPACING: f32 = 4.0;
        let mut words = Vec::new();
        if !self.keys.is_empty() {
            let (title, detail) = self.desk.title();
            let title = Node::text("desk.title", title, TextStyle::Strong).heading(1);
            words.push(title.width(Length::Fill));
            words.extend(detail.map(|detail| {
                Node::text("desk.detail", detail, TextStyle::Caption)
                    .secondary()
                    .width(Length::Fill)
            }));
        }
        let words = Node::column(words).width(Length::Fill);
        let mut line = Vec::new();
        if self.arranges() {
            line.extend(self.undo_buttons());
        }
        if !self.keys.is_empty() {
            let name = self.text("app.action.add-files");
            line.push(
                Node::symbol("desk.add", name, Icon::Add)
                    .tip(self.with_keys(name, Command::AddFiles))
                    .keys(self.keys_of(Command::AddFiles))
                    .enabled(self.desk.can_add_files()),
            );
        }
        line.push(self.menu_button());
        // With large texts the buttons take the room of the words, which go above them.
        let scale = self.room.text_scale;
        let buttons = line.len() as f32 * (20.0 * scale + 12.0 + SPACING);
        let desk = self.room.size.width - self.panel_width();
        let is_tight = desk - 32.0 - buttons < 90.0 * scale;
        let bar = |children| {
            Node::line(children)
                .spacing(SPACING)
                .align(Align::Start, Align::Center)
                .width(Length::Fill)
        };
        let content = if is_tight {
            line.insert(0, Node::space(0.0, 0.0).width(Length::Fill));
            vec![words, bar(line)]
        } else {
            line.insert(0, words);
            vec![bar(line)]
        };
        Node::column(content)
            .padding([20.0, 12.0, 12.0, 4.0])
            .width(Length::Fill)
    }

    pub(super) fn undo_buttons(&self) -> Vec<Node> {
        let buttons = [
            ("desk.undo", Command::Undo, Icon::Undo),
            ("desk.redo", Command::Redo, Icon::Redo),
        ];
        let button = |(id, command, icon): (&'static str, Command, Icon)| {
            // What it is about is in the tip: a name that changes at every turn is tiring.
            let button = Node::symbol(id, self.text(command.name_key()), icon)
                .tip(self.with_keys(&self.name_of(command), command))
                .keys(self.keys_of(command))
                .enabled(self.can(command))
                .shy();
            let what = match command {
                Command::Undo => self.desk.undo_name(),
                _ => self.desk.redo_name(),
            };
            match what {
                Some(what) => button.help(what),
                None => button,
            }
        };
        buttons.map(button).to_vec()
    }

    pub(super) fn menu_button(&self) -> Node {
        let name = self.text("app.menu.main");
        Node::symbol("desk.menu", name, Icon::More)
            .tip(self.with_keys(name, Command::MainMenu))
            .keys(self.keys_of(Command::MainMenu))
            .opens_menu()
            .shy()
    }

    fn empty_desk(&self) -> Node {
        let is_adding = self.desk.is_adding_slow();
        let (title, detail) = self.desk.empty_words();
        let title = if is_adding {
            self.text("app.adding")
        } else {
            title
        };
        let mut children = vec![
            Node::picture(
                Picture::Papers {
                    is_open: self.is_dragged_over,
                },
                150.0,
                150.0,
            ),
            Node::space(0.0, 16.0),
            Node::text("desk.title", title, TextStyle::Subtitle)
                .max_width(380.0)
                .text_align(Align::Center),
        ];
        if is_adding {
            children.extend([
                Node::space(0.0, 20.0),
                Node::progress("desk.adding", title, None).max_width(240.0),
                Node::space(0.0, 20.0),
                Node::button(
                    "desk.stop-adding",
                    self.text("app.action.cancel"),
                    ButtonKind::Secondary,
                ),
            ]);
        } else {
            let choose = Node::button(
                "desk.choose",
                self.text("app.action.choose-files"),
                ButtonKind::Secondary,
            )
            .tip(self.with_keys(self.text("app.action.choose-files"), Command::AddFiles))
            .keys(self.keys_of(Command::AddFiles));
            children.extend([
                Node::space(0.0, 4.0),
                Node::text("desk.detail", detail, TextStyle::Body)
                    .secondary()
                    .max_width(360.0)
                    .text_align(Align::Center),
                Node::space(0.0, 20.0),
                self.if_called("desk.choose", choose),
            ]);
        }
        Node::column(children)
            .align(Align::Center, Align::Center)
            .padding([24.0, 0.0, 24.0, 60.0])
            .width(Length::Fill)
            .height(Length::Fill)
    }

    pub(super) fn drop_frame(&self) -> Option<Node> {
        (self.is_dragged_over && !self.drops_on_image()).then(|| {
            let frame = Node::column(Vec::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .on(Surface::DropFrame);
            Node::column(vec![frame])
                .padding([8.0; 4])
                .width(Length::Fill)
                .height(Length::Fill)
        })
    }

    pub(super) fn toast_view(&self) -> Option<Node> {
        let message = self.toast.as_ref()?;
        let text = Node::text("desk.toast", message.clone(), TextStyle::Body);
        Some(self.above_the_desk(vec![text]))
    }

    /// More files are on their way, and it takes long.
    fn adding_view(&self) -> Option<Node> {
        let is_empty = self.keys.is_empty() && !self.desk.shows_pages();
        if is_empty || !self.desk.is_adding_slow() {
            return None;
        }
        let words = self.text("app.adding");
        let progress = Node::progress("desk.adding", words, None).width(Length::Fixed(90.0));
        let cancel = self.text("app.action.cancel");
        Some(self.above_the_desk(vec![
            // The progress has the same name.
            Node::text("desk.adding.words", words, TextStyle::Body).silent(),
            progress,
            Node::button("desk.stop-adding", cancel, ButtonKind::Secondary),
        ]))
    }

    /// In a box over the lower part of the desk.
    fn above_the_desk(&self, content: Vec<Node>) -> Node {
        // Not over what is under the pages.
        let has_bar = self.desk.shows_pages() || self.is_editing();
        let below = if has_bar { 60.0 } else { 20.0 };
        let toast = Node::line(content)
            .spacing(14.0)
            .align(Align::Start, Align::Center)
            .padding([16.0, 10.0, 16.0, 10.0])
            .max_width(460.0)
            .on(Surface::Toast);
        Node::column(vec![toast])
            .align(Align::End, Align::Center)
            .padding([16.0, 16.0, 16.0, below])
            .width(Length::Fill)
            .height(Length::Fill)
    }

    pub(super) fn preview_of(&self, key: u32) -> PreviewRequest {
        PreviewRequest {
            file: FileId(key),
            page: 0,
            pixels: preview_pixels(self.pixels),
        }
    }

    pub(super) fn file_view(&self, grid: &Id, index: usize) -> Option<Node> {
        let key = self.keys.at(index)?;
        let file = self.desk.file(FileId(key))?;
        let picture = self.desk.preview(self.preview_of(key)).map(Shared);
        let can_edit = self.desk.can_edit_files();
        let is_locked = file.state == FileState::Locked;
        let cell = Cell {
            sheet: sheet(&file, picture),
            title: file.name.clone(),
            lines: [Some(file.caption.clone()), file.mark.clone()]
                .into_iter()
                .flatten()
                .filter(|line| !line.is_empty())
                .collect(),
            number: file.number.map(|number| number.to_string()),
            mark: if file.has_warning {
                Some((Icon::Warning, Mood::Warning))
            } else if file.is_signed {
                Some((Icon::Signature, Mood::Own))
            } else {
                None
            },
            is_selected: self.selected.contains(&key),
            has_button: can_edit && is_locked,
        };
        let mut buttons = Vec::new();
        if can_edit {
            let remove = self.text("app.action.remove");
            buttons.push((
                Slot::Corner,
                Node::badge(format!("file.remove.{key}"), remove, Icon::Close)
                    .tip(self.with_keys(remove, Command::Remove))
                    .keys(self.keys_of(Command::Remove)),
            ));
            if is_locked {
                let unlock = self.text("app.action.enter-password");
                buttons.push((
                    Slot::Below,
                    // It can be cut under a narrow sheet.
                    Node::button(format!("file.unlock.{key}"), unlock, ButtonKind::Secondary)
                        .tip(unlock)
                        .aside(),
                ));
            }
        }
        // The name may be cut, and the folder says which one of two with the same name it is.
        let path = file.path.display().to_string();
        let cell = Node::cell(Id::of_cell(grid, key), file.label, cell, buttons);
        Some(cell.tip(format!("{}\n{path}", file.name)).help(path))
    }

    /// The buttons on a file: the action and the key.
    pub(super) fn file_button_pressed(&mut self, rest: &str) {
        let Some((action, key)) = rest.split_once('.') else {
            return;
        };
        let Ok(file) = key.parse().map(FileId) else {
            return;
        };
        match action {
            "remove" => self.desk.remove(&[file].into()),
            "unlock" => self.desk.ask_password(file),
            _ => {}
        }
    }

    pub(super) fn opened(&mut self, id: &Id) {
        // The key of a page is not that of a file, and a page has nothing to open.
        let cell = id.as_cell().filter(|(grid, _)| grid.as_str() == FILES);
        let Some((_, key)) = cell else {
            return;
        };
        let Some(file) = self.desk.file(FileId(key)) else {
            return;
        };
        if file.state == FileState::Locked && self.desk.can_edit_files() {
            self.desk.ask_password(file.id);
        } else {
            self.tasks.push(Task::Open(vec![file.path]));
        }
    }
}
