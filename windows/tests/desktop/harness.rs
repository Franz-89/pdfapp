//! Starts the app, finds its elements with UI Automation, uses them and photographs the window.
//!
//! Nothing sleeps for a fixed time: [`wait`] looks again and again until a deadline.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use pdfapp_windows::ui::palette::Color;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, BSTR, Interface, Ref, Result, implement};

use crate::screen::Still;

const DEADLINE: Duration = Duration::from_secs(20);
const PICTURES: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/windows-app");
const PROGRAM: &str = env!("CARGO_BIN_EXE_pdfapp-desktop");

/// Looks until there is an answer, and fails with the name of what never came.
pub fn wait<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        if start.elapsed() > DEADLINE {
            screen_shot("failed");
            panic!(
                "waited in vain for {what}; in front there is {}",
                in_front()
            );
        }
        sleep(Duration::from_millis(15));
    }
}

/// The desktop, which only one test at a time can use.
pub struct Desktop {
    automation: IUIAutomation,
    _still: Still,
    _turn: MutexGuard<'static, ()>,
}

impl Desktop {
    pub fn take() -> Desktop {
        static TURN: Mutex<()> = Mutex::new(());
        static PREPARE: Once = Once::new();
        // A test that failed has nothing to say to the next one.
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        PREPARE.call_once(|| {
            std::fs::create_dir_all(PICTURES).unwrap();
            // Before any window: the pixels must be the real ones.
            unsafe {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).unwrap()
            };
        });
        let automation: IUIAutomation = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            // Or every use of an element would give it the keyboard too, and hide a mistake.
            automation.SetAutoSetFocus(false).unwrap();
            automation.cast().unwrap()
        };
        // Away from the window: what is under the pointer looks different, and whatever opens
        // above for a moment would change it.
        let _ = unsafe { SetCursorPos(0, 0) };
        Desktop {
            automation,
            _still: Still::new(),
            _turn: turn,
        }
    }

    pub fn start(&self, args: &[&str]) -> App<'_> {
        let written = std::fs::File::create(errors_file()).unwrap();
        let mut process = Command::new(PROGRAM)
            .args(args)
            .stderr(written)
            .spawn()
            .unwrap();
        let window = wait("the window", || {
            if let Some(status) = process.try_wait().unwrap() {
                panic!("the app ended at once: {status}\n{}", errors());
            }
            window_of(process.id(), "PdfappWindow")
        });
        let app = App {
            desktop: self,
            process,
            window,
        };
        app.settled();
        app
    }

    /// What the app says of its own start.
    pub fn measure_launch(&self) -> f64 {
        let file = Path::new(PICTURES).join("launch.txt");
        let _ = std::fs::remove_file(&file);
        let status = Command::new(PROGRAM)
            .env("PDFAPP_MEASURE_LAUNCH", "1")
            .env("PDFAPP_MEASURE_LAUNCH_FILE", &file)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        let line = std::fs::read_to_string(&file).unwrap();
        let number = line.trim().strip_prefix("launch-ms ").unwrap();
        number.parse().unwrap()
    }
}

fn window_of(process: u32, class: &str) -> Option<HWND> {
    struct Search<'a> {
        process: u32,
        class: &'a str,
        found: Option<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        let is_ours = owner == search.process
            && unsafe { IsWindowVisible(window) }.as_bool()
            && class_of(window) == search.class;
        if is_ours {
            search.found = Some(window);
        }
        (!is_ours).into()
    }
    let mut search = Search {
        process,
        class,
        found: None,
    };
    // It says "error" when the search stops because it has found it.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.found
}

/// What the app writes on the standard error, such as the place of a panic.
fn errors_file() -> PathBuf {
    Path::new(PICTURES).join("app-errors.txt")
}

fn errors() -> String {
    std::fs::read_to_string(errors_file()).unwrap_or_default()
}

fn class_of(window: HWND) -> String {
    let mut name = [0; 128];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..length])
}

