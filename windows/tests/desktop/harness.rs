//! Starts the app, finds its elements with UI Automation, uses them and photographs the window.
//!
//! Nothing sleeps for a fixed time: [`wait`] looks again and again until a deadline.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use pdfapp_windows::ui::palette::{Color, LIGHT};
use tempfile::TempDir;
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
use windows::core::{BOOL, BSTR, Interface, PCWSTR, w};

use crate::ears::{Ears, Handler};
use crate::found::Found;
use crate::image::Image;
use crate::input::{HeldButton, HeldKey, key, mouse, move_to, send};
use crate::screen::Still;

const DEADLINE: Duration = Duration::from_secs(20);
pub const PICTURES: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/windows-app");
pub const PROGRAM: &str = env!("CARGO_BIN_EXE_pdfapp-desktop");

/// Looks until there is an answer, and fails with the name of what never came.
pub fn wait<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        if start.elapsed() > DEADLINE {
            let test = std::thread::current();
            let test = test.name().unwrap_or("test").replace("::", "-");
            screen_shot(&format!("failed-{test}"));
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

/// The program that runs the jobs of GitHub has its console on the desktop. When another window closes,
/// Windows may bring it in front, and the keys would go to it.
fn put_consoles_away() {
    let mut last = None;
    // SAFETY: only looks for a window and makes it small. A window that is gone is not found.
    unsafe {
        while let Ok(window) = FindWindowExW(
            None,
            last,
            w!("CASCADIA_HOSTING_WINDOW_CLASS"),
            PCWSTR::null(),
        ) {
            let _ = ShowWindow(window, SW_SHOWMINNOACTIVE);
            last = Some(window);
        }
    }
}

/// Windows itself, or a program of the machine, can open a small window above all the others, and nobody
/// is there to close it. Only on the machines of GitHub, and never one of the app.
fn put_popup_away(window: HWND, owner: u32) {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let filter = format!("PID eq {owner}");
    let who = std::process::Command::new("tasklist")
        .args(["/FO", "CSV", "/NH", "/FI", &filter])
        .output();
    let who = who.map(|told| String::from_utf8_lossy(&told.stdout).trim().to_owned());
    let mut place = RECT::default();
    let mut title = [0_u16; 200];
    // SAFETY: places for the results.
    let length = unsafe {
        let _ = GetWindowRect(window, &mut place);
        GetWindowTextW(window, &mut title)
    };
    let title = String::from_utf16_lossy(&title[..length.max(0) as usize]);
    println!("a popup of another program is put away: {who:?}, {title:?}, at {place:?}");
    screen_shot("popup-of-another");
    // SAFETY: a window that is gone is not found.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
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
            if std::env::var_os("GITHUB_ACTIONS").is_some() {
                put_consoles_away();
            }
        });
        let automation = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            // Or what is used would get the keyboard by itself, and hide that the app does not
            // give it.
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
        self.open(args.iter().map(OsString::from).collect())
    }

    /// With arguments that may not be texts.
    pub fn open(&self, args: Vec<OsString>) -> App<'_> {
        self.open_with_habits(args, None)
    }

    /// As for a person who has already used it, with what is written in the file of the habits.
    pub fn open_with_habits(&self, args: Vec<OsString>, written: Option<&str>) -> App<'_> {
        let habits = tempfile::tempdir().unwrap();
        if let Some(written) = written {
            let folder = habits.path().join(pdfapp_core::APP_NAME);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("settings.json"), written).unwrap();
        }
        let errors = std::fs::File::create(errors_file()).unwrap();
        let process = command(&habits).args(args).stderr(errors).spawn().unwrap();
        self.of(process, habits)
    }

    /// The app of a program that was started, when its window is there.
    fn of(&self, process: Child, habits: TempDir) -> App<'_> {
        // Before waiting: if it is in vain the program is stopped.
        let mut app = App {
            desktop: self,
            process,
            window: HWND::default(),
            habits,
        };
        app.window = wait("the window", || {
            if let Some(status) = app.process.try_wait().unwrap() {
                panic!("the app ended at once: {status}\n{}", errors());
            }
            window_of(app.process.id(), "PdfappWindow")
        });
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

