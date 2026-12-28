//! What is in a grid: where it is also when it cannot be seen, and which are selected.
//!
//! The app keeps the selection. Here it is only decided what a click or an arrow makes of it,
//! and the app is told with [`Event::Chosen`].

use std::collections::BTreeSet;
use std::rc::Rc;

use super::{Change, Key, View};
use crate::ui::app::{Event, Held, Sight};
use crate::ui::element::{Element, Id};
use crate::ui::grid::{Dragging, Grid, GridPlan, Keys, Towards};
use crate::ui::layout::Item;

/// What a person was looking at in a grid, to leave it there when the size of the things or of the
/// window changes.
pub(super) struct Stand {
    pub grid: Id,
    keys: Rc<Keys>,
    plan: GridPlan,
    /// Of the thing that stays.
    index: usize,
    /// Where its middle is, from the top of what is visible.
    height: f32,
}

impl Stand {
    /// How far down the grid is with the things in new places. `None` to leave it as it is.
    pub fn offset(&self, grid: &Grid, plan: &GridPlan) -> Option<f32> {
        let is_another = !Rc::ptr_eq(&self.keys, &grid.keys);
        let is_same = (plan.pitch, plan.columns) == (self.plan.pitch, self.plan.columns);
        (!is_another && !is_same).then(|| plan.place(self.index).center().y - self.height)
    }
}

/// How a screen reader changes what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Only,
    Add,
    Remove,
}

impl View {
    /// The grid that something is in and its position, also when it cannot be seen.
    pub fn place_in_grid(&self, id: &Id) -> Option<(Id, usize)> {
        let (grid, key) = id.as_cell()?;
        let at = self.element(&grid)?.as_grid()?.keys.position(key)?;
        Some((grid, at))
    }

    pub(super) fn is_in(&self, id: &Id, grid: &Id) -> bool {
        self.place_in_grid(id).is_some_and(|(of, _)| of == *grid)
    }

    pub(super) fn grid(&self, id: &Id) -> Option<&Grid> {
        self.element(id)?.as_grid()
    }

    pub(super) fn chosen_of(&self, grid: &Id) -> BTreeSet<u32> {
        self.grid(grid)
            .map_or_else(BTreeSet::new, |grid| (*grid.selected).clone())
    }

    /// The selection of the grid that something is in.
    pub(super) fn chosen_in(&self, cell: &Id) -> Option<BTreeSet<u32>> {
        let (grid, _) = self.place_in_grid(cell)?;
        Some(self.chosen_of(&grid))
    }

    pub fn is_chosen(&self, cell: &Id) -> bool {
        cell.as_cell().is_some_and(|(grid, key)| {
            self.grid(&grid)
                .is_some_and(|grid| grid.selected.contains(&key))
        })
    }

    /// The button on the corner of something in a grid is seen only when it may be wanted.
    pub fn is_badge_seen(&self, item: &Item) -> bool {
        let Some(cell) = item.parent.and_then(|parent| self.items[parent].element()) else {
            return false;
        };
        let own = item.element().map(Element::id);
        let is_wanted = |id: Option<&Id>| id.is_some() && (id == own || id == Some(cell.id()));
        if self.is_dragging() {
            return false;
        }
        is_wanted(self.hover.as_ref())
            || (self.by_keyboard && is_wanted(self.focus()))
            || self.is_chosen(cell.id())
    }

    /// Where a document could be cut is seen only near the pointer or the keyboard.
    pub fn is_cut_seen(&self, item: &Item) -> bool {
        let page = item.parent.and_then(|parent| self.items[parent].element());
        let (own, page) = (item.element().map(Element::id), page.map(Element::id));
        let is_near = |id: Option<&Id>| id.is_some() && (id == own || id == page);
        !self.is_dragging()
            && (is_near(self.hover.as_ref()) || (self.by_keyboard && is_near(self.focus())))
    }

    /// What is selected in a grid, in order.
    pub fn chosen_ids(&self, grid: &Id) -> Vec<Id> {
        let Some(content) = self.grid(grid) else {
            return Vec::new();
        };
        let chosen = content.keys.list().iter();
        chosen
            .filter(|key| content.selected.contains(key))
            .map(|&key| Id::of_cell(grid, key))
            .collect()
    }

    pub(super) fn choose(&mut self, grid: &Id, keys: BTreeSet<u32>) {
        if self.grid(grid).is_some_and(|grid| *grid.selected != keys) {
            self.events.push(Event::Chosen(grid.clone(), keys));
        }
    }

