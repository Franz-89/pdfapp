//! Trials of the review: they print what happens, and do not judge.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, texts};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, s, w};

use crate::harness::{App, Desktop, class_of, command, errors, wait, window_of};
use crate::samples::{Folder, names_in};

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

fn open<'a>(desktop: &'a Desktop, files: &[PathBuf]) -> App<'a> {
    let files = files.iter().map(|file| file.clone().into_os_string());
    let args = ["--lang".into(), "en".into()].into_iter().chain(files);
    desktop.open(args.collect())
}

fn long_job<'a>(desktop: &'a Desktop, folder: &Folder) -> App<'a> {
    let app = open(desktop, &[folder.numbered("long.pdf", 1500)]);
    app.wait_files(1);
    app.use_it("tool.pdf-to-images");
    app.by_id("option.dpi.300").select();
    app.use_it("start");
    let bar = app.by_id("progress");
    wait("some progress", || (bar.range_value() > 0.0).then_some(()));
    app
}

fn pause(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// What the panel shows now, in few words.
fn panel(app: &App) -> String {
    let name = |id: &str| app.look(id).map(|found| found.name());
    let has = |id: &str| app.look(id).is_some();
    format!(
        "title {:?} detail {:?} start {} stop {} dialog {} problem {:?} note {:?}",
        name("page.title"),
        name("result.detail"),
        has("start"),
        has("stop"),
        has("dialog"),
        name("problem.0.text"),
        name("note.0.text"),
    )
}

fn windows_of_class(class: &str) -> Vec<HWND> {
    struct Search<'a>(&'a str, Vec<HWND>);
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        if unsafe { IsWindowVisible(window) }.as_bool() && class_of(window) == search.0 {
            search.1.push(window);
        }
        true.into()
    }
    let mut search = Search(class, Vec::new());
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.1
}

fn title_of(window: HWND) -> String {
    let mut title = [0; 256];
    let length = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
    String::from_utf16_lossy(&title[..length])
}

fn workers() -> usize {
    let list = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq pdfapp-worker.exe", "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    list.lines()
        .filter(|line| line.contains("pdfapp-worker"))
        .count()
}

#[test]
#[ignore = "needs a desktop"]
fn a_double_click_on_start() {
    let desktop = Desktop::take();
    for gap in [0, 120, 250] {
        for pages in [3, 400] {
            let folder = Folder::new();
            let app = open(&desktop, &[folder.numbered("a.pdf", pages)]);
            app.wait_files(1);
            app.use_it("tool.pdf-to-images");
            let start = app.by_id("start");
            app.point_at(&start);
            app.click(&start);
            pause(gap);
            crate::input::send(&[
                crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
            ]);
            pause(3500);
            println!(
                "REVIEW double click on start, gap {gap}, pages {pages}: {}; files in the folder {}; on the desk {:?}",
                panel(&app),
                folder.names().len(),
                app.look("desk.title").map(|title| title.name()),
            );
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_double_click_on_a_tool() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 3);
    let app = open(&desktop, &[file]);
    app.wait_files(1);
    app.resize(300, 300);
    app.settled();
    let tool = app.by_id("tool.repair");
    println!("REVIEW repair is out of sight: {}", tool.is_offscreen());
    app.click(&tool);
    pause(120);
    crate::input::send(&[
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
    ]);
    pause(3000);
    println!(
        "REVIEW double click on Repair, smallest window: {}; {:?}",
        panel(&app),
        folder.names()
    );
}

#[test]
#[ignore = "needs a desktop"]
fn enter_twice_in_the_password() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = open(&desktop, &[folder.locked("locked.pdf", "right")]);
    app.wait_files(1);
    app.use_it("tool.rotate");
    app.use_it("start");
    app.wait_for_focus("dialog.password");
    app.write("wrong");
    app.press(VK_RETURN);
    app.press(VK_RETURN);
    pause(2500);
    println!(
        "REVIEW Enter twice on a wrong password: the eye says {:?}",
        app.look("dialog.show").map(|eye| eye.name())
    );
    app.shot("review-password-light-en");
}

