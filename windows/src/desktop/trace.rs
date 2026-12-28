//! What the mouse has done and what the window has made of it, on the standard error: for the tests,
//! to understand a click that does nothing. Only in a debug build, with `PDFAPP_TRACE_MOUSE`.

use std::sync::LazyLock;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::Shell;

static IS_ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("PDFAPP_TRACE_MOUSE").is_some());

/// After the message has been answered.
pub fn message(shell: &Shell, message: u32, wparam: WPARAM, lparam: LPARAM) {
    let name = match message {
        WM_LBUTTONDOWN => "down",
        WM_LBUTTONDBLCLK => "down twice",
        WM_LBUTTONUP => "up",
        WM_CAPTURECHANGED => "another has the mouse",
        WM_CANCELMODE => "cancelled",
        WM_ACTIVATE => "active",
        WM_SETFOCUS => "keyboard here",
        WM_KILLFOCUS => "keyboard away",
        WM_DPICHANGED => "scale",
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
