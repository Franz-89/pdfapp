//! What Windows sends to the window.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, HDC, ScreenToClient, SetBkColor, SetTextColor,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::RevokeDragDrop;
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::SystemServices::MK_CONTROL;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

use super::keyboard::{held, is_repeated, key};
use super::{
    LEAST_WINDOW, Shell, TIMER_CARET, TIMER_DRAG, TIMER_FINGER, TIMER_FOLLOW, TIMER_MEASURE,
    TIMER_PAINT_AGAIN, TIMER_PIECES, TIMER_PROGRESS, TIMER_READING, TIMER_REST, TIMER_TELL,
    TIMER_TIP, TIMER_WAIT, WM_NEXT_FRAME, WM_PERFORM, WM_TEXT_SIZE, WM_USE_WAITING, WM_WAKE,
    automation, gdi, instance, native, system,
};
#[cfg(debug_assertions)]
use super::{WM_COUNT_DRAWINGS, WM_DRAW_WRONG, WM_LEAVE_THE_REST, WM_LOSE_DEVICE, WM_USE_JAPANESE};
use crate::ui::{DropKind, Ending, Event, Key, Point, TextStyle, View};

impl Shell {
    pub(super) fn message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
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
            WM_MOVE => {
                self.hide_tip();
                DONE
            }
            WM_ENABLE => {
                if wparam.0 != 0 {
                    self.inbox.dialog_has_gone();
                }
                None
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
                // The places of before are of another size.
                self.view.borrow_mut().forget_press();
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
                match wparam.0 {
                    TIMER_FOLLOW => {
                        self.set_timer(TIMER_FOLLOW, None);
                        self.rebuild();
                    }
                    TIMER_FINGER => self.finger_stays(),
                    TIMER_CARET => self.blink(),
                    TIMER_WAIT => {
                        self.set_timer(TIMER_WAIT, None);
                        self.tell(Event::TimeIsUp);
                    }
                    TIMER_REST => {
                        self.set_timer(TIMER_REST, None);
                        self.view.borrow_mut().rested();
                    }
                    TIMER_DRAG => {
                        self.look_while_dragging();
                        self.change(|view| view.drag_further(held()));
                    }
                    TIMER_PAINT_AGAIN => {
                        self.set_timer(TIMER_PAINT_AGAIN, None);
                        self.redraw();
                    }
                    TIMER_PROGRESS => {
                        #[cfg(debug_assertions)]
                        super::trace::note("something moves by itself");
                        self.redraw();
                    }
                    TIMER_TELL => self.tell_all(),
                    TIMER_READING => self.reading_takes_long(),
                    TIMER_TIP => self.tip_is_due(),
                    TIMER_MEASURE => self.go_on_measuring(),
                    TIMER_PIECES => self.go_on_with_pieces(),
                    _ => return None,
                }
                DONE
            }
            WM_WAKE => {
                self.wake();
                DONE
            }
            WM_PERFORM => {
                self.perform();
                DONE
            }
            WM_TEXT_SIZE => {
                self.follow_text_size();
                DONE
            }
            WM_NEXT_FRAME => {
                self.next_frame();
                DONE
            }
            WM_COPYDATA => {
                // SAFETY: Windows gives the structure of this message.
                let files = unsafe { instance::read(&*(lparam.0 as *const COPYDATASTRUCT))? };
                if !self.app.borrow().takes_files() {
                    return Some(LRESULT(instance::REFUSED));
                }
                self.tell(Event::Handed(files));
                instance::come_to_front(self.window());
                Some(LRESULT(instance::TAKEN))
            }