#[test]
#[ignore = "needs a desktop"]
fn a_flood_of_messages_during_a_job() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let mut app = long_job(&desktop, &folder);
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) };
    println!("REVIEW there is a task bar: {}", tray.is_ok());
    let window = app.window.0 as usize;
    let is_over = Arc::new(AtomicBool::new(false));
    let count = Arc::new(AtomicU32::new(0));
    let threads: Vec<_> = (0..4)
        .map(|number| {
            let (is_over, count) = (is_over.clone(), count.clone());
            std::thread::spawn(move || {
                let relative: Vec<u16> = "x.pdf\0\0\0".encode_utf16().collect();
                while !is_over.load(Ordering::Relaxed) {
                    let list = COPYDATASTRUCT {
                        dwData: 0x7064_6661 + usize::from(number == 3),
                        cbData: [0, 3, 16, 15][number],
                        lpData: if number == 0 {
                            std::ptr::null_mut()
                        } else {
                            relative.as_ptr() as *mut _
                        },
                    };
                    let mut answer = 0;
                    unsafe {
                        SendMessageTimeoutW(
                            HWND(window as *mut _),
                            WM_COPYDATA,
                            WPARAM(0),
                            LPARAM(std::ptr::from_ref(&list) as isize),
                            SMTO_NORMAL,
                            1000,
                            Some(&mut answer),
                        )
                    };
                    count.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    let start = Instant::now();
    let mut slowest = 0;
    while start.elapsed().as_secs() < 20 && app.has_ended().is_none() {
        let ask = Instant::now();
        app.answers();
        slowest = slowest.max(ask.elapsed().as_millis());
        pause(50);
    }
    is_over.store(true, Ordering::Relaxed);
    threads
        .into_iter()
        .for_each(|thread| thread.join().unwrap());
    println!(
        "REVIEW flood: {} messages in {} s, slowest answer {slowest} ms, the app {:?}, errors {:?}",
        count.load(Ordering::Relaxed),
        start.elapsed().as_secs(),
        app.has_ended(),
        errors()
    );
}

#[test]
#[ignore = "needs a desktop"]
fn a_start_while_the_first_closes() {
    let desktop = Desktop::take();
    for delay in [0, 2, 5, 10, 20, 30, 45, 60, 80, 120] {
        let folder = Folder::new();
        let app = open(&desktop, &[]);
        let file = folder.numbered("new.pdf", 1);
        app.ask_to_close();
        pause(delay);
        let start = Instant::now();
        let mut second = app.spawn_again(&[&file]);
        let mut seen = None;
        while start.elapsed().as_secs() < 14 {
            if let Some(status) = second.try_wait().unwrap() {
                seen = Some(format!("ended with {status}"));
                break;
            }
            if window_of(second.id(), "PdfappWindow").is_some() {
                seen = Some("has a window".to_owned());
                break;
            }
            pause(5);
        }
        let after = start.elapsed().as_millis();
        pause(700);
        println!(
            "REVIEW start {delay} ms after closing: the second {seen:?} after {after} ms; windows left {}",
            windows_of_class("PdfappWindow").len()
        );
        let _ = second.kill();
        let _ = second.wait();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_start_while_a_job_is_being_stopped() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    let file = folder.numbered("new.pdf", 1);
    app.ask_to_close();
    app.wait_name("dialog.title", text("app.close.title"));
    app.use_it("dialog.stop");
    let start = Instant::now();
    let mut second = app.spawn_again(&[&file]);
    let end = wait("the second", || {
        let ended = second.try_wait().unwrap().map(|status| status.to_string());
        ended.or_else(|| window_of(second.id(), "PdfappWindow").map(|_| "a window".to_owned()))
    });
    println!(
        "REVIEW start while stopping: the second {end} after {} ms",
        start.elapsed().as_millis()
    );
    pause(2500);
    println!(
        "REVIEW windows left {}",
        windows_of_class("PdfappWindow").len()
    );
    let _ = second.kill();
    let _ = second.wait();
}

#[test]
#[ignore = "needs a desktop"]
fn many_starts_at_once() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let habits = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..8)
        .map(|n| folder.numbered(&format!("{n}.pdf"), 1))
        .collect();
    let start = Instant::now();
    let mut all: Vec<_> = files
        .iter()
        .map(|file| {
            command(&habits)
                .args([Path::new("--lang"), Path::new("en"), file])
                .spawn()
                .unwrap()
        })
        .collect();
    while start.elapsed().as_secs() < 15 {
        let mut alive = 0;
        for one in &mut all {
            alive += usize::from(one.try_wait().unwrap().is_none());
        }
        if alive <= 1 {
            break;
        }
        pause(20);
    }
    println!(
        "REVIEW eight starts: settled after {} ms",
        start.elapsed().as_millis()
    );
    let mut alive: Vec<_> = Vec::new();
    for mut one in all {
        if one.try_wait().unwrap().is_none() {
            alive.push(one);
        }
    }
    println!("REVIEW eight starts: {} windows", alive.len());
    for one in alive {
        {
            let app = desktop.adopt(one);
            pause(1000);
            println!(
                "REVIEW eight starts: files {:?}",
                app.look("desk.title").map(|t| t.name())
            );
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_first_program_that_hangs() {
    type Call = unsafe extern "system" fn(HANDLE) -> i32;
    let call = |name| unsafe {
        let library = GetModuleHandleW(w!("ntdll.dll")).unwrap();
        let address = GetProcAddress(library, name).unwrap();
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Call>(address)
    };
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = open(&desktop, &[]);
    let file = folder.numbered("new.pdf", 1);
    let process = unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, app.pid()) }.unwrap();
    unsafe { call(s!("NtSuspendProcess"))(process) };
    let start = Instant::now();
    let mut second = app.spawn_again(&[&file]);
    let end = loop {
        if window_of(second.id(), "PdfappWindow").is_some() {
            break "a window of its own".to_owned();
        }
        if let Some(status) = second.try_wait().unwrap() {
            break format!("ended {status}");
        }
        if start.elapsed().as_secs() > 25 {
            break "nothing".to_owned();
        }
        pause(20);
    };
    println!(
        "REVIEW first hangs: {end} after {} ms",
        start.elapsed().as_millis()
    );
    unsafe { call(s!("NtResumeProcess"))(process) };
    pause(1500);
    println!(
        "REVIEW first hangs, then goes on: its desk {:?}",
        app.look("desk.title").map(|t| t.name())
    );
    let _ = second.kill();
    let _ = second.wait();
}

#[test]
#[ignore = "needs a desktop"]
fn showing_files_when_one_folder_is_gone() {
    let desktop = Desktop::take();
    for is_gone in [false, true] {
        let folder = Folder::new();
        let (first, second) = (
            folder.path().join("1 first"),
            folder.path().join("2 second"),
        );
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let files = [first.join("a.pdf"), second.join("b.pdf")];
        for file in &files {
            std::fs::write(file, pdfapp_testkit::numbered(1)).unwrap();
        }
        let app = open(&desktop, &files);
        let found = app.wait_files(2);
        app.focus(&found[0]);
        app.press_with(&[VK_CONTROL], VK_A);
        wait("both", || {
            (app.by_id("desk.files").selected_count() == 2).then_some(())
        });
        if is_gone {
            wait("the folder gone", || std::fs::remove_dir_all(&first).ok());
        }
        app.press(VK_APPS);
        app.pick(text("app.menu.reveal"));
        pause(9000);
        let shown = windows_of_class("CabinetWClass");
        let titles: Vec<String> = shown.iter().map(|window| title_of(*window)).collect();
        println!(
            "REVIEW show in folder, first gone {is_gone}: {titles:?}, told {:?}",
            app.look("desk.toast").map(|toast| toast.name())
        );
        for window in shown {
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        pause(500);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_worker_that_is_killed_and_an_app_that_is_killed() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    println!("REVIEW workers during a job: {}", workers());
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "pdfapp-worker.exe"])
        .output();
    pause(3000);
    println!(
        "REVIEW worker killed: {}; {:?}",
        panel(&app),
        folder.names()
    );
    drop(app);
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    // Kills it.
    drop(app);
    pause(4000);
    println!(
        "REVIEW app killed: workers left {}; {:?}",
        workers(),
        folder.names()
    );
}

#[test]
#[ignore = "needs a desktop"]
fn files_open_in_another_program() {
    use std::os::windows::fs::OpenOptionsExt;
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("held.pdf", 2);
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(7)
        .open(&file)
        .unwrap();
    let app = open(&desktop, &[file]);
    println!(
        "REVIEW held by one that shares it: {:?}",
        app.wait_files(1)[0].name()
    );
    pause(1000);
    app.use_it("tool.rotate");
    app.use_it("start");
    pause(4000);
    println!("REVIEW held by one that shares it: {}", panel(&app));
    app.shot("review-held-light-en");
}

#[test]
#[ignore = "needs a desktop"]
fn a_destination_on_a_network_that_is_gone() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 1);
    let settings = r#"{"destination":"\\\\10.255.255.1\\share\\results"}"#;
    let app = desktop.open_with_habits(
        vec!["--lang".into(), "en".into(), file.into_os_string()],
        Some(settings),
    );
    app.wait_files(1);
    app.use_it("tool.rotate");
    println!(
        "REVIEW dead share: destination {:?}",
        app.by_id("destination.choose").name()
    );
    let ask = Instant::now();
    app.use_it("destination.choose");
    app.pick(text("app.destination.choose"));
    let mut slowest = 0;
    let mut opened = None;
    while ask.elapsed().as_secs() < 45 {
        let one = Instant::now();
        app.answers();
        slowest = slowest.max(one.elapsed().as_millis());
        if window_of(app.pid(), "#32770").is_some() {
            opened = Some(ask.elapsed().as_millis());
            break;
        }
        pause(20);
    }
    println!(
        "REVIEW dead share: the dialog opened after {opened:?} ms, slowest answer {slowest} ms"
    );
}

#[test]
#[ignore = "needs a desktop"]
fn closing_in_the_middle_of_something() {
    let desktop = Desktop::take();
    let app = open(&desktop, &[]);
    app.press(VK_F10);
    wait("the menu", || window_of(app.pid(), "#32768"));
    app.ask_to_close();
    println!("REVIEW closing under a menu: {}", app.wait_end_status());

    let app = open(&desktop, &[]);
    app.use_it("desk.choose");
    wait("the dialog", || window_of(app.pid(), "#32770"));
    let folder = Folder::new();
    app.start_again(&[&folder.numbered("handed.pdf", 1)]);
    pause(1200);
    let front = unsafe { GetForegroundWindow() };
    println!(
        "REVIEW files handed with the dialog open: in front {:?}, the app is enabled {}, files {:?}",
        class_of(front),
        unsafe { IsWindowEnabled(app.window) }.as_bool(),
        app.look("desk.title").map(|t| t.name())
    );
    app.ask_to_close();
    println!(
        "REVIEW closing under a dialog of Windows: {}",
        app.wait_end_status()
    );

    let app = open(&desktop, &[]);
    let desk = app.by_id("desk").place();
    let middle = ((desk.left + desk.right) / 2, (desk.top + desk.bottom) / 2);
    let two = [folder.numbered("a.pdf", 1), folder.numbered("b.pdf", 1)];
    let window = app.window.0 as usize;
    let done = std::panic::catch_unwind(|| {
        crate::outside::drop_files(&two, middle, || {
            let window = HWND(window as *mut _);
            unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
            std::thread::sleep(Duration::from_millis(800));
        })
    });
    println!(
        "REVIEW closing under a drag: {:?}, {}",
        done.is_ok(),
        app.wait_end_status()
    );
}

#[test]
#[ignore = "needs a desktop"]
fn names_of_every_kind_with_large_texts() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let files = [
        folder.numbered("مستند طويل جدا 2026 (نسخة 3).pdf", 1),
        folder.numbered("👩‍👩‍👧‍👦 family 🎉.pdf", 1),
        folder.numbered(
            &format!("{}.pdf", "averylongnamewithoutspaces".repeat(8)),
            1,
        ),
        folder.numbered("invoice\u{202E}fdp.exe.pdf", 1),
    ];
    let larger = crate::screen::TextSize::percent(225);
    let app = open(&desktop, &files);
    app.wait_files(4);
    app.shot("review-names-225-light-en");
    app.resize(300, 300);
    app.settled();
    app.shot("review-names-225-small-light-en");
    app.use_it("tool.compress");
    app.shot("review-options-225-small-light-en");
    drop(larger);
    println!(
        "REVIEW names: {:?}",
        app.files().iter().map(|f| f.name()).collect::<Vec<_>>()
    );
    let _ = (names_in(folder.path()), HSTRING::new());
}

fn click_now() {
    crate::input::send(&[
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
    ]);
}

#[test]
#[ignore = "needs a desktop"]
fn impatient_and_shaky_clicks_on_start() {
    let desktop = Desktop::take();
    println!("REVIEW double click time {} ms", unsafe {
        GetDoubleClickTime()
    });
    for (what, gap, clicks, moves) in [
        ("three clicks", 120, 3, 0),
        ("four clicks", 150, 4, 0),
        ("two clicks, the hand moves 8 pixels", 150, 2, 8),
        ("two clicks, the hand moves 3 pixels", 150, 2, 3),
        ("two clicks 600 ms apart", 600, 2, 0),
    ] {
        let folder = Folder::new();
        let app = open(&desktop, &[folder.numbered("a.pdf", 400)]);
        app.wait_files(1);
        app.use_it("tool.pdf-to-images");
        let start = app.by_id("start");
        wait("the file read", || start.is_enabled().then_some(()));
        app.point_at(&start);
        let place = start.place();
        let at = (
            (place.left + place.right) / 2,
            (place.top + place.bottom) / 2,
        );
        for click in 0..clicks {
            if click > 0 {
                pause(gap);
                crate::input::move_to(at.0 + moves * click, at.1);
            }
            click_now();
        }
        pause(2500);
        println!(
            "REVIEW {what}: {}; files {}",
            panel(&app),
            folder.names().len()
        );
    }
}

#[test]
#[ignore = "needs a desktop"]
fn the_first_is_killed_while_others_start() {
    let desktop = Desktop::take();
    for delay in [0, 10, 25, 40, 60, 90, 130, 200] {
        let folder = Folder::new();
        let mut app = open(&desktop, &[]);
        let files: Vec<PathBuf> = (0..6)
            .map(|n| folder.numbered(&format!("{n}.pdf"), 1))
            .collect();
        let start = Instant::now();
        let mut all: Vec<_> = files.iter().map(|file| app.spawn_again(&[file])).collect();
        pause(delay);
        app.stop_by_force();
        let mut alive = usize::MAX;
        while start.elapsed().as_secs() < 14 && alive > 1 {
            pause(20);
            alive = 0;
            for one in &mut all {
                alive += usize::from(one.try_wait().unwrap().is_none());
            }
        }
        let time = start.elapsed().as_millis();
        pause(1200);
        println!(
            "REVIEW first killed {delay} ms after six starts: {alive} left after {time} ms, windows {}",
            windows_of_class("PdfappWindow").len()
        );
        for mut one in all {
            if one.try_wait().unwrap().is_none() && alive == 1 {
                let app = desktop.adopt(one);
                println!(
                    "REVIEW   its files {:?}",
                    app.look("desk.title").map(|t| t.name())
                );
            } else {
                let _ = one.kill();
                let _ = one.wait();
            }
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_third_start_after_one_that_hung_is_killed() {
    type Call = unsafe extern "system" fn(HANDLE) -> i32;
    let desktop = Desktop::take();
    let folder = Folder::new();
    let mut app = open(&desktop, &[]);
    let process = unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, app.pid()) }.unwrap();
    unsafe {
        let library = GetModuleHandleW(w!("ntdll.dll")).unwrap();
        let address = GetProcAddress(library, s!("NtSuspendProcess")).unwrap();
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Call>(address)(process);
    }
    let files = [1, 2, 3].map(|n| folder.numbered(&format!("{n}.pdf"), 1));
    let second = app.spawn_again(&[&files[0]]);
    wait("the second window", || {
        window_of(second.id(), "PdfappWindow")
    });
    pause(800);
    app.stop_by_force();
    let second = desktop.adopt(second);
    for file in &files[1..] {
        let mut next = second.spawn_again(&[file]);
        let end = wait("the next", || {
            let ended = next.try_wait().unwrap().map(|_| "gave its file".to_owned());
            ended.or_else(|| window_of(next.id(), "PdfappWindow").map(|_| "opened a window".into()))
        });
        pause(700);
        println!(
            "REVIEW after the hung one is killed, the next {end}; windows {}, files in the second {:?}",
            windows_of_class("PdfappWindow").len(),
            second.look("desk.title").map(|t| t.name())
        );
        // Kept open until the end of the test.
        std::mem::forget(next);
    }
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "pdfapp-desktop.exe"])
        .output();
}

