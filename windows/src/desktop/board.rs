//! The large pages in the window: what of them is shown at once, the keys and the pointer there.

use pdfapp_desk::editor::{Cursor, Key};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MAPVK_VK_TO_CHAR, MapVirtualKeyW, VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F2, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
    IDC_SIZEWE,
};
use windows::core::PCWSTR;

use super::keyboard::held;
use super::{Shell, TIMER_FOLLOW};
use crate::ui::Point;

/// How long after the last movement what is around the pages is asked for again, in milliseconds.
const STILL: u32 = 80;

impl Shell {
    /// Shows what has come of some events: only the pages when nothing else has changed, or not yet.
    pub(super) fn follow(&self) {
        if !self.app.borrow_mut().has_only_board_news() {
            self.rebuild();
            return;
        }
        let seen = self.app.borrow().board();
        self.view.borrow_mut().see(seen);
        self.apply();
        // While something is dragged the rest waits until it is let go.
        let is_dragging = self.view.borrow().is_on_board();
        self.set_timer(TIMER_FOLLOW, (!is_dragging).then_some(STILL));
    }

    /// Asks Windows to draw again what is different.
    pub(super) fn draw_what_changed(&self) {
        let (is_all, parts) = {
            let mut view = self.view.borrow_mut();
            (view.take_redraw(), view.take_damage())
        };
        if is_all {
            self.redraw();
            return;
        }
        for part in parts {
            self.parts_wanted.borrow_mut().push(part);
            let place = part.outward(self.scale());
            let pixels = |v: f32| (v * self.scale()).round() as i32;
            let place = RECT {
                left: pixels(place.x),
                top: pixels(place.y),
                right: pixels(place.right()),
                bottom: pixels(place.bottom()),
            };
            // SAFETY: a window of ours, and a rectangle that Windows copies.
            let _ = unsafe { InvalidateRect(Some(self.window()), Some(&place), false) };
        }
    }

    /// A key while the pages have the keyboard. Returns whether it did something.
    pub(super) fn key_on_board(&self, which: VIRTUAL_KEY, is_repeated: bool) -> bool {
        let is_ours = {
            let view = self.view.borrow();
            self.is_active() && view.has_keyboard_on_board() && !view.has_dialog()
        };
        let Some(key) = editor_key(which).filter(|_| is_ours) else {
            return false;
        };
        // The keyboard has just come here by itself: who presses Enter twice on a button does not
        // want anything here.
        let is_sudden = self.view.borrow().is_sudden();
        // With Alt it is for the menu of the window.
        if is_sudden && !held().alt && matches!(key, Key::Enter | Key::Character(' ')) {
            return true;
        }
        if key == Key::Escape && is_repeated {
            return true;
        }
        self.view.borrow_mut().uses_keys();
        let is_used = self.app.borrow_mut().board_key(key, held());
        if is_used {
            self.rebuild();
        }
        is_used
    }

    /// The shape of the pointer over the pages.
    pub(super) fn board_pointer(&self, at: Point) -> Option<PCWSTR> {
        if !self.view.borrow().is_over_board(at) {
            return None;
        }
        Some(match self.app.borrow().board_cursor(at) {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Move => IDC_SIZEALL,
            Cursor::Text => IDC_IBEAM,
            Cursor::Cross => IDC_CROSS,
            Cursor::Rotate => IDC_HAND,
            Cursor::Resize(angle) => match (angle.rem_euclid(180.0) / 45.0).round() as i32 {
                1 => IDC_SIZENWSE,
                2 => IDC_SIZENS,
                3 => IDC_SIZENESW,
                _ => IDC_SIZEWE,
            },
        })
    }
}

fn editor_key(which: VIRTUAL_KEY) -> Option<Key> {
    Some(match which {
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_F2 => Key::F2,
        _ => {
            // SAFETY: only reads. The highest bit says that the key waits for a letter to put an
            // accent on.
            let letter = unsafe { MapVirtualKeyW(u32::from(which.0), MAPVK_VK_TO_CHAR) };
            let letter = char::from_u32(letter & 0xFFFF).filter(|letter| *letter >= ' ')?;
            Key::Character(letter.to_lowercase().next()?)
        }
    })
}
