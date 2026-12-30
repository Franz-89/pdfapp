//! Fingers and a pen on the large pages. For everything else Windows makes a mouse of them.

use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::Pointer::{
    GetPointerInfo, GetPointerInfoHistory, GetPointerType, POINTER_FLAG_SECONDBUTTON, POINTER_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    POINTER_INPUT_TYPE, POINTER_MESSAGE_FLAG_INCONTACT, PT_PEN, PT_TOUCH, WM_POINTERCAPTURECHANGED,
    WM_POINTERDOWN, WM_POINTERUP,
};

use super::keyboard::held;
use super::messages::client_point;
use super::{Shell, TIMER_FINGER};
use crate::ui::Point;

/// How long a finger stays before the menu opens, in milliseconds: as for the menus of Windows.
const STAYS: u32 = 600;

impl Shell {
    /// `None` when Windows is to do what it always does.
    pub(super) fn finger(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        let number = wparam.0 as u32 & 0xFFFF;
        if message == WM_POINTERCAPTURECHANGED {
            self.change(crate::ui::View::fingers_lost);
            return None;
        }
        let mut kind = POINTER_INPUT_TYPE::default();
        // SAFETY: a place for the result.
        unsafe { GetPointerType(number, &mut kind) }.ok()?;
        if kind != PT_TOUCH && kind != PT_PEN {
            return None;
        }
        let mut at: POINT = client_point(lparam);
        // SAFETY: a window of ours. This message has the point on the screen.
        let _ = unsafe { ScreenToClient(self.window(), &mut at) };
        let at = self.logical(at);
        let is_ours = match message {
            WM_POINTERDOWN if kind == PT_PEN && has_second_button(number) => {
                let is_over = self.view.borrow().is_over_board(at);
                if is_over {
                    self.change(|view| view.menu_at(at));
                }
                return is_over.then_some(LRESULT(0));
            }
            WM_POINTERDOWN => {
                let is_soon = self.is_pressed_again();
                let mut view = self.view.borrow_mut();
                view.finger_down(number, at, held(), (is_soon, kind == PT_PEN))
            }
            WM_POINTERUP => self.view.borrow_mut().finger_up(number, at, held()),
            // Over the screen without touching it: when it was, its going up was lost.
            _ if wparam.0 as u32 >> 16 & POINTER_MESSAGE_FLAG_INCONTACT == 0 => {
                self.view.borrow_mut().finger_gone(number, held())
            }
            // All the places where it has been since the last time: a line drawn quickly stays round.
            _ => self
                .places_before(number, at)
                .into_iter()
                .fold(false, |_, at| {
                    self.view.borrow_mut().finger_moved(number, at, held())
                }),
        };
        if !is_ours {
            return None;
        }
        let is_still = self.view.borrow().is_finger_still();
        if message == WM_POINTERDOWN || !is_still {
            self.set_timer(TIMER_FINGER, is_still.then_some(STAYS));
        }
        self.settle();
        DONE
    }

    /// Where a finger or a pen has been, from the oldest, and where it is now.
    fn places_before(&self, number: u32, now: Point) -> Vec<Point> {
        const MOST: usize = 64;
        let mut count = MOST as u32;
        let mut history = [POINTER_INFO::default(); MOST];
        // SAFETY: there is room for as many as said.
        let is_known =
            unsafe { GetPointerInfoHistory(number, &mut count, Some(history.as_mut_ptr())) }
                .is_ok();
        let count = if is_known {
            (count as usize).min(MOST)
        } else {
            0
        };
        // The first one is of now.
        let before = history[..count].iter().skip(1).rev().map(|pointer| {
            let mut at = pointer.ptPixelLocation;
            // SAFETY: a window of ours, and a point of the screen.
            let _ = unsafe { ScreenToClient(self.window(), &mut at) };
            self.logical(at)
        });
        let all: Vec<Point> = before.chain([now]).collect();
        #[cfg(debug_assertions)]
        super::trace::note(&format!(
            "pen {number} known {is_known} of {count}: {all:?}"
        ));
        all
    }

    pub(super) fn finger_stays(&self) {
        self.set_timer(TIMER_FINGER, None);
        self.change(crate::ui::View::finger_stays);
    }
}

fn has_second_button(number: u32) -> bool {
    let mut pointer = POINTER_INFO::default();
    // SAFETY: a place for the result.
    let is_known = unsafe { GetPointerInfo(number, &mut pointer) }.is_ok();
    is_known && pointer.pointerFlags.contains(POINTER_FLAG_SECONDBUTTON)
}
