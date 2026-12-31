//! The small pages beside the large ones, to go from one to another.

use std::collections::BTreeSet;
use std::rc::Rc;

use pdfapp_core::PageSize;
use pdfapp_desk::editor::Editor;
use pdfapp_desk::{PreviewRequest, preview_pixels};
use pdfapp_page::PageKey;

use crate::home::Home;
use crate::home::desk::paper;
use crate::ui::board::Images;
use crate::ui::{
    ButtonKind, Dragging, Grid, Id, Length, Marks, Node, Page, Shared, Sheets, Sight, Task,
};

pub const SHEETS: &str = "editor.sheets";

/// How wide they are.
const WIDTH: u32 = 140;

impl Home {
    pub(super) fn sheets_view(&self, editor: &Editor) -> Node {
        let grid = Grid {
            keys: Rc::clone(&self.editing.sheets),
            selected: Rc::clone(&self.editing.current),
            sheets: Sheets::Pages {
                width: WIDTH,
                tallest: self.tallest_sheet(editor),
                has_details: false,
            },
            dragging: Dragging::Nothing,
            plain_selects: true,
        };
        let grid = Node::grid(SHEETS, self.text("app.editor.pages"), grid).shy();
        let words = editor.page_words();
        let number = match &self.editing.typed_page {
            Some(typed) => Node::edit("editor.page-number", &words, typed)
                .number()
                .hint(&words),
            None => Node::button("editor.page", &words, ButtonKind::Quiet)
                .width(Length::Fill)
                .shy(),
        };
        let number = Node::column(vec![number])
            .padding([8.0, 4.0, 8.0, 4.0])
            .width(Length::Fill);
        // The room beside a sheet, on both sides, and the bar that scrolls.
        let width = WIDTH as f32 + 40.0 + 12.0;
        let width = width.max(110.0 * self.room.text_scale);
        Node::group(
            "editor.sheets-side",
            self.text("app.group.pages"),
            vec![grid, super::view::line(false), number],
        )
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .on(crate::ui::Surface::Panel)
    }

    fn tallest_sheet(&self, editor: &Editor) -> Option<f64> {
        let count = editor.page_count() as u32;
        let sizes = (0..count).filter_map(|page| editor.view().page_size(PageKey(page)));
        let shapes = sizes.map(|size| size.height / size.width.max(1e-3));
        shapes.reduce(f64::max)
    }

    pub(in crate::home) fn sheet_view(&self, grid: &Id, index: usize) -> Option<Node> {
        let editor = self.desk.editor()?;
        let page = self.editing.sheets.at(index)?;
        let size = editor.view().page_size(PageKey(page))?;
        let known = PageSize {
            width: size.width as f32,
            height: size.height as f32,
        };
        let picture = self.desk.preview(self.small_picture(editor, page));
        let mut sheet = paper(Some(known), picture.map(Shared), 0, None);
        let pixels = f64::from(WIDTH) * editor.view().screen().pixels;
        let marks = editor.marks_on_at(PageKey(page), pixels / size.width.max(1e-3));
        sheet.marks = (!marks.is_empty()).then(|| Marks {
            images: Images::of(editor, &marks),
            marks: Rc::new(marks),
            width: size.width as f32,
        });
        let count = editor.page_count() as u32;
        let page_view = Page {
            sheet,
            number: (page + 1).to_string(),
            detail: None,
            has_details: false,
            tint: None,
            is_selected: self.editing.current.contains(&page),
            hides_selection: false,
            is_left_out: false,
        };
        let id = Id::of_cell(grid, page);
        Some(Node::page(
            id,
            self.page_name(page, count),
            page_view,
            Vec::new(),
        ))
    }

    fn small_picture(&self, editor: &Editor, page: u32) -> PreviewRequest {
        PreviewRequest {
            file: editor.file(),
            page,
            pixels: preview_pixels(self.editing.pixels),
        }
    }

    pub(in crate::home) fn sheets_in_sight(&mut self, sight: &Sight) -> bool {
        let before = preview_pixels(self.editing.pixels);
        self.editing.pixels = sight.pixels;
        let Some(editor) = self.desk.editor() else {
            return false;
        };
        let (seen, near) = (&sight.seen, &sight.near);
        let after = seen.end..near.end.max(seen.end);
        let above = near.start.min(seen.start)..seen.start;
        let wanted = seen.clone().chain(after).chain(above.rev());
        let pages = wanted.filter_map(|index| self.editing.sheets.at(index));
        let wanted: Vec<PreviewRequest> =
            pages.map(|page| self.small_picture(editor, page)).collect();
        self.desk.want_previews(&wanted);
        before != preview_pixels(sight.pixels)
    }

    /// A small page was chosen: the large ones go there.
    pub(in crate::home) fn sheet_chosen(&mut self, keys: &BTreeSet<u32>) {
        let others = keys.iter().find(|key| !self.editing.current.contains(key));
        let Some(page) = others.or(keys.first()).copied() else {
            return;
        };
        let in_sight = self.edit(|editor| {
            editor.go_to(PageKey(page));
            editor.view().current_page().0
        });
        self.editing.chosen = in_sight.map(|in_sight| (page, in_sight));
        self.editing.current = Rc::new([page].into());
    }

    pub(in crate::home) fn page_typed(&mut self, typed: &str) {
        if let Some(field) = &mut self.editing.typed_page {
            typed.clone_into(field);
        }
    }

    /// Enter in the field, or the keyboard has gone elsewhere.
    pub(in crate::home) fn use_typed_page(&mut self, has_left: bool) {
        let Some(typed) = self.editing.typed_page.take() else {
            return;
        };
        self.edit(|editor| editor.go_to_typed(&typed));
        if !has_left {
            self.tasks.push(Task::Focus(super::BOARD.into()));
        }
    }
}
