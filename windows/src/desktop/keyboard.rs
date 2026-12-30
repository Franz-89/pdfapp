//! The keys, and what happens in the fields of Windows.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_F12, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CBN_KILLFOCUS, CBN_SELCHANGE, CBN_SETFOCUS, EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, IsChild, MSG,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NCLBUTTONDOWN, WM_NCMBUTTONDOWN,
    WM_NCRBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

use super::{Shell, native};
use crate::ui::{Content, Element, Event, Held, Key, Shortcut, ShortcutKey};

impl Shell {
    /// Before Windows gives a message to a window: the keys that do something wherever the
    /// keyboard is, and those that leave a field or that a field would answer with a beep.
    pub(super) fn takes(&self, message: &MSG) -> bool {
        if is_press(message.message) {
            // Wherever it is, also in a field.
            self.hide_tip();
        }
        if !matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            return false;
        }
        let which = VIRTUAL_KEY(message.wParam.0 as u16);
        #[cfg(debug_assertions)]
        super::trace::note(&format!("key {:#x} with {:?}", which.0, held()));
        let field = self.native_id(message.hwnd);
        if message.hwnd != self.window() && field.is_none() {
            return false;
        }
        let is_combo = self.natives.borrow().is_combo(message.hwnd);
        if self.is_shortcut(which, field.is_some(), message.lParam) {
            return true;
        }
        let Some(id) = field.filter(|_| message.message == WM_KEYDOWN) else {
            return false;
        };
        let held = held();
        if which == VK_TAB && !held.ctrl {
            self.change(|view| {
                view.key_down(tab(held), held);
            });
            return true;
        }
        if is_combo {
            return false;
        }
        match which {
            VK_RETURN => {
                let is_sudden = self.view.borrow().is_sudden();
                if !is_repeated(message.lParam) && !is_sudden {
                    self.change(|view| view.tell(Event::Submitted(id)));
                }
            }
            VK_UP | VK_DOWN => self.change(|view| {
                view.uses_keys();
                view.tell(Event::Stepped(id, which == VK_UP));
            }),
            _ => return false,
        }
        true
    }

    fn is_shortcut(&self, which: VIRTUAL_KEY, in_field: bool, how: LPARAM) -> bool {
        let is_repeated = is_repeated(how);
        let Some(key) = shortcut_key(which) else {
            // Such as the space bar, and the marks of the keyboards of each country.
            return !in_field && self.key_on_board(which, how);
        };
        let shortcut = Shortcut {
            key,
            held: held(),
            in_field,
        };
        if key == ShortcutKey::Escape && is_repeated {
            // Held down to stop a job, it would then leave the page.
            return true;
        }
        // It is only for the tip, unless a job is running: that one stops at once.
        let is_free = self.app.borrow().progress().is_none();
        if key == ShortcutKey::Escape && self.hide_tip() && is_free {
            return true;
        }
        if key == ShortcutKey::Escape && self.view.borrow_mut().pointer_cancelled() {
            self.settle();
            return true;
        }
        if !in_field && self.key_on_board(which, how) {
            return true;
        }
        let takes = self.app.borrow().takes(shortcut);
        if takes {
            self.view.borrow_mut().uses_keys();
            self.tell(Event::Pressing(shortcut));
        }
        takes
    }

    /// Something happened in a field.
    pub(super) fn heard(&self, field: HWND, code: u32) {
        let natives = self.natives.borrow();
        let Some(id) = natives.id(field).cloned() else {
            return;
        };
        let is_combo = natives.is_combo(field);
        let is_password = natives.is_password(field);
        drop(natives);
        // The two kinds of field use the same numbers for different things.
        match (is_combo, code) {
            (false, EN_SETFOCUS) | (true, CBN_SETFOCUS) => {
                self.set_active(true);
                self.change(|view| {
                    view.set_focus(&id);
                });
            }
            (false, EN_KILLFOCUS) | (true, CBN_KILLFOCUS) => self.set_active(self.has_keyboard()),
            (false, EN_CHANGE) => {
                // Who writes in a field knows where the keyboard is.
                self.view.borrow_mut().rested();
                let text = native::text_of(field);
                let event = if is_password {
                    Event::PasswordEdited(id, pdfapp_core::Secret::new(text))
                } else {
                    Event::Edited(id, text)
                };
                self.change(|view| view.tell(event));
            }
            (true, CBN_SELCHANGE) => {
                // The same choice can be told twice: by Windows and by `choice_procedure`.
                let known = self.view.borrow().element(&id).and_then(chosen);
                if let Some(index) = native::picked(field).filter(|index| known != Some(*index)) {
                    self.change(|view| view.tell(Event::Picked(id, index)));
                }
            }
            _ => {}
        }
    }

    fn has_keyboard(&self) -> bool {
        // SAFETY: only reads.
        unsafe {
            let focus = GetFocus();
            focus == self.window() || IsChild(self.window(), focus).as_bool()
        }
    }

    pub(super) fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            self.redraw();
            // The tip of the keyboard goes with it.
            self.show_tip();
        }
    }
}