    /// From where the last selection started to here.
    pub(super) fn choose_until(&mut self, grid: &Id, key: u32, keeps_others: bool) {
        let Some(content) = self.grid(grid) else {
            return;
        };
        let keys = Rc::clone(&content.keys);
        let selected = &content.selected;
        let anchor = self.anchors.get(grid).and_then(|key| keys.position(*key));
        let anchor = anchor.or_else(|| {
            let first = keys.list().iter().position(|key| selected.contains(key));
            first.or(Some(0))
        });
        let (Some(from), Some(to)) = (anchor, keys.position(key)) else {
            return;
        };
        let mut chosen = if keeps_others {
            (**selected).clone()
        } else {
            BTreeSet::new()
        };
        chosen.extend(&keys.list()[from.min(to)..=from.max(to)]);
        self.anchors
            .extend(keys.at(from).map(|key| (grid.clone(), key)));
        self.choose(grid, chosen);
    }

    /// The menu is about what is selected, and about this if it is not among them. Where things
    /// are only chosen, looking at the menu does not choose others.
    pub(super) fn choose_for_menu(&mut self, id: &Id) {
        if let Some((grid, key)) = id.as_cell()
            && self.place_in_grid(id).is_some()
        {
            self.move_focus(Some(id.clone()), self.by_keyboard);
            let grid_of = self.grid(&grid);
            let only_chooses = grid_of.is_some_and(|grid| grid.dragging == Dragging::Selects);
            if !self.is_chosen(id) && !only_chooses {
                self.anchors.insert(grid.clone(), key);
                self.choose(&grid, [key].into());
            }
        }
    }

    pub fn choose_cell(&mut self, id: &Id, how: How) {
        let (Some((grid, key)), Some(mut chosen)) = (id.as_cell(), self.chosen_in(id)) else {
            return;
        };
        match how {
            How::Only => chosen = [key].into(),
            How::Add => {
                chosen.insert(key);
            }
            How::Remove => {
                chosen.remove(&key);
            }
        }
        self.anchors.insert(grid.clone(), key);
        self.choose(&grid, chosen);
    }

    // The keyboard.

    pub(super) fn focus_in_grid(&self) -> Option<(Id, usize)> {
        self.place_in_grid(self.focus()?)
    }

    /// Where Tab enters a grid: where the keyboard is or was, else what is selected, else the
    /// first.
    pub(super) fn entrance_of_grid(&self, index: usize) -> Option<Id> {
        let element = self.items[index].element()?;
        let (id, grid) = (element.id(), element.as_grid()?);
        let is_here = |cell: &&Id| {
            cell.as_cell()
                .is_some_and(|(of, key)| of == *id && grid.keys.position(key).is_some())
        };
        if let Some(cell) = self
            .focus()
            .filter(is_here)
            .or(self.last_in.get(id).filter(is_here))
        {
            return Some(cell.clone());
        }
        let mut keys = grid.keys.list().iter();
        let selected = keys.find(|key| grid.selected.contains(key)).copied();
        Some(Id::of_cell(id, selected.or(grid.keys.at(0))?))
    }

    pub(super) fn move_in_grid(&mut self, key: Key, held: Held) -> bool {
        let Some((grid, now)) = self.focus_in_grid() else {
            return false;
        };
        let Some((room, plan)) = self
            .item(&grid)
            .and_then(|item| Some((item.rect, item.plan?)))
        else {
            return false;
        };
        let rows = ((room.height / plan.pitch.height) as isize).max(1);
        let to = match key {
            Key::Left => plan.neighbour(now, Towards::Left),
            Key::Right => plan.neighbour(now, Towards::Right),
            Key::Up => plan.neighbour(now, Towards::Up),
            Key::Down => plan.neighbour(now, Towards::Down),
            Key::PageUp => plan.neighbour(now, Towards::Rows(-rows)),
            Key::PageDown => plan.neighbour(now, Towards::Rows(rows)),
            Key::Home => 0,
            Key::End => plan.count.saturating_sub(1),
            _ => return false,
        };
        let Some(key) = self.grid(&grid).and_then(|grid| grid.keys.at(to)) else {
            return false;
        };
        self.move_focus(Some(Id::of_cell(&grid, key)), true);
        // As in the file manager: Ctrl goes without selecting.
        if held.shift {
            self.choose_until(&grid, key, held.ctrl);
        } else if !held.ctrl {
            self.anchors.insert(grid.clone(), key);
            if self.grid(&grid).is_some_and(|grid| grid.plain_selects) {
                self.choose(&grid, [key].into());
            }
        }
        true
    }