fn in_front() -> String {
    let window = unsafe { GetForegroundWindow() };
    let mut title = [0; 128];
    let length = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
    let title = String::from_utf16_lossy(&title[..length]);
    format!("{:?} of class {:?}", title, class_of(window))
}

pub struct App<'a> {
    desktop: &'a Desktop,
    process: Child,
    window: HWND,
}

impl App<'_> {
    fn root(&self) -> IUIAutomationElement {
        unsafe { self.desktop.automation.ElementFromHandle(self.window) }.unwrap()
    }

    /// The element with this role and name.
    pub fn find(&self, role: UIA_CONTROLTYPE_ID, name: &str) -> Found {
        let automation = &self.desktop.automation;
        let condition = unsafe {
            let role = automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(role.0))
                .unwrap();
            let name = automation
                .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(BSTR::from(name)))
                .unwrap();
            automation.CreateAndCondition(&role, &name).unwrap()
        };
        self.first(&condition, &format!("{name:?} with role {}", role.0))
    }

    pub fn by_id(&self, id: &str) -> Found {
        let id_value = VARIANT::from(BSTR::from(id));
        let condition = unsafe {
            self.desktop
                .automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &id_value)
                .unwrap()
        };
        self.first(&condition, id)
    }

    fn first(&self, condition: &IUIAutomationCondition, what: &str) -> Found {
        let root = self.root();
        Found(wait(what, || {
            unsafe { root.FindFirst(TreeScope_Descendants, condition) }.ok()
        }))
    }

    /// What a screen reader goes through: one line for each element, moved to the right when
    /// it is inside another. Ours have their id; those of Windows have a dash.
    pub fn tree(&self) -> Vec<String> {
        fn walk(
            walker: &IUIAutomationTreeWalker,
            element: &IUIAutomationElement,
            depth: usize,
            lines: &mut Vec<String>,
        ) {
            let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
            while let Some(element) = child {
                let id = unsafe { element.CurrentAutomationId() }.unwrap_or_default();
                let role = unsafe { element.CurrentLocalizedControlType() }.unwrap_or_default();
                let name = unsafe { element.CurrentName() }.unwrap_or_default();
                let id = id.to_string();
                let is_ours = id.starts_with(|c: char| c.is_ascii_lowercase());
                let line = if is_ours {
                    id
                } else {
                    format!("- {role} {name:?} {id}")
                };
                lines.push(format!("{}{line}", "  ".repeat(depth)));
                walk(walker, &element, depth + 1, lines);
                child = unsafe { walker.GetNextSiblingElement(&element) }.ok();
            }
        }
        let walker = unsafe { self.desktop.automation.ControlViewWalker() }.unwrap();
        let mut lines = Vec::new();
        walk(&walker, &self.root(), 0, &mut lines);
        lines
    }

    /// Gives the keyboard to an element, as a screen reader does.
    pub fn focus(&self, on: &Found) {
        self.come_to_front();
        unsafe { on.0.SetFocus() }.unwrap();
    }

    pub fn wait_for_focus(&self, id: &str) {
        let last = RefCell::new(String::new());
        wait(&format!("the keyboard on {id}"), || {
            // Another program can take the front at any moment: the app remembers who had the
            // keyboard, and gives it back when it returns.
            if !self.is_in_front() {
                return None;
            }
            let focused = unsafe { self.desktop.automation.GetFocusedElement() }.ok()?;
            let now = unsafe { focused.CurrentAutomationId() }.ok()?.to_string();
            let is_there = now == id;
            if !is_there && last.replace(now.clone()) != now {
                println!("the keyboard is on {now:?}, not on {id:?}");
            }
            is_there.then_some(())
        });
    }

    /// Hears what a screen reader would, from here on.
    pub fn listen(&self, toggled: &str) -> Ears {
        let (tell, heard) = channel();
        let handler = windows::core::ComObject::new(Handler { tell });
        let toggled = self.by_id(toggled).0;
        let automation = self.desktop.automation.clone();
        let focus: IUIAutomationFocusChangedEventHandler = handler.to_interface();
        let structure: IUIAutomationStructureChangedEventHandler = handler.to_interface();
        let property: IUIAutomationPropertyChangedEventHandler = handler.to_interface();
        unsafe {
            automation
                .AddFocusChangedEventHandler(None, &focus)
                .unwrap();
            automation
                .AddStructureChangedEventHandler(&self.root(), TreeScope_Subtree, None, &structure)
                .unwrap();
            automation
                .AddPropertyChangedEventHandlerNativeArray(
                    &toggled,
                    TreeScope_Element,
                    None,
                    &property,
                    &[UIA_ToggleToggleStatePropertyId],
                )
                .unwrap();
        }
        Ears {
            automation,
            heard,
            before: RefCell::default(),
        }
    }

    // The keyboard and the mouse, as if a person used them.

    /// What is typed goes to the window in front: it must be ours.
    pub fn come_to_front(&self) {
        wait("our window in front", || self.is_in_front().then_some(()));
    }

    /// Asks for the front when another window has it: Windows answers later.
    fn is_in_front(&self) -> bool {
        let front = unsafe { GetForegroundWindow() };
        if front == self.window {
            return true;
        }
        // The Start menu and the search of Windows stay above everything.
        if class_of(front) == "Windows.UI.Core.CoreWindow" {
            send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
        }
        // Windows gives the front only to who has just received a key.
        send(&[key(VK_MENU, 0, false), key(VK_MENU, 0, true)]);
        let _ = unsafe { SetForegroundWindow(self.window) };
        false
    }

    pub fn press(&self, which: VIRTUAL_KEY) {
        self.come_to_front();
        send(&[key(which, 0, false), key(which, 0, true)]);
    }

    /// Holds a key down until it repeats.
    pub fn hold(&self, which: VIRTUAL_KEY) {
        self.come_to_front();
        for _ in 0..5 {
            send(&[key(which, 0, false)]);
        }
        send(&[key(which, 0, true)]);
    }

    pub fn press_with_shift(&self, which: VIRTUAL_KEY) {
        self.come_to_front();
        send(&[
            key(VK_SHIFT, 0, false),
            key(which, 0, false),
            key(which, 0, true),
            key(VK_SHIFT, 0, true),
        ]);
    }

    pub fn write(&self, text: &str) {
        self.come_to_front();
        let none = VIRTUAL_KEY(0);
        let keys: Vec<INPUT> = text
            .encode_utf16()
            .flat_map(|unit| [key(none, unit, false), key(none, unit, true)])
            .collect();
        send(&keys);
    }

    pub fn click(&self, on: &Found) {
        self.point_at(on);
        send(&[
            mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
            mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
        ]);
    }

    pub fn hover(&self, on: &Found) {
        self.point_at(on);
    }

    /// Presses on an element, but another window takes the pointer before the button goes up.
    pub fn click_that_is_interrupted(&self, on: &Found) {
        self.point_at(on);
        let before = self.settled();
        send(&[mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN)]);
        wait("a pressed look", || (self.client() != before).then_some(()));
        unsafe { SendMessageW(self.window, WM_CAPTURECHANGED, None, None) };
        send(&[mouse(0, 0, 0, MOUSEEVENTF_LEFTUP)]);
    }

    pub fn wheel(&self, on: &Found, steps: i32) {
        self.point_at(on);
        send(&[mouse(0, 0, steps * 120, MOUSEEVENTF_WHEEL)]);
    }

    fn point_at(&self, on: &Found) {
        self.come_to_front();
        let place = on.place();
        let (x, y) = (
            (place.left + place.right) / 2,
            (place.top + place.bottom) / 2,
        );
        let (width, height) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN) - 1,
                GetSystemMetrics(SM_CYSCREEN) - 1,
            )
        };
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
        // The whole screen is 65535 wide.
        let part = |at: i32, of: i32| (at * 65535 + of / 2) / of;
        send(&[mouse(part(x, width), part(y, height), 0, flags)]);
    }

    // The window.

    pub fn dpi(&self) -> u32 {
        unsafe { GetDpiForWindow(self.window) }
    }

    pub fn fill_screen(&self) {
        unsafe {
            let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let width = width.min(1360 * self.dpi() as i32 / 96);
            SetWindowPos(self.window, None, 0, 0, width, height - 48, SWP_NOZORDER).unwrap();
        }
        self.settled();
    }

    pub fn resize(&self, width: i32, height: i32) {
        unsafe { SetWindowPos(self.window, None, 0, 0, width, height, SWP_NOZORDER) }.unwrap();
        self.settled();
    }

    pub fn lose_device(&self) {
        unsafe { SendMessageW(self.window, WM_APP + 1, None, None) };
    }

    /// The colour that a person sees at a point of the screen. The other pictures are drawn by
    /// the window on request, and there a field that is cut can appear whole.
    pub fn color_on_screen(&self, at: POINT) -> Color {
        self.settled();
        self.come_to_front();
        let _ = unsafe { SetCursorPos(0, 0) };
        let (printed, mut inside) = (self.client(), at);
        unsafe { ScreenToClient(self.window, &mut inside) }.unwrap();
        let color = unsafe {
            let _ = DwmFlush();
            let screen = GetDC(None);
            let color = GetPixel(screen, at.x, at.y);
            ReleaseDC(None, screen);
            color
        };
        let [red, green, blue, _] = color.0.to_le_bytes();
        let color = Color { red, green, blue };
        println!(
            "on the screen {color:?}, printed {:?}",
            printed.at(inside.x, inside.y)
        );
        color
    }

    /// The content of the window.
    pub fn client(&self) -> Image {
        let mut place = RECT::default();
        unsafe { GetClientRect(self.window, &mut place) }.unwrap();
        print(self.window, place, 1)
    }

    /// The content when it no longer changes: two pictures that are the same, not all of one
    /// colour.
    pub fn settled(&self) -> Image {
        let mut last = self.client();
        wait("a window that is drawn", || {
            let now = self.client();
            let is_still = now == last && !now.is_plain();
            last = now;
            is_still.then(|| last.clone())
        })
    }

    /// Leaves a picture of the whole window for people to look at.
    pub fn shot(&self, name: &str) {
        self.settled();
        let mut place = RECT::default();
        unsafe { GetWindowRect(self.window, &mut place) }.unwrap();
        print(self.window, place, 0).save(name);
    }

    /// Leaves a picture of a menu or a list that has just opened.
    pub fn shot_popup(&self, class: &str, name: &str) {
        let popup = wait(class, || window_of(self.process.id(), class));
        let mut last = None;
        let image = wait("a list that is drawn", || {
            let mut place = RECT::default();
            unsafe { GetWindowRect(popup, &mut place) }.ok()?;
            let now = print(popup, place, 0);
            let is_still = !now.is_plain() && last.as_ref() == Some(&now);
            last = Some(now);
            is_still.then(|| last.take()).flatten()
        });
        image.save(name);
    }

    /// Closes the window as a person does: the program must end well.
    pub fn close(mut self) {
        unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        let status = wait("the end of the app", || self.process.try_wait().unwrap());
        assert!(status.success(), "the app ended with {status}");
    }
}

