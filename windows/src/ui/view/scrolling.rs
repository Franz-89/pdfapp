//! How far down each scroll area is, and the bars that show it.

use super::dragging::Drag;
use super::{Change, Key, View};
use crate::ui::app::Event;
use crate::ui::element::{Element, Id};
use crate::ui::geometry::{Point, Rect, rect};
use crate::ui::grid::{MARGIN, Sheets};
use crate::ui::layout::{Item, metrics};

/// The part of a scroll bar that moves, and where it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBar {
    pub track: Rect,
    pub thumb: Rect,
}

/// How much further down an area must go for a place to be seen, with some room around.
pub(super) fn until_visible(room: Rect, place: Rect, around: f32) -> f32 {
    let above = place.y - around - room.y;
    let below = place.bottom() + around - room.bottom();
    // What is taller than the room shows its beginning.
    if above < 0.0 || place.height + 2.0 * around > room.height {
        above
    } else {
        below.max(0.0)
    }
}

impl View {
    /// The bar of a scroll area, and whether the pointer is on it. `None` when all of the
    /// content is visible.
    pub fn scroll_bar(&self, item: &Item) -> Option<(ScrollBar, bool)> {
        const LEAST: f32 = 32.0;
        let id = item.element()?.id();
        let range = item.scroll_range();
        if range <= 0.0 {
            return None;
        }
        let area = item.rect;
        let track = rect(
            area.right() - metrics::SCROLL_BAR,
            area.y + 2.0,
            metrics::SCROLL_BAR,
            (area.height - 4.0).max(0.0),
        );
        let height = (track.height * area.height / item.content_height)
            .max(LEAST)
            .min(track.height);
        let down = self.scrolled(id) / range;
        let y = track.y + (track.height - height) * down;
        let thumb = rect(track.x, y, track.width, height);
        let is_dragged = matches!(&self.drag, Some(Drag::Bar { area, .. }) if area == id);
        let is_active = self.bar_hover.as_ref() == Some(id) || is_dragged;
        Some((ScrollBar { track, thumb }, is_active))
    }

    /// How far down a scroll area is, in logical pixels.
    pub fn scrolled(&self, id: &Id) -> f32 {
        self.scrolled.get(id).copied().unwrap_or(0.0)
    }

    /// The wheel or two fingers at a point: `by` is how much the content goes down.
    pub fn wheel(&mut self, at: Point, by: f32) {
        let area = self.items.iter().rev().find(|item| {
            let scrolls = item.scroll_range() > 0.0 && !item.is_covered;
            scrolls && item.element().is_some() && item.is_at(at)
        });
        if let Some(id) = area.and_then(Item::element).map(|e| e.id().clone()) {
            self.forget_press();
            self.scroll_by(&id, by);
            self.pointer_moved(at, self.held);
        }
    }

    /// The wheel with Ctrl. False when what is under the pointer has only one size.
    pub fn zoom(&mut self, at: Point, steps: f32) -> bool {
        let Some((grid, _)) = self.grid_at(at) else {
            return false;
        };
        let sheets = self.element(&grid).and_then(Element::as_grid);
        let is_possible = sheets.is_some_and(|grid| matches!(grid.sheets, Sheets::Pages { .. }));
        if is_possible {
            self.pivot = Some(at);
            self.events.push(Event::Zoomed(grid, steps));
        }
        is_possible
    }

    pub fn scroll_by(&mut self, id: &Id, by: f32) {
        self.scroll_to(id, self.scrolled(id) + by);
    }

    pub fn scroll_to(&mut self, id: &Id, to: f32) {
        let Some(index) = self.index(id) else {
            return;
        };
        let to = to.clamp(0.0, self.items[index].scroll_range());
        let by = self.scrolled(id) - to;
        if by == 0.0 {
            return;
        }
        // Only what is inside moves: no need to lay the window out again.
        self.is_stale |= self.items[index].plan.is_some();
        let end = self.items[index].end;
        for item in &mut self.items[index + 1..end] {
            item.rect.y += by;
        }
        self.scrolled.insert(id.clone(), to);
        self.changes.push(Change::Scrolled(id.clone()));
        self.redraw = true;
    }

    pub(super) fn drag_to(&mut self, id: &Id, top: f32) {
        let Some(item) = self.item(id) else {
            return;
        };
        let Some((bar, _)) = self.scroll_bar(item) else {
            return;
        };
        let room = bar.track.height - bar.thumb.height;
        if room > 0.0 {
            let range = item.scroll_range();
            self.scroll_to(id, (top - bar.track.y) / room * range);
        }
    }

