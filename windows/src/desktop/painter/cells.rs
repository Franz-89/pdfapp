//! What is in a grid, and what is drawn while something is being dragged.

use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::core::Result;

use super::Lines;
use super::canvas::{Canvas, RADIUS};
use super::controls::state;
use crate::ui::layout::CellParts;
use crate::ui::{
    Align, Cell, Content, Icon, Id, Item, Look, Measure, Mood, Rect, Sheet, TextStyle, point, rect,
};

impl Canvas<'_> {
    pub(super) fn cell(&mut self, id: &Id, cell: &Cell, item: &Item, look: Look) -> Result<()> {
        let palette = *self.palette;
        let parts = CellParts::new(item.rect, cell, &self.metrics());
        let words = self.words_height(cell, parts.words)?;
        let whole = item.rect.inset(2.0);
        // Down to the last word: a taller tile would look empty.
        let bottom = (parts.words.y + words + 8.0).min(whole.bottom());
        let place = rect(whole.x, whole.y, whole.width, bottom - whole.y).snapped(self.scale);
        let colors = if cell.is_selected {
            palette.chosen
        } else {
            palette.tile
        };
        if cell.is_selected || look.hovered || look.pressed {
            self.fill(place, RADIUS + 2.0, state(colors, look));
        }
        if palette.is_high_contrast && look.hovered && !cell.is_selected {
            self.outline(place, RADIUS + 2.0, 1.0, palette.accent.normal);
        }
        self.sheet(&cell.sheet, parts.sheet)?;
        if cell.is_selected {
            let edge = if palette.is_high_contrast {
                palette.chosen.text
            } else {
                palette.link
            };
            self.outline(parts.sheet.inset(-4.0), RADIUS, 2.0, edge);
        }
        self.words(cell, parts.words, colors.text)?;
        if let Some(number) = &cell.number {
            self.number(number, parts.sheet)?;
        }
        if let Some((icon, mood)) = cell.mark {
            self.corner_mark(icon, mood, parts.sheet)?;
        }
        let is_carried = self
            .scene
            .view
            .carried()
            .zip(id.as_cell())
            .is_some_and(|((grid, keys, _), (of, key))| *grid == of && keys.contains(&key));
        if look.focused {
            self.outline(place, RADIUS + 2.0, 2.0, palette.focus);
        }
        if is_carried {
            // It is on its way.
            self.with_opacity(0.6, |canvas| canvas.fill(item.rect, 0.0, palette.desk));
        }
        Ok(())
    }

    fn title(&mut self, cell: &Cell, width: f32) -> Result<(IDWriteTextLayout, f32)> {
        let lines = if cell.has_button {
            Lines::One
        } else {
            Lines::Two
        };
        let title = self
            .painter
            .drawn_layout(&cell.title, TextStyle::Body, width, lines)?;
        let mut measured = Default::default();
        // SAFETY: a place for the result.
        unsafe { title.GetMetrics(&mut measured)? };
        let height = measured.lineCount.clamp(1, 2) as f32 * self.metrics().line(TextStyle::Body);
        Ok((title, height))
    }

    /// A line alone, such as why a file cannot be opened, takes two when there is room.
    fn is_long(&mut self, cell: &Cell, width: f32, left: f32) -> bool {
        let caption = self.metrics().line(TextStyle::Caption);
        cell.lines.len() == 1
            && !cell.has_button
            && left >= 2.0 * caption - 1.0
            && self
                .painter
                .text(&cell.lines[0], TextStyle::Caption, width)
                .height
                > caption + 1.0
    }

    /// How much of the room for the words is used, with the button under them.
    fn words_height(&mut self, cell: &Cell, place: Rect) -> Result<f32> {
        if cell.has_button {
            return Ok(place.height);
        }
        let (_, title) = self.title(cell, place.width)?;
        let lines = if self.is_long(cell, place.width, place.height - title) {
            2
        } else {
            cell.lines.len()
        };
        let caption = self.metrics().line(TextStyle::Caption);
        Ok((title + lines as f32 * caption).min(place.height))
    }

    fn words(&mut self, cell: &Cell, place: Rect, ink: crate::ui::Color) -> Result<()> {
        let palette = *self.palette;
        let metrics = self.metrics();
        let caption = metrics.line(TextStyle::Caption);
        let (title, used) = self.title(cell, place.width)?;
        self.layout(&title, place.x, place.y, Align::Center, ink)?;
        let quiet = if palette.is_high_contrast && cell.is_selected {
            ink
        } else {
            palette.secondary
        };
        let mut top = place.y + used;
        let is_long = self.is_long(cell, place.width, place.height - used);
        for (index, line) in cell.lines.iter().enumerate() {
            if place.bottom() - top < caption - 1.0 || (cell.has_button && index > 0) {
                break;
            }
            if is_long {
                let style = TextStyle::Caption;
                let layout = self
                    .painter
                    .drawn_layout(line, style, place.width, Lines::Two)?;
                self.layout(&layout, place.x, top, Align::Center, quiet)?;
            } else {
                let at = rect(place.x, top, place.width, caption);
                self.line(line, TextStyle::Caption, at, Align::Center, quiet)?;
            }
            top += caption;
        }
        Ok(())
    }

    /// On the corner where reading starts.
    fn number(&mut self, number: &str, sheet: Rect) -> Result<()> {
        let palette = *self.palette;
        let height = self.metrics().line(TextStyle::Caption) + 6.0;
        let letters = number.chars().count() as f32;
        let width = (letters * 7.5 * self.metrics().text_scale + 10.0).max(height);
        let place = rect(
            sheet.x - height / 2.0 + 2.0,
            sheet.y - height / 2.0 + 2.0,
            width,
            height,
        );
        let around = place.inset(-1.5);
        self.fill(around, around.height / 2.0, palette.desk);
        self.fill(place, height / 2.0, palette.accent.normal);
        self.line(
            number,
            TextStyle::Caption,
            place,
            Align::Center,
            palette.accent.text,
        )
    }

    fn corner_mark(&mut self, icon: Icon, mood: Mood, sheet: Rect) -> Result<()> {
        let palette = *self.palette;
        const SIDE: f32 = 26.0;
        let x = match mood {
            Mood::Warning => sheet.right() - SIDE + 9.0,
            _ => sheet.x - 9.0,
        };
        let place = rect(x, sheet.bottom() - SIDE + 9.0, SIDE, SIDE);
        self.fill(place, SIDE / 2.0, palette.raised);
        let edge = if palette.is_high_contrast {
            palette.edge
        } else {
            palette.separator
        };
        self.outline(place, SIDE / 2.0, 1.0, edge);
        // The triangle looks in the middle when it is a little higher.
        let up = if icon == Icon::Warning { 1.0 } else { 0.0 };
        let inside = rect(place.x, place.y - up, SIDE, SIDE);
        let color = self.mood(mood);
        self.icon(icon, inside, 16.0, color)
    }

    /// Above everything: the rectangle that selects, where things would go, what is carried.
    pub(super) fn dragged(&mut self) -> Result<()> {
        let palette = *self.palette;
        let view = self.scene.view;
        if let Some((band, room)) = view.band() {
            self.inside(room, |canvas| {
                canvas.with_opacity(0.14, |canvas| canvas.fill(band, 0.0, palette.link));
                canvas.outline(band, 0.0, 1.0, palette.link);
                Ok(())
            })?;
        }
        if let Some((mark, room)) = view.drop_mark() {
            self.inside(room, |canvas| {
                let middle = mark.center().x;
                let line = rect(middle - 1.5, mark.y + 6.0, 3.0, mark.height - 6.0);
                canvas.fill(line, 1.5, palette.link);
                let head = rect(middle - 5.0, mark.y, 10.0, 10.0);
                canvas.fill(head, 5.0, palette.link);
                canvas.fill(head.inset(3.0), 2.0, palette.desk);
                Ok(())
            })?;
        }
        let Some((grid, keys, at)) = view.carried() else {
            return Ok(());
        };
        let first = keys.iter().next().map(|key| Id::of_cell(grid, *key));
        let element = first.and_then(|id| view.element(&id));
        let sheet = match element.map(|element| element.content()) {
            Some(Content::Cell(cell)) => cell.sheet.clone(),
            _ => Sheet {
                height_for_width: 1.4,
                angle: 0,
                picture: None,
                symbol: None,
            },
        };
        const SIDE: f32 = 76.0;
        let aspect = sheet.aspect();
        let width = SIDE.min(SIDE / aspect);
        let corner = point(at.x + 6.0, at.y + 8.0);
        let place = rect(corner.x, corner.y, width, width * aspect);
        if keys.len() > 1 {
            let under = rect(place.x + 4.0, place.y + 4.0, place.width, place.height);
            let blank = Sheet {
                picture: None,
                symbol: None,
                ..sheet.clone()
            };
            self.sheet(&blank, under)?;
        }
        self.sheet(&sheet, place)?;
        if keys.len() > 1 {
            self.number(&keys.len().to_string(), place)?;
        }
        Ok(())
    }
}