impl Drop for App<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let status = self.process.try_wait();
            println!("the app: {status:x?}\n{}", errors());
        }
        // Only when the test has failed: after `close` there is nothing to stop.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Asks a window to draw itself, so another one above it does not matter.
fn print(window: HWND, place: RECT, only_client: u32) -> Image {
    const RENDER_FULL_CONTENT: u32 = 2;
    let flags = PRINT_WINDOW_FLAGS(only_client | RENDER_FULL_CONTENT);
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    Image::draw(width, height, |context, _| {
        let _ = unsafe { PrintWindow(window, context, flags) };
    })
}

fn key(which: VIRTUAL_KEY, unit: u16, is_up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if unit != 0 {
        flags |= KEYEVENTF_UNICODE;
    }
    if is_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: which,
                wScan: unit,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn mouse(x: i32, y: i32, wheel: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: wheel as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "the desktop refuses the keys");
}

/// An element, as a screen reader has it.
pub struct Found(IUIAutomationElement);

impl Found {
    fn pattern<T: Interface>(&self, pattern: UIA_PATTERN_ID) -> T {
        unsafe { self.0.GetCurrentPatternAs(pattern) }
            .unwrap_or_else(|error| panic!("pattern {}: {error}", pattern.0))
    }

    /// The window of a field of Windows.
    pub fn window(&self) -> HWND {
        unsafe { self.0.CurrentNativeWindowHandle() }.unwrap()
    }

