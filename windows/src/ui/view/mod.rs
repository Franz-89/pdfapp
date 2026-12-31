//! What changes while a person uses a window: where the keyboard and the pointer are, how far
//! down each scroll area is. Everything that happens becomes an [`Event`] for the app.

mod board;
mod cells;
mod dragging;
mod fingers;
mod focus;
mod holder;
mod keyboard;
mod pointer;
mod scrolling;
mod sliding;

use std::collections::{HashMap, HashSet};
use std::mem::take;

use super::app::{App, Event, Held, Sight};
use super::board::Seen;
use super::element::{Content, Element, Id, Look, Role};
use super::geometry::{Point, Rect, Size};
use super::grid::Gap;
use super::layout::metrics::Metrics;
use super::layout::{Asks, Item, Measure, layout};
use dragging::Drag;
use pointer::Before;

pub use board::{Along, modifiers};
pub use cells::How;
pub use dragging::Carried;
pub use holder::Source;
pub use scrolling::ScrollBar;
pub use sliding::slider_track;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Space,
}

/// Something that assistive programs want to hear about.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Elements came, went or moved to another container.
    Structure,
    /// The element, or nothing in the window.
    Focus(Option<Id>),
    Name(Id),
    Enabled(Id),
    Checked(Id),
    Selected(Id),
    /// Something of a grid has joined those selected, or has left them.
    Joined(Id, bool),
    /// Too many of them at once.
    Selection(Id),
    /// How far a progress is, or where a slider is.
    Value(Id),
    /// A text to be said wherever the person is: it is new, or says something else.
    Told(Id),
    Scrolled(Id),
}

#[derive(Default)]
pub struct View {
    items: Vec<Item>,
    window: Size,
    metrics: Metrics,
    focus: Option<Id>,
    /// The position of what has the keyboard in its grid, for when it goes.
    focus_at: usize,
    /// The keyboard has just gone somewhere by itself: see [`rested`](Self::rested).
    is_sudden: bool,
    has_jumped: bool,
    /// A grid that has gone while it had the keyboard, such as when all of it is removed, and what
    /// has the keyboard since then.
    lost: Option<(Id, Id)>,
    /// What had the keyboard before a dialog took it.
    before_dialog: Option<Id>,
    /// The keyboard was used last, so the focus is drawn.
    by_keyboard: bool,
    hover: Option<Id>,
    /// The scroll area whose bar is under the pointer.
    bar_hover: Option<Id>,
    /// What is held down, with the key or with the mouse.
    pressed: Option<(Id, bool)>,
    drag: Option<Drag>,
    /// When the button of the mouse was last pressed.
    before: Option<Before>,
    /// The mouse was used last, and not the keyboard: the words that say more go to one of them.
    is_pointing: bool,
    /// Where the pointer was last.
    pointer: Point,
    held: Held,
    /// Where what comes from another program would go in a grid.
    dropping: Option<(Id, Gap)>,
    scrolled: HashMap<Id, f32>,
    /// The element of each list where the keyboard was last.
    last_in: HashMap<Id, Id>,
    /// Where a selection made with Shift starts, in each grid.
    anchors: HashMap<Id, u32>,
    /// The numbers by which assistive programs know the elements: they stay the same.
    numbers: HashMap<Id, i32>,
    last_number: i32,
    events: Vec<Event>,
    changes: Vec<Change>,
    redraw: bool,
    /// A grid has moved: other things of it can be seen now.
    is_stale: bool,
    /// Pixels of the screen in a point, when it is known.
    scale: Option<f32>,
    /// What is on the board.
    seen: Option<Seen>,
    /// What must be drawn again, when it is not all of the window.
    damage: Vec<Rect>,
    clicks: board::Clicks,
    /// Those that touch the board, and a pen.
    fingers: fingers::Fingers,
    holder: holder::Holder,
    /// The bar of the board under the pointer.
    board_bar_hover: Option<Along>,
    /// The point of a grid that stays where it is when the size of its things changes.
    pivot: Option<Point>,
}

impl View {
    pub fn new() -> View {
        View::default()
    }

