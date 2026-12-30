//! The menus of Windows: they are read, moved in and coloured as everywhere else.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR};

use crate::ui::{MenuItem, Rect};

/// Opens a menu under a place of the window, or where the pointer is, and waits for an answer.
/// Messages go on meanwhile, so nothing of the window may be borrowed.
pub fn open(window: HWND, items: &[MenuItem], under: Option<Rect>, scale: f32) -> Option<u32> {
    // SAFETY: calls about a menu made here and destroyed at the end, on the thread of the
    // window.
    unsafe {
        let menu = made_of(items)?;
        let around = under.map(|place| on_screen(window, place, scale));
        let at = around.map_or_else(pointer, |place| POINT {
            x: place.left,
            y: place.bottom,
        });
        let keep_away = around.map(|place| TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: place,
        });
        let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_VERTICAL;
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenuEx(
            menu,
            how.0,
            at.x,
            at.y,
            window,
            keep_away.as_ref().map(std::ptr::from_ref),
        );
        let _ = DestroyMenu(menu);
        if let Some(place) = around {
            forget_click(window, place);
        }
        // As Windows asks, or the next menu may close at once.
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        u32::try_from(picked.0).ok().filter(|number| *number != 0)
    }
}

/// A menu, which is to be destroyed. Those inside it go with it.
fn made_of(items: &[MenuItem]) -> Option<HMENU> {
    // SAFETY: the menu has just been made.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (position, item) in items.iter().enumerate() {
            append(menu, position as u32, item);
        }
        Some(menu)
    }
}

unsafe fn append(menu: HMENU, position: u32, item: &MenuItem) {
    // SAFETY: Windows copies the text. The menu is that of the caller.
    unsafe {
        match item {
            MenuItem::Line => {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            MenuItem::Menu { name, items } => {
                if let Some(inside) = made_of(items) {
                    let text = HSTRING::from(name.replace('&', "&&"));
                    let _ = AppendMenuW(menu, MF_POPUP, inside.0 as usize, &text);
                }
            }
            MenuItem::Command {
                number,
                name,
                keys,
                is_enabled,
                is_checked,
            } => {
                // One & would underline the next letter.
                let mut text = name.replace('&', "&&");
                if let Some(keys) = keys {
                    text = format!("{text}\t{keys}");
                }
                let state = if *is_enabled { MF_ENABLED } else { MF_GRAYED };
                let text = HSTRING::from(text);
                let _ = AppendMenuW(menu, MF_STRING | state, *number as usize, &text);
                if *is_checked == Some(true) {
                    let by_position = MF_BYPOSITION.0;
                    let _ = CheckMenuRadioItem(menu, position, position, position, by_position);
                }
            }
        }
    }
}

/// The click that closes a menu on its own button would open it again.
unsafe fn forget_click(window: HWND, button: RECT) {
    // SAFETY: only reads, and takes a message out of the queue of this thread.
    unsafe {
        let at = pointer();
        let is_inside = (button.left..button.right).contains(&at.x)
            && (button.top..button.bottom).contains(&at.y);
        if is_inside {
            let mut message = MSG::default();
            let _ = PeekMessageW(
                &mut message,
                Some(window),
                WM_LBUTTONDOWN,
                WM_LBUTTONDOWN,
                PM_REMOVE,
            );
        }
    }
}

fn pointer() -> POINT {
    let mut at = POINT::default();
    // SAFETY: a place for the result.
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

fn on_screen(window: HWND, place: Rect, scale: f32) -> RECT {
    let mut corner = POINT::default();
    // SAFETY: a place for the result.
    let _ = unsafe { ClientToScreen(window, &mut corner) };
    let whole = |value: f32| (value * scale).round() as i32;
    RECT {
        left: corner.x + whole(place.x),
        top: corner.y + whole(place.y),
        right: corner.x + whole(place.right()),
        bottom: corner.y + whole(place.bottom()),
    }
}