    pub fn name(&self) -> String {
        unsafe { self.0.CurrentName() }.unwrap().to_string()
    }

    pub fn is_enabled(&self) -> bool {
        unsafe { self.0.CurrentIsEnabled() }.unwrap().as_bool()
    }

    pub fn expand(&self) {
        let pattern: IUIAutomationExpandCollapsePattern = self.pattern(UIA_ExpandCollapsePatternId);
        unsafe { pattern.Expand() }.unwrap();
    }

    pub fn collapse(&self) {
        let pattern: IUIAutomationExpandCollapsePattern = self.pattern(UIA_ExpandCollapsePatternId);
        unsafe { pattern.Collapse() }.unwrap();
    }

    pub fn set_value(&self, value: &str) {
        let pattern: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId);
        unsafe { pattern.SetValue(&BSTR::from(value)) }.unwrap();
    }

    pub fn scroll_to_percent(&self, percent: f64) {
        let pattern: IUIAutomationScrollPattern = self.pattern(UIA_ScrollPatternId);
        // The first is horizontal: leave it.
        unsafe { pattern.SetScrollPercent(-1.0, percent) }.unwrap();
    }

    pub fn place(&self) -> RECT {
        unsafe { self.0.CurrentBoundingRectangle() }.unwrap()
    }

    pub fn height(&self) -> i32 {
        let place = self.place();
        place.bottom - place.top
    }

    pub fn heading_level(&self) -> i32 {
        let value = unsafe { self.0.GetCurrentPropertyValue(UIA_HeadingLevelPropertyId) };
        i32::try_from(&value.unwrap()).unwrap()
    }

    pub fn invoke(&self) {
        let pattern: IUIAutomationInvokePattern = self.pattern(UIA_InvokePatternId);
        unsafe { pattern.Invoke() }.unwrap();
    }

    pub fn toggle(&self) {
        let pattern: IUIAutomationTogglePattern = self.pattern(UIA_TogglePatternId);
        unsafe { pattern.Toggle() }.unwrap();
    }

    pub fn toggle_state(&self) -> ToggleState {
        let pattern: IUIAutomationTogglePattern = self.pattern(UIA_TogglePatternId);
        unsafe { pattern.CurrentToggleState() }.unwrap()
    }

    pub fn select(&self) {
        let pattern: IUIAutomationSelectionItemPattern = self.pattern(UIA_SelectionItemPatternId);
        unsafe { pattern.Select() }.unwrap();
    }

    pub fn is_selected(&self) -> bool {
        let pattern: IUIAutomationSelectionItemPattern = self.pattern(UIA_SelectionItemPatternId);
        unsafe { pattern.CurrentIsSelected() }.unwrap().as_bool()
    }

    pub fn range_value(&self) -> f64 {
        let pattern: IUIAutomationRangeValuePattern = self.pattern(UIA_RangeValuePatternId);
        unsafe { pattern.CurrentValue() }.unwrap()
    }

    pub fn scroll_into_view(&self) {
        let pattern: IUIAutomationScrollItemPattern = self.pattern(UIA_ScrollItemPatternId);
        unsafe { pattern.ScrollIntoView() }.unwrap();
    }

    pub fn value(&self) -> String {
        let pattern: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId);
        unsafe { pattern.CurrentValue() }.unwrap().to_string()
    }

    pub fn is_password(&self) -> bool {
        unsafe { self.0.CurrentIsPassword() }.unwrap().as_bool()
    }

    pub fn is_offscreen(&self) -> bool {
        unsafe { self.0.CurrentIsOffscreen() }.unwrap().as_bool()
    }
}