    /// Shows what the app wants now, in a window this large.
    pub fn show(&mut self, app: &dyn App, window: Size, measure: &mut dyn Measure) {
        self.metrics = measure.metrics();
        let stands = self.stands();
        let scrolled = &mut self.scrolled;
        let asks = Asks {
            measure,
            offset: &mut |id, most, grid| {
                let down = scrolled.entry(id.clone()).or_default();
                let stand = stands.iter().find(|stand| stand.grid == *id);
                if let (Some(stand), Some((grid, plan))) = (stand, grid) {
                    *down = stand.offset(grid, plan).unwrap_or(*down);
                }
                *down = down.clamp(0.0, most);
                *down
            },
            cell: &|grid, index| app.cell(grid, index),
        };
        let mut items = layout(app.view(), window, asks);
        self.put_board_on_pixels(&mut items);
        debug_assert_eq!(repeated(&items), None, "two elements with the same id");

        let had_dialog = self.has_dialog();
        let old = std::mem::replace(&mut self.items, items);
        self.compare(&old);
        // Beside a board, which changes all the time, the rest is drawn only when it is different.
        let is_same =
            self.board().is_some() && self.window == window && board::look_alike(&old, &self.items);
        self.window = window;
        self.is_stale = false;
        self.number_elements();
        let gone = |view: &View, id: &Id| {
            view.item(id).is_none_or(|item| {
                item.is_covered || !item.element().is_some_and(Element::is_enabled)
            })
        };
        if self.hover.as_ref().is_some_and(|id| gone(self, id)) {
            self.hover = None;
        }
        if self.pressed.as_ref().is_some_and(|(id, _)| gone(self, id)) {
            self.pressed = None;
        }
        let is_gone = self.drag.as_ref().is_some_and(|drag| {
            let area = drag.area().or(self.board());
            area.is_none_or(|area| gone(self, area))
        });
        if is_gone {
            self.pointer_cancelled();
        }
        self.keep_focus(had_dialog, old);
        self.redraw |= !is_same;
    }

    fn number_elements(&mut self) {
        for element in self.items.iter().filter_map(Item::element) {
            let is_cell = element.as_sheet().is_some();
            if !is_cell && !self.numbers.contains_key(element.id()) {
                self.last_number += 1;
                self.numbers.insert(element.id().clone(), self.last_number);
            }
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.items.iter().any(|item| item.is_covered)
    }

    fn compare(&mut self, old: &[Item]) {
        // What is in a grid is always there for who listens, visible or not.
        let elements = |items: &[Item]| -> Vec<(Id, Option<Id>, Role, bool)> {
            let of = |item: &Item| Some(item.element()?.id().clone());
            let mut grid_end = 0;
            let mut all = Vec::new();
            for (index, item) in items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.is_covered)
            {
                let Some(element) = item.element().filter(|_| index >= grid_end) else {
                    continue;
                };
                let is_grid = element.as_grid().is_some();
                if is_grid {
                    grid_end = item.end;
                }
                let parent = item.parent.and_then(|parent| of(&items[parent]));
                all.push((element.id().clone(), parent, element.role(), is_grid));
            }
            all
        };
        if elements(old) != elements(&self.items) || self.has_other_keys(old) {
            self.changes.push(Change::Structure);
        }
        self.compare_selections(old);
        let current = |items: &[Item]| {
            let mut boards = items.iter().filter_map(|item| item.element()?.as_board());
            let current = boards.next()?.current.clone()?;
            // The same one can begin to be written, and end.
            let mut elements = items.iter().filter_map(Item::element);
            let element = elements.find(|element| *element.id() == current);
            Some((current, element.is_some_and(Element::is_writing)))
        };
        if self.has_keyboard_on_board() && current(old) != current(&self.items) {
            self.changes.push(Change::Focus(self.focus.clone()));
        }
        let before: HashMap<&Id, &Element> = old
            .iter()
            .filter_map(|item| item.element().map(|element| (element.id(), element)))
            .collect();
        for element in self.items.iter().filter_map(Item::element) {
            let id = || element.id().clone();
            let was = before.get(element.id());
            if element.is_told() && was.is_none_or(|was| was.name() != element.name()) {
                self.changes.push(Change::Told(id()));
            }
            let Some(was) = was else {
                continue;
            };
            if was.spoken() != element.spoken() {
                self.changes.push(Change::Name(id()));
            }
            if was.is_enabled() != element.is_enabled() {
                self.changes.push(Change::Enabled(id()));
            }
            if was.is_selected() != element.is_selected() && element.id().as_cell().is_none() {
                self.changes.push(Change::Selected(id()));
            }
            match (was.content(), element.content()) {
                (Content::CheckBox { checked: a }, Content::CheckBox { checked: b }) if a != b => {
                    self.changes.push(Change::Checked(id()));
                }
                (Content::Button(a), Content::Button(b)) if b.toggles && a.is_on != b.is_on => {
                    self.changes.push(Change::Checked(id()));
                }
                // At every hundredth: more often it would only be noise.
                (Content::Progress { done: a }, Content::Progress { done: b })
                    if a.map(hundredths) != b.map(hundredths) =>
                {
                    self.changes.push(Change::Value(id()));
                }
                (Content::Slider(a), Content::Slider(b)) if a.value != b.value => {
                    self.changes.push(Change::Value(id()));
                }
                _ => {}
            }
        }
    }

