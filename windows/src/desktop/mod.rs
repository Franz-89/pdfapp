//! The window: takes what Windows sends to the view, and what the view wants back to Windows.
//!
//! Everything runs on one thread, but Windows calls the window back in the middle of many of
//! its own functions: to give the keyboard to a field sends messages here before it returns.
//! So nothing stays borrowed during a call that can send messages.

mod automation;
mod native;
mod painter;
mod system;

use std::cell::{Cell, Ref, RefCell};
use std::rc::{Rc, Weak};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, HBRUSH, HDC, InvalidateRect, PAINTSTRUCT,
    ScreenToClient, SetBkColor, SetTextColor, UpdateWindow,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

use crate::home::{LEAST_WINDOW, WINDOW};
use crate::ui::{App, Color, Content, Element, Event, Id, Key, Palette, Point, View, point, size};
use native::{Natives, Wants};
use painter::{Painter, Scene};
use system::LaunchTime;

/// Uses the elements in `Shell::waiting`.
const WM_USE_WAITING: u32 = WM_APP;
/// Sent by the tests to a debug build: the next drawing behaves as if the graphics card had
/// been restarted.
#[cfg(debug_assertions)]
const WM_LOSE_DEVICE: u32 = WM_APP + 1;

const TIMER_PROGRESS: usize = 1;
const TIMER_PAINT_AGAIN: usize = 2;

/// Shows the app in a window until it is closed.
pub fn run(app: Box<dyn App>) -> Result<()> {
    let launch = LaunchTime::if_asked();
    // SAFETY: the calls to make a window and its loop, on one thread.
    unsafe {
        // UI Automation and the file dialogs need it.
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        system::follow_dark_menus();
        let result = Shell::open(app, launch).and_then(|shell| shell.answer_until_closed());
        CoUninitialize();
        result
    }
}

pub struct Shell {
    this: Weak<Shell>,
    window: Cell<HWND>,
    app: RefCell<Box<dyn App>>,
    view: RefCell<View>,
    painter: RefCell<Painter>,
    natives: RefCell<Natives>,
    palette: Cell<Palette>,
    brushes: Cell<Brushes>,
    scale: Cell<f32>,
    /// The keyboard is in this window, on an element or in a field.
    active: Cell<bool>,
    /// What an assistive program asked to use.
    waiting: RefCell<Vec<Id>>,
    title: RefCell<String>,
    launch: RefCell<Option<LaunchTime>>,
    painted: Cell<bool>,
    has_timer: Cell<bool>,
}

/// What is behind the text of the fields.
#[derive(Clone, Copy, Default)]
struct Brushes {
    field: HBRUSH,
    disabled: HBRUSH,
}

impl Brushes {
    fn new(palette: &Palette) -> Brushes {
        // SAFETY: the arguments are values.
        let brush = |color| unsafe { CreateSolidBrush(gdi(color)) };
        Brushes {
            field: brush(palette.field),
            disabled: brush(palette.disabled_fill),
        }
    }

    fn delete(self) {
        for brush in [self.field, self.disabled] {
            // SAFETY: nobody uses them any more.
            let _ = unsafe { DeleteObject(brush.into()) };
        }
    }
}

fn gdi(color: Color) -> COLORREF {
    COLORREF(system::color_ref(color))
}

