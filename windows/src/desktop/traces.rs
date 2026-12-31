//! Where the mouse has been between two messages: while the window is busy Windows makes one of many, and
//! a line drawn quickly would lose its shape.

use windows::Win32::Foundation::{LPARAM, POINT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GMMP_USE_DISPLAY_POINTS, GetMouseMovePointsEx, MOUSEMOVEPOINT,
};
use windows::Win32::UI::WindowsAndMessaging::GetMessageTime;

use pdfapp_desk::editor::Tool;

use super::Shell;
use super::messages::client_point;
use super::release::has_mark_of_finger;
use crate::ui::Point;

/// Where the mouse was at the last message, on the screen, and when.
#[derive(Clone, Copy, Default)]
pub struct Last {
    pub at: POINT,
    pub time: u32,
}

/// Those after the last message and before this one, `now`, from the oldest. Windows gives them from the
/// newest.
fn between(history: &[Last], last: Last, now: Last) -> Vec<POINT> {
    // The first is told by the message itself.
    let is_told = history.first().is_some_and(|first| first.at == now.at);
    let history = &history[usize::from(is_told)..];
    let is_new = |point: &Last| {
        // The clock goes round, and stands still for some milliseconds.
        let later = point.time.wrapping_sub(last.time) as i32;
        later > 0 || later == 0 && point.at != last.at
    };
    let end = history.iter().position(|point| !is_new(point));
    let new = &history[..end.unwrap_or(history.len())];
    // At the same place and at the same moment as before: nothing has moved, or it has gone around and
    // come back. Then the place is there once more, and what is between them is new.
    let is_same = now.at == last.at && now.time == last.time;
    if is_same && end.is_none_or(|end| history[end].at != last.at) {
        return Vec::new();
    }
    new.iter().rev().map(|point| point.at).collect()
}

impl Shell {
    /// Something is being drawn by hand: every place counts.
    fn draws_by_hand(&self) -> bool {
        let view = self.view.borrow();
        let app = self.app.borrow();
        let has_ink = || {
            app.editor()
                .is_some_and(|editor| editor.tool() == Tool::Ink)
        };
        view.is_on_pad() || view.is_on_board() && has_ink()
    }

    /// What comes before a press is not of the line.
    pub(super) fn mouse_is_pressed_at(&self, lparam: LPARAM) {
        let mut at = client_point(lparam);
        // SAFETY: a window of ours and a point. The time is only read.
        let time = unsafe {
            let _ = ClientToScreen(self.window(), &mut at);
            GetMessageTime() as u32
        };
        self.mouse_told.set(Last { at, time });
    }

    /// The places before that of the message in hand, which is at this point of the screen.
    pub(super) fn mouse_was_at(&self, now: POINT) -> Vec<Point> {
        // Windows keeps so many.
        const MOST: usize = 64;
        // SAFETY: only reads.
        let time = unsafe { GetMessageTime() } as u32;
        let last = self.mouse_told.replace(Last { at: now, time });
        if !self.draws_by_hand() {
            return Vec::new();
        }
        let size = size_of::<MOUSEMOVEPOINT>() as u32;
        // On a screen to the left of the first one the numbers are below zero, and have 16 bits here.
        let start = MOUSEMOVEPOINT {
            x: now.x & 0xFFFF,
            y: now.y & 0xFFFF,
            time,
            ..Default::default()
        };
        let mut history = [MOUSEMOVEPOINT::default(); MOST];
        // SAFETY: there is room for as many as the list says.
        let count =
            unsafe { GetMouseMovePointsEx(size, &start, &mut history, GMMP_USE_DISPLAY_POINTS) };
        let history: Vec<Last> = history[..usize::try_from(count).unwrap_or(0).min(MOST)]
            .iter()
            // As with the messages: what Windows has made from a finger or a pen is not of this mouse.
            .filter(|point| !has_mark_of_finger(point.dwExtraInfo))
            .map(|point| Last {
                at: POINT {
                    x: i32::from(point.x as i16),
                    y: i32::from(point.y as i16),
                },
                time: point.time,
            })
            .collect();
        let places = between(&history, last, Last { at: now, time })
            .into_iter()
            .map(|mut at| {
                // SAFETY: a window of ours, and a point of the screen.
                let _ = unsafe { ScreenToClient(self.window(), &mut at) };
                self.logical(at)
            });
        places.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn last(x: i32, time: u32) -> Last {
        let at = POINT { x, y: 0 };
        Last { at, time }
    }

    #[test]
    fn only_what_is_new_is_added_and_from_the_oldest() {
        let of = |history: &[Last], before: Last| -> Vec<i32> {
            let places = between(history, before, last(9, 30));
            places.iter().map(|at| at.x).collect()
        };
        let history = [
            last(9, 30),
            last(7, 30),
            last(5, 20),
            last(3, 10),
            last(1, 10),
        ];
        assert_eq!(of(&history, last(3, 10)), [5, 7]);
        // What came before the press, and what was told, is not drawn again.
        assert_eq!(of(&history, last(5, 20)), [7]);
        assert_eq!(of(&history, last(9, 30)), [0; 0]);
        assert_eq!(of(&history[..1], last(3, 10)), [0; 0]);
        // Without that of the message, all of them are new.
        assert_eq!(of(&history[1..], last(3, 10)), [5, 7]);
        assert_eq!(of(&[], last(3, 10)), [0; 0]);
        // Around, and back to where it was pressed, before the clock has gone on.
        let around = [
            last(9, 30),
            last(7, 30),
            last(5, 30),
            last(9, 30),
            last(1, 30),
        ];
        assert_eq!(of(&around, last(9, 30)), [5, 7]);
        let pressed_later = [last(9, 30), last(7, 30), last(9, 25), last(1, 20)];
        assert_eq!(of(&pressed_later, last(9, 30)), [7]);
        // The clock has gone round.
        let round = [last(9, 5), last(7, 2), last(5, u32::MAX - 3)];
        let places = between(&round, last(5, u32::MAX - 3), last(9, 5));
        assert_eq!(places.iter().map(|at| at.x).collect::<Vec<_>>(), [7]);
    }
}