#[test]
#[ignore = "needs a desktop"]
fn fifteen_starts_on_a_busy_machine() {
    let _desktop = Desktop::take();
    let folder = Folder::new();
    let habits = tempfile::tempdir().unwrap();
    let is_over = Arc::new(AtomicBool::new(false));
    let burners: Vec<_> = (0..48)
        .map(|_| {
            let is_over = is_over.clone();
            std::thread::spawn(move || while !is_over.load(Ordering::Relaxed) {})
        })
        .collect();
    let files: Vec<PathBuf> = (0..15)
        .map(|n| folder.numbered(&format!("{n}.pdf"), 1))
        .collect();
    let start = Instant::now();
    let mut all: Vec<_> = files
        .iter()
        .map(|file| {
            command(&habits)
                .args([Path::new("--lang"), Path::new("en"), file])
                .spawn()
                .unwrap()
        })
        .collect();
    let mut alive = usize::MAX;
    while start.elapsed().as_secs() < 40 && alive > 1 {
        pause(50);
        alive = 0;
        for one in &mut all {
            alive += usize::from(one.try_wait().unwrap().is_none());
        }
    }
    println!(
        "REVIEW fifteen starts, busy machine: {alive} programs after {} ms, windows {}",
        start.elapsed().as_millis(),
        windows_of_class("PdfappWindow").len()
    );
    is_over.store(true, Ordering::Relaxed);
    burners.into_iter().for_each(|one| one.join().unwrap());
    for mut one in all {
        let _ = one.kill();
        let _ = one.wait();
    }
}

