//! The large pages in the window: what the pointer does there goes to the app as a [`Hand`], and
//! what the app shows there is kept here until the next time.

use std::mem::take;

use pdfapp_desk::editor::{Modifiers, Pointer};

use super::dragging::Drag;
use super::scrolling::until_visible;
use super::{Change, ScrollBar, View};
use crate::ui::app::{Event, Held};
use crate::ui::board::{Hand, Seen, on_board};
use crate::ui::element::{Content, Element, Id};
use crate::ui::geometry::{Point, Rect, rect};
use crate::ui::layout::Item;
use crate::ui::layout::metrics::SCROLL_BAR;

/// How far a hand that clicks twice can move.
const STILL: f32 = 4.0;
/// How far a step of the arrows of an assistive program goes.
const LINE: f64 = 48.0;

/// How many times in a row the button has gone down.
#[derive(Clone, Copy, Default)]
pub(super) struct Clicks {
    count: u32,
    at: Point,
}

/// A direction in which a board scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Down,
    Across,
}

pub fn modifiers(held: Held) -> Modifiers {
    Modifiers {
        shift: held.shift,
        primary: held.ctrl,
        alt: held.alt,
    }
}

impl View {
    fn board_item(&self) -> Option<&Item> {
        let is_board = |item: &&Item| item.element().is_some_and(|e| e.as_board().is_some());
        self.items.iter().find(is_board)
    }

    pub fn board(&self) -> Option<&Id> {
        Some(self.board_item()?.element()?.id())
    }

