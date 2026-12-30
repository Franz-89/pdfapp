//! The keyboard and the mouse, as if a person used them.

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

pub fn key(which: VIRTUAL_KEY, unit: u16, is_up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if unit != 0 {
        flags |= KEYEVENTF_UNICODE;
    }
    if is_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: which,
                wScan: unit,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

pub fn mouse(x: i32, y: i32, wheel: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: wheel as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// The pointer, in the pixels of the screen.
pub fn move_to(x: i32, y: i32) {
    send(&[movement(x, y)]);
}

/// To send with others at once.
pub fn movement(x: i32, y: i32) -> INPUT {
    let (width, height) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) - 1,
            GetSystemMetrics(SM_CYSCREEN) - 1,
        )
    };
    let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
    // The whole screen is 65535 wide.
    let part = |at: i32, of: i32| (at * 65535 + of / 2) / of;
    mouse(part(x, width), part(y, height), 0, flags)
}

/// A key is down while it lives, also when a test fails in the middle.
pub struct HeldKey(VIRTUAL_KEY);

impl HeldKey {
    pub fn press(which: VIRTUAL_KEY) -> HeldKey {
        send(&[key(which, 0, false)]);
        HeldKey(which)
    }

    /// As the keyboard does by itself, after a while.
    pub fn repeat(&self) {
        send(&[key(self.0, 0, false)]);
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        send(&[key(self.0, 0, true)]);
    }
}

/// The button of the mouse is down while it lives: also when a test fails in the middle.
pub struct HeldButton;

impl HeldButton {
    pub fn press() -> HeldButton {
        send(&[mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN)]);
        HeldButton
    }
}

impl Drop for HeldButton {
    fn drop(&mut self) {
        send(&[mouse(0, 0, 0, MOUSEEVENTF_LEFTUP)]);
    }
}

pub fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "the desktop refuses the keys");
}
