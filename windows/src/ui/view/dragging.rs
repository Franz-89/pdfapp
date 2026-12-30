//! What goes on while the button of the mouse is down: a scroll bar, a slider, the things of a grid
//! that are moved, a rectangle that selects.

use std::collections::BTreeSet;

use super::{Along, View};
use crate::ui::app::{Event, Held, Pen, Sweep};
use crate::ui::element::{Element, Id, Sheet};
use crate::ui::geometry::{Point, Rect, point, rect};
use crate::ui::grid::{Dragging, Gap};

/// What goes on while the button is down.
pub(super) enum Drag {
    /// The bar of a scroll area.
    Bar {
        area: Id,
        /// From the top of the thumb to the pointer.
        grip: f32,
    },
    Slider(Id),
    /// What it does is known by the app.
    Board,
    /// A line on a sheet.
    Pad(Id),
    BoardBar {
        along: Along,
        grip: f32,
    },
    /// Some things of a grid. They move only when the pointer has gone far enough.
    Cells {
        grid: Id,
        keys: BTreeSet<u32>,
        /// The one under the pointer when the button went down.
        key: u32,
        /// How it looks, also once it has scrolled away.
        sheet: Option<Sheet>,
        /// What is selected if the button goes up before that.
        click: Option<BTreeSet<u32>>,
        /// What was selected before the button went down.
        original: BTreeSet<u32>,
        start: Point,
        has_started: bool,
        gap: Option<Gap>,
    },
    /// A rectangle that selects. The corners are in the content of the grid.
    Band {
        grid: Id,
        from: Point,
        to: Point,
        /// What stays selected besides what it touches.
        before: BTreeSet<u32>,
        /// What was selected before the button went down.
        original: BTreeSet<u32>,
    },
}

impl Drag {
    /// Where it goes on. `None` on the board, of which there is only one.
    pub fn area(&self) -> Option<&Id> {
        match self {
            Drag::Bar { area, .. } | Drag::Slider(area) | Drag::Pad(area) => Some(area),
            Drag::Cells { grid, .. } | Drag::Band { grid, .. } => Some(grid),
            Drag::Board | Drag::BoardBar { .. } => None,
        }
    }
}

/// What is being moved to another place of a grid.
pub struct Carried<'a> {
    pub grid: &'a Id,
    pub keys: &'a BTreeSet<u32>,
    /// The one that the person has taken, as it looked last.
    pub sheet: Option<&'a Sheet>,
    /// Where the pointer is.
    pub at: Point,
    /// Copies of them go.
    pub is_copy: bool,
}

/// How far the pointer goes before it is a drag and not a click.
const ENOUGH: f32 = 5.0;

impl View {
    /// The pointer has moved, or the grid under it.
    pub(super) fn drag_on(&mut self) {
        let at = self.pointer;
        if matches!(self.drag, Some(Drag::Board | Drag::BoardBar { .. })) {
            self.drag_on_board(at);
            return;
        }
        if let Some(Drag::Pad(pad)) = &self.drag {
            let pad = pad.clone();
            if let Some(at) = self.on_pad(&pad, at) {
                self.events.push(Event::Pen(pad, Pen::Moves(at)));
            }
            return;
        }
        let area = self.drag.as_ref().and_then(|drag| drag.area().cloned());
        let Some(inside) = area.and_then(|area| self.in_content(&area, at)) else {
            return;
        };
        self.start_band();
        self.look_at_carried();
        // What is let go outside its grid stays where it was.
        let is_inside = self.drag.as_ref().is_some_and(|drag| {
            let item = drag.area().and_then(|area| self.item(area));
            item.is_some_and(|item| item.is_at(at))
        });
        let mut chosen = None;
        match &mut self.drag {
            Some(Drag::Bar { area, grip }) => {
                let (area, grip) = (area.clone(), *grip);
                self.drag_to(&area, at.y - grip);
                return;
            }
            Some(Drag::Slider(id)) => {
                let id = id.clone();
                self.slide_to(&id, at.x);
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
                    && grid.dragging.moves()
                    && *has_started
                {
                    *gap = is_inside.then(|| plan.gap(inside));
                } else {
                    // What cannot go elsewhere stays where it is.
                    *has_started = false;
                }
            }
            Some(Drag::Band { grid, to, .. }) => {
                *to = inside;
                chosen = Some(grid.clone());
            }
            Some(Drag::Board | Drag::BoardBar { .. } | Drag::Pad(_)) | None => return,
        }
        self.redraw = true;
        if let Some(grid) = chosen {
            self.choose_in_band(&grid);
        }
    }

