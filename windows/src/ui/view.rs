//! What changes while a person uses a window: where the keyboard and the pointer are, how far
//! down each scroll area is. Everything that happens becomes an [`Event`] for the app.

use std::collections::HashMap;
use std::mem::take;

use super::element::{App, Content, Element, Event, Id, Look, Role};
use super::geometry::{Point, Rect, Size, rect};
use super::layout::{Item, Measure, layout, metrics};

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
    Progress(Id),
    Scrolled(Id),
}

/// The part of a scroll bar that moves, and where it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBar {
    pub track: Rect,
    pub thumb: Rect,
}

struct Drag {
    area: Id,
    /// From the top of the thumb to the pointer.
    grip: f32,
}

#[derive(Default)]
pub struct View {
    items: Vec<Item>,
    window: Size,
    focus: Option<Id>,
    /// The keyboard was used last, so the focus is drawn.
    by_keyboard: bool,
    hover: Option<Id>,
    /// The scroll area whose bar is under the pointer.
    bar_hover: Option<Id>,
    /// What is held down, with the key or with the mouse.
    pressed: Option<(Id, bool)>,
    drag: Option<Drag>,
    scrolled: HashMap<Id, f32>,
    /// The element of each list where the keyboard was last.
    last_in: HashMap<Id, Id>,
    /// The numbers by which assistive programs know the elements: they stay the same.
    numbers: HashMap<Id, i32>,
    events: Vec<Event>,
    changes: Vec<Change>,
    redraw: bool,
}

impl View {
    pub fn new() -> View {
        View::default()
    }

    /// Shows what the app wants now, in a window this large.
    pub fn show(&mut self, app: &dyn App, window: Size, measure: &mut dyn Measure) {
        let scrolled = &mut self.scrolled;
        let items = layout(app.view(), window, measure, &mut |id, most| {
            let down = scrolled.entry(id.clone()).or_default();
            *down = down.clamp(0.0, most);
            *down
        });
        debug_assert_eq!(repeated(&items), None, "two elements with the same id");

        let old = std::mem::replace(&mut self.items, items);
        self.compare(&old);
        self.window = window;
        for item in &self.items {
            if let Some(element) = item.element()
                && !self.numbers.contains_key(element.id())
            {
                let next = self.numbers.len() as i32 + 1;
                self.numbers.insert(element.id().clone(), next);
            }
        }
        let gone = |view: &View, id: &Id| !view.element(id).is_some_and(Element::is_enabled);
        if self.hover.as_ref().is_some_and(|id| gone(self, id)) {
            self.hover = None;
        }
        if self.pressed.as_ref().is_some_and(|(id, _)| gone(self, id)) {
            self.pressed = None;
        }
        if let Some(focus) = self.focus.clone()
            && !self.can_focus(&focus)
        {
            let next = self.heir(&focus, old);
            self.move_focus(next, self.by_keyboard);
        }
        self.redraw = true;
    }

