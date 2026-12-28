//! What the mouse does: pressing, dragging a scroll bar, moving and selecting in a grid.

use std::collections::BTreeSet;

use super::{ScrollBar, View};
use crate::ui::app::{Event, Held, MenuPlace};
use crate::ui::element::{Element, Id, Role};
use crate::ui::geometry::{Point, Rect, point, rect};
use crate::ui::grid::Gap;

/// What goes on while the button is down.
pub(super) enum Drag {
    /// The bar of a scroll area.
    Bar {
        area: Id,
        /// From the top of the thumb to the pointer.
        grip: f32,
    },
    /// Some things of a grid. They move only when the pointer has gone far enough.
    Cells {
        grid: Id,
        key: u32,
        keys: BTreeSet<u32>,
        start: Point,
        has_started: bool,
        gap: Option<Gap>,
    },
    /// A rectangle that selects. The corners are in the content of the grid.
    Band {
        grid: Id,
        from: Point,
        to: Point,
        before: BTreeSet<u32>,
    },
}

impl Drag {
    pub fn area(&self) -> &Id {
        match self {
            Drag::Bar { area, .. } => area,
            Drag::Cells { grid, .. } | Drag::Band { grid, .. } => grid,
        }
    }
}

/// How far the pointer goes before it is a drag and not a click.
const ENOUGH: f32 = 5.0;

/// How far an impatient hand moves the mouse between two clicks. Farther, the person has gone
/// to something else on purpose.
const SHAKE: f32 = 20.0;

/// What could be seen when the button of the mouse went down.
pub(super) struct Before {
    at: Point,
    /// The last is above the others.
    places: Vec<(Id, Rect)>,
}

impl Before {
    fn id_at(&self, at: Point) -> Option<&Id> {
        let mut places = self.places.iter().rev();
        places
            .find(|(_, place)| place.contains(at))
            .map(|(id, _)| id)
    }
}

impl View {
    /// The control at a point: texts and containers do not answer the pointer.
    fn control_at(&self, at: Point) -> Option<&Element> {
        let item = self.item(self.element_at(at)?)?;
        let element = item.element()?;
        // Between two sheets there is some room that belongs to nobody.
        let is_beside = element.id().as_cell().is_some() && !item.rect.inset(4.0).contains(at);
        (element.is_control() && element.is_enabled() && !is_beside).then_some(element)
    }

    /// Is on a link, which has its own pointer.
    pub fn is_link_at(&self, at: Point) -> bool {
        self.bar_at(at).is_none()
            && self
                .control_at(at)
                .is_some_and(|element| element.role() == Role::Link)
    }

    fn bar_at(&self, at: Point) -> Option<(Id, ScrollBar)> {
        let items = self.items.iter().rev().filter(|item| !item.is_covered);
        items.into_iter().find_map(|item| {
            let (bar, _) = self.scroll_bar(item)?;
            (bar.track.contains(at) && item.clip.contains(at))
                .then(|| (item.element().expect("has a bar").id().clone(), bar))
        })
    }

