//! The pages of a document, and the cuts between them.

use windows::core::Result;

use super::canvas::{Canvas, RADIUS};
use super::controls::state;
use crate::ui::layout::CellParts;
use crate::ui::layout::metrics::CUT;
use crate::ui::{Align, Element, Icon, Look, Measure, Page, Rect, TextStyle, rect};

/// Beside where a page comes from.
const DOT: f32 = 7.0;
const DOT_GAP: f32 = 5.0;

impl Canvas<'_> {
    /// `room` is where it is, before the pixels of the screen.
    pub(super) fn page_cell(
        &mut self,
        element: &Element,
        page: &Page,
        room: Rect,
        look: Look,
    ) -> Result<()> {
        let palette = *self.palette;
        let Some(parts) = CellParts::new(room, element, &self.metrics()) else {
            return Ok(());
        };
        let is_marked = page.is_selected && !page.hides_selection;
        let tile = rect(room.x, room.y + 1.0, room.width, room.height - 1.0);
        let tile = tile.inset(2.0).snapped(self.scale);
        let colors = if is_marked {
            palette.chosen
        } else {
            palette.tile
        };
        let is_plain = palette.is_high_contrast;
        if is_plain {
            // Only lines: the words under the sheet are not made for another background.
            if look.hovered || look.pressed {
                self.outline(tile, RADIUS + 2.0, 1.0, palette.accent.normal);
            }
        } else if look.hovered || look.pressed || is_marked {
            self.fill(tile, RADIUS + 2.0, state(colors, look));
        }
        self.sheet(&page.sheet, parts.sheet)?;
        if page.is_left_out {
            let behind = if look.hovered {
                palette.tile.hovered
            } else {
                palette.desk
            };
            self.with_opacity(0.65, |canvas| {
                canvas.fill(parts.sheet.inset(-1.0), 0.0, behind);
            });
        }
        if is_marked {
            let edge = if is_plain {
                palette.accent.normal
            } else {
                palette.link
            };
            self.outline(parts.sheet.inset(-4.0), RADIUS, 2.0, edge);
        }
        self.page_words(page, parts.words, is_marked)?;
        if look.focused {
            self.outline(tile, RADIUS + 2.0, 2.0, palette.focus);
        }
        self.lift(element.id(), room);
        Ok(())
    }

    fn page_words(&mut self, page: &Page, place: Rect, is_marked: bool) -> Result<()> {
        let palette = *self.palette;
        let metrics = self.metrics();
        let strong = TextStyle::Strong;
        let line = metrics.line(strong);
        let number = rect(place.x, place.y, place.width, line);
        let ink = if is_marked {
            let width = self.painter.text(&page.number, strong, f32::INFINITY).width;
            let width = (width + 16.0).max(line + 8.0).min(place.width);
            let pill = rect(place.center().x - width / 2.0, place.y, width, line);
            self.fill(pill, line / 2.0, palette.accent.normal);
            palette.accent.text
        } else if page.is_left_out {
            palette.secondary
        } else {
            palette.text
        };
        self.line(&page.number, strong, number, Align::Center, ink)?;

        let Some(detail) = &page.detail else {
            return Ok(());
        };
        let caption = TextStyle::Caption;
        let below = rect(
            place.x,
            number.bottom() + 2.0,
            place.width,
            metrics.line(caption),
        );
        // The colours of Windows with high contrast do not tell more than two things apart.
        let Some(tint) = page.tint.filter(|_| !palette.is_high_contrast) else {
            let detail = self.shortened(detail, caption, place.width);
            return self.line(&detail, caption, below, Align::Center, palette.secondary);
        };
        let before = DOT + DOT_GAP;
        let detail = &self.shortened(detail, caption, place.width - before);
        let width = self.painter.text(detail, caption, f32::INFINITY).width;
        let start = place.x + (place.width - before - width) / 2.0;
        let dot = rect(start, below.center().y - DOT / 2.0, DOT, DOT);
        self.fill(dot, DOT / 2.0, palette.tints[tint % palette.tints.len()]);
        let words = rect(start + before, below.y, width + 1.0, below.height);
        self.line(detail, caption, words, Align::Start, palette.secondary)
    }

    /// A text without what is in the middle of it, when it is too long: the end of a name often
    /// says more, and after it there is the number of the page.
    fn shortened(&mut self, text: &str, style: TextStyle, room: f32) -> String {
        let mut fits = |text: &str| self.painter.text(text, style, f32::INFINITY).width <= room;
        if fits(text) {
            return text.to_owned();
        }
        let letters: Vec<char> = text.chars().collect();
        let with = |count: usize| {
            let (start, end) = (count / 2, letters.len() - count.div_ceil(2));
            let start: String = letters[..start].iter().collect();
            let end: String = letters[end..].iter().collect();
            format!("{}…{}", start.trim_end(), end.trim_start())
        };
        let (mut least, mut most) = (0, letters.len());
        while most - least > 1 {
            let middle = (least + most) / 2;
            if fits(&with(middle)) {
                least = middle;
            } else {
                most = middle;
            }
        }
        with(least)
    }

    /// A dashed line with the scissors in the middle.
    pub(super) fn cut(&mut self, is_made: bool, place: Rect, look: Look) -> Result<()> {
        const DASH: f32 = 5.0;
        const APART: f32 = 3.0;
        let palette = *self.palette;
        let is_used = is_made || look.hovered || look.pressed;
        let color = if is_used {
            palette.link
        } else {
            palette.strong_edge
        };
        let middle = place.center();
        let count = ((place.height + APART) / (DASH + APART)).floor().max(1.0);
        let length = count * (DASH + APART) - APART;
        let top = middle.y - length / 2.0;
        for index in 0..count as usize {
            let y = top + index as f32 * (DASH + APART);
            let dash = rect(middle.x - 1.0, y, 2.0, DASH);
            self.fill(dash.snapped(self.scale), 0.0, color);
        }
        let disc = rect(middle.x - CUT / 2.0, middle.y - CUT / 2.0, CUT, CUT);
        // The line stops a little before it.
        self.fill(disc.inset(-2.0), CUT / 2.0 + 2.0, palette.desk);
        let (back, ink) = if is_made {
            (palette.accent.normal, palette.accent.text)
        } else {
            (palette.control.normal, color)
        };
        self.fill(disc, CUT / 2.0, back);
        if !is_made {
            self.outline(disc, CUT / 2.0, 1.0, color);
        }
        self.icon(Icon::Cut, disc, 13.0, ink)
    }
}
