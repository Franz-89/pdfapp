//! The window while a document is being edited: the pages in the middle, and around them what is
//! needed to work on them.

use std::collections::HashMap;

use pdfapp_desk::editor::{Command, Editor, ObjectView, SheetState};
use pdfapp_page::PageKey;

use super::{BOARD, id_of};
use crate::home::{Home, commands};
use crate::ui::board::from_page;
use crate::ui::{
    Align, Board, ButtonKind, Icon, Landmark, Length, Mood, Node, Picture, Rect, Surface,
    TextStyle, rect,
};

/// Below these widths of the window something beside the pages goes, and is there on request.
const ROOM_FOR_PANEL: f32 = 900.0;
const ROOM_FOR_SHEETS: f32 = 700.0;

/// What is there beside the pages now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sides {
    pub has_panel: bool,
    pub has_sheets: bool,
}

pub(super) fn line(is_vertical: bool) -> Node {
    let line = Node::column(Vec::new()).on(Surface::Separator);
    if is_vertical {
        line.width(Length::Fixed(1.0)).height(Length::Fill)
    } else {
        line.width(Length::Fill).height(Length::Fixed(1.0))
    }
}

impl Home {
    pub(super) fn sides(&self) -> Sides {
        // Larger words make larger panels.
        let grown = 1.0 + (self.room.text_scale - 1.0) * 0.45;
        let width = self.room.size.width;
        Sides {
            has_panel: width >= ROOM_FOR_PANEL * grown,
            has_sheets: width >= ROOM_FOR_SHEETS * grown,
        }
    }

    pub(in crate::home) fn editor_view(&self, editor: &Editor) -> Node {
        let sides = self.sides();
        let mut middle = Vec::new();
        if sides.has_sheets {
            middle.extend([self.sheets_view(editor), line(true)]);
        }
        let mut layers = vec![
            Node::column(vec![
                self.board_view(editor),
                line(false),
                self.zoom_bar(editor),
            ])
            .width(Length::Fill)
            .height(Length::Fill),
        ];
        let over = |side: Align, content: Vec<Node>| {
            Node::line(content)
                .align(side, Align::Start)
                .width(Length::Fill)
                .height(Length::Fill)
        };
        if !sides.has_sheets && self.editing.shows_sheets {
            layers.push(over(
                Align::Start,
                vec![self.sheets_view(editor), line(true)],
            ));
        }
        if !sides.has_panel && self.editing.shows_panel {
            layers.push(over(
                Align::End,
                vec![line(true), self.properties_view(editor)],
            ));
        }
        layers.extend(self.drop_frame());
        layers.extend(self.toast_view());
        middle.push(Node::layers(layers));
        if sides.has_panel {
            middle.extend([line(true), self.properties_view(editor)]);
        }
        let middle = Node::line(middle).width(Length::Fill).height(Length::Fill);
        let mut rows = vec![self.editor_bar(editor), line(false)];
        rows.extend(self.strip_view(editor));
        rows.push(middle);
        Node::column(rows)
            .width(Length::Fill)
            .height(Length::Fill)
            .on(Surface::Panel)
    }

    /// The pages, with what was added to them for who does not see it.
    fn board_view(&self, editor: &Editor) -> Node {
        let objects = editor.objects();
        let writing = objects.iter().find(|object| object.is_writing);
        let current = match (writing, editor.selected()) {
            (Some(writing), _) => Some(id_of(writing.id)),
            (None, [only]) => Some(id_of(*only)),
            _ => None,
        };
        let mut on_pages: HashMap<PageKey, Vec<&ObjectView>> = HashMap::new();
        for object in &objects {
            on_pages.entry(object.page).or_default().push(object);
        }
        let count = editor.page_count() as u32;
        let seen = editor.view().visible();
        let mut pages: Vec<u32> = (0..count).collect();
        // One without anything is told while it is in sight.
        pages.retain(|page| seen.contains(page) || on_pages.contains_key(&PageKey(*page)));
        let failed: Vec<PageKey> = editor
            .frame()
            .pages
            .iter()
            .filter(|page| page.sheet == SheetState::Failed)
            .map(|page| page.page)
            .collect();
        let leaves =
            pages.into_iter().map(|page| {
                let page = PageKey(page);
                let place = from_page(editor.view().place(page));
                let objects = on_pages.remove(&page).unwrap_or_default();
                let mut things: Vec<(Rect, Node)> = Vec::new();
                if failed.contains(&page) {
                    things.push(self.failed_page(editor, page, place));
                }
                things.extend(objects.into_iter().map(|object| {
                    let on_board = from_page(object.place);
                    let at = rect(
                        on_board.x - place.x,
                        on_board.y - place.y,
                        on_board.width,
                        on_board.height,
                    );
                    let id = id_of(object.id);
                    // What it says is read as a text, and not as a name.
                    let node = if object.is_writing {
                        Node::writing(id, self.text("app.editor.tool.text"))
                    } else {
                        // Only what was added is an object of the editor.
                        let is_of_page = editor.object(object.id).is_none();
                        Node::object(id, &object.name, object.is_selected, is_of_page)
                    };
                    (at, node)
                }));
                let warning = editor.warning().zip(writing);
                things.extend(warning.filter(|(_, writing)| writing.page == page).map(
                    |(words, writing)| self.warning_view(words, from_page(writing.place), place),
                ));
                let name = self.page_name(page.0, count);
                let leaf = Node::leaf(format!("editor.page.{}", page.0 + 1), name, things);
                (place, leaf)
            });
        let leaves = leaves.collect();
        let name = self.desk.file(editor.file()).map(|file| file.name);
        let name = name.filter(|name| !name.trim().is_empty());
        let name = name.unwrap_or_else(|| self.text("app.editor.pages").to_owned());
        Node::board(BOARD, name, Board { current }, leaves)
            .landmark(Landmark::Main)
            .entrance()
    }

