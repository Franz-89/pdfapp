//! The controls of Windows among the elements drawn here: text fields, password fields and
//! drop-down lists. Writing, correcting, foreign keyboards and passwords work as everywhere.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_NATURAL_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRectRgn, CreateSolidBrush,
    DEFAULT_CHARSET, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DT_VCENTER,
    DeleteObject, DrawTextW, FONT_QUALITY, FW_NORMAL, FillRect, GetDC, HFONT, HGDIOBJ,
    InvalidateRect, OUT_DEFAULT_PRECIS, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    COMBOBOXINFO, DRAWITEMSTRUCT, EM_GETSEL, EM_SCROLLCARET, EM_SETMARGINS, EM_SETSEL,
    GetComboBoxInfo, ODS_COMBOBOXEDIT, ODS_DISABLED, ODS_FLAGS, ODS_SELECTED, SetWindowTheme,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CB_ADDSTRING, CB_GETCURSEL, CB_GETDROPPEDSTATE, CB_GETLBTEXT, CB_GETLBTEXTLEN, CB_RESETCONTENT,
    CB_SELECTSTRING, CB_SETCURSEL, CB_SETITEMHEIGHT, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    CBS_HASSTRINGS, CBS_OWNERDRAWFIXED, CS_PARENTDC, CreateWindowExW, DestroyWindow, EC_LEFTMARGIN,
    EC_RIGHTMARGIN, ES_AUTOHSCROLL, ES_PASSWORD, GCL_STYLE, GetClassLongPtrW, GetClientRect,
    GetParent, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HideCaret, LB_SELECTSTRING,
    LB_SETCURSEL, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOREDRAW, SWP_NOZORDER, SendMessageW,
    SetClassLongPtrW, SetWindowPos, SetWindowTextW, ShowCaret, WINDOW_STYLE, WM_COMMAND,
    WM_GETFONT, WM_KILLFOCUS, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS, WM_SETFONT,
    WS_CHILD, WS_EX_NOPARENTNOTIFY, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::painter::inside_field;
