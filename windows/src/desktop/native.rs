//! The controls of Windows among the elements drawn here: text fields, password fields and
//! drop-down lists. Writing, correcting, foreign keyboards and passwords work as everywhere.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_NATURAL_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRectRgn, DEFAULT_CHARSET,
    DeleteObject, FONT_QUALITY, FW_NORMAL, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS, SetWindowRgn,
};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, SetWindowTheme};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CB_SETITEMHEIGHT, CBS_DROPDOWNLIST,
    CreateWindowExW, DestroyWindow, ES_AUTOHSCROLL, ES_PASSWORD, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    SetWindowTextW, WINDOW_STYLE, WM_SETFONT, WS_CHILD, WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::painter::inside_field;
use crate::ui::{Content, Id, Item, Palette, Rect, TextStyle, View};

/// The room for the list of a drop-down when it is open, in logical pixels.
const OPEN_LIST: f32 = 320.0;

/// A field as the app wants it now.
struct Wanted {
    id: Id,
    content: Content,
    is_enabled: bool,
    place: Rect,
    /// The part that can be seen, less than `place` when it scrolls away.
    visible: Rect,
}

impl Wanted {
    fn of(item: &Item) -> Option<Wanted> {
        let element = item.element().filter(|element| element.is_native())?;
        let place = match element.content() {
            Content::Edit { icon, .. } => inside_field(item.rect, icon.is_some()),
            Content::Password { .. } => inside_field(item.rect, false),
            _ => item.rect,
        };
        Some(Wanted {
            id: element.id().clone(),
            content: element.content().clone(),
            is_enabled: element.is_enabled(),
            place,
            visible: place.intersect(&item.clip),
        })
    }
}

struct Native {
    id: Id,
    window: HWND,
    is_combo: bool,
    is_password: bool,
    is_enabled: bool,
    choices: Vec<String>,
    /// In physical pixels: what was asked last, and what was visible of it.
    place: Option<(RECT, RECT)>,
}

/// What the fields share: made again when the scale or the theme changes.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    scale: f32,
    is_dark: bool,
}

#[derive(Default)]
pub struct Natives {
    all: Vec<Native>,
    style: Option<Style>,
    font: HFONT,
}

impl Natives {
    pub fn window(&self, id: &Id) -> Option<HWND> {
        let native = self.all.iter().find(|native| native.id == *id)?;
        Some(native.window)
    }

    pub fn id(&self, window: HWND) -> Option<&Id> {
        let native = self.all.iter().find(|native| native.window == window)?;
        Some(&native.id)
    }

    pub fn is_combo(&self, window: HWND) -> bool {
        self.all
            .iter()
            .any(|native| native.window == window && native.is_combo)
    }

    pub fn is_password(&self, window: HWND) -> bool {
        self.all
            .iter()
            .any(|native| native.window == window && native.is_password)
    }

    /// Makes, moves, fills and removes the fields until they are those of the view.
    ///
    /// Windows calls the window back while this happens, so it must not be borrowed: see
    /// `Shell::arrange_natives`.
    pub fn arrange(
        &mut self,
        parent: HWND,
        wanted: &Wants,
        scale: f32,
        palette: &Palette,
        font: &HSTRING,
    ) -> Result<()> {
        self.all.retain(|native| {
            let stays = wanted.0.iter().any(|wanted| wanted.id == native.id);
            if !stays {
                // SAFETY: a window of ours, on its thread.
                unsafe {
                    if GetFocus() == native.window {
                        let _ = SetFocus(Some(parent));
                    }
                    let _ = DestroyWindow(native.window);
                }
            }
            stays
        });

        let style = Style {
            scale,
            is_dark: palette.is_dark && !palette.is_high_contrast,
        };
        let old_style = self.style.replace(style);
        let is_restyled = old_style != Some(style);
        let old_font = self.font;
        if old_style.is_none_or(|old| old.scale != scale) {
            self.font = field_font(font, scale);
        }
        for wanted in &wanted.0 {
            let known = self.all.iter().position(|native| native.id == wanted.id);
            let index = match known {
                Some(index) => index,
                None => {
                    self.all.push(Native::new(parent, wanted)?);
                    self.all.len() - 1
                }
            };
            let native = &mut self.all[index];
            if known.is_none() || is_restyled {
                native.dress(style, self.font);
            }
            native.fill(wanted);
            native.place(wanted, scale);
        }
        if old_font != self.font && !old_font.is_invalid() {
            // SAFETY: nobody uses it any more.
            let _ = unsafe { DeleteObject(old_font.into()) };
        }
        Ok(())
    }

