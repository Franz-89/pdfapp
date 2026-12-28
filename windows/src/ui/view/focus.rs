//! Who gets the keyboard when what had it is gone, and until when that is a surprise.

use std::mem::take;

use super::View;
use crate::ui::element::{Element, Id};
use crate::ui::geometry::Rect;
use crate::ui::grid::Sheets;
use crate::ui::layout::Item;

impl View {
    /// What had the keyboard may be gone, or under a dialog.
    pub(super) fn keep_focus(&mut self, had_dialog: bool, old: Vec<Item>) {
        let has_dialog = self.has_dialog();
        if has_dialog && !had_dialog {
            self.before_dialog = self.focus.clone();
        }
        if had_dialog
            && !has_dialog
            && let Some(before) = self.before_dialog.take()
            && self.can_focus(&before)
        {
            self.jump(Some(before));
            return;
        }
        let Some(focus) = self.focus.clone() else {
            if has_dialog {
                self.jump(self.first_place());
            }
            return;
        };
        // Once the person has gone elsewhere, a grid that comes back does not call them.
        let lost = self.lost.take().filter(|(_, now)| *now == focus);
        let back = lost.as_ref().and_then(|(grid, _)| {
            let back = self.entrance_of_grid(self.index(grid)?)?;
            self.can_focus(&back).then_some(back)
        });
        if back.is_some() {
            self.jump(back);
            return;
        }
        if self.can_focus(&focus) || self.waits_with_focus(&focus) {
            if let Some((_, at)) = self.place_in_grid(&focus) {
                self.focus_at = at;
            }
            self.lost = lost;
            return;
        }
        let in_grid = focus.as_cell().and_then(|(grid, _)| {
            let keys = &self.element(&grid)?.as_grid()?.keys;
            let last = keys.len().checked_sub(1)?;
            Some(Id::of_cell(&grid, keys.at(self.focus_at.min(last))?))
        });
        let next = in_grid
            .filter(|id| self.can_focus(id))
            .or_else(|| self.heir(&focus, old));
        let is_empty = |grid: &Id| {
            let grid = self.element(grid).and_then(Element::as_grid);
            grid.is_none_or(|grid| grid.keys.is_empty())
        };
        let gone = focus
            .as_cell()
            .map(|(grid, _)| grid)
            .filter(is_empty)
            .or(lost.map(|(grid, _)| grid));
        // From a page that is deleted to the next: the person is still there, and what Space does
        // to a page is nothing to protect from.
        let stays = |next: &Id| {
            let grid = next.as_cell().map(|(grid, _)| grid);
            let grid = grid.filter(|grid| focus.as_cell().is_some_and(|(of, _)| of == *grid));
            let grid = grid.and_then(|grid| self.element(&grid)?.as_grid());
            grid.is_some_and(|grid| matches!(grid.sheets, Sheets::Pages { .. }))
        };
        if next.as_ref().is_some_and(stays) {
            self.move_focus(next, self.by_keyboard);
        } else {
            self.jump(next);
        }
        self.lost = gone.zip(self.focus.clone());
    }

    /// In a new window something must have the keyboard, or who listens hears only the name of the
    /// window. Returns whether something has it.
    pub fn begin(&mut self, id: &Id) -> bool {
        if self.focus.is_none() {
            let to = self.index(id).and_then(|index| {
                let grid = self.entrance_of_grid(index);
                grid.or_else(|| self.can_focus(id).then(|| id.clone()))
            });
            if to.is_some() {
                self.move_focus(to, false);
            }
        }
        self.focus.is_some()
    }

    /// What says more about the element with the keyboard, and where it is: as near the pointer,
    /// for who has none.
    pub fn tip_of_focus(&self) -> Option<(&Id, &str, Rect)> {
        let is_used = self.by_keyboard && !self.is_pointing;
        let id = self.focus.as_ref().filter(|_| is_used)?;
        let item = self.item(id)?;
        let place = item.visible();
        (!place.is_empty() && !item.is_covered).then_some((id, item.element()?.tip()?, place))
    }

    /// What can be used around what has the keyboard.
    pub fn around_focus(&self) -> Vec<Rect> {
        let is_other = |item: &&Item| {
            let element = item.element().filter(|element| element.is_control());
            !item.is_covered
                && element.is_some_and(|element| self.focus.as_ref() != Some(element.id()))
        };
        self.items
            .iter()
            .filter(is_other)
            .map(Item::visible)
            .collect()
    }

    /// The keyboard goes where the app wants it, if it is in the window at all.
    pub fn enter(&mut self) {
        let to = self.first_place().filter(|_| self.focus.is_some());
        if to.is_some() {
            self.jump(to);
        }
    }

    /// The keyboard goes somewhere without the person having said so.
    pub(super) fn jump(&mut self, to: Option<Id>) {
        self.move_focus(to, self.by_keyboard);
        (self.is_sudden, self.has_jumped) = (true, true);
    }

    /// Whether the keyboard has gone somewhere by itself since the last call. After a moment
    /// the window calls [`rested`](Self::rested).
    pub fn take_jump(&mut self) -> bool {
        take(&mut self.has_jumped)
    }

    /// The person has had the time to see where the keyboard is now. Before, Enter and Space
    /// were for what was there: pressed twice on "Start", they must not reach "Stop".
    pub fn rested(&mut self) {
        self.is_sudden = false;
    }

    /// Enter and Space would do something that the person has not seen yet.
    pub fn is_sudden(&self) -> bool {
        self.is_sudden
    }

    /// It has the keyboard and is disabled for a moment.
    pub fn waits_with_focus(&self, id: &Id) -> bool {
        self.focus.as_ref() == Some(id)
            && self.item(id).is_some_and(|item| {
                !item.is_covered && item.element().is_some_and(|element| element.is_patient)
            })
    }

    /// Who gets the keyboard from an element that is gone or disabled: the next one in the same
    /// list, or the one before; without a list, the one that the app has chosen for this, or
    /// the one that took its place.
    fn heir(&mut self, focus: &Id, old: Vec<Item>) -> Option<Id> {
        let new = std::mem::replace(&mut self.items, old);
        let index = self.index(focus);
        let group = index.and_then(|index| self.group_of(index));
        let near: Vec<Id> = group.map_or_else(Vec::new, |group| {
            let ids = self.children(self.items[group].element().map(Element::id));
            let at = ids.iter().position(|id| *id == focus).unwrap_or(0);
            let (before, after) = ids.split_at(at);
            let near = after.iter().chain(before.iter().rev());
            near.map(|id| (*id).clone()).collect()
        });
        let stops = self.stops();
        self.items = new;

        if let Some(id) = near.into_iter().find(|id| self.can_focus(id)) {
            return Some(id);
        }
        if let Some(id) = self.first_place() {
            return Some(id);
        }
        let place = stops.iter().position(|id| id == focus).unwrap_or(0);
        let now = self.stops();
        now.get(place.min(now.len().saturating_sub(1))).cloned()
    }

    /// Where the app wants the keyboard when what had it is gone.
    pub(super) fn first_place(&self) -> Option<Id> {
        let is_entrance = |item: &&Item| {
            !item.is_covered && item.element().is_some_and(|element| element.is_entrance)
        };
        let id = self.items.iter().find(is_entrance)?.element()?.id();
        if self.can_focus(id) {
            return Some(id.clone());
        }
        self.entrance(self.index(id)?)
    }
}
