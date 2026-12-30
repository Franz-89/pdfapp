//! What the mouse does: pressing and letting go. What happens in between is in `dragging`.

use std::collections::BTreeSet;

use super::dragging::Drag;
use super::{ScrollBar, View};
use crate::ui::app::{Event, Held, MenuPlace, Moved, Pen, Sweep};
use crate::ui::element::{Content, Element, Id, Role};
use crate::ui::geometry::{Point, Rect, point};
use crate::ui::grid::{Dragging, Sheets};
use crate::ui::layout::Item;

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
    fn at(&self, at: Point) -> Option<&(Id, Rect)> {
        let mut places = self.places.iter().rev();
        places.find(|(_, place)| place.contains(at))
    }

    fn id_at(&self, at: Point) -> Option<&Id> {
        self.at(at).map(|(id, _)| id)
    }

    fn place_at(&self, at: Point) -> Option<Rect> {
        self.at(at).map(|(_, place)| *place)
    }
}

impl View {
    /// The control at a point: texts and containers do not answer the pointer.
    fn control_at(&self, at: Point) -> Option<&Element> {
        let item = self.item(self.element_at(at)?)?;
        let element = item.element()?;
        // Between two sheets there is some room that belongs to nobody.
        let is_beside = element.id().as_cell().is_some() && !item.rect.inset(4.0).contains(at);
        let is_board = element.as_board().is_some();
        (element.is_control() && element.is_enabled() && !is_beside && !is_board).then_some(element)
    }

    /// A sheet to draw on.
    pub fn pad_at(&self, at: Point) -> Option<&Id> {
        let id = self.element_at(at)?;
        let element = self.element(id)?;
        matches!(element.content(), Content::Pad { .. }).then_some(id)
    }