#[derive(Debug, PartialEq)]
pub enum Heard {
    Focus(String),
    Structure,
    Toggled(i32),
}

#[implement(
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationStructureChangedEventHandler,
    IUIAutomationPropertyChangedEventHandler
)]
struct Handler {
    tell: Sender<Heard>,
}

impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
    fn HandleFocusChangedEvent(&self, sender: Ref<IUIAutomationElement>) -> Result<()> {
        let id = unsafe { sender.ok()?.CurrentAutomationId() }?;
        let _ = self.tell.send(Heard::Focus(id.to_string()));
        Ok(())
    }
}

impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: StructureChangeType,
        _: *const SAFEARRAY,
    ) -> Result<()> {
        let _ = self.tell.send(Heard::Structure);
        Ok(())
    }
}

impl IUIAutomationPropertyChangedEventHandler_Impl for Handler_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> Result<()> {
        let _ = self.tell.send(Heard::Toggled(i32::try_from(value)?));
        Ok(())
    }
}

pub struct Ears {
    automation: IUIAutomation,
    heard: Receiver<Heard>,
    /// What came while waiting for something else.
    before: RefCell<Vec<Heard>>,
}

impl Ears {
    pub fn wait_for(&self, expected: &Heard) {
        let mut before = self.before.borrow_mut();
        wait(&format!("{expected:?}"), || {
            before.extend(self.heard.try_iter());
            before.contains(expected).then_some(())
        });
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        let _ = unsafe { self.automation.RemoveAllEventHandlers() };
    }
}

