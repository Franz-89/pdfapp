//! What the mouse and the keys have done and what the window has made of it, on the standard error: for
//! the tests, to understand a click or a key that does nothing. Only in a debug build, with `PDFAPP_TRACE_INPUT`.

use std::sync::LazyLock;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::Shell;

static IS_ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("PDFAPP_TRACE_INPUT").is_some());

/// Something else that has to do with it, from any thread.
pub fn note(what: &str) {
    if *IS_ON {
        // SAFETY: only reads.
        eprintln!("{} {what}", unsafe { GetTickCount64() });
    }
}

/// After the message has been answered.
pub fn message(shell: &Shell, message: u32, wparam: WPARAM, lparam: LPARAM) {
    let name = match message {
        WM_LBUTTONDOWN => "down",
        WM_LBUTTONDBLCLK => "down twice",
        WM_LBUTTONUP => "up",
        WM_CAPTURECHANGED => "another has the mouse",
        WM_CANCELMODE => "cancelled",
        WM_DEADCHAR => "an accent",
        WM_CHAR => "a letter",
        WM_INPUTLANGCHANGE => "another keyboard",
        WM_IME_SETCONTEXT => "the input method",
        WM_ACTIVATE => "active",
        WM_SETFOCUS => "keyboard here",
        WM_KILLFOCUS => "keyboard away",
        WM_DPICHANGED => "scale",
        WM_ENABLE => "can be used",
        _ => return,
    };
    if !*IS_ON {
        return;
    }
    // SAFETY: only reads.
    let (now, sent) = unsafe { (GetTickCount64(), GetMessageTime()) };
    let (x, y) = (lparam.0 as i16, (lparam.0 >> 16) as i16);
    let view = shell.view().pointer_state();
    eprintln!(
        "{now} (sent {sent}) {name} {:#x} at {x},{y}: {view}",
        wparam.0
    );
}
