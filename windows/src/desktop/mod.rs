//! The window: takes what Windows sends to the view, and what the view wants back to Windows.
//!
//! Everything runs on one thread, but Windows calls the window back in the middle of many of
//! its own functions: to give the keyboard to a field sends messages here before it returns.
//! So nothing stays borrowed during a call that can send messages.

mod automation;
mod board;
mod choose;
mod clipboard;
mod drawing;
mod drop;
mod first_page;
pub mod inbox;
pub mod instance;
mod keyboard;
mod measure;
mod measure_board;
mod measure_pieces;
mod menu;
mod messages;
mod native;
mod open;
mod painter;
mod reading;
mod release;
mod system;
mod taskbar;
mod tasks;
mod text_size;
mod tips;
mod told;
mod touch;
#[cfg(debug_assertions)]
mod trace;
mod traces;
mod writing;

use std::cell::{Cell, Ref, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, HBRUSH, InvalidateRect, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, OleInitialize, OleUninitialize, RegisterDragDrop};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result};

use crate::home::{LEAST_WINDOW, WINDOW};
use crate::identity::WINDOW_CLASS;
use crate::ui::{
    App, Color, Content, Copied, Element, Event, Id, Palette, Point, Rect, Room, Task, View, point,
    size,
};
use first_page::FirstPage;
use inbox::Inbox;
use measure::Measured;
use measure_board::MeasuredBoard;
use measure_pieces::MeasuredPieces;
use native::{Natives, Wants};
use painter::Painter;
use system::LaunchTime;
use taskbar::Taskbar;
use tips::Tips;
use told::{Beside, Untold};

/// The name of the class of the window, by which a program started again finds the first.
pub const CLASS: PCWSTR = {
    const NAME: [u16; WINDOW_CLASS.len() + 1] = {
        // The name is plain ASCII. The last place stays zero.
        let mut wide = [0; WINDOW_CLASS.len() + 1];
        let mut at = 0;
        while at < WINDOW_CLASS.len() {
            wide[at] = WINDOW_CLASS.as_bytes()[at] as u16;
            at += 1;
        }
        wide
    };
    PCWSTR(&NAME as *const u16)
};

/// Uses the elements in `Shell::waiting`.
const WM_USE_WAITING: u32 = WM_APP;
/// Sent by the tests to a debug build: the next drawing behaves as if the graphics card had
/// been restarted.
#[cfg(debug_assertions)]
const WM_LOSE_DEVICE: u32 = WM_APP + 1;

/// Sent by the tests to a debug build: the Japanese input method, open, as when a person chooses it in
/// the task bar. From another program it stays closed.
#[cfg(debug_assertions)]
const WM_USE_JAPANESE: u32 = WM_APP + 6;

/// Sent by the tests to a debug build: from now on the large pages are drawn with the mistake that has
/// this number.
#[cfg(debug_assertions)]
const WM_DRAW_WRONG: u32 = WM_APP + 7;

/// Sent by the tests to a debug build: how many times the window has been drawn.
#[cfg(debug_assertions)]
const WM_COUNT_DRAWINGS: u32 = WM_APP + 8;

/// Sent by the tests to a debug build: whether what is around the pages is left as it is after a change on
/// them. To show it draws all of the window, and hides what was wrong in the parts drawn before.
#[cfg(debug_assertions)]
const WM_LEAVE_THE_REST: u32 = WM_APP + 9;

/// The background has something to say, or there is something in the inbox.
const WM_WAKE: u32 = WM_APP + 2;
/// Does what is in `Shell::pending`.
const WM_PERFORM: u32 = WM_APP + 3;
/// The size of the texts has changed in the settings.
const WM_TEXT_SIZE: u32 = WM_APP + 4;
/// The next frame, while the program measures how smooth it is.
const WM_NEXT_FRAME: u32 = WM_APP + 5;