    /// Under the text that is being written, what is wrong with it.
    fn warning_view(&self, words: &str, writing: Rect, page: Rect) -> (Rect, Node) {
        let scale = self.room.text_scale;
        let side = (16.0 * scale).round();
        let words = Node::text("editor.warning", words, TextStyle::Body).told();
        let line = Node::line(vec![
            Node::picture(Picture::Icon(Icon::Warning, Mood::Warning), side, side),
            words.width(Length::Fill),
        ]);
        let width = (300.0 * scale).min(self.editing.place.width - 24.0);
        let node = line
            .spacing(8.0)
            .padding([12.0, 8.0, 12.0, 8.0])
            .width(Length::Fixed(width))
            .on(Surface::Toast);
        let under = rect(
            writing.x - page.x,
            writing.bottom() - page.y + 12.0,
            width,
            0.0,
        );
        (under, node)
    }

    pub(super) fn page_name(&self, page: u32, count: u32) -> String {
        let numbers = [(page + 1).to_string(), count.to_string()];
        self.format("app.editor.page-of", &[&numbers[0], &numbers[1]])
    }

    /// Words on a page that cannot be drawn, with a way to try again.
    fn failed_page(&self, editor: &Editor, page: PageKey, place: Rect) -> (Rect, Node) {
        let number = page.0;
        let words = Node::text(
            format!("editor.failed.{}", number + 1),
            editor.failed_page_text(),
            TextStyle::Body,
        )
        .text_align(Align::Center)
        .on_paper()
        .max_width(320.0);
        let again = Node::button(
            format!("editor.again.{number}"),
            self.text("app.action.retry"),
            ButtonKind::Secondary,
        )
        .shy();
        let content = Node::column(vec![words, again])
            .spacing(12.0)
            .align(Align::Center, Align::Center)
            .padding([16.0; 4])
            .width(Length::Fill)
            .height(Length::Fill);
        // Where it can be seen, when the page is larger than the window.
        let board = self.editing.place;
        let whole = rect(0.0, 0.0, board.width, board.height);
        let seen = place.intersect(&whole);
        let at = rect(seen.x - place.x, seen.y - place.y, seen.width, seen.height);
        (at, content)
    }

    /// Under the pages: how large they are.
    fn zoom_bar(&self, editor: &Editor) -> Node {
        let button = |id: &'static str, command: Command, icon: Icon| {
            let item = editor.item(command);
            let keys = item.shortcut.map(|shortcut| shortcut.words);
            Node::symbol(id, &item.label, icon)
                .tip(commands::tip(&item.label, keys.as_deref()))
                .keys(keys)
                .enabled(item.is_enabled)
                .shy()
        };
        let words = editor.zoom_words();
        let zoom = Node::button("editor.zoom", &words, ButtonKind::Quiet)
            .opens_menu()
            .shy();
        Node::line(vec![
            Node::space(0.0, 0.0).width(Length::Fill),
            button("editor.zoom-out", Command::ZoomOut, Icon::Minus),
            zoom,
            button("editor.zoom-in", Command::ZoomIn, Icon::Add),
        ])
        .spacing(4.0)
        .align(Align::End, Align::Center)
        .padding([16.0, 4.0, 16.0, 4.0])
        .width(Length::Fill)
    }
}
