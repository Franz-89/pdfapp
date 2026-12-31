//! Where the keyboard is, and what the keys do.

use std::collections::HashMap;

use super::{Change, Key, View};
use crate::ui::app::{Event, Held};
use crate::ui::element::{Content, Element, Id};
use crate::ui::layout::Item;

impl View {
    pub fn can_focus(&self, id: &Id) -> bool {
        if let Some((grid, _)) = self.place_in_grid(id) {
            return self.item(&grid).is_some_and(|item| {
                !item.is_covered && item.element().is_some_and(Element::is_enabled)
            });
        }
        let Some(index) = self.index(id) else {
            return false;
        };
        let item = &self.items[index];
        !item.is_covered
            && item.element().is_some_and(|element| {
                element.is_enabled() && (element.is_control() || self.is_scroll_stop(index))
            })
    }

    /// A long text must be readable with the keyboard, so a scroll area with nothing to use
    /// inside takes the focus itself.
    fn is_scroll_stop(&self, index: usize) -> bool {
        let item = &self.items[index];
        let is_grid = item.element().is_some_and(|e| e.as_grid().is_some());
        !is_grid
            && item.scroll_range() > 0.0
            && !self.items[index + 1..item.end]
                .iter()
                .filter_map(Item::element)
                .any(|element| element.is_control() && element.is_enabled())
    }

    /// Where Tab stops, in order. A list, a choice or a grid counts as one.
    pub fn stops(&self) -> Vec<Id> {
        let mut stops = Vec::new();
        let mut grid_end = 0;
        // Looked for once in each list: a list can be long.
        let mut entrances: HashMap<usize, Option<Id>> = HashMap::new();
        for (index, item) in self.items.iter().enumerate() {
            let Some(element) = item.element() else {
                continue;
            };
            let is_usable = element.is_enabled() || self.waits_with_focus(element.id());
            if !is_usable || item.is_covered || element.is_aside || index < grid_end {
                continue;
            }
            if element.as_grid().is_some() {
                grid_end = item.end;
                stops.extend(self.entrance(index));
                continue;
            }
            let group = self.group_of(index);
            let is_stop = match group {
                Some(group) => {
                    let entrance = entrances
                        .entry(group)
                        .or_insert_with(|| self.entrance(group));
                    entrance.as_ref() == Some(element.id())
                }
                None => element.is_control() || self.is_scroll_stop(index),
            };
            if is_stop {
                stops.push(element.id().clone());
            }
        }
        stops
    }

    /// The list or choice that an element belongs to.
    pub(super) fn group_of(&self, index: usize) -> Option<usize> {
        let is_member = matches!(
            self.items[index].element()?.content(),
            Content::Row { .. } | Content::Radio { .. } | Content::Swatch { .. }
        );
        let parent = self.items[index].parent?;
        (is_member && self.items[parent].element()?.is_roving()).then_some(parent)
    }

    fn members(&self, group: usize) -> Vec<&Element> {
        self.items
            .iter()
            .filter(|item| item.parent == Some(group))
            .filter_map(Item::element)
            .filter(|element| element.is_control() && element.is_enabled())
            .collect()
    }

    /// Where Tab enters a list: where the keyboard is or was, else what is chosen, else the
    /// first.
    pub(super) fn entrance(&self, group: usize) -> Option<Id> {
        if self.items[group].element()?.as_grid().is_some() {
            return self.entrance_of_grid(group);
        }
        let members = self.members(group);
        let chosen = members.iter().find(|e| e.is_selected() == Some(true));
        let last = self.last_in.get(self.items[group].element()?.id());
        let last = members.iter().find(|e| Some(e.id()) == last);
        let now = members.iter().find(|e| Some(e.id()) == self.focus());
        now.or(chosen)
            .or(last)
            .or(members.first())
            .map(|element| element.id().clone())
    }

    /// Gives the keyboard to an element, as when it is clicked. False when it cannot have it.
    pub fn set_focus(&mut self, id: &Id) -> bool {
        if self.reach_on_board(id) {
            return true;
        }
        let can = self.can_focus(id);
        if can {
            self.move_focus(Some(id.clone()), self.by_keyboard);
        }
        can
    }