impl Shell {
    fn open(app: Box<dyn App>, launch: Option<LaunchTime>) -> Result<Rc<Shell>> {
        let palette = system::palette();
        let painter = Painter::new()?;
        let title = app.title();
        let shell = Rc::new_cyclic(|this| Shell {
            this: this.clone(),
            window: Cell::default(),
            app: RefCell::new(app),
            view: RefCell::new(View::new()),
            painter: RefCell::new(painter),
            natives: RefCell::default(),
            palette: Cell::new(palette),
            brushes: Cell::new(Brushes::new(&palette)),
            scale: Cell::new(1.0),
            active: Cell::new(false),
            waiting: RefCell::default(),
            title: RefCell::new(title.clone()),
            launch: RefCell::new(launch),
            painted: Cell::new(false),
            has_timer: Cell::new(false),
        });
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        // SAFETY: the window keeps a reference to the shell until WM_NCDESTROY.
        unsafe {
            let instance = HINSTANCE::from(GetModuleHandleW(None)?);
            let class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("PdfappWindow"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                &windows::core::HSTRING::from(title),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                Some(instance),
                Some(Rc::as_ptr(&shell).cast()),
            )?;
            // Known only now: the scale of the screen where Windows put the window.
            shell.scale.set(GetDpiForWindow(window) as f32 / 96.0);
            let (width, height) = shell.outer_size(WINDOW);
            let free = shell.free_screen();
            let (width, height) = (
                width.min(free.right - free.left),
                height.min(free.bottom - free.top),
            );
            let mut place = RECT::default();
            GetWindowRect(window, &mut place)?;
            let x = place.left.min(free.right - width).max(free.left);
            let y = place.top.min(free.bottom - height).max(free.top);
            system::paint_title_bar(window, &palette);
            SetWindowPos(window, None, x, y, width, height, SWP_NOZORDER)?;
            shell.rebuild();
            // Drawn before it is seen, or it would appear white for a moment.
            system::set_hidden(window, true);
            let _ = ShowWindow(window, SW_SHOWDEFAULT);
            let _ = UpdateWindow(window);
            system::set_hidden(window, false);
        }
        Ok(shell)
    }

    fn answer_until_closed(self: Rc<Self>) -> Result<()> {
        let mut message = MSG::default();
        // SAFETY: the loop of messages of this thread.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                if !self.takes_from_field(&message) {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        Ok(())
    }

    // For the other parts.

    pub fn window(&self) -> HWND {
        self.window.get()
    }