            WM_CLOSE => {
                if self.app.borrow_mut().close() {
                    self.leave();
                } else {
                    self.rebuild();
                }
                DONE
            }
            WM_QUERYENDSESSION => {
                let ending = self.app.borrow_mut().ending();
                self.rebuild();
                let Ending::Busy(why) = ending else {
                    return Some(LRESULT(1));
                };
                self.is_blocking_end.set(true);
                // Windows shows the reason, and the person can wait or end everything.
                // SAFETY: a window of ours; Windows copies the text.
                let _ = unsafe { ShutdownBlockReasonCreate(self.window(), &HSTRING::from(why)) };
                Some(LRESULT(0))
            }
            WM_ENDSESSION => {
                if self.is_blocking_end.replace(false) {
                    // SAFETY: a window of ours.
                    let _ = unsafe { ShutdownBlockReasonDestroy(self.window()) };
                }
                if wparam.0 != 0 {
                    self.stop_everything();
                }
                DONE
            }
            WM_ACTIVATE => {
                if wparam.0 as u32 & 0xFFFF != WA_INACTIVE {
                    self.look_at_button();
                    self.tell(Event::CameToFront);
                }
                // Windows gives the keyboard back.
                None
            }

            WM_SETFOCUS => {
                self.set_active(true);
                self.begin();
                // The focus may be in a field: also when the person comes back to the window.
                self.place_keyboard();
                // Otherwise it is said at the end, with the rest.
                if !self.is_rebuilding.get() {
                    self.tell_focus();
                }
                DONE
            }
            WM_KILLFOCUS => {
                // The keyboard goes to a field, or to another program: it is not ours to take
                // back, so nothing else follows.
                let to = HWND(wparam.0 as *mut _);
                // SAFETY: only reads.
                let is_ours = unsafe { IsChild(self.window(), to) }.as_bool();
                self.set_active(is_ours);
                self.stop_composing();
                self.tend_the_text();
                let has_given_up = self.view.borrow_mut().pointer_cancelled();
                if has_given_up && !is_ours {
                    // What a rectangle had selected is as before.
                    self.settle();
                }
                self.redraw();
                DONE
            }
            // Alt alone looks for a menu bar, and without one the next key would be lost.
            WM_SYSCOMMAND if wparam.0 as u32 & 0xFFF0 == SC_KEYMENU && lparam.0 == 0 => DONE,
            WM_KEYDOWN => {
                let key = key(VIRTUAL_KEY(wparam.0 as u16))?;
                if is_repeated(lparam) && matches!(key, Key::Enter | Key::Space) {
                    return DONE;
                }
                let is_used = self.view.borrow_mut().key_down(key, held());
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

            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP
                if self.is_of_another_pointer() =>
            {
                DONE
            }
            WM_MOUSEMOVE => {
                self.look_at_movement(wparam);
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.window(),
                    dwHoverTime: 0,
                };
                // SAFETY: the structure says its size.
                let _ = unsafe { TrackMouseEvent(&mut leave) };
                let at = self.pointer(lparam);
                let mut on_screen = client_point(lparam);
                // SAFETY: a window of ours and a point.
                let _ = unsafe { ClientToScreen(self.window(), &mut on_screen) };
                let is_still = self.mouse_at.replace(on_screen) == on_screen;
                let before = self.mouse_was_at(on_screen);
                self.change(|view| {
                    for at in before {
                        view.pointer_moved(at, held());
                    }
                    if is_still {
                        view.moved_under_pointer(at);
                    }
                    view.pointer_moved(at, held());
                });
                DONE
            }
            WM_MOUSELEAVE => {
                self.change(View::pointer_left);
                DONE
            }
            WM_LBUTTONDOWN => {
                // SAFETY: a window of ours; it gets the pointer until the button goes up.
                unsafe { SetCapture(self.window()) };
                let is_soon = self.is_pressed_again();
                self.press_begins();
                self.mouse_is_pressed_at(lparam);
                self.change(|view| {
                    let at = self.pointer(lparam);
                    if is_soon {
                        view.pointer_again(at, held());
                    } else {
                        view.pointer_down(at, held());
                    }
                });
                DONE
            }
            WM_LBUTTONDBLCLK => {
                // SAFETY: as above.
                unsafe { SetCapture(self.window()) };
                self.is_pressed_again();
                self.press_begins();
                self.change(|view| view.pointer_twice(self.pointer(lparam), held()));
                DONE
            }
            WM_CONTEXTMENU => {
                // The keyboard says it with a point that cannot be.
                if lparam.0 as i32 == -1 {
                    self.change(View::menu_by_key);
                    return DONE;
                }
                let mut at = client_point(lparam);
                // SAFETY: a window of ours. This message has the point on the screen.
                let _ = unsafe { ScreenToClient(self.window(), &mut at) };
                if wparam.0 != self.window().0 as usize || at.y < 0 {
                    // Of a field, or of the title bar.
                    return None;
                }
                self.change(|view| view.menu_at(self.logical(at)));
                DONE
            }
            WM_LBUTTONUP => {
                self.press_ends();
                self.change(|view| view.pointer_up(self.pointer(lparam), held()));
                // SAFETY: only gives the pointer back.
                let _ = unsafe { ReleaseCapture() };
                DONE
            }
            WM_CAPTURECHANGED => {
                self.look_at_button();
                self.press_ends();
                self.change(View::mouse_is_taken);
                DONE
            }
            WM_MOUSEWHEEL => {
                // A step of the wheel is 120; a touchpad sends much less, and often.
                let steps = f32::from((wparam.0 >> 16) as i16) / 120.0;
                let page = self.pixels()?.height / self.scale() * 0.9;
                let line = self.view.borrow().metrics().line(TextStyle::Body);
                let step = system::wheel_lines().map_or(page, |lines| lines as f32 * line);
                let mut at = client_point(lparam);
                // SAFETY: a window of ours. This message has the point on the screen.
                let _ = unsafe { ScreenToClient(self.window(), &mut at) };
                let at = self.logical(at);
                let zooms = wparam.0 as u32 & MK_CONTROL.0 != 0;
                // On the pages a step is always as long.
                if self.wheel_on_board(at, 0.0, -steps) {
                    return DONE;
                }
                self.change(|view| {
                    if !(zooms && view.zoom(at, steps)) {
                        view.wheel(at, -steps * step);
                    }
                });
                DONE
            }
            WM_CHAR
            | WM_IME_SETCONTEXT
            | WM_IME_STARTCOMPOSITION
            | WM_IME_COMPOSITION
            | WM_IME_ENDCOMPOSITION => self.letters(message, wparam, lparam),
            WM_RENDERFORMAT => {
                self.render_copied(wparam.0 as u32);
                DONE
            }
            WM_RENDERALLFORMATS => {
                self.render_all_copied();
                DONE
            }
            WM_DESTROYCLIPBOARD => {
                self.forget_copied();
                DONE
            }
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
                self.finger(message, wparam, lparam)
            }
            WM_MOUSEHWHEEL => {
                let steps = f32::from((wparam.0 >> 16) as i16) / 120.0;
                let mut at = client_point(lparam);
                // SAFETY: as above.
                let _ = unsafe { ScreenToClient(self.window(), &mut at) };
                let is_used = self.wheel_on_board(self.logical(at), steps, 0.0);
                is_used.then_some(LRESULT(0))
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
                    let at = self.logical(at);
                    let is_link = self.view.borrow().is_link_at(at);
                    // Until a dialog of Windows appears, which can take a while: then the window
                    // is disabled and does not hear of the pointer.
                    let is_opening = self.inbox.is_asking() || self.shows_reading();
                    let shape = match (is_opening, is_link) {
                        (true, _) => IDC_APPSTARTING,
                        (false, true) => IDC_HAND,
                        (false, false) => self.board_pointer(at).unwrap_or(IDC_ARROW),
                    };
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
            #[cfg(debug_assertions)]
            WM_COUNT_DRAWINGS => Some(LRESULT(self.drawings.get() as isize)),
            #[cfg(debug_assertions)]
            WM_LEAVE_THE_REST => {
                self.leaves_the_rest.set(wparam.0 != 0);
                if wparam.0 == 0 {
                    self.rebuild();
                }
                DONE
            }
            #[cfg(debug_assertions)]
            WM_USE_JAPANESE => Some(LRESULT(self.use_japanese().into())),
            #[cfg(debug_assertions)]
            WM_DRAW_WRONG => {
                self.painter.borrow_mut().fault = super::painter::Fault::numbered(wparam.0);
                self.redraw();
                DONE
            }
            WM_DESTROY => {
                self.inbox.close();
                self.taskbar.borrow_mut().release();
                // SAFETY: tells UI Automation that the window goes, and ends the loop.
                unsafe {
                    let _ = RevokeDragDrop(self.window());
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

    /// The button of the mouse goes down: whether that is less than a double click after the
    /// last time. Windows says it by itself only of the second time, and of a still hand.
    pub(super) fn is_pressed_again(&self) -> bool {
        // SAFETY: only reads.
        let (now, moment) = unsafe { (GetMessageTime() as u32, GetDoubleClickTime()) };
        let before = self.pressed_at.replace(Some(now));
        before.is_some_and(|before| now.wrapping_sub(before) <= moment)
    }

    /// The background has news, or somebody has left something in the inbox.
    fn wake(&self) {
        self.inbox.has_come();
        let events = self.inbox.take();
        let has_events = !events.is_empty();
        for event in events {
            self.give(event);
        }
        let focus = self.view.borrow().focus().cloned();
        self.app.borrow_mut().keyboard_on(focus);
        let has_news = self.app.borrow_mut().pump();
        if has_events {
            self.rebuild();
        } else if has_news {
            #[cfg(debug_assertions)]
            if self.leaves_the_rest.get() {
                self.follow_only_on_the_pages();
                return;
            }
            self.follow();
        }
    }

    /// So many steps of the wheel to the right and down.
    fn wheel_on_board(&self, at: Point, x: f32, y: f32) -> bool {
        const STEP: f32 = 60.0;
        let is_used = self
            .view
            .borrow_mut()
            .wheel_on_board(at, x * STEP, y * STEP, held());
        if is_used {
            self.settle();
        }
        is_used
    }

    /// Windows is closing the program when this returns, so this is the only place that waits:
    /// for the job to stop and to remove what it was writing.
    fn stop_everything(&self) {
        const LONGEST: Duration = Duration::from_secs(4);
        let start = Instant::now();
        while !self.app.borrow_mut().stop_now() && start.elapsed() < LONGEST {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // For what is dragged from other programs.

    pub(super) fn could_drop(&self, paths: &[PathBuf]) -> Option<DropKind> {
        self.app.borrow().could_drop(paths)
    }

    pub(super) fn dragged_over(&self, is_over: bool) {
        self.app.borrow_mut().dragged_over(is_over);
        self.rebuild();
    }

    /// At every movement of what is held over the window.
    pub(super) fn dragged_to(&self, files: &[PathBuf], at: Point) {
        let is_on_board = self.view.borrow().is_over_board(at);
        let at = is_on_board.then_some(at);
        // Out of the condition, or the app would still be in use while it is shown.
        let is_other = self.app.borrow_mut().dragged_to(files, at);
        if is_other {
            self.rebuild();
        }
    }

    pub(super) fn drop_over(&self, at: Option<Point>) -> Option<usize> {
        let position = self.view.borrow_mut().drop_over(at);
        self.settle();
        position
    }
}

/// The two numbers of 16 bits of a message of the mouse, which can be negative.
pub(super) fn client_point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    }
}

/// # Safety
/// Called by Windows. The pointer given to `CreateWindowExW` comes from an `Rc<Shell>`.
pub(super) unsafe extern "system" fn procedure(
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
        // The others are noted when they are answered. This one may never be, and then it must be known
        // whether it came.
        #[cfg(debug_assertions)]
        if message == WM_LBUTTONUP {
            super::trace::note("up arrives");
        }
        let answer = shell.message(message, wparam, lparam);
        #[cfg(debug_assertions)]
        super::trace::message(&shell, message, wparam, lparam);
        match answer {
            Some(result) => result,
            None => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}