/// The machines of the tests say in a console that WSL is old, whenever they like, and take the
/// front from the app in the middle of a click.
fn close_notice_of_the_machine(window: HWND) {
    let mut title = [0; 128];
    let length = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
    let title = String::from_utf16_lossy(&title[..length]);
    if std::env::var_os("CI").is_some() && title.ends_with("\\wsl.exe") {
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// What the app writes on the standard error, such as the place of a panic.
fn errors_file() -> PathBuf {
    Path::new(PICTURES).join("app-errors.txt")
}

pub fn errors() -> String {
    std::fs::read_to_string(errors_file()).unwrap_or_default()
}

/// The app as a new person has it: with habits of its own.
fn command(habits: &TempDir) -> Command {
    let mut command = Command::new(PROGRAM);
    command.env("APPDATA", habits.path());
    command.env("PDFAPP_WORKER", worker());
    command.env("PDFAPP_TRACE_INPUT", "1");
    if GIVES_UP_SOON.swap(false, Ordering::Relaxed) {
        command.env("PDFAPP_PAGE_SECONDS", "5");
    }
    command
}

static GIVES_UP_SOON: AtomicBool = AtomicBool::new(false);

/// The next app does not wait for a minute until it gives up a page that cannot be drawn.
pub fn give_up_pages_soon() {
    GIVES_UP_SOON.store(true, Ordering::Relaxed);
}

/// Cargo does not say where the worker is. It is beside some folder with this test.
pub fn worker() -> PathBuf {
    let program = std::env::current_exe().unwrap();
    let mut folders = program.ancestors().skip(1);
    let worker = folders.find_map(|folder| {
        let worker = folder.join("pdfapp-worker.exe");
        worker.is_file().then_some(worker)
    });
    worker.expect("the worker is not built: run cargo build -p pdfapp-worker")
}

pub fn window_of(process: u32, class: &str) -> Option<HWND> {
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

pub fn class_of(window: HWND) -> String {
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
    pub window: HWND,
    habits: TempDir,
}

impl App<'_> {
    fn root(&self) -> IUIAutomationElement {
        unsafe { self.desktop.automation.ElementFromHandle(self.window) }.unwrap()
    }

    /// To listen, and where: the window.
    pub fn automation(&self) -> (IUIAutomation, IUIAutomationElement) {
        (self.desktop.automation.clone(), self.root())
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

    /// The element, if it is there now.
    pub fn look(&self, id: &str) -> Option<Found> {
        let id = VARIANT::from(BSTR::from(id));
        unsafe {
            let automation = &self.desktop.automation;
            let condition = automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &id);
            let root = self.root();
            let found = root.FindFirst(TreeScope_Descendants, &condition.unwrap());
            found.ok().map(Found)
        }
    }

    pub fn wait_gone(&self, id: &str) {
        wait(&format!("{id} to go"), || {
            self.look(id).is_none().then_some(())
        });
    }

    pub fn wait_name(&self, id: &str, name: &str) {
        let last = RefCell::new(String::new());
        wait(&format!("{id} to be {name:?}"), || {
            let now = self.look(id)?.name();
            if now != name && last.replace(now.clone()) != now {
                println!("{id} is {now:?}, not {name:?} yet");
            }
            (now == name).then_some(())
        });
    }

    /// Uses an element as soon as it can be used.
    pub fn use_it(&self, id: &str) {
        let found = self.by_id(id);
        wait(&format!("{id} enabled"), || {
            found.is_enabled().then_some(())
        });
        found.invoke();
    }

    /// All the elements of a kind inside another.
    pub fn inside(&self, id: &str, role: UIA_CONTROLTYPE_ID) -> Vec<Found> {
        let place = self.by_id(id);
        unsafe {
            let automation = &self.desktop.automation;
            let role = VARIANT::from(role.0);
            let condition = automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &role)
                .unwrap();
            let all = place.0.FindAll(TreeScope_Children, &condition).unwrap();
            (0..all.Length().unwrap())
                .map(|index| Found(all.GetElement(index).unwrap()))
                .collect()
        }
    }

    /// The files on the desk, in order.
    pub fn files(&self) -> Vec<Found> {
        self.inside("desk.files", UIA_ListItemControlTypeId)
    }

    pub fn wait_files(&self, count: usize) -> Vec<Found> {
        wait(&format!("{count} files"), || {
            self.look("desk.files")?;
            let files = self.files();
            (files.len() == count).then_some(files)
        })
    }

    /// Picks a line of the menu that is open.
    pub fn pick(&self, name: &str) {
        let line = wait(&format!("the line {name:?} of a menu"), || {
            let menu = window_of(self.process.id(), "#32768")?;
            unsafe {
                let automation = &self.desktop.automation;
                let menu = automation.ElementFromHandle(menu).ok()?;
                let any = automation.CreateTrueCondition().ok()?;
                let lines = menu.FindAll(TreeScope_Descendants, &any).ok()?;
                (0..lines.Length().ok()?)
                    .filter_map(|index| lines.GetElement(index).ok().map(Found))
                    // Some versions of Windows write the keys in the name.
                    .find(|line| line.name().split('\t').next() == Some(name))
            }
        });
        line.invoke();
    }

    /// Writes a path in the dialog of Windows that is open, and accepts it.
    pub fn answer_dialog(&self, path: &Path) {
        // The field with the name, when choosing files and when choosing a folder.
        const FIELDS: [i32; 2] = [1148, 1152];
        let (dialog, field) = wait("the dialog of Windows", || {
            let dialog = window_of(self.process.id(), "#32770")?;
            let field = FIELDS
                .iter()
                .find_map(|id| unsafe { GetDlgItem(Some(dialog), *id) }.ok())?;
            Some((dialog, field))
        });
        let text = windows::core::HSTRING::from(path.as_os_str());
        unsafe {
            let text = LPARAM(text.as_ptr() as isize);
            SendMessageW(field, WM_SETTEXT, None, Some(text));
            let accept = GetDlgItem(Some(dialog), IDOK.0).unwrap();
            PostMessageW(Some(accept), BM_CLICK, WPARAM(0), LPARAM(0)).unwrap();
        }
        wait("the dialog to go", || {
            window_of(self.process.id(), "#32770")
                .is_none()
                .then_some(())
        });
    }

    /// Writes a path in the dialog of Windows with real keys: the field has the keyboard.
    pub fn answer_dialog_with_keys(&self, path: &Path) {
        let is_open = || self.window_of_class("#32770");
        wait("the dialog of Windows in front", || {
            let field = unsafe { self.desktop.automation.GetFocusedElement() }.ok()?;
            let is_field = unsafe { field.CurrentControlType() }.ok()? == UIA_EditControlTypeId;
            let is_ours = is_open()? == unsafe { GetForegroundWindow() };
            (is_field && is_ours).then_some(())
        });
        send(&letters(&path.display().to_string()));
        send(&[key(VK_RETURN, 0, false), key(VK_RETURN, 0, true)]);
        wait("the dialog to go", || is_open().is_none().then_some(()));
    }

    /// Whether the picture shows that an element has the keyboard: a ring around it, or a line
    /// under a field. In the light theme.
    pub fn shows_focus(&self, on: &Found) -> bool {
        let (place, corner, image) = (on.place(), self.corner(), self.client());
        let (left, right) = (place.left - corner.0, place.right - corner.0);
        let (top, bottom) = (place.top - corner.1, place.bottom - corner.1);
        let is = |x: i32, y: i32, wanted: Color| {
            (0..image.width).contains(&x)
                && (0..image.height).contains(&y)
                && image.at(x, y) == wanted
        };
        if on.window() != HWND::default() {
            let middle = (left + right) / 2;
            return (bottom - 6..bottom + 8).any(|y| is(middle, y, LIGHT.link));
        }
        let middle = (top + bottom) / 2;
        // What is on a page has the line around it that says that it is selected.
        let sign = if on.id().starts_with("editor.object.") {
            LIGHT.accent.normal
        } else {
            LIGHT.focus
        };
        (left - 8..left + 10).any(|x| is(x, middle, sign))
    }

    /// Starts the program again, as when a file is opened from its folder. It must end by
    /// itself.
    pub fn start_again(&self, args: &[&Path]) {
        let mut second = Second(command(&self.habits).args(args).spawn().unwrap());
        let status = wait("the end of the second program", || {
            second.0.try_wait().unwrap()
        });
        assert!(status.success(), "{status}");
    }

    /// Starts the program again and does not wait: it may end, or open a window of its own.
    pub fn start_beside(&self, args: &[&Path]) -> Second {
        Second(command(&self.habits).args(args).spawn().unwrap())
    }

    /// A window of the app or of its dialogs, by its class.
    pub fn window_of_class(&self, class: &str) -> Option<HWND> {
        window_of(self.process.id(), class)
    }

    pub fn process(&self) -> u32 {
        self.process.id()
    }

    /// The window answers within a moment: nobody is waiting on its thread.
    pub fn answers(&self) -> bool {
        let mut result = 0;
        let sent = unsafe {
            SendMessageTimeoutW(
                self.window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                500,
                Some(&mut result),
            )
        };
        sent != LRESULT(0)
    }

    /// Draws at once what is still to be drawn.
    pub fn draw_now(&self) {
        let _ = unsafe { RedrawWindow(Some(self.window), None, None, RDW_UPDATENOW) };
    }

    pub fn ask_to_close(&self) {
        unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    }

    /// The app ends by itself, and well.
    pub fn wait_end(mut self) {
        let status = wait("the end of the app", || self.process.try_wait().unwrap());
        assert!(status.success(), "the app ended with {status}");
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
            let now = self.focused()?.id();
            let is_there = now == id;
            if !is_there && last.replace(now.clone()) != now {
                println!("the keyboard is on {now:?}, not on {id:?}");
            }
            is_there.then_some(())
        });
    }

    /// What has the keyboard, for who listens.
    pub fn focused(&self) -> Option<Found> {
        let focused = unsafe { self.desktop.automation.GetFocusedElement() };
        focused.ok().map(Found)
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
        let said: IUIAutomationNotificationEventHandler = handler.to_interface();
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
            let newer: IUIAutomation5 = automation.cast().unwrap();
            newer
                .AddNotificationEventHandler(&self.root(), TreeScope_Subtree, None, &said)
                .unwrap();
        }
        Ears {
            automation,
            heard,
            before: RefCell::default(),
        }
    }

    // The keyboard and the mouse, as if a person used them.

    /// What is typed goes to the window in front: it must be ours, and must have the keyboard.
    /// When a dialog goes, Windows gives the front back at once and the keyboard a little later:
    /// a key pressed in between reaches nobody.
    pub fn come_to_front(&self) {
        let mut without = None;
        wait("our window in front, with the keyboard", || {
            if !self.is_in_front() {
                return None;
            }
            if self.has_keyboard() {
                return Some(());
            }
            without.get_or_insert_with(Instant::now);
            None
        });
        if let Some(since) = without {
            let time = since.elapsed();
            println!("for {time:?} the app was in front without the keyboard");
        }
    }

    /// The window or one of its fields.
    fn has_keyboard(&self) -> bool {
        let mut state = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let thread = GetWindowThreadProcessId(self.window, None);
            GetGUIThreadInfo(thread, &mut state).is_ok()
                && (state.hwndFocus == self.window
                    || IsChild(self.window, state.hwndFocus).as_bool())
        }
    }

    /// A window of the app is in front, also a dialog of Windows or a menu that it has opened.
    pub fn has_front(&self) -> bool {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner)) };
        owner == self.process.id()
    }

    /// Asks for the front when another window has it: Windows answers later.
    fn is_in_front(&self) -> bool {
        let front = unsafe { GetForegroundWindow() };
        if front == self.window {
            return true;
        }
        close_notice_of_the_machine(front);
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

    /// Holds a key down, repeating, until something has happened and for a while more.
    pub fn hold_until(&self, which: VIRTUAL_KEY, mut has_happened: impl FnMut() -> bool) {
        self.come_to_front();
        let held = HeldKey::press(which);
        wait("the effect of a key held down", || {
            held.repeat();
            has_happened().then_some(())
        });
        for _ in 0..10 {
            held.repeat();
        }
    }

    pub fn press_with_shift(&self, which: VIRTUAL_KEY) {
        self.press_with(&[VK_SHIFT], which);
    }

    pub fn press_with(&self, held: &[VIRTUAL_KEY], which: VIRTUAL_KEY) {
        self.come_to_front();
        let down = held.iter().chain([&which]);
        let up = [&which].into_iter().chain(held.iter().rev());
        let keys: Vec<INPUT> = down
            .map(|which| key(*which, 0, false))
            .chain(up.map(|which| key(*which, 0, true)))
            .collect();
        send(&keys);
    }

    /// Enter in a field that has been given a text.
    pub fn press_enter_in(&self, id: &str) {
        let field = self.by_id(id);
        self.focus(&field);
        self.wait_for_focus(id);
        self.press(VK_RETURN);
    }

    /// Does something while a key is held down.
    pub fn press_down(&self, which: VIRTUAL_KEY, does: impl FnOnce()) {
        self.come_to_front();
        let _held = HeldKey::press(which);
        does();
    }

    pub fn write(&self, text: &str) {
        self.come_to_front();
        send(&letters(text));
    }

    pub fn click(&self, on: &Found) {
        self.point_at(on);
        self.wait_under_pointer();
        press_and_let_go();
    }

    /// The window has the front as soon as it opens, but the mouse finds it only when Windows has
    /// put it on the screen: before, a click would go to what is behind.
    fn wait_under_pointer(&self) {
        let start = Instant::now();
        let mut others = Vec::new();
        while start.elapsed() < Duration::from_secs(5) {
            let (window, owner) = under_pointer();
            if owner == self.process.id() {
                break;
            }
            let class = class_of(window);
            if start.elapsed() > Duration::from_secs(2) && class == "Xaml_WindowedPopupClass" {
                put_popup_away(window, owner);
            }
            if others.last() != Some(&class) {
                others.push(class);
            }
            sleep(Duration::from_millis(5));
        }
        if !others.is_empty() {
            let time = start.elapsed();
            println!("for {time:?} under the pointer there was {others:?}, and not the app");
        }
    }

    /// Clicks on what goes away once it is used. A window of the machine can take the front, and
    /// the click with it: then it is done again. Once in a run also when nobody has seen it, with
    /// all that is known: the second time it is a fault.
    pub fn click_away(&self, id: &str) {
        const PATIENCE: Duration = Duration::from_secs(5);
        self.click(&self.by_id(id));
        let mut last = Instant::now();
        wait(&format!("{id} to go with a click"), || {
            let Some(still_there) = self.look(id) else {
                return Some(());
            };
            let is_lost = last.elapsed() > PATIENCE;
            if is_lost {
                static LOST: AtomicUsize = AtomicUsize::new(0);
                let (window, owner) = under_pointer();
                println!(
                    "a click on {id} at {:?} has done nothing; under the pointer there is {:?} of \
                     {owner}, and the app is {}; it says:\n{}",
                    still_there.place(),
                    class_of(window),
                    self.process.id(),
                    errors()
                );
                // What another program has taken, the app has not lost.
                if owner == self.process.id() {
                    let count = LOST.fetch_add(1, Ordering::SeqCst) + 1;
                    assert!(count < 2, "{count} clicks have been lost");
                }
            }
            if is_lost || !self.is_in_front() {
                self.click(&still_there);
                last = Instant::now();
            }
            None
        });
    }

    /// The place is looked for once: the first click can take the element away.
    pub fn click_twice(&self, on: &Found) {
        self.click(on);
        press_and_let_go();
    }

    /// Clicks as many times as asked, this far apart, moving the mouse a little each time. Says
    /// whether the machine has kept the time: every wait was shorter than twice as asked.
    pub fn click_impatiently(&self, on: &Found, times: usize, apart: Duration, by: i32) -> bool {
        self.point_at(on);
        let place = on.place();
        let middle = |a: i32, b: i32| (a + b) / 2;
        let (x, y) = (
            middle(place.left, place.right),
            middle(place.top, place.bottom),
        );
        press_and_let_go();
        (1..times as i32).fold(true, |in_time, step| {
            let start = Instant::now();
            // The moment is what is tried here.
            std::thread::sleep(apart);
            move_to(x + by * step, y);
            press_and_let_go();
            in_time && start.elapsed() < apart * 2
        })
    }

    pub fn click_right(&self, on: &Found) {
        self.point_at(on);
        send(&[
            mouse(0, 0, 0, MOUSEEVENTF_RIGHTDOWN),
            mouse(0, 0, 0, MOUSEEVENTF_RIGHTUP),
        ]);
    }

    /// Drags from the middle of an element to a point beside another, in steps as a hand does.
    /// `at_middle` is called before letting go.
    pub fn drag(&self, from: &Found, to: &Found, side: f32, at_middle: impl FnOnce()) {
        self.point_at(from);
        let (start, end) = (from.place(), to.place());
        let x = end.left + ((end.right - end.left) as f32 * side) as i32;
        let y = (end.top + end.bottom) / 2;
        let _held = HeldButton::press();
        let from = (
            (start.left + start.right) / 2,
            (start.top + start.bottom) / 2,
        );
        for step in 1..=10 {
            let part = |a: i32, b: i32| a + (b - a) * step / 10;
            move_to(part(from.0, x), part(from.1, y));
        }
        at_middle();
    }

    pub fn hover(&self, on: &Found) {
        self.point_at(on);
    }

    /// Presses on an element, but another window takes the pointer before the button goes up.
    pub fn click_that_is_interrupted(&self, on: &Found) {
        self.point_at(on);
        let before = self.settled();
        let _held = HeldButton::press();
        wait("a pressed look", || (self.client() != before).then_some(()));
        unsafe { SendMessageW(self.window, WM_CAPTURECHANGED, None, None) };
    }

    pub fn wheel(&self, on: &Found, steps: i32) {
        self.point_at(on);
        send(&[mouse(0, 0, steps * 120, MOUSEEVENTF_WHEEL)]);
    }

    pub fn point_at(&self, on: &Found) {
        self.come_to_front();
        let place = on.place();
        let (x, y) = (
            (place.left + place.right) / 2,
            (place.top + place.bottom) / 2,
        );
        move_to(x, y);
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

    /// As small as Windows lets it be.
    pub fn make_smallest(&self) {
        self.resize(100, 100);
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

    /// Where the content of the window is on the screen.
    pub fn corner(&self) -> (i32, i32) {
        let mut corner = POINT::default();
        unsafe { ClientToScreen(self.window, &mut corner) }.unwrap();
        (corner.x, corner.y)
    }

    /// The content of the window.
    pub fn client(&self) -> Image {
        let mut place = RECT::default();
        unsafe { GetClientRect(self.window, &mut place) }.unwrap();
        print(self.window, place, 1)
    }

    /// What is on the screen where the window has its content. Nothing is asked of the window, which draws
    /// itself again when it is asked for a picture: what it had drawn before would not be seen. It has to be
    /// in front, and all of it on the screen.
    pub fn on_screen(&self) -> Image {
        let mut place = RECT::default();
        let mut corner = POINT::default();
        unsafe {
            GetClientRect(self.window, &mut place).unwrap();
            let _ = ClientToScreen(self.window, &mut corner);
            // What was drawn has to be on the screen: that takes until the next picture of it.
            for _ in 0..2 {
                let _ = DwmFlush();
            }
        }
        let (width, height) = (place.right, place.bottom);
        Image::draw(width, height, |context, screen| {
            let from = Some(screen);
            let _ = unsafe {
                BitBlt(
                    context, 0, 0, width, height, from, corner.x, corner.y, SRCCOPY,
                )
            };
        })
    }

    /// Waits until the window has drawn nothing for a while. Not for one with a caret, which blinks.
    pub fn wait_at_rest(&self) {
        let mut last = self.drawings();
        let mut since = Instant::now();
        wait("a window that rests", || {
            let now = self.drawings();
            if now != last {
                (last, since) = (now, Instant::now());
            }
            (since.elapsed() > Duration::from_millis(400)).then_some(())
        });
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
        let mut last = None;
        let image = wait(&format!("{class} drawn for {name}"), || {
            // The one of before may still be closing.
            let popup = window_of(self.process.id(), class)?;
            let mut place = RECT::default();
            unsafe { GetWindowRect(popup, &mut place) }.ok()?;
            let now = print(popup, place, 0);
            let is_still = !now.is_plain() && last.as_ref() == Some(&now);
            last = Some(now);
            is_still.then(|| last.take()).flatten()
        });
        image.save(name);
    }

    /// The same, when something was added to a document and is not wanted.
    pub fn close_without_saving(self) {
        self.ask_to_close();
        self.use_it("dialog.discard");
        self.wait_end();
    }

    /// How many times the window has been drawn.
    pub fn drawings(&self) -> isize {
        unsafe { SendMessageW(self.window, WM_APP + 8, None, None) }.0
    }

    /// The same in this time, with nobody doing anything.
    pub fn drawings_in(&self, time: Duration) -> isize {
        let before = self.drawings();
        sleep(time);
        self.drawings() - before
    }

    /// How many times the window has found out that the button had gone up without a word.
    pub fn lost_releases(&self) -> usize {
        errors().matches("the release was lost").count()
    }

    /// Closes the window as a person does: the program must end well.
    pub fn close(mut self) {
        unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        let status = wait("the end of the app", || self.process.try_wait().unwrap());
        assert!(status.success(), "the app ended with {status}");
    }
}

/// Stopped if it does not end by itself: no test leaves a program behind.
pub struct Second(Child);

impl Second {
    /// Whether it has given its files and ended, or has a window. Nothing, not yet.
    pub fn has_window(&mut self) -> Option<bool> {
        if self.0.try_wait().unwrap().is_some() {
            return Some(false);
        }
        window_of(self.0.id(), "PdfappWindow").map(|_| true)
    }

    pub fn into_app(mut self, desktop: &Desktop) -> App<'_> {
        // Its place is taken by one that has nothing to stop.
        let ended = Command::new("cmd").args(["/C", "exit"]).spawn().unwrap();
        let process = std::mem::replace(&mut self.0, ended);
        desktop.of(process, tempfile::tempdir().unwrap())
    }
}

impl Drop for Second {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for App<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let status = self.process.try_wait();
            // SAFETY: a message that does nothing, and the state of a button.
            let (answers, is_down) = unsafe {
                let time = 2000;
                let how = SMTO_ABORTIFHUNG;
                let sent = SendMessageTimeoutW(
                    self.window,
                    WM_NULL,
                    WPARAM(0),
                    LPARAM(0),
                    how,
                    time,
                    None,
                );
                (sent.0 != 0, GetAsyncKeyState(VK_LBUTTON.0.into()) < 0)
            };
            println!("the app: {status:x?}, it answers: {answers}, the button is down: {is_down}");
            println!("{}", errors());
        }
        // Only when the test has failed: after `close` there is nothing to stop.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The window that would get a click now, and its process.
fn under_pointer() -> (HWND, u32) {
    let (mut at, mut owner) = (POINT::default(), 0);
    unsafe {
        let _ = GetCursorPos(&mut at);
        let window = GetAncestor(WindowFromPoint(at), GA_ROOT);
        GetWindowThreadProcessId(window, Some(&mut owner));
        (window, owner)
    }
}

fn letters(text: &str) -> Vec<INPUT> {
    let none = VIRTUAL_KEY(0);
    text.encode_utf16()
        .flat_map(|unit| [key(none, unit, false), key(none, unit, true)])
        .collect()
}

fn press_and_let_go() {
    send(&[
        mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
        mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
    ]);
}

/// Asks a window to draw itself, so another one above it does not matter. All of it is drawn again: for what
/// it had drawn before see [`App::on_screen`].
fn print(window: HWND, place: RECT, only_client: u32) -> Image {
    const RENDER_FULL_CONTENT: u32 = 2;
    let flags = PRINT_WINDOW_FLAGS(only_client | RENDER_FULL_CONTENT);
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    Image::draw(width, height, |context, _| {
        let _ = unsafe { PrintWindow(window, context, flags) };
    })
}

/// All of the screen, to understand what went wrong.
pub fn screen_shot(name: &str) {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let image = Image::draw(width, height, |context, screen| {
        let _ = unsafe { BitBlt(context, 0, 0, width, height, Some(screen), 0, 0, SRCCOPY) };
    });
    image.save(name);
}