    /// After a change of colours.
    pub fn redraw(&self) {
        for native in &self.all {
            // SAFETY: a window of ours.
            let _ = unsafe { InvalidateRect(Some(native.window), None, true) };
        }
    }
}

impl Drop for Natives {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            // SAFETY: the windows that used it are gone with their parent.
            let _ = unsafe { DeleteObject(self.font.into()) };
        }
    }
}

/// The fields that a view shows.
pub struct Wants(Vec<Wanted>);

impl Wants {
    pub fn of(view: &View) -> Wants {
        Wants(view.items().iter().filter_map(Wanted::of).collect())
    }
}

impl Native {
    fn new(parent: HWND, wanted: &Wanted) -> Result<Native> {
        let is_combo = matches!(wanted.content, Content::Combo { .. });
        let is_password = matches!(wanted.content, Content::Password { .. });
        let (class, style) = if is_combo {
            (w!("COMBOBOX"), CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0)
        } else if is_password {
            (w!("EDIT"), (ES_AUTOHSCROLL | ES_PASSWORD) as u32)
        } else {
            (w!("EDIT"), ES_AUTOHSCROLL as u32)
        };
        // SAFETY: a class of Windows, in a window of ours.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                class,
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                None,
                None,
            )?
        };
        if let Content::Edit { hint, .. } | Content::Password { hint } = &wanted.content
            && !hint.is_empty()
        {
            let hint = HSTRING::from(hint);
            // Visible until something is typed, also with the keyboard in the field.
            // SAFETY: Windows copies the text.
            unsafe {
                SendMessageW(
                    window,
                    EM_SETCUEBANNER,
                    Some(WPARAM(1)),
                    Some(LPARAM(hint.as_ptr() as isize)),
                )
            };
        }
        Ok(Native {
            id: wanted.id.clone(),
            window,
            is_combo,
            is_password,
            is_enabled: true,
            choices: Vec::new(),
            place: None,
        })
    }

    fn dress(&mut self, style: Style, font: HFONT) {
        // The only dark theme in which these controls are right, in Windows 10 and in 11.
        let theme = if style.is_dark {
            w!("DarkMode_CFD")
        } else {
            PCWSTR::null()
        };
        // SAFETY: a window of ours and a font that lives as long.
        unsafe {
            let _ = SetWindowTheme(self.window, theme, PCWSTR::null());
            SendMessageW(
                self.window,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        // The new font changes the height of a drop-down list.
        self.place = None;
    }

    fn fill(&mut self, wanted: &Wanted) {
        if self.is_enabled != wanted.is_enabled {
            self.is_enabled = wanted.is_enabled;
            // SAFETY: a window of ours.
            let _ = unsafe { EnableWindow(self.window, wanted.is_enabled) };
        }
        match &wanted.content {
            Content::Edit { text, .. } if *text != text_of(self.window) => {
                // SAFETY: Windows copies the text.
                let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(text)) };
            }
            Content::Combo { choices, selected } => {
                // SAFETY: messages to a list of ours; Windows copies the texts.
                unsafe {
                    if self.choices != *choices {
                        SendMessageW(self.window, CB_RESETCONTENT, None, None);
                        for choice in choices {
                            let choice = HSTRING::from(choice);
                            SendMessageW(
                                self.window,
                                CB_ADDSTRING,
                                None,
                                Some(LPARAM(choice.as_ptr() as isize)),
                            );
                        }
                        self.choices.clone_from(choices);
                    }
                    // Nothing is chosen at -1.
                    let index = selected.map_or(-1, |index| index as isize);
                    if SendMessageW(self.window, CB_GETCURSEL, None, None).0 != index {
                        SendMessageW(
                            self.window,
                            CB_SETCURSEL,
                            Some(WPARAM(index as usize)),
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn place(&mut self, wanted: &Wanted, scale: f32) {
        let place = pixels(wanted.place, scale);
        let visible = pixels(wanted.visible, scale);
        if self.place == Some((place, visible)) {
            return;
        }
        let is_moved_only = self
            .place
            .is_some_and(|(old, _)| width(old) == width(place) && height(old) == height(place));
        self.place = Some((place, visible));
        let mut tall = height(place);
        if self.is_combo {
            if !is_moved_only {
                self.set_closed_height(tall);
            }
            tall += (OPEN_LIST * scale) as i32;
        }
        // SAFETY: a window of ours; Windows takes the region.
        unsafe {
            let _ = SetWindowPos(
                self.window,
                None,
                place.left,
                place.top,
                width(place),
                tall,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let region = (visible != place).then(|| {
                CreateRectRgn(
                    visible.left - place.left,
                    visible.top - place.top,
                    visible.right - place.left,
                    visible.bottom - place.top,
                )
            });
            SetWindowRgn(self.window, region, true);
        }
    }

    /// A drop-down list decides its own height from that of its text, with edges that depend
    /// on the theme: they are measured.
    fn set_closed_height(&self, wanted: i32) {
        const CLOSED: WPARAM = WPARAM(usize::MAX);
        let set = |text: i32| {
            // SAFETY: a message to a list of ours.
            unsafe {
                SendMessageW(
                    self.window,
                    CB_SETITEMHEIGHT,
                    Some(CLOSED),
                    Some(LPARAM(text as isize)),
                )
            };
        };
        set(wanted);
        let mut now = RECT::default();
        // SAFETY: a place for the result.
        if unsafe { GetWindowRect(self.window, &mut now) }.is_ok() {
            let edges = height(now) - wanted;
            set((wanted - edges).max(1));
        }
    }
}

/// The text that is in a field.
pub fn text_of(window: HWND) -> String {
    // SAFETY: the buffer has room for what Windows says and for the end.
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(window) as usize + 1];
        let length = GetWindowTextW(window, &mut text) as usize;
        String::from_utf16_lossy(&text[..length])
    }
}

/// The line that is chosen in a drop-down list.
pub fn picked(window: HWND) -> Option<usize> {
    // SAFETY: a message to a list of ours.
    let index = unsafe { SendMessageW(window, CB_GETCURSEL, None, None) };
    usize::try_from(index.0).ok()
}

fn field_font(family: &HSTRING, scale: f32) -> HFONT {
    let height = (TextStyle::Body.font_size() * scale).round() as i32;
    // SAFETY: the arguments are values.
    unsafe {
        CreateFontW(
            // Negative: the height of the letters, as in DirectWrite, and not of the line.
            -height,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            // The same as the text drawn here.
            FONT_QUALITY(CLEARTYPE_NATURAL_QUALITY as u8),
            0,
            family,
        )
    }
}

fn pixels(place: Rect, scale: f32) -> RECT {
    let whole = |value: f32| (value * scale).round() as i32;
    RECT {
        left: whole(place.x),
        top: whole(place.y),
        right: whole(place.right()),
        bottom: whole(place.bottom()),
    }
}

fn width(rect: RECT) -> i32 {
    rect.right - rect.left
}

fn height(rect: RECT) -> i32 {
    rect.bottom - rect.top
}
