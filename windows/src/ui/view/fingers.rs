//! Fingers and a pen on the large pages. One finger does what the mouse does; two scroll and make
//! the pages larger; one that stays still opens the menu, and one that comes twice makes the page
//! larger. Elsewhere in the window Windows makes a
//! mouse of them.

use super::View;
use super::dragging::Drag;
use crate::ui::app::{Event, Held};
use crate::ui::board::{Hand, on_board};
use crate::ui::geometry::{Point, point};

/// How far a finger that is still can move.
const SHAKE: f32 = 10.0;

#[derive(Default)]
pub(super) struct Fingers {
    /// By their number, which Windows gives, and where they are now.
    down: Vec<(u32, Point)>,
    /// Those that came while something else was going on: they do nothing until they go.
    others: Vec<u32>,
    /// What is down is a pen: a hand that lies beside it is not a second finger.
    is_pen: bool,
    /// Where the last one came down.
    last: Point,
    doing: Doing,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Doing {
    /// Nothing, until all of them are up.
    #[default]
    Nothing,
    One {
        start: Point,
        has_moved: bool,
    },
    Two,
}

/// The middle of two fingers, and how far they are from each other.
fn between(one: Point, other: Point) -> (Point, f32) {
    let middle = point((one.x + other.x) / 2.0, (one.y + other.y) / 2.0);
    (middle, (one.x - other.x).hypot(one.y - other.y))
}

impl View {
    /// A finger or a pen comes down. False when it is not for the board. `is_soon` is less than a
    /// double click after the last one. A pen writes and points as a mouse does.
    pub fn finger_down(
        &mut self,
        number: u32,
        at: Point,
        held: Held,
        (is_soon, is_pen): (bool, bool),
    ) -> bool {
        let is_for_us = self.board_at(at).is_some() || self.pad_at(at).is_some();
        if self.fingers.down.is_empty() && !is_for_us {
            return false;
        }
        self.with_fingers(|view| view.finger_comes(number, at, held, (is_soon, is_pen)));
        true
    }

    fn finger_comes(
        &mut self,
        number: u32,
        at: Point,
        held: Held,
        (is_soon, is_pen): (bool, bool),
    ) {
        // Two fingers are one thing. A pen and a finger are not, nor a finger and a mouse.
        let is_first = self.fingers.down.is_empty();
        let is_another = !is_first && (is_pen || self.fingers.is_pen);
        if is_another || self.is_of_another() {
            self.fingers.others.push(number);
            return;
        }
        if is_first {
            self.fingers.is_pen = is_pen;
            let last = std::mem::replace(&mut self.fingers.last, at);
            let is_near = (at.x - last.x).abs().max((at.y - last.y).abs()) <= 2.0 * SHAKE;
            if is_soon && is_near && !is_pen {
                self.tap_again(at, held);
            } else if is_soon {
                self.pointer_again(at, held);
            } else {
                self.pointer_down(at, held);
            }
            self.fingers.doing = Doing::One {
                start: at,
                has_moved: false,
            };
        } else if self.fingers.down.len() == 1 && self.fingers.doing != Doing::Nothing {
            // What the first one was doing was only the start of this.
            self.pointer_cancelled();
            self.fingers.doing = Doing::Two;
        } else {
            self.pointer_cancelled();
            self.fingers.doing = Doing::Nothing;
        }
        self.fingers.down.push((number, at));
    }

    pub fn has_fingers(&self) -> bool {
        !self.fingers.down.is_empty()
    }

    /// False when it is not one of those that came down on the board.
    pub fn finger_moved(&mut self, number: u32, at: Point, held: Held) -> bool {
        self.fingers.others.contains(&number)
            || self.with_fingers(|view| view.finger_goes_on(number, at, held))
    }

    fn finger_goes_on(&mut self, number: u32, at: Point, held: Held) -> bool {
        let before = self.fingers.down.clone();
        let Some(finger) = self.fingers.down.iter_mut().find(|(one, _)| *one == number) else {
            return false;
        };
        finger.1 = at;
        match &mut self.fingers.doing {
            Doing::Nothing => {}
            Doing::One { start, has_moved } => {
                let far = (at.x - start.x).abs().max((at.y - start.y).abs());
                *has_moved |= far > SHAKE;
                self.pointer_moved(at, held);
            }
            Doing::Two => {
                let (then, was) = between(before[0].1, before[1].1);
                let (now, is) = between(self.fingers.down[0].1, self.fingers.down[1].1);
                if let Some(place) = self.board_place() {
                    // The page follows the fingers.
                    self.events.push(Event::Board(Hand::Pinch {
                        factor: f64::from(is.max(1.0) / was.max(1.0)),
                        at: on_board(then, place),
                        x: f64::from(then.x - now.x),
                        y: f64::from(then.y - now.y),
                    }));
                }
            }
        }
        true
    }

    /// The same.
    pub fn finger_up(&mut self, number: u32, at: Point, held: Held) -> bool {
        let others = self.fingers.others.len();
        self.fingers.others.retain(|one| *one != number);
        if self.fingers.others.len() != others {
            return true;
        }
        if !self.fingers.down.iter().any(|(one, _)| *one == number) {
            return false;
        }
        if let Doing::One { .. } = self.fingers.doing {
            // Before it is forgotten: what it holds is still its own.
            self.with_fingers(|view| view.pointer_up(at, held));
        }
        self.fingers.down.retain(|(one, _)| *one != number);
        // The one that is left does not begin anything.
        self.fingers.doing = Doing::Nothing;
        true
    }

    /// It is no longer there, and nobody has said that it went up: it did where it was last.
    pub fn finger_gone(&mut self, number: u32, held: Held) -> bool {
        let last = self.fingers.down.iter().find(|(one, _)| *one == number);
        let is_other = self.fingers.others.contains(&number);
        let last = last.map(|(_, at)| *at);
        let last = last.or(is_other.then_some(self.pointer));
        last.is_some_and(|at| self.finger_up(number, at, held))
    }

    /// Windows has taken them all, such as when another window comes.
    pub fn fingers_lost(&mut self) {
        self.fingers.others.clear();
        if !std::mem::take(&mut self.fingers.down).is_empty() {
            self.pointer_cancelled();
        }
        self.fingers.doing = Doing::Nothing;
    }

    /// There is a finger that has not moved: it may open the menu if it stays.
    pub fn is_finger_still(&self) -> bool {
        // On a sheet to sign on it only stays still.
        if !matches!(self.drag, Some(Drag::Board)) {
            return false;
        }
        matches!(
            self.fingers.doing,
            Doing::One {
                has_moved: false,
                ..
            }
        )
    }

    /// It has stayed for long enough.
    pub fn finger_stays(&mut self) {
        if let Doing::One {
            start,
            has_moved: false,
        } = self.fingers.doing
        {
            self.pointer_cancelled();
            self.fingers.doing = Doing::Nothing;
            self.menu_at(start);
        }
    }
}