/// As any other program could.
fn text_from_outside(window: HWND) -> String {
    let mut text = [0u16; 128];
    let mut length = 0;
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_GETTEXT,
            WPARAM(text.len()),
            LPARAM(text.as_mut_ptr() as isize),
            SMTO_NORMAL,
            1000,
            Some(&mut length),
        )
    };
    String::from_utf16_lossy(&text[..length.min(text.len())])
}

#[test]
#[ignore = "needs a desktop"]
fn a_password_shown_and_covered() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = open(&desktop, &[folder.numbered("a.pdf", 1)]);
    app.wait_files(1);
    app.use_it("tool.protect");
    let id = app
        .tree()
        .iter()
        .map(|line| line.trim().to_owned())
        .find(|line| line.starts_with("option.") && line.matches('.').count() == 1)
        .unwrap();
    println!("REVIEW the field is {id}");
    let show = id.replace("option.", "show.");
    let say = |when: &str| {
        let field = app.by_id(&id);
        println!(
            "REVIEW {when}: is_password {}, from outside {:?}, the eye {:?}",
            field.is_password(),
            text_from_outside(field.window()),
            app.by_id(&show).name()
        );
    };
    app.focus(&app.by_id(&id));
    app.wait_for_focus(&id);
    app.write("sesame");
    pause(300);
    let covered = app.by_id(&id).window();
    say("covered");
    app.click(&app.by_id(&show));
    pause(400);
    say("shown");
    println!(
        "REVIEW the covered window is gone {}",
        !unsafe { IsWindow(Some(covered)) }.as_bool()
    );
    app.shot("review-shown-light-en");
    let plain = app.by_id(&id).window();
    // Everything selected, covered by a screen reader while the keyboard is in the field.
    app.focus(&app.by_id(&id));
    app.wait_for_focus(&id);
    app.press_with(&[VK_CONTROL], VK_A);
    app.by_id(&show).invoke();
    pause(400);
    app.wait_for_focus(&id);
    app.write("X");
    pause(300);
    say("covered again, X written over the selection");
    println!(
        "REVIEW the plain window is gone {}",
        !unsafe { IsWindow(Some(plain)) }.as_bool()
    );
    app.click(&app.by_id(&show));
    pause(300);
    say("shown again");
    app.focus(&app.by_id(&id));
    app.press_with(&[VK_CONTROL], VK_Z);
    pause(300);
    say("after undo");
    app.by_id(&show).invoke();
    pause(300);
    say("covered at last");
}

