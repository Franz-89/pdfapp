//! The release of the mouse button that never comes. It is seldom, but what is dragged would stay on the
//! pointer for ever: the window finds out by itself, and the press ends where the button was last known
//! to be down, as if it had been released there.

use windows::Win32::Foundation::WPARAM;
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageExtraInfo, GetSystemMetrics, SM_SWAPBUTTON,
};

use super::Shell;
use super::keyboard::held;
use crate::ui::Source;

/// A timer comes only when nothing else waits. Once more, for a release that is just on its way.
const LOOKS: u8 = 2;

impl Shell {
    /// A message of the mouse, while a pen or something else holds what is dragged. From here on the window
    /// knows who the message is of.
    pub(super) fn is_of_another_pointer(&self) -> bool {
        let source = if is_of_finger() {
            Source::MadeOfFinger
        } else {
            Source::Mouse
        };
        let mut view = self.view.borrow_mut();
        view.comes_from(source);
        view.is_of_another()
    }

    /// The button has gone down.
    pub(super) fn press_begins(&self) {
        // What Windows makes of a finger may not be told by the state of the button.
        self.is_mouse_held.set(!is_of_finger());
        self.looks_without.set(0);
    }

    /// The release has come, or the press is somebody else's now.
    pub(super) fn press_ends(&self) {
        self.is_mouse_held.set(false);
    }

    /// Before a movement, which says which buttons were down.
    pub(super) fn look_at_movement(&self, buttons: WPARAM) {
        if buttons.0 as u32 & MK_LBUTTON.0 == 0 {
            self.end_lost_press();
        }
    }

    /// When the mouse is taken away, or the window is in front again.
    pub(super) fn look_at_button(&self) {
        if !is_button_down() {
            self.end_lost_press();
        }
    }

    /// The pointer may stay still, and then nothing else comes.
    pub(super) fn look_while_dragging(&self) {
        let looks = if is_button_down() {
            0
        } else {
            self.looks_without.get() + 1
        };
        self.looks_without.set(looks);
        if looks >= LOOKS {
            self.end_lost_press();
        }
    }

    fn end_lost_press(&self) {
        if !self.is_mouse_held.replace(false) {
            return;
        }
        #[cfg(debug_assertions)]
        super::trace::note("the release was lost");
        self.change(|view| {
            view.comes_from(Source::Mouse);
            view.pointer_up(view.last_pointer(), held());
        });
        // SAFETY: only gives the pointer back.
        let _ = unsafe { ReleaseCapture() };
    }
}

/// The first button, which can be the one on the right.
fn is_button_down() -> bool {
    // SAFETY: only reads.
    unsafe {
        let is_swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        let button = if is_swapped { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(button.0.into()) < 0
    }
}

/// Whether the message in hand was made by Windows from a finger or a pen.
fn is_of_finger() -> bool {
    // SAFETY: only reads.
    let extra = unsafe { GetMessageExtraInfo() };
    has_mark_of_finger(extra.0 as usize)
}

/// What Windows adds to a movement that it has made from a finger or a pen.
pub(super) fn has_mark_of_finger(extra: usize) -> bool {
    const SIGNATURE: u32 = 0xFF51_5700;
    extra as u32 & 0xFFFF_FF00 == SIGNATURE
}