use super::system::color_ref;
use crate::ui::layout::metrics::{FIELD_PADDING, Metrics};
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
    /// Under a dialog it is only drawn: a window of Windows would be above the dialog.
    fn of(item: &Item, metrics: &Metrics) -> Option<Wanted> {
        let element = item.element().filter(|element| element.is_native())?;
        if item.is_covered {
            return None;
        }
        let place = match element.content() {
            Content::Edit { icon, .. } => inside_field(item.rect, icon.is_some(), metrics),
            Content::Password { .. } => inside_field(item.rect, false, metrics),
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

/// What is written over a field.
struct Over {
    /// The grey text of an empty field. The one that Windows can write has a grey of its own,
    /// which cannot be read in the dark theme.
    hint: RefCell<Vec<u16>>,
    hint_color: Cell<COLORREF>,
    /// What is in a password field is drawn as it is while the keyboard is elsewhere. For
    /// Windows and for the other programs the field stays one with a password: they never get
    /// the text.
    is_shown: Cell<bool>,
    text_color: Cell<COLORREF>,
    back_color: Cell<COLORREF>,
}

struct Native {
    id: Id,
    window: HWND,
    is_combo: bool,
    is_password: bool,
    is_enabled: bool,
    choices: Vec<String>,
    /// The window looks at it: it must live as long. Not used by drop-down lists.
    over: Box<Over>,
    /// In physical pixels: what was asked last, and what was visible of it.
    place: Option<(RECT, RECT)>,
}

/// What the fields share: made again when the scale or the theme changes.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    /// Of the letters, in physical pixels.
    font_size: f32,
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
            let stays = wanted.all.iter().any(|wanted| native.can_be(wanted));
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
            font_size: wanted.metrics.font_size(TextStyle::Body) * scale,
            scale,
            is_dark: palette.is_dark && !palette.is_high_contrast,
        };
        let old_style = self.style.replace(style);
        let is_restyled = old_style != Some(style);
        let old_font = self.font;
        if old_style.is_none_or(|old| old.font_size != style.font_size) {
            self.font = field_font(font, style.font_size);
        }
        for wanted in &wanted.all {
            let known = self.all.iter().position(|native| native.id == wanted.id);
            let index = match known {
                Some(index) => index,
                None => {
                    self.all.push(Native::new(parent, wanted)?);
                    self.all.len() - 1
                }
            };
            let native = &mut self.all[index];
            native.color(wanted, palette);
            native.suggest(wanted);
            if known.is_none() || is_restyled {
                native.dress(style, self.font);
            }
            native.fill(wanted);
            if known.is_none() && !native.is_combo {
                native.go_to_end();
            }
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
pub struct Wants {
    all: Vec<Wanted>,
    metrics: Metrics,
}

impl Wants {
    pub fn of(view: &View) -> Wants {
        let metrics = view.metrics();
        let items = view.items().iter();
        Wants {
            all: items
                .filter_map(|item| Wanted::of(item, &metrics))
                .collect(),
            metrics,
        }
    }
}

impl Native {
    fn new(parent: HWND, wanted: &Wanted) -> Result<Native> {
        let is_combo = matches!(wanted.content, Content::Combo { .. });
        let is_password = matches!(wanted.content, Content::Password { .. });
        let (class, style) = if is_combo {
            // Its lines are drawn by `draw_choice`: Windows would keep them too low for the
            // other controls, and white in the dark theme.
            let style = CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS;
            (w!("COMBOBOX"), style as u32 | WS_VSCROLL.0)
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
        // The windows of these classes are made to draw with the limits of the window around
        // them. One that is cut by the edge of a scroll area would draw past it.
        // SAFETY: only changes how this program's own fields get the context to draw.
        unsafe {
            let style = GetClassLongPtrW(window, GCL_STYLE);
            SetClassLongPtrW(
                window,
                GCL_STYLE,
                (style & !(CS_PARENTDC.0 as usize)) as isize,
            );
        }
        let over = Box::new(Over {
            hint: RefCell::default(),
            hint_color: Cell::default(),
            is_shown: Cell::new(false),
            text_color: Cell::default(),
            back_color: Cell::default(),
        });
        // SAFETY: what is written over is in a box that is dropped after the window. The list of
        // a drop-down goes with it.
        unsafe {
            if is_combo {
                let combo = window.0 as usize;
                let _ = SetWindowSubclass(window, Some(choice_procedure), 0, combo);
                let mut parts = COMBOBOXINFO {
                    cbSize: size_of::<COMBOBOXINFO>() as u32,
                    ..Default::default()
                };
                if GetComboBoxInfo(window, &mut parts).is_ok() {
                    let _ = SetWindowSubclass(parts.hwndList, Some(choice_procedure), 0, combo);
                }
            } else {
                let over = std::ptr::from_ref::<Over>(&over) as usize;
                let _ = SetWindowSubclass(window, Some(field_procedure), 0, over);
            }
        }
        Ok(Native {
            id: wanted.id.clone(),
            window,
            is_combo,
            is_password,
            is_enabled: true,
            choices: Vec::new(),
            over,
            place: None,
        })
    }

    /// Whether the window is of the right kind: a password field cannot become a plain one.
    fn can_be(&self, wanted: &Wanted) -> bool {
        self.id == wanted.id
            && self.is_combo == matches!(wanted.content, Content::Combo { .. })
            && self.is_password == matches!(wanted.content, Content::Password { .. })
    }

    fn suggest(&self, wanted: &Wanted) {
        if let Content::Edit { hint, .. } | Content::Password { hint, .. } = &wanted.content {
            let hint: Vec<u16> = hint.encode_utf16().collect();
            if *self.over.hint.borrow() != hint {
                self.over.hint.replace(hint);
                // SAFETY: a window of ours.
                let _ = unsafe { InvalidateRect(Some(self.window), None, true) };
            }
        }
    }

    /// Changes the text of a field. Who is writing goes on from the same place, which is
    /// counted from the end: the app may have added something before it.
    fn write(&self, text: &str) {
        // SAFETY: a window of ours, with places for the results. Windows copies the text.
        unsafe {
            let (mut start, mut end) = (0u32, 0u32);
            SendMessageW(
                self.window,
                EM_GETSEL,
                Some(WPARAM(&raw mut start as usize)),
                Some(LPARAM(&raw mut end as isize)),
            );
            let old = GetWindowTextLengthW(self.window) as usize;
            let _ = SetWindowTextW(self.window, &HSTRING::from(text));
            if GetFocus() == self.window {
                let new = GetWindowTextLengthW(self.window) as usize;
                let moved = |at: u32| (new + at as usize).saturating_sub(old).min(new);
                SendMessageW(
                    self.window,
                    EM_SETSEL,
                    Some(WPARAM(moved(start))),
                    Some(LPARAM(moved(end) as isize)),
                );
                SendMessageW(self.window, EM_SCROLLCARET, None, None);
            } else {
                self.go_to_end();
            }
        }
    }

    /// Who shows a password while writing it goes on from its end.
    fn go_to_end(&self) {
        // SAFETY: a window of ours.
        unsafe {
            let end = GetWindowTextLengthW(self.window) as usize;
            let (from, to) = (WPARAM(end), LPARAM(end as isize));
            SendMessageW(self.window, EM_SETSEL, Some(from), Some(to));
        }
    }

    fn color(&self, wanted: &Wanted, palette: &Palette) {
        let of = |normal, disabled| {
            let color = if wanted.is_enabled { normal } else { disabled };
            COLORREF(color_ref(color))
        };
        let over = &self.over;
        over.hint_color.set(of(palette.secondary, palette.disabled));
        over.text_color.set(of(palette.text, palette.disabled));
        over.back_color
            .set(of(palette.field, palette.disabled_fill));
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
            if !self.is_combo {
                // The frame around has the room already.
                let sides = (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize;
                SendMessageW(self.window, EM_SETMARGINS, Some(WPARAM(sides)), None);
            }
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
            Content::Edit { text, .. } if *text != text_of(self.window) => self.write(text),
            Content::Password { text, is_shown, .. } => {
                if text.reveal() != text_of(self.window) {
                    self.write(text.reveal());
                }
                if self.over.is_shown.replace(*is_shown) != *is_shown {
                    // SAFETY: a window of ours.
                    let _ = unsafe { InvalidateRect(Some(self.window), None, true) };
                }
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
        let has_new_size = self
            .place
            .is_none_or(|(old, _)| width(old) != width(place) || height(old) != height(place));
        self.place = Some((place, visible));
        let tall = if self.is_combo {
            height(place) + (OPEN_LIST * scale) as i32
        } else {
            height(place)
        };
        // Nothing is drawn until the end: in its new place but not yet cut, the field would
        // leave its colour on what is around the scroll area.
        // SAFETY: a window of ours; Windows takes the region.
        unsafe {
            let _ = SetWindowPos(
                self.window,
                None,
                place.left,
                place.top,
                width(place),
                tall,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS,
            );
            let region = (visible != place).then(|| {
                CreateRectRgn(
                    visible.left - place.left,
                    visible.top - place.top,
                    visible.right - place.left,
                    visible.bottom - place.top,
                )
            });
            SetWindowRgn(self.window, region, false);
        }
        if self.is_combo && has_new_size {
            self.set_closed_height(height(place));
        }
        // SAFETY: windows of ours.
        unsafe {
            let all = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME;
            let _ = RedrawWindow(Some(self.window), None, None, all);
            if let Ok(parent) = GetParent(self.window) {
                let _ = InvalidateRect(Some(parent), None, false);
            }
        }
    }

    /// A drop-down list decides its own height from that of its text, with edges that depend
    /// on the theme: what comes out is measured and corrected.
    fn set_closed_height(&self, wanted: i32) {
        const CLOSED: WPARAM = WPARAM(usize::MAX);
        // A line of the open list is as tall as the closed one.
        // SAFETY: a message to a list of ours.
        unsafe {
            SendMessageW(
                self.window,
                CB_SETITEMHEIGHT,
                Some(WPARAM(0)),
                Some(LPARAM(wanted as isize)),
            )
        };
        let mut text = wanted;
        for _ in 0..3 {
            let mut now = RECT::default();
            // SAFETY: a message to a list of ours, and a place for the result.
            unsafe {
                SendMessageW(
                    self.window,
                    CB_SETITEMHEIGHT,
                    Some(CLOSED),
                    Some(LPARAM(text as isize)),
                );
                let _ = GetWindowRect(self.window, &mut now);
            }
            let missing = wanted - height(now);
            if missing == 0 {
                break;
            }
            text = (text + missing).max(1);
        }
    }
}

/// Writes over a field, after Windows has drawn the rest: the hint when it is empty, and a
/// password that the person wants to see.
///
/// # Safety
/// Called by Windows. `over` is the pointer given to `SetWindowSubclass`.
unsafe extern "system" fn field_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    over: usize,
) -> LRESULT {
    // SAFETY: the box lives longer than the window.
    unsafe {
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(window, Some(field_procedure), id);
        }
        let result = DefSubclassProc(window, message, wparam, lparam);
        let over = &*(over as *const Over);
        match message {
            WM_PAINT if GetWindowTextLengthW(window) == 0 => {
                let mut hint = over.hint.borrow().clone();
                write_over(
                    window,
                    &mut hint,
                    over.hint_color.get(),
                    over.back_color.get(),
                );
            }
            // With the keyboard in the field the caret would be in the wrong place.
            WM_PAINT if over.is_shown.get() && GetFocus() != window => {
                let mut text: Vec<u16> = text_of(window).encode_utf16().collect();
                write_over(
                    window,
                    &mut text,
                    over.text_color.get(),
                    over.back_color.get(),
                );
            }
            WM_SETFOCUS | WM_KILLFOCUS if over.is_shown.get() => {
                let _ = InvalidateRect(Some(window), None, true);
            }
            _ => {}
        }
        result
    }
}

/// # Safety
/// `window` must be a field of ours, on its thread.
unsafe fn write_over(window: HWND, text: &mut [u16], color: COLORREF, back: COLORREF) {
    // Windows would read a text of no letters all the same.
    if text.is_empty() {
        return;
    }
    // SAFETY: the context, the font and the caret are put back, and the brush is deleted.
    unsafe {
        let _ = HideCaret(Some(window));
        let context = GetDC(Some(window));
        let mut place = RECT::default();
        let _ = GetClientRect(window, &mut place);
        // Written over itself, a text becomes bolder every time.
        let brush = CreateSolidBrush(back);
        FillRect(context, &place, brush);
        let _ = DeleteObject(brush.into());
        let font = SendMessageW(window, WM_GETFONT, None, None);
        let old = SelectObject(context, HGDIOBJ(font.0 as *mut _));
        SetBkMode(context, TRANSPARENT);
        SetTextColor(context, color);
        let how = DT_SINGLELINE | DT_LEFT | DT_TOP | DT_END_ELLIPSIS | DT_NOPREFIX;
        DrawTextW(context, text, &mut place, how);
        SelectObject(context, old);
        ReleaseDC(Some(window), context);
        let _ = ShowCaret(Some(window));
    }
}

/// For a drop-down list and for the list that it opens.
///
/// The wheel over a closed one is for what is around it: it must not change a choice that
/// nobody is looking at. And Windows says nothing of a choice made by a program: those are
/// made by screen readers and by dictation, so the window is told as if a person had chosen.
///
/// # Safety
/// Called by Windows. `combo` is the window of the drop-down list.
unsafe extern "system" fn choice_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    combo: usize,
) -> LRESULT {
    let combo = HWND(combo as *mut _);
    // SAFETY: messages between windows of ours.
    unsafe {
        let parent = GetParent(combo).unwrap_or_default();
        match message {
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(choice_procedure), id);
            }
            WM_MOUSEWHEEL
                if window == combo
                    && SendMessageW(combo, CB_GETDROPPEDSTATE, None, None).0 == 0 =>
            {
                return SendMessageW(parent, message, Some(wparam), Some(lparam));
            }
            _ => {}
        }
        let result = DefSubclassProc(window, message, wparam, lparam);
        let is_choice = if window == combo {
            matches!(message, CB_SETCURSEL | CB_SELECTSTRING)
        } else {
            matches!(message, LB_SETCURSEL | LB_SELECTSTRING)
        };
        if is_choice {
            let code = WPARAM((CBN_SELCHANGE as usize) << 16);
            SendMessageW(
                parent,
                WM_COMMAND,
                Some(code),
                Some(LPARAM(combo.0 as isize)),
            );
        }
        result
    }
}