    /// The same point, from the corner of the sheet.
    pub(super) fn on_pad(&self, pad: &Id, at: Point) -> Option<Point> {
        let place = self.item(pad)?.rect;
        Some(point(at.x - place.x, at.y - place.y))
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

    /// What is under the pointer moves without the person pressing anything on it, such as when it
    /// scrolls: the last press says nothing of what is there now.
    pub fn forget_press(&mut self) {
        self.before = None;
    }

    /// The window has moved under a mouse that lies still: nobody is using it.
    pub fn moved_under_pointer(&mut self, at: Point) {
        if self.is_for_holder() {
            self.pointer = at;
        }
    }

    pub fn pointer_moved(&mut self, at: Point, held: Held) {
        if self.is_for_holder() {
            self.move_pointer(at, held);
        }
    }

    /// The same, for what is known to be for us.
    pub(super) fn move_pointer(&mut self, at: Point, held: Held) {
        // Windows says it also when something has appeared under a pointer that is still.
        self.is_pointing |= at != self.pointer;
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
        self.hover_board(at);
        if hover != self.hover || bar != self.bar_hover {
            (self.hover, self.bar_hover) = (hover, bar);
            self.redraw = true;
        }
    }

    /// Where the pointer was last.
    pub fn last_pointer(&self) -> Point {
        self.pointer
    }

    /// To be read by who looks for a click that did nothing.
    #[cfg(debug_assertions)]
    pub fn pointer_state(&self) -> String {
        let before = self.before.as_ref();
        let before = before.map(|before| (before.at, before.id_at(before.at)));
        format!(
            "pressed {:?}, under it {:?}, the last press {before:?}",
            self.pressed, self.hover
        )
    }

    pub fn pointer_left(&mut self) {
        if !self.is_for_holder() {
            return;
        }
        self.leave_board();
        if self.hover.take().is_some() | self.bar_hover.take().is_some() {
            self.redraw = true;
        }
    }

    /// The element under the pointer, and where the pointer is.
    pub fn hovered(&self) -> Option<&Id> {
        let is_free = self.pressed.is_none() && self.is_pointing;
        self.hover.as_ref().filter(|_| is_free)
    }

    pub fn pointer_down(&mut self, at: Point, held: Held) {
        if !self.takes_hold() {
            return;
        }
        self.count_click(at, false);
        self.press(at, held);
    }

    fn press(&mut self, at: Point, held: Held) {
        self.move_pointer(at, held);
        self.is_pointing = true;
        // Who clicks has seen where.
        self.rested();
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
        if self.press_board(at) {
            return;
        }
        if let Some(pad) = self.pad_at(at).cloned() {
            if let Some(at) = self.on_pad(&pad, at) {
                self.events.push(Event::Pen(pad.clone(), Pen::Down(at)));
            }
            self.drag = Some(Drag::Pad(pad));
            return;
        }
        let Some(element) = self.control_at(at) else {
            self.press_beside(at, held);
            return;
        };
        let (id, is_aside, is_shy) = (element.id().clone(), element.is_aside, element.is_shy);
        let is_slider = element.as_slider().is_some();
        if self.place_in_grid(&id).is_some() {
            self.press_cell(&id, at, held);
            return;
        }
        let board = self.board().filter(|_| is_shy).cloned();
        if board.is_some() {
            self.move_focus(board, false);
        } else if !is_aside {
            self.move_focus(Some(id.clone()), false);
        }
        self.redraw = true;
        if is_slider {
            self.drag = Some(Drag::Slider(id));
            self.drag_on();
            return;
        }
        self.pressed = Some((id, false));
    }

    fn remember(&mut self, at: Point) {
        // What is on a board moves under the pointer, because of the pointer.
        let is_there =
            |item: &&Item| !item.is_covered && !item.element().is_some_and(Element::is_on_board);
        let items = self.items.iter().filter(is_there);
        let places = items.filter_map(|item| Some((item.element()?.id().clone(), item.visible())));
        self.before = Some(Before {
            at,
            places: places.collect(),
        });
    }

    /// Something else has taken the place of what was pressed the last time. Only of that: who
    /// goes quickly to another thing, also a near one that has just come, wants it.
    fn is_replaced_at(&self, at: Point) -> bool {
        let Some(before) = &self.before else {
            return false;
        };
        let far = (at.x - before.at.x).abs().max((at.y - before.at.y).abs());
        let is_there = before
            .place_at(before.at)
            .is_some_and(|place| place.contains(at));
        far <= SHAKE
            && is_there
            && self.bar_at(at).is_none()
            && self.thing_at(at) != before.id_at(at)
    }

    /// The element at a point, and the board for what is on it.
    fn thing_at(&self, at: Point) -> Option<&Id> {
        match self.board_at(at) {
            Some(_) => self.board(),
            None => self.element_at(at),
        }
    }

    /// The button goes down again before the person can have seen what the last time has done:
    /// pressed twice, or three times, on "Start", it must not reach "Stop". What was there
    /// already is used as always.
    pub fn pointer_again(&mut self, at: Point, held: Held) {
        if !self.takes_hold() {
            return;
        }
        if self.is_replaced_at(at) {
            self.move_pointer(at, held);
        } else {
            self.count_click(at, true);
            self.press(at, held);
        }
    }

    /// A page has nothing to open: the second click may be the start of moving it.
    fn opens(&self, id: &Id) -> bool {
        let grid = self
            .place_in_grid(id)
            .and_then(|(grid, _)| self.grid(&grid));
        grid.is_some_and(|grid| matches!(grid.sheets, Sheets::Fit { .. }))
    }

    /// As [`pointer_again`](Self::pointer_again), and Windows says that it is a double click.
    pub fn pointer_twice(&mut self, at: Point, held: Held) {
        if !self.takes_hold() {
            return;
        }
        let cell = self.element_at(at).filter(|id| {
            let first = self
                .before
                .as_ref()
                .and_then(|before| before.id_at(before.at));
            first == Some(id) && held == Held::default() && self.opens(id)
        });
        match cell.cloned() {
            Some(id) => self.events.push(Event::Opened(id)),
            None => self.pointer_again(at, held),
        }
    }

    /// The other button, which opens a menu.
    pub fn menu_at(&mut self, at: Point) {
        if self.is_dragging() || self.menu_on_board(at) {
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
        let is_shy = self.element(&grid).is_some_and(|grid| grid.is_shy);
        let board = self.board().filter(|_| is_shy).cloned();
        self.move_focus(board.or_else(|| Some(id.clone())), false);
        if held.shift {
            self.choose_until(&grid, key, held.ctrl);
            return;
        }
        self.anchors.insert(grid.clone(), key);
        let (plain_selects, sweeps) = self.grid(&grid).map_or((true, false), |grid| {
            (grid.plain_selects, grid.dragging == Dragging::Selects)
        });
        // Pressing one of many may be the start of moving them all: choosing only this one, or
        // taking it away, waits for the button to go up.
        let is_chosen = chosen.contains(&key);
        let original = chosen.clone();
        let mut keys = chosen;
        let mut click = None;
        match (held.ctrl, is_chosen) {
            (false, _) if !plain_selects => {}
            (true, true) => {
                let others = keys.iter().copied().filter(|other| *other != key);
                click = Some(others.collect());
            }
            (false, true) => click = Some([key].into()),
            (is_added, false) => {
                if !is_added {
                    keys.clear();
                }
                keys.insert(key);
                if sweeps {
                    // It may be the beginning of a rectangle.
                    self.sweep(&grid, keys.clone());
                } else {
                    self.choose(&grid, keys.clone());
                }
            }
        }
        self.drag = Some(Drag::Cells {
            grid,
            keys,
            key,
            sheet: None,
            click,
            original,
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
        let original = self.chosen_of(&grid);
        let before = if held.ctrl || held.shift {
            original.clone()
        } else {
            if self.grid(&grid).is_some_and(|grid| grid.plain_selects) {
                self.sweep(&grid, BTreeSet::new());
            }
            BTreeSet::new()
        };
        self.drag = Some(Drag::Band {
            grid,
            from,
            to: from,
            before,
            original,
        });
    }

    pub(super) fn sweep(&mut self, grid: &Id, keys: BTreeSet<u32>) {
        if self.grid(grid).is_some_and(|grid| *grid.selected != keys) {
            let goes = Sweep::Goes(keys);
            self.events.push(Event::Swept(grid.clone(), goes));
        }
    }

    pub fn pointer_up(&mut self, at: Point, held: Held) {
        if !self.is_for_holder() {
            return;
        }
        (self.pointer, self.held) = (at, held);
        let is_copy = self.carried().is_some_and(|carried| carried.is_copy);
        if self.is_dragging() {
            // Who has dragged something knows that another is there now: taking it at once is on
            // purpose, and not a click too many.
            self.before = None;
        }
        match self.drag.take() {
            Some(Drag::Cells {
                grid,
                keys,
                click,
                has_started,
                gap,
                ..
            }) => {
                self.redraw = true;
                match (gap, click) {
                    (Some(gap), _) if has_started => {
                        let to = gap.position;
                        let moved = Moved { keys, to, is_copy };
                        self.events.push(Event::Moved(grid, moved));
                    }
                    (None, _) if has_started => {}
                    (_, Some(chosen)) => self.choose(&grid, chosen),
                    // A click where a rectangle could have started is over too.
                    _ => self.events.push(Event::Swept(grid, Sweep::Ends)),
                }
                self.move_pointer(at, held);
                return;
            }
            Some(Drag::Pad(pad)) => {
                self.events.push(Event::Pen(pad, Pen::Up));
                self.pointer_moved(at, held);
                return;
            }
            Some(Drag::Board) => {
                self.release_board(at);
                self.move_pointer(at, held);
                return;
            }
            Some(drag) => {
                if let Drag::Band { grid, .. } = drag {
                    self.events.push(Event::Swept(grid, Sweep::Ends));
                }
                self.redraw = true;
                self.move_pointer(at, held);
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
}