    pub fn view(&self) -> Ref<'_, View> {
        self.view.borrow()
    }

    pub fn scale(&self) -> f32 {
        self.scale.get()
    }

    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// From the pixels of the window.
    pub fn logical(&self, at: POINT) -> Point {
        point(at.x as f32 / self.scale(), at.y as f32 / self.scale())
    }

    pub fn native_window(&self, id: &Id) -> Option<HWND> {
        self.natives.borrow().window(id)
    }

    pub fn native_id(&self, window: HWND) -> Option<Id> {
        self.natives.borrow().id(window).cloned()
    }

    /// Changes the view and does what follows.
    pub fn change(&self, how: impl FnOnce(&mut View)) {
        how(&mut self.view.borrow_mut());
        self.settle();
    }

    /// Uses an element after having answered to who asks.
    pub fn use_later(&self, id: &Id) {
        self.waiting.borrow_mut().push(id.clone());
        // SAFETY: a message to a window of ours.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_USE_WAITING, WPARAM(0), LPARAM(0)) };
    }

    // From an event to the screen.

    /// Gives the events to the app, shows what it wants now, and tells Windows.
    fn settle(&self) {
        let events = self.view.borrow_mut().take_events();
        if events.is_empty() {
            self.apply();
            return;
        }
        for event in events {
            self.app.borrow_mut().handle(event);
        }
        self.rebuild();
    }

    fn rebuild(&self) {
        let Some(pixels) = self.pixels() else {
            return;
        };
        let room = size(pixels.width / self.scale(), pixels.height / self.scale());
        {
            let app = self.app.borrow();
            let mut painter = self.painter.borrow_mut();
            painter.start_round();
            self.view.borrow_mut().show(&**app, room, &mut *painter);
        }
        let title = self.app.borrow().title();
        if *self.title.borrow() != title {
            // SAFETY: Windows copies the text.
            let _ = unsafe {
                SetWindowTextW(self.window(), &windows::core::HSTRING::from(title.as_str()))
            };
            self.title.replace(title);
        }
        self.apply();
    }

    fn apply(&self) {
        self.arrange_natives();
        self.place_keyboard();
        let changes = self.view.borrow_mut().take_changes();
        if !changes.is_empty() {
            automation::announce(&self.this, &changes);
        }
        if self.view.borrow_mut().take_redraw() {
            self.redraw();
        }
        self.keep_progress_moving();
    }

    /// While the fields change they are out of the shell, so what they say in the meantime,
    /// which comes from us and not from the person, is not heard.
    fn arrange_natives(&self) {
        let wants = Wants::of(&self.view.borrow());
        let font = self.painter.borrow().fonts().field().clone();
        let mut natives = self.natives.take();
        let (window, palette) = (self.window(), self.palette.get());
        let arranged = natives.arrange(window, &wants, self.scale(), &palette, &font);
        debug_assert!(arranged.is_ok(), "{arranged:?}");
        self.natives.replace(natives);
    }

    /// The keyboard goes to the field that has the focus, or to the window for the elements
    /// that are drawn.
    fn place_keyboard(&self) {
        if !self.is_active() {
            return;
        }
        let field = self.view.borrow().focus().cloned();
        let field = field.and_then(|id| self.native_window(&id));
        let wanted = field.unwrap_or(self.window());
        // SAFETY: windows of ours, on their thread.
        unsafe {
            if GetFocus() != wanted {
                let _ = SetFocus(Some(wanted));
            }
        }
    }

    fn keep_progress_moving(&self) {
        let is_moving = system::has_animations()
            && self.view.borrow().items().iter().any(|item| {
                let content = item.element().map(|element| element.content());
                matches!(content, Some(Content::Progress { done: None }))
                    && !item.visible().is_empty()
            });
        if is_moving != self.has_timer.replace(is_moving) {
            // SAFETY: a timer of our window.
            unsafe {
                if is_moving {
                    SetTimer(Some(self.window()), TIMER_PROGRESS, 33, None);
                } else {
                    let _ = KillTimer(Some(self.window()), TIMER_PROGRESS);
                }
            }
        }
    }

    fn redraw(&self) {
        // SAFETY: a window of ours.
        let _ = unsafe { InvalidateRect(Some(self.window()), None, false) };
    }

    // Sizes.

    /// Of the content, in physical pixels. `None` when the window is minimized.
    fn pixels(&self) -> Option<crate::ui::Size> {
        let mut client = RECT::default();
        // SAFETY: a place for the result.
        unsafe { GetClientRect(self.window(), &mut client) }.ok()?;
        (client.right > 0 && client.bottom > 0)
            .then(|| size(client.right as f32, client.bottom as f32))
    }

    /// The size in physical pixels of a window with this content.
    fn outer_size(&self, content: crate::ui::Size) -> (i32, i32) {
        let mut outer = RECT {
            right: (content.width * self.scale()).round() as i32,
            bottom: (content.height * self.scale()).round() as i32,
            ..Default::default()
        };
        let dpi = (self.scale() * 96.0).round() as u32;
        // SAFETY: a place for the result.
        let _ = unsafe {
            AdjustWindowRectExForDpi(
                &mut outer,
                WS_OVERLAPPEDWINDOW,
                false,
                WINDOW_EX_STYLE(0),
                dpi,
            )
        };
        (outer.right - outer.left, outer.bottom - outer.top)
    }

    /// The screen without the task bar.
    fn free_screen(&self) -> RECT {
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure says its size.
        let found = unsafe {
            let monitor = MonitorFromWindow(self.window(), MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info)
        };
        if found.as_bool() {
            info.rcWork
        } else {
            RECT {
                right: i32::MAX,
                bottom: i32::MAX,
                ..Default::default()
            }
        }
    }

    // Drawing.

    fn paint(&self) {
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: BeginPaint has its EndPaint.
        unsafe { BeginPaint(self.window(), &mut paint) };
        let drawn = match self.pixels() {
            Some(pixels) => {
                let view = self.view.borrow();
                let scene = Scene {
                    view: &view,
                    palette: &self.palette.get(),
                    scale: self.scale(),
                    is_active: self.is_active(),
                    phase: phase(),
                };
                self.painter
                    .borrow_mut()
                    .paint(self.window(), pixels, &scene)
            }
            None => Ok(()),
        };
        // SAFETY: as above.
        unsafe {
            let _ = EndPaint(self.window(), &paint);
            if drawn.is_err() {
                // The graphics card may be starting again: not at once, or it would never end.
                SetTimer(Some(self.window()), TIMER_PAINT_AGAIN, 500, None);
                return;
            }
        }
        if !self.painted.replace(true)
            && let Some(launch) = self.launch.take()
        {
            launch.report();
            // SAFETY: a message to a window of ours.
            let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    fn follow_theme(&self) {
        system::refresh_menus();
        let palette = system::palette();
        if self.palette.replace(palette) == palette {
            return;
        }
        self.brushes.replace(Brushes::new(&palette)).delete();
        system::paint_title_bar(self.window(), &palette);
        self.arrange_natives();
        self.natives.borrow().redraw();
        self.redraw();
    }

    // The keyboard and the fields.

    /// The keys that leave a field, or that a field would answer with a beep.
    fn takes_from_field(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN || message.hwnd == self.window() {
            return false;
        }
        let natives = self.natives.borrow();
        let Some(id) = natives.id(message.hwnd).cloned() else {
            return false;
        };
        let is_combo = natives.is_combo(message.hwnd);
        drop(natives);
        let key = VIRTUAL_KEY(message.wParam.0 as u16);
        if key == VK_TAB && !is_down(VK_CONTROL) {
            self.change(|view| {
                view.key_down(tab());
            });
            return true;
        }
        if key == VK_RETURN && !is_combo {
            let is_repeated = message.lParam.0 & (1 << 30) != 0;
            if !is_repeated {
                self.change(|view| view.tell(Event::Submitted(id)));
            }
            return true;
        }
        false
    }

    /// Something happened in a field.
    fn heard(&self, field: HWND, code: u32) {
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

    fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            self.redraw();
        }
    }

    // Messages.

    fn message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        match message {
            WM_PAINT => {
                self.paint();
                DONE
            }
            // Everything is drawn in WM_PAINT: erasing before would flicker.
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_SIZE => {
                self.rebuild();
                DONE
            }
            WM_GETMINMAXINFO => {
                let (width, height) = self.outer_size(LEAST_WINDOW);
                let free = self.free_screen();
                // SAFETY: Windows gives the structure of this message.
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                // On a small screen with a large scale, a window that fits comes first.
                info.ptMinTrackSize.x = width.min(free.right - free.left);
                info.ptMinTrackSize.y = height.min(free.bottom - free.top);
                DONE
            }
            WM_DPICHANGED => {
                self.scale.set((wparam.0 & 0xFFFF) as f32 / 96.0);
                // SAFETY: Windows gives the new place of the window.
                unsafe {
                    let place = *(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        self.window(),
                        None,
                        place.left,
                        place.top,
                        place.right - place.left,
                        place.bottom - place.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.rebuild();
                DONE
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                self.follow_theme();
                None
            }
            WM_TIMER => {
                if wparam.0 == TIMER_PAINT_AGAIN {
                    // SAFETY: a timer of our window.
                    let _ = unsafe { KillTimer(Some(self.window()), TIMER_PAINT_AGAIN) };
                }
                self.redraw();
                DONE
            }

            WM_SETFOCUS => {
                self.set_active(true);
                // The focus may be in a field: also when the person comes back to the window.
                self.place_keyboard();
                let focus = self.view.borrow().focus().cloned();
                automation::announce(&self.this, &[crate::ui::Change::Focus(focus)]);
                DONE
            }
            WM_KILLFOCUS => {
                // The keyboard goes to a field, or to another program: it is not ours to take
                // back, so nothing else follows.
                let to = HWND(wparam.0 as *mut _);
                // SAFETY: only reads.
                self.set_active(unsafe { IsChild(self.window(), to) }.as_bool());
                self.view.borrow_mut().pointer_cancelled();
                self.redraw();
                DONE
            }
            WM_KEYDOWN => {
                let is_repeated = lparam.0 & (1 << 30) != 0;
                let key = key(VIRTUAL_KEY(wparam.0 as u16))?;
                if is_repeated && matches!(key, Key::Enter | Key::Space) {
                    return DONE;
                }
                let is_used = self.view.borrow_mut().key_down(key);
                self.settle();
                is_used.then_some(LRESULT(0))
            }
            WM_KEYUP => {
                let key = key(VIRTUAL_KEY(wparam.0 as u16))?;
                self.change(|view| {
                    view.key_up(key);
                });
                DONE
            }
            WM_COMMAND if lparam.0 != 0 => {
                let code = (wparam.0 >> 16) as u32 & 0xFFFF;
                self.heard(HWND(lparam.0 as *mut _), code);
                DONE
            }
            WM_DRAWITEM => {
                // SAFETY: Windows gives the structure of this message.
                unsafe {
                    let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
                    native::draw_choice(item, &self.palette.get(), self.scale());
                }
                Some(LRESULT(1))
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
                let palette = self.palette.get();
                let brushes = self.brushes.get();
                let (text, back, brush) = if message == WM_CTLCOLORSTATIC {
                    (palette.disabled, palette.disabled_fill, brushes.disabled)
                } else {
                    (palette.text, palette.field, brushes.field)
                };
                let context = HDC(wparam.0 as *mut _);
                // SAFETY: Windows gives the context to prepare.
                unsafe {
                    SetTextColor(context, gdi(text));
                    SetBkColor(context, gdi(back));
                }
                Some(LRESULT(brush.0 as isize))
            }

            WM_MOUSEMOVE => {
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.window(),
                    dwHoverTime: 0,
                };
                // SAFETY: the structure says its size.
                let _ = unsafe { TrackMouseEvent(&mut leave) };
                self.change(|view| view.pointer_moved(self.pointer(lparam)));
                DONE
            }
            WM_MOUSELEAVE => {
                self.change(View::pointer_left);
                DONE
            }
            WM_LBUTTONDOWN => {
                // SAFETY: a window of ours; it gets the pointer until the button goes up.
                unsafe { SetCapture(self.window()) };
                self.change(|view| view.pointer_down(self.pointer(lparam)));
                DONE
            }
            WM_LBUTTONUP => {
                self.change(|view| view.pointer_up(self.pointer(lparam)));
                // SAFETY: only gives the pointer back.
                let _ = unsafe { ReleaseCapture() };
                DONE
            }
            WM_CAPTURECHANGED => {
                self.change(View::pointer_cancelled);
                DONE
            }
            WM_MOUSEWHEEL => {
                // A step of the wheel is 120; a touchpad sends much less, and often.
                let steps = f32::from((wparam.0 >> 16) as i16) / 120.0;
                let page = self.pixels()?.height / self.scale() * 0.9;
                let line = crate::ui::TextStyle::Body.line_height();
                let step = system::wheel_lines().map_or(page, |lines| lines as f32 * line);
                let mut at = client_point(lparam);
                // SAFETY: a window of ours. This message has the point on the screen.
                let _ = unsafe { ScreenToClient(self.window(), &mut at) };
                self.change(|view| view.wheel(self.logical(at), -steps * step));
                DONE
            }
            WM_SETCURSOR if lparam.0 as u32 & 0xFFFF == HTCLIENT => {
                if wparam.0 != self.window().0 as usize {
                    // A field has its own.
                    return None;
                }
                let mut at = POINT::default();
                // SAFETY: places for the results, and a pointer of Windows.
                unsafe {
                    let _ = GetCursorPos(&mut at);
                    let _ = ScreenToClient(self.window(), &mut at);
                    let is_link = self.view.borrow().is_link_at(self.logical(at));
                    let shape = if is_link { IDC_HAND } else { IDC_ARROW };
                    SetCursor(LoadCursorW(None, shape).ok());
                }
                Some(LRESULT(1))
            }

            WM_GETOBJECT if lparam.0 as i32 == UiaRootObjectId => {
                let root = automation::Root::provider(self.this.clone());
                // SAFETY: the answer that UI Automation asks for.
                Some(unsafe { UiaReturnRawElementProvider(self.window(), wparam, lparam, &root) })
            }
            WM_USE_WAITING => {
                let waiting = self.waiting.take();
                self.change(|view| waiting.iter().for_each(|id| view.use_element(id)));
                DONE
            }
            #[cfg(debug_assertions)]
            WM_LOSE_DEVICE => {
                self.painter.borrow_mut().lose_device = true;
                self.redraw();
                DONE
            }
            WM_DESTROY => {
                // SAFETY: tells UI Automation that the window goes, and ends the loop.
                unsafe {
                    let none: Option<&IRawElementProviderSimple> = None;
                    UiaReturnRawElementProvider(self.window(), WPARAM(0), LPARAM(0), none);
                    // Here and not later: with the thread half closed the graphics driver
                    // makes the program end with an error.
                    self.painter.borrow_mut().release();
                    PostQuitMessage(0);
                }
                DONE
            }
            _ => None,
        }
    }

    fn pointer(&self, lparam: LPARAM) -> Point {
        self.logical(client_point(lparam))
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.brushes.get().delete();
    }
}