    /// How many pixels of the screen are in a point.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = Some(scale);
    }

    /// Where the board is, on whole pixels.
    pub fn board_place(&self) -> Option<Rect> {
        Some(self.board_item()?.rect)
    }

    /// The pages are drawn from a whole pixel on, whatever is above them, and what is on them has to be told
    /// where it is drawn.
    pub(super) fn put_board_on_pixels(&self, items: &mut [Item]) {
        let is_board = |item: &Item| item.element().is_some_and(|e| e.as_board().is_some());
        let Some(index) = items.iter().position(is_board) else {
            return;
        };
        let place = items[index].rect;
        let on_pixels = place.snapped(self.scale.unwrap_or(1.0));
        let (across, down) = (on_pixels.x - place.x, on_pixels.y - place.y);
        items[index].rect = on_pixels;
        let end = items[index].end;
        for item in &mut items[index + 1..end] {
            for place in [&mut item.rect, &mut item.clip] {
                place.x += across;
                place.y += down;
            }
            item.clip = item.clip.intersect(&on_pixels);
        }
    }

    pub fn has_keyboard_on_board(&self) -> bool {
        self.focus.is_some() && self.focus.as_ref() == self.board()
    }

    /// Where the keyboard is, for who listens: on a board it is on a thing of it.
    pub fn told_focus(&self) -> Option<&Id> {
        let focus = self.focus.as_ref()?;
        let board = self.element(focus).and_then(Element::as_board);
        board
            .and_then(|board| board.current.as_ref())
            .filter(|current| self.index(current).is_some())
            .or(Some(focus))
    }

    /// The board, where it answers to the pointer: not under something above it, nor under a
    /// button that is on it.
    pub(super) fn board_at(&self, at: Point) -> Option<Rect> {
        let mut item = self.item(self.element_at(at)?)?;
        while let Some(element) = item.element() {
            if element.as_board().is_some() {
                return self.board_place();
            }
            if element.is_control() {
                break;
            }
            item = &self.items[item.parent?];
        }
        None
    }

    /// The pages are under the pointer, and not one of their bars.
    pub fn is_over_board(&self, at: Point) -> bool {
        matches!(self.drag, Some(Drag::Board))
            || self.drag.is_none() && self.board_at(at).is_some() && self.board_bar_at(at).is_none()
    }

    // What is seen on it.

    /// What is on the board now. What changes is to be drawn again: see
    /// [`take_damage`](Self::take_damage).
    pub fn see(&mut self, seen: Option<Seen>) {
        let place = self.board_place().filter(|place| !place.is_empty());
        if let (Some(place), Some(seen)) = (place, &seen) {
            let before = self.seen.as_ref();
            self.damage.extend(seen.changes_from(before, place));
            let has_moved = before.is_some_and(|before| {
                (before.scroll, before.content) != (seen.scroll, seen.content)
            });
            if let Some(board) = self.board().filter(|_| has_moved).cloned() {
                self.changes.push(Change::Scrolled(board));
            }
        }
        self.seen = seen;
    }

    pub fn seen(&self) -> Option<&Seen> {
        self.seen.as_ref()
    }

    /// The parts of the window to draw again, when it is not all of it.
    pub fn take_damage(&mut self) -> Vec<Rect> {
        take(&mut self.damage)
    }

    /// How far it is scrolled, how far it can be, and how much of it is seen.
    pub fn board_scroll(&self, along: Along) -> (f32, f32, f32) {
        let (Some(seen), Some(place)) = (&self.seen, self.board_place()) else {
            return (0.0, 0.0, 0.0);
        };
        let (now, content, room) = match along {
            Along::Down => (seen.scroll.1, seen.content.1, place.height),
            Along::Across => (seen.scroll.0, seen.content.0, place.width),
        };
        // Less than a point is only a matter of rounding.
        let range = if content - room < 1.0 {
            0.0
        } else {
            content - room
        };
        (now, range, room)
    }

    /// The bars that are there, and whether the pointer is on them.
    pub fn board_bars(&self) -> Vec<(Along, ScrollBar, bool)> {
        const LEAST: f32 = 32.0;
        let Some(place) = self.board_place() else {
            return Vec::new();
        };
        let bar = |along: Along| {
            let (now, range, room) = self.board_scroll(along);
            if range <= 0.0 {
                return None;
            }
            // They leave the corner free, where they would meet.
            let length = (room - 4.0 - SCROLL_BAR).max(0.0);
            let thumb = (length * room / (room + range)).max(LEAST).min(length);
            let start = 2.0 + (length - thumb) * (now / range).clamp(0.0, 1.0);
            let on = |from: f32, length: f32| match along {
                Along::Down => rect(
                    place.right() - SCROLL_BAR,
                    place.y + from,
                    SCROLL_BAR,
                    length,
                ),
                Along::Across => rect(
                    place.x + from,
                    place.bottom() - SCROLL_BAR,
                    length,
                    SCROLL_BAR,
                ),
            };
            let bar = ScrollBar {
                track: on(2.0, length),
                thumb: on(start, thumb),
            };
            let is_dragged =
                matches!(self.drag, Some(Drag::BoardBar { along: other, .. }) if other == along);
            let is_active = self.board_bar_hover == Some(along) || is_dragged;
            Some((along, bar, is_active))
        };
        [Along::Down, Along::Across]
            .into_iter()
            .filter_map(bar)
            .collect()
    }

    fn board_bar_at(&self, at: Point) -> Option<(Along, ScrollBar)> {
        self.board_at(at)?;
        let bars = self.board_bars().into_iter();
        let mut there = bars.filter(|(_, bar, _)| bar.track.contains(at));
        there.next().map(|(along, bar, _)| (along, bar))
    }

    // The pointer.

    fn hand(&mut self, hand: Hand) {
        self.events.push(Event::Board(hand));
    }

    fn pointer_on(&self, place: Rect, at: Point, clicks: u32) -> Pointer {
        Pointer {
            at: on_board(at, place),
            held: modifiers(self.held),
            clicks,
        }
    }

    /// Before the button goes down: how many times in a row. `is_soon` is less than a double click
    /// after the last one.
    pub(super) fn count_click(&mut self, at: Point, is_soon: bool) {
        let Clicks { count, at: before } = self.clicks;
        let far = (at.x - before.x).abs().max((at.y - before.y).abs());
        let is_next = is_soon && far <= STILL;
        self.clicks = Clicks {
            count: if is_next { count + 1 } else { 1 },
            at,
        };
    }

    /// Returns whether the board has taken it.
    pub(super) fn press_board(&mut self, at: Point) -> bool {
        let Some(place) = self.board_at(at) else {
            return false;
        };
        if let Some(board) = self.board().cloned() {
            self.move_focus(Some(board), false);
        }
        if let Some((along, bar)) = self.board_bar_at(at) {
            let (at, start, end) = match along {
                Along::Down => (at.y, bar.thumb.y, bar.thumb.bottom()),
                Along::Across => (at.x, bar.thumb.x, bar.thumb.right()),
            };
            if (start..end).contains(&at) {
                let grip = at - start;
                self.drag = Some(Drag::BoardBar { along, grip });
                self.damage_bars();
            } else {
                let (_, _, room) = self.board_scroll(along);
                let page = room * if at < start { -0.9 } else { 0.9 };
                self.scroll_board(along, f64::from(page));
            }
            return true;
        }
        let pointer = self.pointer_on(place, at, self.clicks.count);
        self.hand(Hand::Press(pointer));
        self.drag = Some(Drag::Board);
        true
    }

    /// A finger that comes again in the same place.
    pub(super) fn tap_again(&mut self, at: Point, held: Held) {
        let before = self.events.len();
        self.pointer_again(at, held);
        if let Some(Event::Board(hand)) = self.events[before..].last_mut()
            && let Hand::Press(pointer) = *hand
        {
            // A finger is never as still as a mouse.
            let clicks = pointer.clicks.max(2);
            *hand = Hand::SecondTap(Pointer { clicks, ..pointer });
        }
    }

    /// While the button is down.
    pub(super) fn drag_on_board(&mut self, at: Point) {
        let Some(place) = self.board_place() else {
            return;
        };
        match self.drag {
            Some(Drag::Board) => {
                let pointer = self.pointer_on(place, at, 1);
                // Those that nobody has seen yet go together: they are drawn once.
                if let Some(Event::Traced(places)) = self.events.last_mut() {
                    places.push(pointer);
                } else {
                    self.events.push(Event::Traced(vec![pointer]));
                }
            }
            Some(Drag::BoardBar { along, grip }) => {
                let bars = self.board_bars();
                let Some((_, bar, _)) = bars.iter().find(|(other, ..)| *other == along) else {
                    return;
                };
                let (now, range, _) = self.board_scroll(along);
                let (from, room, at) = match along {
                    Along::Down => (bar.track.y, bar.track.height - bar.thumb.height, at.y),
                    Along::Across => (bar.track.x, bar.track.width - bar.thumb.width, at.x),
                };
                if room > 0.0 {
                    let to = ((at - grip - from) / room).clamp(0.0, 1.0) * range;
                    self.scroll_board(along, f64::from(to - now));
                }
            }
            _ => {}
        }
    }

    pub(super) fn release_board(&mut self, at: Point) {
        if let Some(place) = self.board_place() {
            let pointer = self.pointer_on(place, at, 1);
            self.hand(Hand::Release(pointer));
        }
    }

    /// The board, or a bar of it, no longer has the pointer: nothing is left of what went on.
    pub(super) fn give_up_board(&mut self) {
        self.hand(Hand::GiveUp);
    }

    /// A line is being drawn on a sheet of its own.
    pub fn is_on_pad(&self) -> bool {
        matches!(self.drag, Some(Drag::Pad(_)))
    }

    /// Something is dragged on the board: time to call it at every frame.
    pub fn is_on_board(&self) -> bool {
        matches!(self.drag, Some(Drag::Board))
    }

    /// Time passes, with the button down: near the edge of the board, and out of it, it scrolls. How near
    /// is for the editor to say.
    pub(super) fn wait_on_board(&mut self, has_other_keys: bool) {
        let at = self.pointer;
        if has_other_keys {
            self.drag_on_board(at);
        }
        self.hand(Hand::Wait);
    }

    pub(super) fn hover_board(&mut self, at: Point) {
        let bar = self.board_bar_at(at).map(|(along, _)| along);
        if self.board_bar_hover != bar {
            self.board_bar_hover = bar;
            self.damage_bars();
        }
    }

    pub(super) fn leave_board(&mut self) {
        if self.board_bar_hover.take().is_some() {
            self.damage_bars();
        }
    }

    fn damage_bars(&mut self) {
        let bars = self.board_bars();
        self.damage.extend(bars.iter().map(|(_, bar, _)| bar.track));
    }

    /// The wheel, or two fingers on a touchpad. False when it is not over the board.
    pub fn wheel_on_board(&mut self, at: Point, x: f32, y: f32, held: Held) -> bool {
        let Some(place) = self.board_at(at) else {
            return false;
        };
        self.forget_press();
        self.hand(Hand::Wheel {
            x: f64::from(x),
            y: f64::from(y),
            at: on_board(at, place),
            held,
        });
        true
    }

    /// The other button, or a finger that stays. False when it is not over the board.
    pub(super) fn menu_on_board(&mut self, at: Point) -> bool {
        let Some(place) = self.board_at(at) else {
            return false;
        };
        if let Some(board) = self.board().cloned() {
            self.move_focus(Some(board), false);
        }
        self.hand(Hand::Menu(on_board(at, place)));
        true
    }

    // For assistive programs.

    pub fn scroll_board(&mut self, along: Along, by: f64) {
        let Some(seen) = &self.seen else {
            return;
        };
        let (x, y) = (f64::from(seen.scroll.0), f64::from(seen.scroll.1));
        self.hand(match along {
            Along::Down => Hand::ScrollTo(x, y + by),
            Along::Across => Hand::ScrollTo(x + by, y),
        });
    }

    /// By a step, or by as much as is seen.
    pub fn step_board(&mut self, along: Along, is_page: bool, is_back: bool) {
        let (_, _, room) = self.board_scroll(along);
        let by = if is_page { f64::from(room) * 0.9 } else { LINE };
        self.scroll_board(along, if is_back { -by } else { by });
    }

    /// Scrolls until something on the board can be seen.
    pub(super) fn show_on_board(&mut self, id: &Id) {
        let (Some(room), Some(item)) = (self.board_place(), self.item(id)) else {
            return;
        };
        let place = item.rect;
        let turned = |place: Rect| rect(place.y, place.x, place.height, place.width);
        let down = until_visible(room, place, 8.0);
        let across = until_visible(turned(room), turned(place), 8.0);
        if let Some(seen) = &self.seen
            && (down, across) != (0.0, 0.0)
        {
            let (x, y) = seen.scroll;
            self.hand(Hand::ScrollTo(f64::from(x + across), f64::from(y + down)));
        }
    }

    /// Something on the board, when the keyboard is wanted there.
    pub(super) fn reach_on_board(&mut self, id: &Id) -> bool {
        let is_object = self
            .element(id)
            .is_some_and(|element| matches!(element.content(), Content::Object { .. }));
        if is_object {
            if let Some(board) = self.board().cloned() {
                self.move_focus(Some(board), self.by_keyboard);
            }
            self.events.push(Event::Reached(id.clone()));
        }
        is_object
    }
}

/// Whether two layouts are drawn alike. What is on a board is drawn by the board.
pub(super) fn look_alike(one: &[Item], other: &[Item]) -> bool {
    let is_drawn = |item: &&Item| !item.element().is_some_and(Element::is_on_board);
    let mut others = other.iter().filter(is_drawn);
    let is_same = |item: &Item| {
        others.next().is_some_and(|other| {
            let boards = (
                item.element().and_then(Element::as_board),
                other.element().and_then(Element::as_board),
            );
            let has_same_look = match boards {
                (Some(one), Some(other)) => one.current.is_some() == other.current.is_some(),
                _ => item.drawn == other.drawn,
            };
            has_same_look
                && (item.rect, item.clip, item.is_covered)
                    == (other.rect, other.clip, other.is_covered)
                && (item.content_height, item.plan) == (other.content_height, other.plan)
        })
    };
    one.iter().filter(is_drawn).all(is_same) && others.next().is_none()
}