    pub(super) fn use_cell_with(&mut self, key: Key, held: Held) -> bool {
        let Some(id) = self.focus.clone() else {
            return false;
        };
        self.by_keyboard = true;
        self.redraw = true;
        let grid = self.focus_in_grid();
        let adds = held.ctrl
            || grid.is_some_and(|(id, _)| self.grid(&id).is_some_and(|grid| !grid.plain_selects));
        if key == Key::Enter {
            self.events.push(Event::Opened(id));
        } else if held.shift {
            let key = id.as_cell().map(|(_, key)| key);
            if let Some((grid, _)) = self.place_in_grid(&id) {
                key.into_iter()
                    .for_each(|key| self.choose_until(&grid, key, held.ctrl));
            }
        } else if self.is_chosen(&id) && adds {
            self.choose_cell(&id, How::Remove);
        } else {
            self.choose_cell(&id, if adds { How::Add } else { How::Only });
        }
        true
    }

    pub(super) fn sight_of(&self, item: &Item, scale: f32) -> Option<(Id, Sight)> {
        /// How far beyond the edges, for the height of the grid.
        const NEAR: f32 = 0.75;
        let (id, plan) = (item.element()?.id(), item.plan?);
        let (down, height) = (self.scrolled(id), item.rect.height);
        let sheet = plan.sheet();
        let sight = Sight {
            seen: plan.rows_between(down, down + height),
            near: plan.rows_between(down - NEAR * height, down + (1.0 + NEAR) * height),
            columns: plan.columns.max(1),
            rows: ((height / plan.pitch.height) as usize).max(1),
            pixels: f64::from(sheet.width.max(sheet.height) * scale),
        };
        Some((id.clone(), sight))
    }

    /// Where the grids are now.
    pub(super) fn stands(&mut self) -> Vec<Stand> {
        let pivot = self.pivot.take();
        let grids = self.items.iter().filter_map(|item| {
            let (element, plan) = (item.element()?, item.plan?);
            let (grid, down) = (element.id(), self.scrolled(element.id()));
            let seen = plan.rows_between(down, down + item.rect.height);
            let middle = |index: usize| plan.place(index).center().y - down;
            let index = match pivot.filter(|at| item.rect.contains(*at)) {
                Some(at) => {
                    let y = at.y - item.rect.y + down;
                    plan.rows_between(y, y).start
                }
                // At the top it stays at the top.
                None if down <= 0.0 => return None,
                None => seen.clone().find(|&index| middle(index) >= 0.0)?,
            };
            Some(Stand {
                grid: grid.clone(),
                keys: Rc::clone(&element.as_grid()?.keys),
                plan,
                index,
                height: middle(index),
            })
        });
        grids.collect()
    }

    // What to tell after a change.

    pub(super) fn has_other_keys(&self, old: &[Item]) -> bool {
        grids(old).any(|(id, before)| {
            self.grid(id).is_some_and(|now| {
                !Rc::ptr_eq(&before.keys, &now.keys) && before.keys.list() != now.keys.list()
            })
        })
    }

    pub(super) fn compare_selections(&mut self, old: &[Item]) {
        for (id, before) in grids(old) {
            let Some(now) = self.grid(id).filter(|now| now.selected != before.selected) else {
                continue;
            };
            // One by one, more than these would never end.
            const MOST: usize = 20;
            let changed: Vec<u32> = now
                .selected
                .symmetric_difference(&before.selected)
                .take(MOST + 1)
                .copied()
                .collect();
            let of = |key| Id::of_cell(id, key);
            let mut chosen = now.selected.iter();
            let changes: Vec<Change> = match (chosen.next(), chosen.next()) {
                // It is the only one now, and not the one that stays when another leaves.
                (Some(&key), None) if !before.selected.contains(&key) => {
                    vec![Change::Selected(of(key))]
                }
                _ if changed.len() <= MOST => {
                    let joined = |key| Change::Joined(of(key), now.selected.contains(&key));
                    changed.into_iter().map(joined).collect()
                }
                _ => vec![Change::Selection(id.clone())],
            };
            self.changes.extend(changes);
        }
    }
}

fn grids(items: &[Item]) -> impl Iterator<Item = (&Id, &Grid)> {
    let elements = items.iter().filter_map(Item::element);
    elements.filter_map(|element: &Element| Some((element.id(), element.as_grid()?)))
}
