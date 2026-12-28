//! The words that appear when the pointer stays on something.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Accessibility::{UiaReturnRawElementProvider, UiaRootObjectId};
use windows::Win32::UI::Controls::{
    SetWindowTheme, TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_SUBCLASS, TTF_TRACK, TTF_TRANSPARENT,
    TTM_ADDTOOLW, TTM_NEWTOOLRECTW, TTM_POP, TTM_RELAYEVENT, TTM_SETMAXTIPWIDTH, TTM_TRACKACTIVATE,
    TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DestroyWindow, GetCursorPos, GetWindowRect, MSG, SendMessageW,
    WINDOW_STYLE, WM_GETOBJECT, WM_MOUSEMOVE, WM_NCDESTROY, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::automation;
use crate::ui::{Id, Palette, Point, Rect, Size, size};

pub struct Tips {
    window: HWND,
    parent: HWND,
    shown: Option<(Id, String, Rect)>,
    /// Windows reads it when the tip appears.
    text: HSTRING,
}

impl Tips {
    pub fn new(parent: HWND, palette: &Palette) -> Option<Tips> {
        let tips = Tips::empty(parent)?;
        tips.send(TTM_ADDTOOLW, &mut tips.tool(RECT::default()));
        tips.dress(palette);
        Some(tips)
    }

    fn empty(parent: HWND) -> Option<Tips> {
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
        Some(Tips {
            window: window.ok()?,
            parent,
            shown: None,
            text: HSTRING::new(),
        })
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

    fn send(&self, message: u32, tool: &mut TTTOOLINFOW) -> isize {
        self.send_with(message, 0, tool)
    }

    fn send_with(&self, message: u32, first: usize, tool: &mut TTTOOLINFOW) -> isize {
        let tool = std::ptr::from_mut(tool) as isize;
        // SAFETY: the structure is the one of these messages, and says its size.
        unsafe {
            SendMessageW(
                self.window,
                message,
                Some(WPARAM(first)),
                Some(LPARAM(tool)),
            )
        }
        .0
    }

    /// With a width the text can have more lines.
    fn set_width(&self, scale: f32) {
        let (none, width) = (WPARAM(0), LPARAM((420.0 * scale) as isize));
        // SAFETY: a message to a window of ours, with values.
        unsafe { SendMessageW(self.window, TTM_SETMAXTIPWIDTH, Some(none), Some(width)) };
    }

    /// The pointer may stay still from now on: the time that it waits starts here.
    fn tell_pointer(&self) {
        let mut at = POINT::default();
        // SAFETY: windows of ours, and a structure that lives longer than the message.
        unsafe {
            let _ = GetCursorPos(&mut at);
            let _ = ScreenToClient(self.parent, &mut at);
            let place = (at.y as u32 & 0xFFFF) << 16 | (at.x as u32 & 0xFFFF);
            let moved = MSG {
                hwnd: self.parent,
                message: WM_MOUSEMOVE,
                lParam: LPARAM(place as isize),
                ..Default::default()
            };
            let moved = LPARAM(std::ptr::from_ref(&moved) as isize);
            SendMessageW(self.window, TTM_RELAYEVENT, None, Some(moved));
        }
    }

    pub fn show(&mut self, tip: Option<(Id, String, Rect)>, scale: f32) {
        if tip == self.shown {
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
        self.shown = tip;
        // SAFETY: a message to a window of ours, with nothing in it.
        unsafe { SendMessageW(self.window, TTM_POP, None, None) };
        self.set_width(scale);
        self.send(TTM_NEWTOOLRECTW, &mut self.tool(place));
        self.send(TTM_UPDATETIPTEXTW, &mut self.tool(place));
        if self.shown.is_some() {
            self.tell_pointer();
        }
    }
}

/// The same words for who does not use the mouse. It goes when it is dropped.
pub struct KeyTip(Tips);

impl KeyTip {
    /// `place` is asked where, once Windows has said how large it is: in the pixels of the screen.
    pub fn open(
        parent: HWND,
        palette: &Palette,
        text: &str,
        scale: f32,
        place: impl FnOnce(Size) -> Point,
    ) -> Option<KeyTip> {
        let mut tips = Tips::empty(parent)?;
        // Who listens has heard the same words with the element.
        // SAFETY: a window of ours, and a procedure for windows like it.
        unsafe { SetWindowSubclass(tips.window, Some(unsaid), 1, 0) }
            .ok()
            .ok()?;
        tips.text = HSTRING::from(text);
        let mut tool = TTTOOLINFOW {
            // The mouse goes through it, to what is behind.
            uFlags: TTF_TRACK | TTF_ABSOLUTE | TTF_TRANSPARENT,
            ..tips.tool(RECT::default())
        };
        tips.send(TTM_ADDTOOLW, &mut tool);
        tips.dress(palette);
        tips.set_width(scale);
        // The size that it says before it is shown is not the one that it has then: it is shown
        // where nobody looks.
        tips.go_to(-32000, -32000);
        tips.send_with(TTM_TRACKACTIVATE, 1, &mut tool);
        let mut now = RECT::default();
        // SAFETY: a window of ours and a place for the result.
        unsafe { GetWindowRect(tips.window, &mut now) }.ok()?;
        let at = place(size(
            (now.right - now.left) as f32,
            (now.bottom - now.top) as f32,
        ));
        tips.go_to(at.x.round() as i32, at.y.round() as i32);
        Some(KeyTip(tips))
    }
}

impl Tips {
    fn go_to(&self, x: i32, y: i32) {
        let at = (y as u32 & 0xFFFF) << 16 | (x as u32 & 0xFFFF);
        let at = LPARAM(at as i32 as isize);
        // SAFETY: a message to a window of ours, with values.
        unsafe { SendMessageW(self.window, TTM_TRACKPOSITION, None, Some(at)) };
    }
}

/// A window of Windows that says nothing of itself to assistive programs.
unsafe extern "system" fn unsaid(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: called by Windows for a window that has this procedure, with its message.
    unsafe {
        match message {
            WM_GETOBJECT if lparam.0 as i32 == UiaRootObjectId => {
                let provider = automation::unsaid(window);
                return UiaReturnRawElementProvider(window, wparam, lparam, &provider);
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(unsaid), id);
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

impl Drop for KeyTip {
    fn drop(&mut self) {
        // SAFETY: a window of ours, on its thread.
        let _ = unsafe { DestroyWindow(self.0.window) };
    }
}