/// Draws a line of a drop-down list: the closed one, or one of those of the open list.
///
/// # Safety
/// `item` must be what comes with WM_DRAWITEM, during that message.
pub unsafe fn draw_choice(item: &DRAWITEMSTRUCT, palette: &Palette, scale: f32) {
    let is = |state: ODS_FLAGS| item.itemState.0 & state.0 != 0;
    let is_closed = is(ODS_COMBOBOXEDIT);
    let is_enabled = !is(ODS_DISABLED);
    let (back, text) = if !is_enabled {
        // As the frame that Windows draws around it: white in the light theme.
        let back = if palette.is_dark {
            palette.disabled_fill
        } else {
            palette.field
        };
        (back, palette.disabled)
    } else if is(ODS_SELECTED) && !is_closed {
        (palette.chosen.normal, palette.chosen.text)
    } else {
        (palette.field, palette.text)
    };
    // The closed line is already inside the frame.
    let before = FIELD_PADDING - if is_closed { 3.0 } else { 0.0 };
    let mut place = item.rcItem;
    // SAFETY: the context and the list are those of the message; the brush is deleted.
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color_ref(back)));
        FillRect(item.hDC, &place, brush);
        let _ = DeleteObject(brush.into());
        let index = WPARAM(item.itemID as usize);
        let length = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, Some(index), None).0;
        // There is no line when nothing is chosen.
        let Ok(length) = usize::try_from(length as i32) else {
            return;
        };
        let mut name = vec![0u16; length + 1];
        SendMessageW(
            item.hwndItem,
            CB_GETLBTEXT,
            Some(index),
            Some(LPARAM(name.as_mut_ptr() as isize)),
        );
        name.truncate(length);
        place.left += (before * scale).round() as i32;
        SetTextColor(item.hDC, COLORREF(color_ref(text)));
        SetBkMode(item.hDC, TRANSPARENT);
        let how = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
        DrawTextW(item.hDC, &mut name, &mut place, how);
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

fn field_font(family: &HSTRING, size: f32) -> HFONT {
    let height = size.round() as i32;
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
