//! The words that appear when the pointer stays on something.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::{
    SetWindowTheme, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_NEWTOOLRECTW, TTM_POP,
    TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, SendMessageW, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::ui::{Id, Palette, Rect};

pub struct Tips {
    window: HWND,
    parent: HWND,
    shown: Option<Id>,
    /// Windows reads it when the tip appears.
    text: HSTRING,
}

impl Tips {
    pub fn new(parent: HWND, palette: &Palette) -> Option<Tips> {
        let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
        // SAFETY: a class of Windows. The window goes with its owner.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                Some(parent),
                None,
                None,
                None,
            )
        };
        let tips = Tips {
            window: window.ok()?,
            parent,
            shown: None,
            text: HSTRING::new(),
        };
        tips.send(TTM_ADDTOOLW, &mut tips.tool(RECT::default()));
        tips.dress(palette);
        Some(tips)
    }

    pub fn dress(&self, palette: &Palette) {
        let theme = if palette.is_dark && !palette.is_high_contrast {
            w!("DarkMode_Explorer")
        } else {
            PCWSTR::null()
        };
        // SAFETY: a window of ours.
        let _ = unsafe { SetWindowTheme(self.window, theme, PCWSTR::null()) };
    }

    /// One place at a time has a tip: that of the element under the pointer.
    fn tool(&self, rect: RECT) -> TTTOOLINFOW {
        TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.parent,
            uId: 1,
            rect,
            lpszText: PWSTR(self.text.as_ptr().cast_mut()),
            ..Default::default()
        }
    }

    fn send(&self, message: u32, tool: &mut TTTOOLINFOW) {
        let tool = std::ptr::from_mut(tool) as isize;
        // SAFETY: the structure is the one of these messages, and says its size.
        unsafe { SendMessageW(self.window, message, None, Some(LPARAM(tool))) };
    }

    pub fn show(&mut self, tip: Option<(Id, String, Rect)>, scale: f32) {
        let now = tip.as_ref().map(|(id, ..)| id);
        if now == self.shown.as_ref() {
            return;
        }
        let place = match &tip {
            Some((_, text, place)) => {
                self.text = HSTRING::from(text);
                let whole = |value: f32| (value * scale).round() as i32;
                RECT {
                    left: whole(place.x),
                    top: whole(place.y),
                    right: whole(place.right()),
                    bottom: whole(place.bottom()),
                }
            }
            None => {
                self.text = HSTRING::new();
                RECT::default()
            }
        };
        self.shown = tip.map(|(id, ..)| id);
        // SAFETY: messages to a window of ours, with values.
        unsafe {
            SendMessageW(self.window, TTM_POP, None, None);
            // With a width the text can have more lines.
            let width = LPARAM((420.0 * scale) as isize);
            SendMessageW(
                self.window,
                TTM_SETMAXTIPWIDTH,
                Some(WPARAM(0)),
                Some(width),
            );
        }
        self.send(TTM_NEWTOOLRECTW, &mut self.tool(place));
        self.send(TTM_UPDATETIPTEXTW, &mut self.tool(place));
    }
}