    /// The scroll area around an item, or itself.
    fn area_of(&self, index: usize) -> Option<usize> {
        let mut at = Some(index);
        while let Some(index) = at {
            let item = &self.items[index];
            if item.element()?.scrolls() {
                return Some(index);
            }
            at = item.parent;
        }
        None
    }

    pub(super) fn page_of(&self, index: usize) -> f32 {
        self.area_of(index)
            .map_or(self.window.height, |area| self.items[area].rect.height)
    }

    /// Scrolls until an element can be seen, with a little room around it.
    pub fn show_element(&mut self, id: &Id) {
        if let Some((grid, at)) = self.place_in_grid(id) {
            self.reveal_cell(&grid, at);
        } else if self.element(id).is_some_and(Element::is_on_board) {
            self.show_on_board(id);
        } else if let Some(index) = self.index(id) {
            self.reveal(index);
        }
    }

    /// Another thing is in a grid, whose keys say nothing of those of before.
    pub fn start_again(&mut self, grid: &Id) {
        self.scroll_to(grid, 0.0);
        self.last_in.remove(grid);
        self.anchors.remove(grid);
        // What was being dragged is no longer there.
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.area() == Some(grid))
        {
            self.drag = None;
            self.redraw = true;
        }
        // Assistive programs find other elements too.
        self.numbers.remove(grid);
        self.number_elements();
        self.changes.push(Change::Structure);
        if self.focus.as_ref().is_some_and(|id| self.is_in(id, grid)) {
            self.focus = None;
            let first = self
                .index(grid)
                .and_then(|index| self.entrance_of_grid(index));
            self.move_focus(first, self.by_keyboard);
        }
    }

    /// Scrolls to something in a grid that has just been selected, or to what has the keyboard
    /// when it is selected too. When the grid has the keyboard it goes there. A selection made
    /// with Shift starts from the other end.
    pub fn show_cell(&mut self, id: &Id) {
        let Some((grid, _)) = self.place_in_grid(id) else {
            return;
        };
        let last = self.focus.as_ref().filter(|id| self.is_in(id, &grid));
        let last = last.or(self.last_in.get(&grid)).cloned();
        let is_kept = |last: &Id| self.is_chosen(id) && self.is_chosen(last);
        let id = &last.filter(is_kept).unwrap_or_else(|| id.clone());
        let chosen = self.chosen_ids(&grid);
        let ends = (chosen.first(), chosen.last());
        let anchor = if ends.0 == Some(id) { ends.1 } else { ends.0 };
        if let Some((_, key)) = anchor.or(Some(id)).and_then(Id::as_cell) {
            self.anchors.insert(grid.clone(), key);
        }
        if self.focus_in_grid().is_some_and(|(of, _)| of == grid) {
            self.move_focus(Some(id.clone()), self.by_keyboard);
        }
        self.last_in.insert(grid, id.clone());
        self.show_element(id);
    }

    pub(super) fn reveal(&mut self, index: usize) {
        let Some(area) = self.area_of(index).filter(|area| *area != index) else {
            return;
        };
        let (room, item) = (self.items[area].rect, self.items[index].rect);
        if let Some(id) = self.items[area].element().map(|e| e.id().clone()) {
            self.scroll_by(&id, until_visible(room, item, 8.0));
        }
    }

    pub(super) fn reveal_cell(&mut self, grid: &Id, at: usize) {
        let down = self.scrolled(grid);
        let Some((room, plan)) = self
            .item(grid)
            .and_then(|item| Some((item.rect, item.plan?)))
        else {
            return;
        };
        let place = plan.place(at);
        let place = Rect {
            y: place.y + room.y - down,
            ..place
        };
        self.scroll_by(grid, until_visible(room, place, MARGIN));
    }

    pub(super) fn scroll_with(&mut self, key: Key) -> bool {
        const LINE: f32 = 48.0;
        let focused = self.focus.as_ref().and_then(|id| self.index(id));
        let area = match focused {
            Some(index) => self.area_of(index),
            None => (0..self.items.len()).find(|index| {
                let item = &self.items[*index];
                item.scroll_range() > 0.0 && !item.is_covered
            }),
        };
        let Some(area) = area.filter(|area| self.items[*area].scroll_range() > 0.0) else {
            return false;
        };
        let item = &self.items[area];
        let id = item.element().expect("a scroll area").id().clone();
        let (page, now) = (item.rect.height * 0.9, self.scrolled(&id));
        let to = match key {
            Key::Up => now - LINE,
            Key::Down => now + LINE,
            Key::PageUp => now - page,
            Key::PageDown => now + page,
            Key::Home => 0.0,
            Key::End => f32::MAX,
            _ => return false,
        };
        self.scroll_to(&id, to);
        true
    }
}