    /// Where things are only chosen, dragging one of them selects those that the pointer goes
    /// over.
    fn start_band(&mut self) {
        let Some(Drag::Cells {
            grid,
            start,
            original,
            ..
        }) = &self.drag
        else {
            return;
        };
        let (grid, start, at) = (grid.clone(), *start, self.pointer);
        let original = original.clone();
        let far = (at.x - start.x).abs().max((at.y - start.y).abs()) >= ENOUGH;
        let element = self.element(&grid).and_then(Element::as_grid);
        let selects = element.is_some_and(|grid| grid.dragging == Dragging::Selects);
        if let Some(from) = self.in_content(&grid, start).filter(|_| far && selects) {
            let before = if self.held.ctrl {
                self.chosen_of(&grid)
            } else {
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
    }

    /// While what was taken can be seen, how it looks: its picture may have just come.
    fn look_at_carried(&mut self) {
        let Some(Drag::Cells { grid, key, .. }) = &self.drag else {
            return;
        };
        let element = self.element(&Id::of_cell(grid, *key));
        let now = element.and_then(Element::as_sheet).cloned();
        if let (Some(Drag::Cells { sheet, .. }), Some(now)) = (&mut self.drag, now) {
            *sheet = Some(now);
        }
    }

    /// The button went up elsewhere, another window took the pointer, or the person gave up.
    pub fn pointer_cancelled(&mut self) -> bool {
        let drag = self.drag.take();
        if let Some(Drag::Band { grid, original, .. }) = &drag {
            let given_up = Sweep::GivenUp(original.clone());
            self.events.push(Event::Swept(grid.clone(), given_up));
        }
        if matches!(drag, Some(Drag::Board)) {
            self.give_up_board();
        }
        if let Some(Drag::Pad(pad)) = &drag {
            self.events.push(Event::Pen(pad.clone(), Pen::Up));
        }
        let was = drag.is_some() | self.pressed.take().is_some();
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
    pub fn drag_further(&mut self, held: Held) {
        let has_other_keys = std::mem::replace(&mut self.held, held) != held;
        if self.is_on_board() {
            self.wait_on_board(has_other_keys);
            return;
        }
        if has_other_keys {
            // With Ctrl what is dragged is copied.
            self.redraw = true;
        }
        let area = self.drag.as_ref().and_then(|drag| drag.area().cloned());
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

    pub fn carried(&self) -> Option<Carried<'_>> {
        let Some(Drag::Cells {
            grid,
            keys,
            sheet,
            has_started: true,
            ..
        }) = &self.drag
        else {
            return None;
        };
        let content = self.element(grid)?.as_grid()?;
        Some(Carried {
            grid,
            keys,
            sheet: sheet.as_ref(),
            at: self.pointer,
            is_copy: self.held.ctrl && content.dragging == Dragging::MovesOrCopies,
        })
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
    pub(super) fn grid_at(&self, at: Point) -> Option<(Id, Point)> {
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

    pub(super) fn in_content(&self, area: &Id, at: Point) -> Option<Point> {
        let room = self.item(area)?.rect;
        Some(point(at.x - room.x, at.y - room.y + self.scrolled(area)))
    }

    fn choose_in_band(&mut self, grid: &Id) {
        let Some(Drag::Band {
            from,
            to,
            before,
            original,
            ..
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
        if chosen.is_empty() && !content.plain_selects {
            chosen.clone_from(original);
        }
        self.sweep(grid, chosen);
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