    /// Who gets the keyboard from an element that is gone or disabled: the next one in the same
    /// list, or the one before; without a list, the one that took its place.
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
        let place = stops.iter().position(|id| id == focus).unwrap_or(0);
        let now = self.stops();
        now.get(place.min(now.len().saturating_sub(1))).cloned()
    }

    fn compare(&mut self, old: &[Item]) {
        let elements = |items: &[Item]| -> Vec<(Id, Option<Id>, Role)> {
            let of = |item: &Item| Some(item.element()?.id().clone());
            items
                .iter()
                .filter_map(|item| {
                    let parent = item.parent.and_then(|parent| of(&items[parent]));
                    Some((of(item)?, parent, item.element()?.role()))
                })
                .collect()
        };
        if elements(old) != elements(&self.items) {
            self.changes.push(Change::Structure);
        }
        let before: HashMap<&Id, &Element> = old
            .iter()
            .filter_map(|item| item.element().map(|element| (element.id(), element)))
            .collect();
        for element in self.items.iter().filter_map(Item::element) {
            let Some(was) = before.get(element.id()) else {
                continue;
            };
            let id = || element.id().clone();
            if was.spoken() != element.spoken() {
                self.changes.push(Change::Name(id()));
            }
            if was.is_enabled() != element.is_enabled() {
                self.changes.push(Change::Enabled(id()));
            }
            if was.is_selected() != element.is_selected() {
                self.changes.push(Change::Selected(id()));
            }
            match (was.content(), element.content()) {
                (Content::CheckBox { checked: a }, Content::CheckBox { checked: b }) if a != b => {
                    self.changes.push(Change::Checked(id()));
                }
                (Content::Progress { done: a }, Content::Progress { done: b }) if a != b => {
                    self.changes.push(Change::Progress(id()));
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

    pub fn number(&self, id: &Id) -> Option<i32> {
        self.numbers.get(id).copied()
    }

    pub fn parent(&self, id: &Id) -> Option<&Id> {
        self.items[self.item(id)?.parent?]
            .element()
            .map(Element::id)
    }

    /// The elements directly inside another, or at the top of the window.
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
            .filter(|item| item.parent == parent)
            .filter_map(|item| item.element().map(Element::id))
            .collect()
    }

    /// Which one it is in its list or choice, from 0, and of how many.
    pub fn place_in_group(&self, id: &Id) -> Option<(usize, usize)> {
        let group = self.group_of(self.index(id)?)?;
        let group = self.children(self.items[group].element().map(Element::id));
        let at = group.iter().position(|member| *member == id)?;
        Some((at, group.len()))
    }

    /// The innermost element at a point.
    pub fn element_at(&self, at: Point) -> Option<&Id> {
        self.items
            .iter()
            .rev()
            .find(|item| item.element().is_some() && item.is_at(at))
            .and_then(|item| item.element().map(Element::id))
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
            pressed,
            focused: self.by_keyboard && self.focus.as_ref() == Some(id),
        }
    }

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
        let down = self.scrolled.get(id).copied().unwrap_or(0.0) / range;
        let y = track.y + (track.height - height) * down;
        let thumb = rect(track.x, y, track.width, height);
        let active = self.bar_hover.as_ref() == Some(id)
            || self.drag.as_ref().is_some_and(|drag| drag.area == *id);
        Some((ScrollBar { track, thumb }, active))
    }

    /// How far down a scroll area is, in logical pixels.
    pub fn scrolled(&self, id: &Id) -> f32 {
        self.scrolled.get(id).copied().unwrap_or(0.0)
    }

    // What happened since the last call.

    pub fn take_events(&mut self) -> Vec<Event> {
        take(&mut self.events)
    }

    pub fn take_changes(&mut self) -> Vec<Change> {
        take(&mut self.changes)
    }

    pub fn take_redraw(&mut self) -> bool {
        take(&mut self.redraw)
    }

    // The keyboard.

    pub fn can_focus(&self, id: &Id) -> bool {
        let Some(index) = self.index(id) else {
            return false;
        };
        let item = &self.items[index];
        item.element().is_some_and(|element| {
            element.is_enabled() && (element.is_control() || self.is_scroll_stop(index))
        })
    }

    /// A long text must be readable with the keyboard, so a scroll area with nothing to use
    /// inside takes the focus itself.
    fn is_scroll_stop(&self, index: usize) -> bool {
        let item = &self.items[index];
        item.scroll_range() > 0.0
            && !self.items[index + 1..item.end]
                .iter()
                .filter_map(Item::element)
                .any(|element| element.is_control() && element.is_enabled())
    }

    /// Where Tab stops, in order. A list or a choice counts as one.
    pub fn stops(&self) -> Vec<Id> {
        let mut stops = Vec::new();
        // Looked for once in each list: a list can be long.
        let mut entrances: HashMap<usize, Option<&Id>> = HashMap::new();
        for (index, item) in self.items.iter().enumerate() {
            let Some(element) = item.element() else {
                continue;
            };
            if !element.is_enabled() {
                continue;
            }
            let group = self.group_of(index);
            let is_stop = match group {
                Some(group) => {
                    let entrance = entrances
                        .entry(group)
                        .or_insert_with(|| self.entrance(group));
                    *entrance == Some(element.id())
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
    fn group_of(&self, index: usize) -> Option<usize> {
        let is_member = matches!(
            self.items[index].element()?.content(),
            Content::Row { .. } | Content::Radio { .. }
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
    fn entrance(&self, group: usize) -> Option<&Id> {
        let members = self.members(group);
        let chosen = members.iter().find(|e| e.is_selected() == Some(true));
        let last = self.last_in.get(self.items[group].element()?.id());
        let last = members.iter().find(|e| Some(e.id()) == last);
        let now = members.iter().find(|e| Some(e.id()) == self.focus());
        now.or(chosen)
            .or(last)
            .or(members.first())
            .map(|element| element.id())
    }

    /// Gives the keyboard to an element, as when it is clicked. False when it cannot have it.
    pub fn set_focus(&mut self, id: &Id) -> bool {
        let can = self.can_focus(id);
        if can {
            self.move_focus(Some(id.clone()), self.by_keyboard);
        }
        can
    }

    fn move_focus(&mut self, to: Option<Id>, by_keyboard: bool) {
        if self.by_keyboard != by_keyboard {
            self.by_keyboard = by_keyboard;
            self.redraw = true;
        }
        if self.focus == to {
            return;
        }
        if let Some(index) = to.as_ref().and_then(|id| self.index(id)) {
            if let Some(group) = self.group_of(index)
                && let Some(group) = self.items[group].element()
            {
                let group = group.id().clone();
                self.last_in.extend(to.clone().map(|id| (group, id)));
            }
            self.reveal(index);
        }
        self.focus = to.clone();
        self.changes.push(Change::Focus(to));
        self.redraw = true;
    }

    /// Returns whether the key did something.
    pub fn key_down(&mut self, key: Key) -> bool {
        match key {
            Key::Tab | Key::BackTab => self.tab(key == Key::BackTab),
            Key::Enter => self.press_focused(true),
            Key::Space => self.press_focused(false),
            _ => self.move_in_group(key) || self.scroll_with(key),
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
        if element.is_native() || !element.is_control() {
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

    // What is used.

    fn activate(&mut self, id: &Id) {
        let Some(element) = self.element(id).filter(|element| element.is_enabled()) else {
            return;
        };
        let id = id.clone();
        let event = match element.content() {
            Content::Button(_) | Content::Row { selected: None, .. } => Event::Pressed(id),
            Content::CheckBox { .. } => Event::Toggled(id),
            Content::Radio { .. } | Content::Row { .. } => Event::Selected(id),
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

    // The pointer.

    /// The control at a point: texts and containers do not answer the pointer.
    fn control_at(&self, at: Point) -> Option<&Element> {
        let id = self.element_at(at)?;
        self.element(id)
            .filter(|element| element.is_control() && element.is_enabled())
    }

    /// Is on a link, which has its own pointer.
    pub fn is_link_at(&self, at: Point) -> bool {
        self.bar_at(at).is_none()
            && self
                .control_at(at)
                .is_some_and(|element| element.role() == Role::Link)
    }

    fn bar_at(&self, at: Point) -> Option<(Id, ScrollBar)> {
        self.items.iter().rev().find_map(|item| {
            let (bar, _) = self.scroll_bar(item)?;
            (bar.track.contains(at) && item.clip.contains(at))
                .then(|| (item.element().expect("has a bar").id().clone(), bar))
        })
    }

    pub fn pointer_moved(&mut self, at: Point) {
        if let Some(Drag { area, grip }) = &self.drag {
            let (area, grip) = (area.clone(), *grip);
            self.drag_to(&area, at.y - grip);
            return;
        }
        let bar = self.bar_at(at).map(|(id, _)| id);
        let hover = match bar {
            Some(_) => None,
            None => self.control_at(at).map(|element| element.id().clone()),
        };
        if hover != self.hover || bar != self.bar_hover {
            (self.hover, self.bar_hover) = (hover, bar);
            self.redraw = true;
        }
    }

    pub fn pointer_left(&mut self) {
        if self.hover.take().is_some() | self.bar_hover.take().is_some() {
            self.redraw = true;
        }
    }

    pub fn pointer_down(&mut self, at: Point) {
        self.pointer_moved(at);
        if let Some((area, bar)) = self.bar_at(at) {
            if bar.thumb.contains(at) {
                let grip = at.y - bar.thumb.y;
                self.drag = Some(Drag { area, grip });
                self.redraw = true;
            } else {
                let page = self.item(&area).map_or(0.0, |item| item.rect.height * 0.9);
                let by = if at.y < bar.thumb.y { -page } else { page };
                self.scroll_by(&area, by);
            }
            return;
        }
        let Some(id) = self.control_at(at).map(|element| element.id().clone()) else {
            return;
        };
        self.move_focus(Some(id.clone()), false);
        self.pressed = Some((id, false));
        self.redraw = true;
    }

    pub fn pointer_up(&mut self, at: Point) {
        if self.drag.take().is_some() {
            self.redraw = true;
            self.pointer_moved(at);
            return;
        }
        if let Some((id, false)) = self.pressed.clone() {
            self.pressed = None;
            self.redraw = true;
            if self.control_at(at).map(Element::id) == Some(&id) {
                self.activate(&id);
            }
        }
    }

    /// The button went up elsewhere, or another window took the pointer.
    pub fn pointer_cancelled(&mut self) {
        self.redraw |= self.drag.take().is_some() | self.pressed.take().is_some();
    }

    // Scrolling.

    /// The wheel or two fingers at a point: `by` is how much the content goes down.
    pub fn wheel(&mut self, at: Point, by: f32) {
        let area =
            self.items.iter().rev().find(|item| {
                item.scroll_range() > 0.0 && item.element().is_some() && item.is_at(at)
            });
        if let Some(id) = area.and_then(Item::element).map(|e| e.id().clone()) {
            self.scroll_by(&id, by);
            self.pointer_moved(at);
        }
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
        let end = self.items[index].end;
        for item in &mut self.items[index + 1..end] {
            item.rect.y += by;
        }
        self.scrolled.insert(id.clone(), to);
        self.changes.push(Change::Scrolled(id.clone()));
        self.redraw = true;
    }

    fn drag_to(&mut self, id: &Id, top: f32) {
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
            if matches!(item.element()?.content(), Content::Scroll) {
                return Some(index);
            }
            at = item.parent;
        }
        None
    }

    fn page_of(&self, index: usize) -> f32 {
        self.area_of(index)
            .map_or(self.window.height, |area| self.items[area].rect.height)
    }

    /// Scrolls until an element can be seen, with a little room around it.
    pub fn show_element(&mut self, id: &Id) {
        if let Some(index) = self.index(id) {
            self.reveal(index);
        }
    }

    fn reveal(&mut self, index: usize) {
        const AROUND: f32 = 8.0;
        let Some(area) = self.area_of(index).filter(|area| *area != index) else {
            return;
        };
        let (room, item) = (self.items[area].rect, self.items[index].rect);
        let above = item.y - AROUND - room.y;
        let below = item.bottom() + AROUND - room.bottom();
        // An element taller than the room shows its beginning.
        let by = if above < 0.0 || item.height + 2.0 * AROUND > room.height {
            above
        } else {
            below.max(0.0)
        };
        if by != 0.0
            && let Some(id) = self.items[area].element().map(|e| e.id().clone())
        {
            self.scroll_by(&id, by);
        }
    }

    fn scroll_with(&mut self, key: Key) -> bool {
        const LINE: f32 = 48.0;
        let focused = self.focus.as_ref().and_then(|id| self.index(id));
        let area = match focused {
            Some(index) => self.area_of(index),
            None => (0..self.items.len()).find(|index| self.items[*index].scroll_range() > 0.0),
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

fn repeated(items: &[Item]) -> Option<Id> {
    let mut seen = std::collections::HashSet::new();
    items
        .iter()
        .filter_map(Item::element)
        .find(|element| !seen.insert(element.id()))
        .map(|element| element.id().clone())
}

#[cfg(test)]
mod tests;
