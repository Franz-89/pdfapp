//! What is done twice in a moment, programs started again, and other programs in the way.

use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, texts};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCSTR, s, w};

use crate::harness::{App, Desktop, class_of, wait};
use crate::samples::{Folder, names_in};

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

fn args(files: &[PathBuf]) -> Vec<std::ffi::OsString> {
    let files = files.iter().map(|file| file.clone().into_os_string());
    ["--lang".into(), "en".into()]
        .into_iter()
        .chain(files)
        .collect()
}

fn with_pages<'a>(desktop: &'a Desktop, folder: &Folder, pages: u32) -> App<'a> {
    let app = desktop.open(args(&[folder.numbered("a.pdf", pages)]));
    app.wait_files(1);
    app.use_it("tool.pdf-to-images");
    let start = app.by_id("start");
    wait("the file to be read", || start.is_enabled().then_some(()));
    app
}

#[test]
#[ignore = "needs a desktop"]
fn two_clicks_or_two_enters_start_one_job() {
    let desktop = Desktop::take();
    for by_mouse in [true, false] {
        let folder = Folder::new();
        let app = with_pages(&desktop, &folder, 1500);
        let start = app.by_id("start");
        if by_mouse {
            app.click_twice(&start);
        } else {
            app.focus(&start);
            app.wait_for_focus("start");
            app.press(VK_RETURN);
            app.press(VK_RETURN);
        }
        let bar = app.by_id("progress");
        wait("the job to go on", || {
            (bar.range_value() > 0.0).then_some(())
        });
        assert!(app.by_id("stop").is_enabled());
        app.press(VK_ESCAPE);
        app.by_id("start");
        app.close();
    }

    // A short one is over at the second click, which must not use its results.
    let folder = Folder::new();
    let app = with_pages(&desktop, &folder, 1);
    app.click_twice(&app.by_id("start"));
    app.wait_name("page.title", text("app.result.done"));
    app.settled();
    assert!(app.look("result.continue").is_some());
    app.close();
}