    pub fn pointer_moved(&mut self, at: Point, held: Held) {
        (self.pointer, self.held) = (at, held);
        if self.drag.is_some() {
            self.drag_on();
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

    /// The element under the pointer, and where the pointer is.
    pub fn hovered(&self) -> Option<&Id> {
        self.hover.as_ref().filter(|_| self.pressed.is_none())
    }

    pub fn pointer_down(&mut self, at: Point, held: Held) {
        self.pointer_moved(at, held);
        self.remember(at);
        if let Some((area, bar)) = self.bar_at(at) {
            if bar.thumb.contains(at) {
                let grip = at.y - bar.thumb.y;
                self.drag = Some(Drag::Bar { area, grip });
                self.redraw = true;
            } else {
                let page = self.item(&area).map_or(0.0, |item| item.rect.height * 0.9);
                let by = if at.y < bar.thumb.y { -page } else { page };
                self.scroll_by(&area, by);
            }
            return;
        }
        let Some(element) = self.control_at(at) else {
            self.press_beside(at, held);
            return;
        };
        let (id, is_aside) = (element.id().clone(), element.is_aside);
        if self.place_in_grid(&id).is_some() {
            self.press_cell(&id, at, held);
            return;
        }
        if !is_aside {
            self.move_focus(Some(id.clone()), false);
        }
        self.pressed = Some((id, false));
        self.redraw = true;
    }

    fn remember(&mut self, at: Point) {
        let items = self.items.iter().filter(|item| !item.is_covered);
        let places = items.filter_map(|item| Some((item.element()?.id().clone(), item.visible())));
        self.before = Some(Before {
            at,
            places: places.collect(),
        });
    }

    /// Something else has come under the pointer since the button was last pressed.
    fn has_changed_at(&self, at: Point) -> bool {
        let Some(before) = &self.before else {
            return false;
        };
        let far = (at.x - before.at.x).abs().max((at.y - before.at.y).abs());
        far <= SHAKE && self.bar_at(at).is_none() && self.element_at(at) != before.id_at(at)
    }

    /// The button goes down again before the person can have seen what the last time has done:
    /// pressed twice, or three times, on "Start", it must not reach "Stop". What was there
    /// already is used as always.
    pub fn pointer_again(&mut self, at: Point, held: Held) {
        if self.has_changed_at(at) {
            self.pointer_moved(at, held);
        } else {
            self.pointer_down(at, held);
        }
    }

    /// As [`pointer_again`](Self::pointer_again), and Windows says that it is a double click.
    pub fn pointer_twice(&mut self, at: Point, held: Held) {
        let cell = self.element_at(at).filter(|id| {
            let first = self
                .before
                .as_ref()
                .and_then(|before| before.id_at(before.at));
            first == Some(id) && held == Held::default() && self.place_in_grid(id).is_some()
        });
        match cell.cloned() {
            Some(id) => self.events.push(Event::Opened(id)),
            None => self.pointer_again(at, held),
        }
    }

    /// The other button, which opens a menu.
    pub fn menu_at(&mut self, at: Point) {
        if self.is_dragging() {
            return;
        }
        let id = self.control_at(at).map(|element| element.id().clone());
        if let Some(id) = &id {
            self.choose_for_menu(id);
        }
        self.events.push(Event::MenuAsked(id, MenuPlace::Pointer));
    }

    /// The key that opens a menu.
    pub fn menu_by_key(&mut self) {
        let Some(id) = self.focus.clone() else {
            return;
        };
        self.choose_for_menu(&id);
        self.show_element(&id);
        let place = MenuPlace::At(id.clone());
        self.events.push(Event::MenuAsked(Some(id), place));
    }

    fn press_cell(&mut self, id: &Id, at: Point, held: Held) {
        let (Some((grid, key)), Some(chosen)) = (id.as_cell(), self.chosen_in(id)) else {
            return;
        };
        self.move_focus(Some(id.clone()), false);
        if held.shift {
            self.choose_until(&grid, key, held.ctrl);
            return;
        }
        self.anchors.insert(grid.clone(), key);
        if held.ctrl {
            let mut now = chosen;
            if !now.remove(&key) {
                now.insert(key);
            }
            self.choose(&grid, now);
            return;
        }
        // Pressing one of many may be the start of moving them all: choosing only this one waits
        // for the button to go up.
        let keys = if chosen.contains(&key) {
            chosen
        } else {
            self.choose(&grid, [key].into());
            [key].into()
        };
        self.drag = Some(Drag::Cells {
            grid,
            key,
            keys,
            start: at,
            has_started: false,
            gap: None,
        });
    }

    /// Where there is nothing, in a grid: a rectangle starts.
    fn press_beside(&mut self, at: Point, held: Held) {
        let Some((grid, from)) = self.grid_at(at) else {
            return;
        };
        let chosen = self.chosen_of(&grid);
        let before = if held.ctrl || held.shift {
            chosen
        } else {
            self.choose(&grid, BTreeSet::new());
            BTreeSet::new()
        };
        self.drag = Some(Drag::Band {
            grid,
            from,
            to: from,
            before,
        });
    }

    /// The pointer has moved, or the grid under it.
    fn drag_on(&mut self) {
        let at = self.pointer;
        let area = self.drag.as_ref().map(|drag| drag.area().clone());
        let Some(inside) = area.and_then(|area| self.in_content(&area, at)) else {
            return;
        };
        let mut chosen = None;
        match &mut self.drag {
            Some(Drag::Bar { area, grip }) => {
                let (area, grip) = (area.clone(), *grip);
                self.drag_to(&area, at.y - grip);
                return;
            }
            Some(Drag::Cells {
                grid,
                start,
                has_started,
                gap,
                ..
            }) => {
                let far = (at.x - start.x).abs().max((at.y - start.y).abs());
                *has_started |= far >= ENOUGH;
                let item = self.items.iter().find(|item| {
                    let id = item.element().map(Element::id);
                    id == Some(&*grid)
                });
                let element = item.and_then(|item| Some((item.plan?, item.element()?.as_grid()?)));
                if let Some((plan, grid)) = element
                    && grid.can_move
                    && *has_started
                {
                    *gap = Some(plan.gap(inside));
                } else {
                    // What cannot go elsewhere stays where it is.
                    *has_started = false;
                }
            }
            Some(Drag::Band { grid, to, .. }) => {
                *to = inside;
                chosen = Some(grid.clone());
            }
            None => return,
        }
        self.redraw = true;
        if let Some(grid) = chosen {
            self.choose_in_band(&grid);
        }
    }

    pub fn pointer_up(&mut self, at: Point, held: Held) {
        (self.pointer, self.held) = (at, held);
        match self.drag.take() {
            Some(Drag::Cells {
                grid,
                key,
                keys,
                has_started,
                gap,
                ..
            }) => {
                self.redraw = true;
                match gap {
                    Some(gap) if has_started => {
                        self.events.push(Event::Moved(grid, keys, gap.position));
                    }
                    _ if keys.len() > 1 => self.choose(&grid, [key].into()),
                    _ => {}
                }
                self.pointer_moved(at, held);
                return;
            }
            Some(_) => {
                self.redraw = true;
                self.pointer_moved(at, held);
                return;
            }
            None => {}
        }
        if let Some((id, false)) = self.pressed.clone() {
            self.pressed = None;
            self.redraw = true;
            if self.control_at(at).map(Element::id) == Some(&id) {
                self.activate(&id);
            }
        }
    }

    /// The button went up elsewhere, another window took the pointer, or the person gave up.
    pub fn pointer_cancelled(&mut self) -> bool {
        let was = self.drag.take().is_some() | self.pressed.take().is_some();
        self.redraw |= was;
        was
    }

    /// Something is being moved or selected with the pointer: time to call
    /// [`drag_further`](Self::drag_further) now and then.
    pub fn is_dragging(&self) -> bool {
        matches!(
            self.drag,
            Some(
                Drag::Band { .. }
                    | Drag::Cells {
                        has_started: true,
                        ..
                    }
            )
        )
    }

    /// Near the edges of a grid it scrolls, the faster the nearer.
    pub fn drag_further(&mut self) {
        let area = self.drag.as_ref().map(|drag| drag.area().clone());
        if let Some(area) = area.filter(|_| self.is_dragging()) {
            let at = self.pointer;
            if self.scroll_near_edge(&area, at) {
                self.drag_on();
            }
        }
    }

    pub(super) fn scroll_near_edge(&mut self, area: &Id, at: Point) -> bool {
        const EDGE: f32 = 36.0;
        const FASTEST: f32 = 28.0;
        let Some(room) = self.item(area).map(|item| item.rect) else {
            return false;
        };
        let above = room.y + EDGE - at.y;
        let below = at.y - (room.bottom() - EDGE);
        let by = if above > 0.0 {
            -(above / EDGE).min(1.0) * FASTEST
        } else if below > 0.0 {
            (below / EDGE).min(1.0) * FASTEST
        } else {
            return false;
        };
        let before = self.scrolled(area);
        self.scroll_by(area, by);
        self.scrolled(area) != before
    }

    /// The rectangle that selects, in the window.
    pub fn band(&self) -> Option<(Rect, Rect)> {
        let Some(Drag::Band { grid, from, to, .. }) = &self.drag else {
            return None;
        };
        let room = self.item(grid)?.rect;
        let down = self.scrolled(grid);
        let area = between(*from, *to);
        let area = rect(
            area.x + room.x,
            area.y + room.y - down,
            area.width,
            area.height,
        );
        Some((area, room))
    }

    /// What is being moved, and where the pointer is.
    pub fn carried(&self) -> Option<(&Id, &BTreeSet<u32>, Point)> {
        match &self.drag {
            Some(Drag::Cells {
                grid,
                keys,
                has_started: true,
                ..
            }) => Some((grid, keys, self.pointer)),
            _ => None,
        }
    }

    /// The line where what is dragged would go, in the window, and the room of its grid.
    pub fn drop_mark(&self) -> Option<(Rect, Rect)> {
        let (grid, gap) = match (&self.drag, &self.dropping) {
            (
                Some(Drag::Cells {
                    grid,
                    gap: Some(gap),
                    has_started: true,
                    ..
                }),
                _,
            ) => (grid, *gap),
            (_, Some((grid, gap))) => (grid, *gap),
            _ => return None,
        };
        let item = self.item(grid)?;
        let mark = item.plan?.mark(gap);
        let room = item.rect;
        let y = mark.y + room.y - self.scrolled(grid);
        let mark = rect(mark.x + room.x, y, mark.width, mark.height);
        Some((mark, room))
    }

    /// Something from another program is over the window, or no longer. Gives its position in
    /// the grid under it.
    pub fn drop_over(&mut self, at: Option<Point>) -> Option<usize> {
        if let Some(at) = at
            && let Some((grid, _)) = self.grid_at(at)
        {
            self.scroll_near_edge(&grid, at);
        }
        let place = at.and_then(|at| {
            let (grid, inside) = self.grid_at(at)?;
            Some((grid.clone(), self.item(&grid)?.plan?.gap(inside)))
        });
        if place != self.dropping {
            self.dropping = place;
            self.redraw = true;
        }
        self.dropping.as_ref().map(|(_, gap)| gap.position)
    }

    /// The grid at a point, and the point in its content.
    fn grid_at(&self, at: Point) -> Option<(Id, Point)> {
        let item = self.items.iter().rev().find(|item| {
            !item.is_covered
                && item.is_at(at)
                && item
                    .element()
                    .is_some_and(|element| element.as_grid().is_some())
        })?;
        let id = item.element()?.id().clone();
        let inside = self.in_content(&id, at)?;
        Some((id, inside))
    }

    fn in_content(&self, area: &Id, at: Point) -> Option<Point> {
        let room = self.item(area)?.rect;
        Some(point(at.x - room.x, at.y - room.y + self.scrolled(area)))
    }

    fn choose_in_band(&mut self, grid: &Id) {
        let Some(Drag::Band {
            from, to, before, ..
        }) = &self.drag
        else {
            return;
        };
        let (area, mut chosen) = (between(*from, *to), before.clone());
        let Some(item) = self.item(grid) else { return };
        let (Some(plan), Some(content)) = (item.plan, item.element().and_then(Element::as_grid))
        else {
            return;
        };
        chosen.extend(plan.touched(area).filter_map(|at| content.keys.at(at)));
        if chosen != *content.selected {
            self.choose(grid, chosen);
        }
    }
}

/// The rectangle with these corners.
fn between(a: Point, b: Point) -> Rect {
    rect(
        a.x.min(b.x),
        a.y.min(b.y),
        (a.x - b.x).abs(),
        (a.y - b.y).abs(),
    )
}