    pub(super) fn move_focus(&mut self, to: Option<Id>, by_keyboard: bool) {
        if self.by_keyboard != by_keyboard {
            self.by_keyboard = by_keyboard;
            self.redraw = true;
        }
        if self.focus == to {
            return;
        }
        if let Some((grid, at)) = to.as_ref().and_then(|id| self.place_in_grid(id)) {
            self.focus_at = at;
            self.last_in.extend(to.clone().map(|id| (grid.clone(), id)));
            self.reveal_cell(&grid, at);
        } else if let Some(index) = to.as_ref().and_then(|id| self.index(id)) {
            if let Some(group) = self.group_of(index)
                && let Some(group) = self.items[group].element()
            {
                let group = group.id().clone();
                self.last_in.extend(to.clone().map(|id| (group, id)));
            }
            self.reveal(index);
        }
        if let Some(left) = &self.focus
            && matches!(
                self.element(left).map(Element::content),
                Some(Content::Edit { .. })
            )
        {
            self.events.push(Event::Left(left.clone()));
        }
        self.focus = to.clone();
        self.changes.push(Change::Focus(to));
        self.redraw = true;
    }

    /// A key that does something, also one that does not come here, such as a shortcut or an arrow
    /// in a field: the person must see where the keyboard is, and not only where the mouse lies.
    pub fn uses_keys(&mut self) {
        self.is_pointing = false;
        if !self.by_keyboard {
            self.by_keyboard = true;
            self.redraw = true;
        }
    }

    /// Returns whether the key did something.
    pub fn key_down(&mut self, key: Key, held: Held) -> bool {
        self.uses_keys();
        if matches!(key, Key::Enter | Key::Space) && self.is_sudden {
            return true;
        }
        self.is_sudden = false;
        match key {
            Key::Enter | Key::Space if self.focus_in_grid().is_some() => {
                self.use_cell_with(key, held)
            }
            Key::Tab | Key::BackTab => self.tab(key == Key::BackTab),
            Key::Enter => self.press_focused(true),
            Key::Space => self.press_focused(false),
            _ => {
                self.slide_with(key)
                    || self.move_in_grid(key, held)
                    || self.move_in_group(key)
                    || self.scroll_with(key)
            }
        }
    }

    /// Space acts when it goes up, like the button of the mouse.
    pub fn key_up(&mut self, key: Key) -> bool {
        match self.pressed.take() {
            Some((id, true)) if key == Key::Space => {
                self.redraw = true;
                self.activate(&id);
                true
            }
            other => {
                self.pressed = other;
                false
            }
        }
    }

    fn tab(&mut self, back: bool) -> bool {
        let stops = self.stops();
        let count = stops.len();
        if count == 0 {
            return false;
        }
        let now = self
            .focus()
            .and_then(|focus| stops.iter().position(|id| id == focus));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(now), false) => (now + 1) % count,
            (Some(now), true) => (now + count - 1) % count,
        };
        self.pressed = None;
        self.move_focus(Some(stops[next].clone()), true);
        true
    }

    fn press_focused(&mut self, at_once: bool) -> bool {
        let Some(id) = self.focus.clone() else {
            return false;
        };
        let Some(element) = self.element(&id) else {
            return false;
        };
        // On a board the keys are for the app.
        let is_board = element.as_board().is_some();
        if element.is_native() || !element.is_control() || is_board {
            return false;
        }
        self.by_keyboard = true;
        self.redraw = true;
        if at_once {
            self.activate(&id);
        } else {
            self.pressed = Some((id, true));
        }
        true
    }

    fn move_in_group(&mut self, key: Key) -> bool {
        let Some(index) = self.focus.as_ref().and_then(|id| self.index(id)) else {
            return false;
        };
        let Some(group) = self.group_of(index) else {
            return false;
        };
        let members = self.members(group);
        let last = members.len().saturating_sub(1);
        let Some(now) = members.iter().position(|e| Some(e.id()) == self.focus()) else {
            return false;
        };
        let is_choice = matches!(
            self.items[group].element().map(Element::content),
            Some(Content::Choice)
        );
        let to = match key {
            // Radio buttons go round, a list stops at its ends.
            Key::Up | Key::Left if is_choice => (now + last) % (last + 1),
            Key::Down | Key::Right if is_choice => (now + 1) % (last + 1),
            Key::Up => now.saturating_sub(1),
            Key::Down => (now + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::PageUp | Key::PageDown => {
                let page = self.page_of(index);
                let row = self.items[index].rect.height.max(1.0);
                let rows = ((page / row).floor() as usize).max(1);
                if key == Key::PageUp {
                    now.saturating_sub(rows)
                } else {
                    (now + rows).min(last)
                }
            }
            _ => return false,
        };
        let element = members[to];
        let id = element.id().clone();
        let choose = element.is_selected() == Some(false);
        self.move_focus(Some(id.clone()), true);
        if choose {
            self.events.push(Event::Selected(id));
        }
        true
    }
}
