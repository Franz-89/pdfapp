//! The large pages in the window: what of them is shown at once, the keys and the pointer there.

use pdfapp_desk::editor::{Cursor, Key};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MAPVK_VK_TO_CHAR, MapVirtualKeyW, VIRTUAL_KEY, VK_0, VK_BACK, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F2, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
    IDC_SIZEWE,
};
use windows::core::PCWSTR;

use super::keyboard::{held, is_repeated, times};
use super::{Shell, TIMER_FOLLOW};
use crate::ui::{Event, News, Point};

/// How long after the last movement what is around the pages is asked for again, in milliseconds.
const STILL: u32 = 80;
/// The same after a letter in a text that is longer than so many bytes: the small picture of its page takes
/// its time, and who writes must not wait for it at every word.
const LONG_STILL: u32 = 500;
const LONG: usize = 5_000;

impl Shell {
    /// Shows what has come of some events: only the pages when that is all, and what is around them as soon
    /// as nothing moves for a moment, also with the button down.
    pub(super) fn follow(&self) {
        let news = self.app.borrow_mut().take_news();
        // A grid that has scrolled has to ask for what is in sight now, and that is told by nobody.
        if news == News::All || self.view.borrow().is_stale() {
            self.rebuild();
            return;
        }
        if news == News::Board {
            let seen = self.app.borrow().board();
            self.view.borrow_mut().see(seen);
            self.show_the_rest_later();
        }
        // Without news the rest is not put off: under a hand that is still, time passes many times in a second.
        self.apply();
    }

    /// For the tests of what is drawn of a change. The small picture of a page comes half a second after it, and
    /// draws all of the window: what the pages have left old would no longer be seen.
    #[cfg(debug_assertions)]
    pub(super) fn follow_only_on_the_pages(&self) {
        let seen = {
            let mut app = self.app.borrow_mut();
            app.take_news();
            app.board()
        };
        self.view.borrow_mut().see(seen);
        self.apply();
    }

    fn show_the_rest_later(&self) {
        let is_long = {
            let app = self.app.borrow();
            let typing = app.editor().and_then(|editor| editor.typing());
            typing.is_some_and(|typing| typing.text().len() > LONG)
        };
        let pause = Some(if is_long { LONG_STILL } else { STILL });
        #[cfg(debug_assertions)]
        let pause = pause.filter(|_| !self.leaves_the_rest.get());
        self.set_timer(TIMER_FOLLOW, pause);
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
            self.invalidate(part);
        }
    }

    /// A key while the pages have the keyboard. Returns whether it did something.
    pub(super) fn key_on_board(&self, which: VIRTUAL_KEY, how: LPARAM) -> bool {
        let is_repeated = is_repeated(how);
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
        // With Alt it is for the menu of the window. In a text that has just begun they are letters like
        // the others: only a key that is still down from before is not.
        let is_for_text = self.is_writing() && !is_repeated;
        let is_too_soon = is_sudden && !held().alt && !is_for_text;
        if is_too_soon && matches!(key, Key::Enter | Key::Character(' ')) {
            return true;
        }
        if key == Key::Escape && is_repeated {
            return true;
        }
        self.view.borrow_mut().uses_keys();
        let mut is_used = false;
        for _ in 0..times(how) {
            let held = held();
            // With Alt too it is a letter, such as the @ of a French keyboard.
            let digit = digit_of(which).filter(|_| held.ctrl && !held.alt);
            let mut app = self.app.borrow_mut();
            is_used = match (key, digit) {
                (Key::Character(character), Some(digit)) => app.board_digit(character, digit, held),
                _ => app.board_key(key, held),
            };
            drop(app);
            if !is_used || key == Key::Escape {
                break;
            }
        }
        if is_used {
            self.rebuild();
        }
        is_used
    }

    /// As a screen reader asks.
    pub fn select_text(&self, part: std::ops::Range<usize>) {
        self.tell(Event::TextSelected(part));
    }

    /// The shape of the pointer over the pages.
    pub(super) fn board_pointer(&self, at: Point) -> Option<PCWSTR> {
        if self.view.borrow().pad_at(at).is_some() {
            return Some(IDC_CROSS);
        }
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

/// The digit that is on this key of the main row, whatever it writes.
fn digit_of(which: VIRTUAL_KEY) -> Option<u8> {
    let digit = which.0.checked_sub(VK_0.0)?;
    (digit < 10).then_some(digit as u8)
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