/// The line of a drop-down list that the app has chosen.
fn chosen(element: &Element) -> Option<usize> {
    match element.content() {
        Content::Combo { selected, .. } => *selected,
        _ => None,
    }
}

/// Where the bar of unknown progress is now.
fn phase() -> f32 {
    const ROUND: u64 = 1600;
    // SAFETY: only reads the clock.
    let now = unsafe { GetTickCount64() };
    if system::has_animations() {
        (now % ROUND) as f32 / ROUND as f32
    } else {
        0.5
    }
}

/// The two numbers of 16 bits of a message of the mouse, which can be negative.
fn client_point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: only reads.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

fn tab() -> Key {
    if is_down(VK_SHIFT) {
        Key::BackTab
    } else {
        Key::Tab
    }
}

fn key(key: VIRTUAL_KEY) -> Option<Key> {
    Some(match key {
        VK_TAB if !is_down(VK_CONTROL) => tab(),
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

/// # Safety
/// Called by Windows. The pointer given to `CreateWindowExW` comes from an `Rc<Shell>`.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the window owns a reference to the shell from WM_NCCREATE to WM_NCDESTROY, and
    // one more is held during the call.
    unsafe {
        if message == WM_NCCREATE {
            let created = &*(lparam.0 as *const CREATESTRUCTW);
            let shell = created.lpCreateParams as *const Shell;
            Rc::increment_strong_count(shell);
            (*shell).window.set(window);
            SetWindowLongPtrW(window, GWLP_USERDATA, shell as isize);
            return DefWindowProcW(window, message, wparam, lparam);
        }
        let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shell;
        if pointer.is_null() {
            return DefWindowProcW(window, message, wparam, lparam);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            drop(Rc::from_raw(pointer));
            return DefWindowProcW(window, message, wparam, lparam);
        }
        Rc::increment_strong_count(pointer);
        let shell = Rc::from_raw(pointer);
        match shell.message(message, wparam, lparam) {
            Some(result) => result,
            None => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}