/// Windows calls it a double click only the second time, and only if the mouse is still.
#[test]
#[ignore = "needs a desktop"]
fn clicks_of_an_impatient_hand_start_one_job() {
    let desktop = Desktop::take();
    for (times, apart, by) in [(3, 120, 0), (4, 150, 0), (2, 150, 3), (2, 150, 8)] {
        let what = format!("{times} clicks {apart} ms apart, {by} pixels");
        // A machine that was busy has clicked later, and then the job may stop.
        let is_going_on = (0..5).find_map(|_| {
            let folder = Folder::new();
            let app = with_pages(&desktop, &folder, 1500);
            let start = app.by_id("start");
            let in_time = app.click_impatiently(&start, times, Duration::from_millis(apart), by);
            let goes_on = in_time.then(|| {
                let bar = app.by_id("progress");
                wait("the job to go on, or its end", || {
                    let is_going_on = bar.range_value() > 0.0;
                    (is_going_on || app.look("start").is_some()).then_some(is_going_on)
                })
            });
            if app.look("stop").is_some() {
                app.press(VK_ESCAPE);
            }
            app.by_id("start");
            app.close();
            goes_on
        });
        assert_eq!(is_going_on, Some(true), "{what}");
    }

    // Who has seen the button change can use it.
    let folder = Folder::new();
    let app = with_pages(&desktop, &folder, 1500);
    let moment = unsafe { GetDoubleClickTime() } + 100;
    let moment = Duration::from_millis(moment.into());
    app.click_impatiently(&app.by_id("start"), 2, moment, 0);
    app.wait_gone("stop");
    app.by_id("start");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_program_started_while_the_first_one_closes() {
    let desktop = Desktop::take();
    for wait_before in [0, 5, 15, 30, 60, 100] {
        let folder = Folder::new();
        let file = folder.numbered("new.pdf", 1);
        let app = desktop.open(args(&[]));
        app.ask_to_close();
        // The moment is what is tried here, and nothing says when it comes.
        std::thread::sleep(Duration::from_millis(wait_before));
        let start = Instant::now();
        let mut second = app.start_beside(&[&file]);
        let has_window = wait("the second program", || second.has_window());
        let time = start.elapsed();
        println!("{wait_before} ms after closing: a window {has_window} after {time:?}");
        // The files are never lost: a window that is closing does not take them.
        assert!(has_window, "given to a window that was closing");
        assert!(time < Duration::from_secs(5), "{time:?}");
        let second = second.into_app(&desktop);
        second.wait_files(1);
        app.wait_end();
        second.close();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_first_program_that_hangs() {
    type Call = unsafe extern "system" fn(HANDLE) -> i32;
    let call = |name: PCSTR| unsafe {
        let library = GetModuleHandleW(w!("ntdll.dll")).unwrap();
        let address = GetProcAddress(library, name).unwrap();
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Call>(address)
    };
    let desktop = Desktop::take();
    for is_killed in [false, true] {
        let folder = Folder::new();
        let app = desktop.open(args(&[]));
        let [file, later] = ["new.pdf", "later.pdf"].map(|name| folder.numbered(name, 1));
        let process = unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, app.process()) }.unwrap();
        unsafe { call(s!("NtSuspendProcess"))(process) };
        let start = Instant::now();
        let mut second = app.start_beside(&[&file]);
        let has_window = wait("the second program", || second.has_window());
        let time = start.elapsed();
        // Before anything can fail, or the first could not even be stopped well.
        unsafe {
            if !is_killed {
                call(s!("NtResumeProcess"))(process);
            }
            CloseHandle(process).unwrap();
        }
        println!("beside one that hangs: a window {has_window} after {time:?}");
        assert!(has_window && time < Duration::from_secs(5), "{time:?}");
        let second = second.into_app(&desktop);
        second.wait_name("desk.toast", text("app.open.another"));
        second.wait_files(1);
        if is_killed {
            drop(app);
        } else {
            app.close();
        }
        // Now the second is the one that takes the files.
        second.start_again(&[&later]);
        second.wait_files(2);
        second.close();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn files_given_while_a_dialog_of_windows_is_open() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = desktop.open(args(&[]));
    app.use_it("desk.choose");
    let dialog = wait("the dialog", || app.window_of_class("#32770"));
    wait("the window to wait for it", || {
        let is_waiting = !unsafe { IsWindowEnabled(app.window) }.as_bool();
        is_waiting.then_some(())
    });
    app.start_again(&[&folder.numbered("given.pdf", 1)]);
    app.wait_files(1);
    wait("the dialog in front", || {
        (unsafe { GetForegroundWindow() } == dialog).then_some(())
    });
    unsafe { PostMessageW(Some(dialog), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
    wait("the dialog to go", || {
        app.window_of_class("#32770").is_none().then_some(())
    });
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_file_that_another_program_has_open_and_shares() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("shared.pdf", 2);
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(7)
        .open(&file)
        .unwrap();
    let app = desktop.open(args(&[file]));
    app.wait_files(1);
    let before = folder.names();
    app.use_it("tool.rotate");
    app.use_it("start");
    app.wait_name("page.title", text("app.result.done"));
    let made = folder.new_since(&before);
    assert_eq!(pdfapp_testkit::rotations(&made[0], None), [90, 90]);
    app.close();
}

/// Closes the windows of File Explorer that a test has opened.
pub struct Explorers;

impl Explorers {
    pub fn all() -> Vec<HWND> {
        unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
            let found = unsafe { &mut *(found.0 as *mut Vec<HWND>) };
            if class_of(window) == "CabinetWClass" {
                found.push(window);
            }
            true.into()
        }
        let mut found = Vec::new();
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
        found
    }
}

impl Drop for Explorers {
    fn drop(&mut self) {
        for window in Explorers::all() {
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_folder_that_is_gone_does_not_hide_the_others() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let folders = ["1 first", "2 second"].map(|name| folder.path().join(name));
    let files = folders.clone().map(|folder| {
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("a.pdf");
        std::fs::write(&file, pdfapp_testkit::numbered(1)).unwrap();
        file
    });
    let app = desktop.open(args(&files));
    let shown = app.wait_files(2);
    app.focus(&shown[0]);
    app.press_with(&[VK_CONTROL], VK_A);
    wait("both", || {
        (app.by_id("desk.files").selected_count() == 2).then_some(())
    });
    wait("the first folder to go", || {
        std::fs::remove_dir_all(&folders[0]).ok()
    });
    let _explorers = Explorers;
    app.press(VK_APPS);
    app.pick(text("app.menu.reveal"));
    app.wait_name("desk.toast", text("app.reveal.failed"));
    wait("the second folder", || {
        (!Explorers::all().is_empty()).then_some(())
    });
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_destination_on_a_network_that_is_gone() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 1);
    // An address that nobody has.
    let habits = r#"{"destination":"\\\\10.255.255.1\\share\\results"}"#;
    let app = desktop.open_with_habits(args(&[file]), Some(habits));
    app.wait_files(1);
    // How long this machine takes for the first dialog, which has nothing to do with the network.
    let opening = |what: &str| {
        let start = Instant::now();
        let dialog = wait("the dialog", || {
            assert!(app.answers());
            app.window_of_class("#32770")
        });
        let time = start.elapsed();
        println!("the dialog for {what} has opened after {time:?}");
        unsafe { PostMessageW(Some(dialog), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
        wait("the dialog to go", || {
            app.window_of_class("#32770").is_none().then_some(())
        });
        time
    };
    app.press_with(&[VK_CONTROL], VK_O);
    opening("the files");
    // Asked for at once, while Windows still puts the first one away. And only one of them.
    app.press_with(&[VK_CONTROL], VK_O);
    app.press_with(&[VK_CONTROL], VK_O);
    opening("the files again");
    app.use_it("tool.rotate");
    app.wait_name("destination.choose", "Save in: results");
    app.use_it("destination.choose");
    app.pick(text("app.destination.choose"));
    // The answer of the network would take more than twenty seconds; a slow machine, some.
    let time = opening("the folder");
    assert!(time < Duration::from_secs(10), "{time:?}");
    app.close();
    assert_eq!(names_in(folder.path()), ["a.pdf"]);
}

/// Every window of the app: class, whether it is seen, whether it can be used.
fn windows_of(process: u32) -> Vec<(HWND, String, bool, bool)> {
    struct Search(u32, Vec<(HWND, String, bool, bool)>);
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner == search.0 {
            let is_seen = unsafe { IsWindowVisible(window) }.as_bool();
            let is_free = unsafe { IsWindowEnabled(window) }.as_bool();
            search.1.push((window, class_of(window), is_seen, is_free));
        }
        true.into()
    }
    let mut search = Search(process, Vec::new());
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.1
}

#[test]
#[ignore = "uses the desktop"]
fn trial_of_dialogs() {
    let patient = |time: u64, look: &mut dyn FnMut() -> bool| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(time) {
            if look() {
                return Some(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    };
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 1);
    for round in 0..10 {
        for mode in ["queue", "later", "at once"] {
            unsafe { std::env::set_var("PDFAPP_TRIAL", mode) };
            let app = desktop.open(args(&[file.clone()]));
            app.wait_files(1);
            let dialog = || app.window_of_class("#32770");
            app.press_with(&[VK_CONTROL], VK_O);
            if patient(15, &mut || dialog().is_some()).is_none() {
                println!("TRIAL {mode} {round}: not even the first");
                continue;
            }
            for time in 1..=3 {
                let Some(open) = dialog() else { break };
                unsafe { PostMessageW(Some(open), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
                patient(10, &mut || dialog().is_none());
                app.press_with(&[VK_CONTROL], VK_O);
                let seen = patient(8, &mut || dialog().is_some());
                if let Some(seen) = seen {
                    println!("TRIAL {mode} {round}.{time}: seen after {seen:?}");
                    continue;
                }
                let all = windows_of(app.process());
                println!("TRIAL {mode} {round}.{time}: FAULT, there are {all:?}");
                let hidden = all.iter().find(|one| one.1 == "#32770");
                if let Some(hidden) = hidden {
                    let later = patient(12, &mut || dialog().is_some());
                    println!("TRIAL {mode} {round}.{time}: it comes later: {later:?}");
                    if later.is_none() {
                        unsafe { PostMessageW(Some(hidden.0), WM_COMMAND, WPARAM(2), LPARAM(0)) }
                            .unwrap();
                        let free =
                            patient(5, &mut || unsafe { IsWindowEnabled(app.window) }.as_bool());
                        println!("TRIAL {mode} {round}.{time}: closed blindly, free: {free:?}");
                    }
                }
                break;
            }
        }
    }
}