const TIMER_PROGRESS: usize = 1;
const TIMER_PAINT_AGAIN: usize = 2;
/// Asked by the app.
const TIMER_WAIT: usize = 3;
/// While something is dragged near an edge.
const TIMER_DRAG: usize = 4;
/// Until the person can have seen where the keyboard is.
const TIMER_REST: usize = 5;
/// Until nothing more important is being said.
const TIMER_TELL: usize = 6;
/// Before the tip of what has the keyboard, and then until it goes.
const TIMER_TIP: usize = 7;
/// The next thing to do, while the program measures itself.
const TIMER_MEASURE: usize = 8;
/// Until what is on the board has been still for a moment: then the rest follows it.
const TIMER_FOLLOW: usize = 9;
/// Until a finger has stayed still for long enough.
const TIMER_FINGER: usize = 10;
/// Until the caret of a text is seen, or no longer.
const TIMER_CARET: usize = 11;
/// An image has taken long enough to be told of.
const TIMER_READING: usize = 12;
/// Between a thing that is measured by itself and the next.
const TIMER_PIECES: usize = 13;

/// Shows the app in a window until it is closed. What wakes the app goes through the inbox.
pub fn run(app: Box<dyn App>, inbox: Arc<Inbox>) -> Result<()> {
    let launch = LaunchTime::if_asked();
    // SAFETY: the calls to make a window and its loop, on one thread.
    unsafe {
        // UI Automation, the task bar and what is dragged from other programs need it.
        OleInitialize(None)?;
        system::follow_dark_menus();
        let result = Shell::open(app, inbox, launch).and_then(|shell| shell.answer_until_closed());
        OleUninitialize();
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
    measured: RefCell<Option<Measured>>,
    measured_board: RefCell<Option<MeasuredBoard>>,
    measured_pieces: RefCell<Option<MeasuredPieces>>,
    first_page: RefCell<Option<FirstPage>>,
    painted: Cell<bool>,
    has_timer: Cell<bool>,
    inbox: Arc<Inbox>,
    /// What needs a loop of messages of its own, or ends the window: one at a time, and not in
    /// the middle of something else.
    pending: RefCell<VecDeque<Task>>,
    room: Cell<Room>,
    taskbar: RefCell<Taskbar>,
    tips: RefCell<Option<Tips>>,
    beside: RefCell<Beside>,
    untold: RefCell<Untold>,
    /// The button whose menu is open.
    menu_of: RefCell<Option<Id>>,
    /// Something has had the keyboard since the window opened.
    has_begun: Cell<bool>,
    /// The window is being made again, and what has changed is not all known.
    is_rebuilding: Cell<bool>,
    is_drag_timed: Cell<bool>,
    /// When the button of the mouse was last pressed, on the clock of the messages.
    pressed_at: Cell<Option<u32>>,
    /// The button of the mouse has gone down on the window, and its release has not come. How many times
    /// in a row it was found up.
    is_mouse_held: Cell<bool>,
    /// For the places between two messages.
    mouse_told: Cell<traces::Last>,
    looks_without: Cell<u8>,
    /// Where the mouse was last, on the screen.
    mouse_at: Cell<POINT>,
    /// What was copied from here, for as long as it is in the clipboard.
    copied: RefCell<Option<Copied>>,
    /// The number that the clipboard had when something was asked for that comes later.
    copies_since: Cell<Option<u32>>,
    /// What is known outside of the text being written.
    told_text: RefCell<writing::Told>,
    is_caret_seen: Cell<bool>,
    #[cfg(debug_assertions)]
    drawings: Cell<usize>,
    #[cfg(debug_assertions)]
    leaves_the_rest: Cell<bool>,
    reading: reading::Reading,
    /// That images are being read was noticed, and then shown.
    told_reading: Cell<Option<bool>>,
    /// As the person has chosen it in Windows, in pixels.
    caret_width: Cell<u32>,
    /// An input method is being told to finish: what it answers meanwhile does not count.
    is_finishing: Cell<bool>,
    /// What we have asked to draw again, and whether it is all of the window.
    parts_wanted: RefCell<Vec<Rect>>,
    wants_all: Cell<bool>,
    /// Windows shows why it cannot end the program.
    is_blocking_end: Cell<bool>,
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
    fn open(app: Box<dyn App>, inbox: Arc<Inbox>, launch: Option<LaunchTime>) -> Result<Rc<Shell>> {
        let palette = system::palette();
        let text_scale = text_size::now();
        let painter = Painter::new(text_scale)?;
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
            measured: RefCell::new(Measured::if_asked()),
            measured_board: RefCell::new(MeasuredBoard::if_asked()),
            measured_pieces: RefCell::new(MeasuredPieces::if_asked()),
            first_page: RefCell::new(FirstPage::if_asked()),
            painted: Cell::new(false),
            has_timer: Cell::new(false),
            inbox: Arc::clone(&inbox),
            pending: RefCell::default(),
            room: Cell::new(Room {
                size: WINDOW,
                text_scale,
            }),
            taskbar: RefCell::default(),
            tips: RefCell::default(),
            beside: RefCell::default(),
            untold: RefCell::default(),
            menu_of: RefCell::default(),
            has_begun: Cell::default(),
            is_rebuilding: Cell::default(),
            is_drag_timed: Cell::new(false),
            pressed_at: Cell::default(),
            is_mouse_held: Cell::default(),
            mouse_told: Cell::default(),
            looks_without: Cell::default(),
            mouse_at: Cell::default(),
            copied: RefCell::default(),
            copies_since: Cell::default(),
            told_text: RefCell::default(),
            is_caret_seen: Cell::new(true),
            #[cfg(debug_assertions)]
            drawings: Cell::default(),
            #[cfg(debug_assertions)]
            leaves_the_rest: Cell::default(),
            reading: reading::Reading::default(),
            told_reading: Cell::default(),
            caret_width: Cell::new(system::caret_width()),
            is_finishing: Cell::new(false),
            parts_wanted: RefCell::default(),
            wants_all: Cell::new(true),
            is_blocking_end: Cell::new(false),
        });
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        // SAFETY: the window keeps a reference to the shell until WM_NCDESTROY.
        unsafe {
            let instance = HINSTANCE::from(GetModuleHandleW(None)?);
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(messages::procedure),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: system::program_icon(instance, SM_CXICON),
                hIconSm: system::program_icon(instance, SM_CXSMICON),
                ..Default::default()
            };
            RegisterClassExW(&class);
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
            shell.tips.replace(Tips::new(window, &palette));
            let target: IDropTarget = drop::Target::new(shell.this.clone()).into();
            // Without it files can still be chosen with the button.
            let _ = RegisterDragDrop(window, &target);
            text_size::watch(window);
            inbox.open(window);
            shell.rebuild();
            // Drawn before it is seen, or it would appear white for a moment.
            system::set_hidden(window, true);
            let _ = ShowWindow(window, SW_SHOWDEFAULT);
            let _ = UpdateWindow(window);
            system::set_hidden(window, false);
        }
        shell.start_measuring_the_first_page();
        Ok(shell)
    }

    fn answer_until_closed(self: Rc<Self>) -> Result<()> {
        let mut message = MSG::default();
        // SAFETY: the loop of messages of this thread.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                if !self.takes(&message) {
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

    /// Something of a grid that is not on the screen, as the app would show it.
    pub fn hidden_element(&self, view: &View, id: &Id) -> Option<Element> {
        let (grid, at) = view.place_in_grid(id)?;
        self.app.try_borrow().ok()?.cell(&grid, at)?.into_element()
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
        if events.is_empty() && !self.view.borrow().is_stale() {
            self.apply();
            return;
        }
        for event in events {
            self.give(event);
        }
        self.follow();
    }

    /// Gives something to the app that does not come from the view.
    pub fn tell(&self, event: Event) {
        self.give(event);
        self.rebuild();
    }

    fn give(&self, event: Event) {
        let focus = self.view.borrow().focus().cloned();
        let mut app = self.app.borrow_mut();
        app.keyboard_on(focus);
        app.handle(event);
    }

    fn rebuild(&self) {
        #[cfg(debug_assertions)]
        trace::note("all is asked for again");
        // Whatever was owed is shown now.
        self.app.borrow_mut().take_news();
        self.set_timer(TIMER_FOLLOW, None);
        // Who listens hears where the keyboard is at the end, and then what has happened.
        let is_inside = self.is_rebuilding.replace(true);
        self.show();
        let told = self.begin_tasks();
        // They may have scrolled a grid.
        if self.view.borrow().is_stale() {
            self.show();
        }
        self.is_rebuilding.set(is_inside);
        self.announce();
        self.say(told);
    }

    /// Tells who listens what has changed, unless more is about to.
    fn announce(&self) {
        if self.is_rebuilding.get() {
            return;
        }
        let changes = self.view.borrow_mut().take_changes();
        if !changes.is_empty() {
            automation::announce(&self.this, &changes);
            self.keep_told(&changes);
        }
    }

    fn show(&self) {
        let Some(pixels) = self.pixels() else {
            return;
        };
        let room = Room {
            size: size(pixels.width / self.scale(), pixels.height / self.scale()),
            ..self.room.get()
        };
        self.room.set(room);
        {
            let mut app = self.app.borrow_mut();
            app.fit(room);
            let mut painter = self.painter.borrow_mut();
            let mut view = self.view.borrow_mut();
            let mut show = |app: &dyn App| {
                painter.start_round();
                view.set_scale(self.scale());
                view.show(app, room.size, &mut *painter);
                view.in_sight(self.scale())
            };
            let mut has_news = false;
            for (grid, sight) in show(&**app) {
                has_news |= app.in_sight(&grid, &sight);
            }
            if has_news {
                show(&**app);
            }
            // Where it is depends on the rest, and what is on it on where it is.
            let place = view.board_place();
            if place.is_some_and(|place| app.fit_board(place, self.scale())) {
                painter.start_round();
                view.show(&**app, room.size, &mut *painter);
            }
            view.see(app.board());
        }
        let title = self.app.borrow().title();
        if *self.title.borrow() != title {
            // SAFETY: Windows copies the text.
            let _ = unsafe {
                SetWindowTextW(self.window(), &windows::core::HSTRING::from(title.as_str()))
            };
            self.title.replace(title);
        }
        self.begin();
        self.apply();
    }

    /// The first thing to use gets the keyboard, once, when the window has it.
    fn begin(&self) {
        if self.is_active() && !self.has_begun.get() {
            let first = self.app.borrow().first_focus();
            let has_begun = first.is_none_or(|id| self.view.borrow_mut().begin(&id));
            self.has_begun.set(has_begun);
        }
    }

    /// Whether the menu of this button is open.
    pub fn is_menu_open(&self, id: &Id) -> bool {
        self.menu_of.borrow().as_ref() == Some(id)
    }

    fn apply(&self) {
        self.arrange_natives();
        self.place_keyboard();
        self.announce();
        self.draw_what_changed();
        if self.view.borrow_mut().take_jump() {
            // SAFETY: only reads.
            let moment = unsafe { GetDoubleClickTime() };
            self.set_timer(TIMER_REST, Some(moment));
        }
        self.keep_progress_moving();
        self.keep_dragging();
        self.keep_telling_of_images();
        let progress = self.app.borrow().progress();
        self.taskbar.borrow_mut().show(self.window(), progress);
        self.show_tip();
        self.tend_the_text();
    }

    /// The tip of what is under the pointer.
    fn show_tip(&self) {
        let view = self.view.borrow();
        let hovered = view.hovered().filter(|_| !view.is_dragging());
        let tip = hovered.and_then(|id| {
            let item = view.item(id)?;
            let tip = item.element()?.tip()?;
            Some((id.clone(), tip.to_owned(), item.visible()))
        });
        drop(view);
        self.follow_with_tip();
        // Windows may call back: it is out of the shell meanwhile.
        if let Some(mut tips) = self.tips.take() {
            tips.show(tip, self.scale());
            self.tips.replace(Some(tips));
        }
    }

    /// Near an edge a grid scrolls also when the pointer does not move.
    fn keep_dragging(&self) {
        let is_dragging = self.view.borrow().is_dragging();
        // On a board something can always be just out of sight.
        let is_on_board = self.view.borrow().is_on_board();
        let is_timed = is_dragging || is_on_board;
        if is_timed != self.is_drag_timed.replace(is_timed) {
            let pause = if is_on_board { 16 } else { 30 };
            self.set_timer(TIMER_DRAG, is_timed.then_some(pause));
        }
    }

    /// Starts a timer, or stops it.
    fn set_timer(&self, timer: usize, milliseconds: Option<u32>) {
        // SAFETY: a timer of our window.
        unsafe {
            match milliseconds {
                Some(time) => {
                    SetTimer(Some(self.window()), timer, time, None);
                }
                None => {
                    let _ = KillTimer(Some(self.window()), timer);
                }
            }
        }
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
            self.set_timer(TIMER_PROGRESS, is_moving.then_some(33));
        }
    }

    fn redraw(&self) {
        self.wants_all.set(true);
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
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.brushes.get().delete();
    }
}