    // What there is.

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn index(&self, id: &Id) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.element().is_some_and(|element| element.id() == id))
    }

    pub fn item(&self, id: &Id) -> Option<&Item> {
        self.index(id).map(|index| &self.items[index])
    }

    pub fn element(&self, id: &Id) -> Option<&Element> {
        self.item(id)?.element()
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Two for something in a grid: that of the grid and its key.
    pub fn number(&self, id: &Id) -> Option<Vec<i32>> {
        if let Some((grid, key)) = id.as_cell()
            && let Some(number) = self.numbers.get(&grid)
        {
            return Some(vec![*number, key as i32]);
        }
        self.numbers.get(id).map(|number| vec![*number])
    }

    pub fn parent(&self, id: &Id) -> Option<Id> {
        if let Some((grid, _)) = self.place_in_grid(id) {
            return Some(grid);
        }
        let parent = &self.items[self.item(id)?.parent?];
        parent.element().map(|element| element.id().clone())
    }

    /// The elements directly inside another, or at the top of the window. Under a dialog there
    /// is nothing to use, so there is nothing to tell.
    ///
    /// Only what can be seen, for a grid: see [`first_child`](Self::first_child).
    pub fn children(&self, id: Option<&Id>) -> Vec<&Id> {
        let parent = match id {
            Some(id) => match self.index(id) {
                Some(index) => Some(index),
                None => return Vec::new(),
            },
            None => None,
        };
        self.items
            .iter()
            .filter(|item| item.parent == parent && !item.is_covered)
            .filter_map(|item| item.element().map(Element::id))
            .collect()
    }

    /// The first or the last element inside another, also when it cannot be seen.
    pub fn first_child(&self, id: Option<&Id>, is_last: bool) -> Option<Id> {
        if let Some(id) = id
            && let Some(grid) = self.element(id).and_then(Element::as_grid)
        {
            let at = if is_last {
                grid.keys.len().checked_sub(1)?
            } else {
                0
            };
            return Some(Id::of_cell(id, grid.keys.at(at)?));
        }
        let children = self.children(id);
        let child = if is_last {
            children.last()
        } else {
            children.first()
        };
        child.map(|id| (*id).clone())
    }

    /// The next element with the same parent, or the one before.
    pub fn sibling(&self, id: &Id, is_next: bool) -> Option<Id> {
        let by = if is_next { 1 } else { -1 };
        if let Some((grid, at)) = self.place_in_grid(id) {
            let keys = &self.element(&grid)?.as_grid()?.keys;
            return Some(Id::of_cell(&grid, keys.at(at.checked_add_signed(by)?)?));
        }
        let siblings = self.children(self.parent(id).as_ref());
        let at = siblings.iter().position(|sibling| *sibling == id)?;
        let next = siblings.get(at.checked_add_signed(by)?);
        next.map(|id| (*id).clone())
    }

    /// Which one it is in its list or choice, from 0, and of how many.
    pub fn place_in_group(&self, id: &Id) -> Option<(usize, usize)> {
        if let Some((grid, at)) = self.place_in_grid(id) {
            return Some((at, self.element(&grid)?.as_grid()?.keys.len()));
        }
        let index = self.index(id)?;
        let is_object = |element: &Element| matches!(element.content(), Content::Object { .. });
        let group = if self.items[index].element().is_some_and(is_object) {
            self.items[index].parent?
        } else {
            self.group_of(index)?
        };
        // Not the titles that may be among them.
        let is_member = |item: &&Item| {
            let element = item.element();
            element.is_some_and(|element| element.is_control() || is_object(element))
        };
        let group: Vec<&Id> = self
            .items
            .iter()
            .filter(|item| item.parent == Some(group))
            .filter(is_member)
            .filter_map(|item| item.element().map(Element::id))
            .collect();
        let at = group.iter().position(|member| *member == id)?;
        Some((at, group.len()))
    }

    /// The innermost element at a point.
    pub fn element_at(&self, at: Point) -> Option<&Id> {
        let is_there =
            |item: &&Item| item.element().is_some() && item.is_at(at) && !item.is_covered;
        // What was already on a page comes after what is over it.
        let mut of_page: Option<&Item> = None;
        let mut found = None;
        for (index, item) in self.items.iter().enumerate().rev() {
            if !is_there(&item) {
                continue;
            }
            let is_of_page = matches!(
                item.element().map(Element::content),
                Some(Content::Object {
                    is_of_page: true,
                    ..
                })
            );
            if is_of_page {
                of_page = of_page.or(Some(item));
                continue;
            }
            let is_around = of_page.is_some_and(|of_page| of_page.parent == Some(index));
            found = if is_around { of_page } else { Some(item) };
            break;
        }
        found?.element().map(Element::id)
    }

    pub fn focus(&self) -> Option<&Id> {
        self.focus.as_ref()
    }

    pub fn look(&self, element: &Element) -> Look {
        if let Some(look) = element.shown_as {
            return look;
        }
        let id = element.id();
        let hovered = self.hover.as_ref() == Some(id);
        let pressed = self
            .pressed
            .as_ref()
            .is_some_and(|(pressed, by_key)| pressed == id && (*by_key || hovered));
        Look {
            hovered: hovered
                && self
                    .pressed
                    .as_ref()
                    .is_none_or(|(id, _)| id == element.id()),
            pressed: pressed || self.slides(id),
            focused: self.by_keyboard && self.focus.as_ref() == Some(id),
        }
    }

    // What happened since the last call.

    pub fn take_events(&mut self) -> Vec<Event> {
        take(&mut self.events)
    }

    /// Of all the places where the keyboard has been only the last one counts, and there what is
    /// said on the way in does not have to be said as a change too.
    pub fn take_changes(&mut self) -> Vec<Change> {
        let mut changes = take(&mut self.changes);
        for change in &mut changes {
            if let Change::Focus(to) = change
                && *to == self.focus
            {
                *to = self.told_focus().cloned();
            }
        }
        let is_focus = |change: &Change| matches!(change, Change::Focus(_));
        let Some(at) = changes.iter().rposition(is_focus) else {
            return changes;
        };
        let last = changes[at].clone();
        let mut index = 0..;
        changes.retain(|change| match (index.next(), change) {
            (index, Change::Focus(_)) => index == Some(at),
            (_, Change::Name(id) | Change::Joined(id, true)) => {
                last != Change::Focus(Some(id.clone()))
            }
            _ => true,
        });
        changes
    }

    pub fn take_redraw(&mut self) -> bool {
        take(&mut self.redraw)
    }

    /// The app must be asked again what to show: see [`show`](Self::show).
    pub fn is_stale(&self) -> bool {
        self.is_stale
    }

    /// What can be seen of each grid, on a screen with so many pixels in a point.
    pub fn in_sight(&self, scale: f32) -> Vec<(Id, Sight)> {
        let sights = self.items.iter();
        sights
            .filter_map(|item| self.sight_of(item, scale))
            .collect()
    }

    // What is used.

    fn activate(&mut self, id: &Id) {
        if self.place_in_grid(id).is_some() {
            self.events.push(Event::Opened(id.clone()));
            return;
        }
        let Some(element) = self.element(id).filter(|element| element.is_enabled()) else {
            return;
        };
        let id = id.clone();
        let event = match element.content() {
            Content::Object { .. } => Event::Reached(id),
            Content::Button(_) | Content::Row { selected: None, .. } => Event::Pressed(id),
            Content::CheckBox { .. } => Event::Toggled(id),
            Content::Radio { .. } | Content::Swatch { .. } | Content::Row { .. } => {
                Event::Selected(id)
            }
            _ => return,
        };
        self.events.push(event);
    }

    /// Uses an element without the mouse and the keyboard: for assistive programs.
    pub fn use_element(&mut self, id: &Id) {
        self.activate(id);
    }

    /// Something that happened in a field of Windows.
    pub fn tell(&mut self, event: Event) {
        self.events.push(event);
    }
}

/// Of a part from 0 to 1. Rounded down: a hundred must mean that nothing is left.
pub fn hundredths(done: f32) -> u8 {
    // A little more, or 0.29 would be 28.
    (done * 100.0 + 0.001) as u8
}

fn repeated(items: &[Item]) -> Option<Id> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(Item::element)
        .find(|element| !seen.insert(element.id()))
        .map(|element| element.id().clone())
}

#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod tests;
