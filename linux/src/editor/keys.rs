//! The keyboard on the canvas: every key goes to the editor, which knows what it means.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use pdfapp_desk::editor::Key;

use super::EditorView;
use super::pointer::held;

pub fn follow(view: &Rc<EditorView>) {
    let this = Rc::downgrade(view);
    view.keys.connect_key_pressed(move |_, value, code, state| {
        let Some(view) = this.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let is_menu = value == gdk::Key::Menu
            || value == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK);
        if is_menu {
            view.open_menu(None);
            return glib::Propagation::Stop;
        }
        let Some(key) = key_of(&view, value, code, state) else {
            return glib::Propagation::Proceed;
        };
        let is_letters =
            matches!(key, Key::Backspace | Key::Delete | Key::Enter) && view.is_writing();
        if !is_letters {
            view.is_all_different.set(true);
        }
        let digit = digit_of(code);
        let selection = || {
            view.session
                .read(|desk| Some(desk.editor()?.typing()?.selection()))
        };
        let before = selection();
        let answer = view.write(|editor| {
            Some(match (key, digit) {
                (Key::Character(character), Some(digit)) => {
                    editor.key_at(character, digit, held(state))
                }
                _ => editor.key(key, held(state)),
            })
        });
        if selection() != before {
            view.give_the_selection();
        }
        match answer.is_some_and(|answer| view.answer(answer, None)) {
            true => glib::Propagation::Stop,
            false => glib::Propagation::Proceed,
        }
    });
    view.canvas.add_controller(view.keys.clone());
}

/// The digit of a key of the row above the letters, which on some keyboards is written only with Shift. The keys
/// have the same numbers on X11 and Wayland, whatever is written on them.
fn digit_of(code: u32) -> Option<u8> {
    match code {
        10..=18 => Some((code - 9) as u8),
        19 => Some(0),
        _ => None,
    }
}

fn key_of(view: &EditorView, value: gdk::Key, code: u32, state: gdk::ModifierType) -> Option<Key> {
    Some(match value {
        gdk::Key::Left | gdk::Key::KP_Left => Key::Left,
        gdk::Key::Right | gdk::Key::KP_Right => Key::Right,
        gdk::Key::Up | gdk::Key::KP_Up => Key::Up,
        gdk::Key::Down | gdk::Key::KP_Down => Key::Down,
        gdk::Key::Home | gdk::Key::KP_Home => Key::Home,
        gdk::Key::End | gdk::Key::KP_End => Key::End,
        gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Key::PageUp,
        gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Key::PageDown,
        gdk::Key::BackSpace => Key::Backspace,
        gdk::Key::Delete | gdk::Key::KP_Delete => Key::Delete,
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => Key::Enter,
        gdk::Key::Escape => Key::Escape,
        // With Shift it has a name of its own.
        gdk::Key::Tab | gdk::Key::KP_Tab | gdk::Key::ISO_Left_Tab => Key::Tab,
        gdk::Key::F2 => Key::F2,
        _ => {
            let character = value.to_unicode()?;
            let is_shortcut = state.contains(gdk::ModifierType::CONTROL_MASK);
            let latin = match is_shortcut && !character.is_ascii() {
                true => on_a_latin_keyboard(&view.canvas.display(), code),
                false => None,
            };
            Key::Character(latin.unwrap_or(character))
        }
    })
}

/// On a keyboard for another alphabet the shortcuts are those of the Latin letters of the same keys.
fn on_a_latin_keyboard(display: &gdk::Display, code: u32) -> Option<char> {
    let keys = display.map_keycode(code)?;
    let plain = keys.into_iter().filter(|(place, _)| place.level() == 0);
    let mut letters = plain.filter_map(|(_, value)| value.to_unicode());
    letters.find(char::is_ascii_alphanumeric)
}