#[test]
#[ignore = "needs a desktop"]
fn who_types_fast_and_who_uses_a_screen_reader() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = open(&desktop, &[folder.locked("locked.pdf", "right")]);
    app.wait_files(1);
    app.use_it("tool.rotate");
    let start = app.by_id("start");
    wait("the file read", || start.is_enabled().then_some(()));
    app.focus(&start);
    app.wait_for_focus("start");
    app.press(VK_RETURN);
    let field = wait("the question", || app.look("dialog.password"));
    drop(field);
    app.write("right");
    app.press(VK_RETURN);
    pause(3000);
    println!("REVIEW password typed at once with Enter: {}", panel(&app));
    drop(app);

    // A screen reader uses the button at once.
    let folder = Folder::new();
    let app = open(&desktop, &[folder.numbered("long.pdf", 1500)]);
    app.wait_files(1);
    app.use_it("tool.pdf-to-images");
    let start = app.by_id("start");
    wait("the file read", || start.is_enabled().then_some(()));
    app.focus(&start);
    app.wait_for_focus("start");
    app.press(VK_RETURN);
    let stop = wait("the button", || app.look("stop"));
    stop.invoke();
    pause(2500);
    println!(
        "REVIEW Stop used at once by a screen reader: {}",
        panel(&app)
    );

    // The key at growing distances from the change.
    for gap in [100, 300, 450, 550, 700] {
        app.focus(&app.by_id("start"));
        app.wait_for_focus("start");
        pause(700);
        app.press(VK_RETURN);
        app.by_id("stop");
        pause(gap);
        app.press(VK_SPACE);
        pause(1200);
        let has_stopped = app.look("stop").is_none();
        println!("REVIEW Space on Stop {gap} ms after it came: stopped {has_stopped}");
        if !has_stopped {
            app.press(VK_ESCAPE);
        }
        wait("the end", || {
            app.look("start").filter(|start| start.is_enabled())
        });
    }
}

#[test]
#[ignore = "needs a desktop"]
fn escape_held_during_a_job() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    app.come_to_front();
    for _ in 0..30 {
        crate::input::send(&[crate::input::key(VK_ESCAPE, 0, false)]);
        pause(33);
    }
    crate::input::send(&[crate::input::key(VK_ESCAPE, 0, true)]);
    pause(1000);
    println!(
        "REVIEW Escape held for a second: {}, tools {}",
        panel(&app),
        app.look("tool.merge").is_some()
    );
}