#[derive(Clone, PartialEq)]
pub struct Image {
    width: i32,
    height: i32,
    /// Red, green, blue.
    pixels: Vec<u8>,
}

impl Image {
    fn draw(width: i32, height: i32, draw: impl FnOnce(HDC, HDC)) -> Image {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(context, bitmap.into());
            draw(context, screen);
            SelectObject(context, old);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // From the top.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            GetDIBits(
                context,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(context);
            ReleaseDC(None, screen);
        }
        let pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect();
        Image {
            width,
            height,
            pixels,
        }
    }

    /// The colour this far from the bottom, on the left or on the right.
    pub fn near_corner(&self, x: i32, y: i32, on_right: bool) -> Color {
        let x = if on_right { self.width - 1 - x } else { x };
        let at = (((self.height - 1 - y) * self.width + x) * 3) as usize;
        Color {
            red: self.pixels[at],
            green: self.pixels[at + 1],
            blue: self.pixels[at + 2],
        }
    }

    pub fn at(&self, x: i32, y: i32) -> Color {
        self.near_corner(x, self.height - 1 - y, false)
    }

    fn is_plain(&self) -> bool {
        let first = &self.pixels[..3];
        self.pixels.chunks(3).all(|pixel| pixel == first)
    }

    pub fn save(&self, name: &str) {
        let path = PathBuf::from(PICTURES).join(format!("{name}.png"));
        let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.pixels).unwrap();
    }
}

/// All of the screen, to understand what went wrong.
fn screen_shot(name: &str) {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let image = Image::draw(width, height, |context, screen| {
        let _ = unsafe { BitBlt(context, 0, 0, width, height, Some(screen), 0, 0, SRCCOPY) };
    });
    image.save(name);
}