/// A button of the mouse goes down.
fn is_press(message: u32) -> bool {
    matches!(
        message,
        WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_NCMBUTTONDOWN
    )
}

/// The line of a drop-down list that the app has chosen.
fn chosen(element: &Element) -> Option<usize> {
    match element.content() {
        Content::Combo { selected, .. } => *selected,
        _ => None,
    }
}

/// The key is held down, and this is not the first time that it is told.
pub(super) fn is_repeated(lparam: LPARAM) -> bool {
    lparam.0 & (1 << 30) != 0
}

/// How many times a key was pressed, in one message: a few, or somebody has fallen asleep on it.
pub(super) fn times(lparam: LPARAM) -> usize {
    (lparam.0 as usize & 0xFFFF).clamp(1, 200)
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: only reads.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

/// The keys that change what the others do.
pub(super) fn held() -> Held {
    Held {
        ctrl: is_down(VK_CONTROL),
        shift: is_down(VK_SHIFT),
        alt: is_down(VK_MENU),
    }
}

fn tab(held: Held) -> Key {
    if held.shift { Key::BackTab } else { Key::Tab }
}

pub(super) fn key(which: VIRTUAL_KEY) -> Option<Key> {
    let held = held();
    Some(match which {
        VK_TAB if !held.ctrl => tab(held),
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        _ => return None,
    })
}

fn shortcut_key(which: VIRTUAL_KEY) -> Option<ShortcutKey> {
    Some(match which {
        VK_DELETE => ShortcutKey::Delete,
        VK_ESCAPE => ShortcutKey::Escape,
        VK_RETURN => ShortcutKey::Enter,
        VK_LEFT => ShortcutKey::Left,
        VK_RIGHT => ShortcutKey::Right,
        VK_UP => ShortcutKey::Up,
        VK_DOWN => ShortcutKey::Down,
        VK_PRIOR => ShortcutKey::PageUp,
        VK_NEXT => ShortcutKey::PageDown,
        VK_HOME => ShortcutKey::Home,
        VK_END => ShortcutKey::End,
        VK_OEM_PLUS | VK_ADD => ShortcutKey::Plus,
        VK_OEM_MINUS | VK_SUBTRACT => ShortcutKey::Minus,
        VIRTUAL_KEY(code) if (VK_F1.0..=VK_F12.0).contains(&code) => {
            ShortcutKey::Function((code - VK_F1.0 + 1) as u8)
        }
        // The letters and the digits have the codes of their capitals.
        VIRTUAL_KEY(code) if (0x30..=0x5A).contains(&code) => {
            let letter = char::from(code as u8);
            letter
                .is_ascii_alphanumeric()
                .then_some(ShortcutKey::Letter(letter))?
        }
        _ => return None,
    })
}
