//! Trials of a review.

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

use crate::harness::{App, Desktop, PICTURES, class_of};
use crate::samples::{Folder, lease, report_of};
use crate::screen::{Screen, Theme};
use crate::tools::args;

const TIP: &str = "tooltips_class32";

fn place(window: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.unwrap();
    rect
}

fn until<T>(time: u64, mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(time) {
        if let Some(found) = look() {
            return Some(found);
        }
        sleep(Duration::from_millis(10));
    }
    None
}

fn all_of(process: u32, class: &str) -> usize {
    struct Search<'a>(u32, &'a str, usize);
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner == search.0
            && unsafe { IsWindowVisible(window) }.as_bool()
            && class_of(window) == search.1
        {
            search.2 += 1;
        }
        true.into()
    }
    let mut search = Search(process, class, 0);
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.2
}

fn meet(a: &RECT, b: &RECT) -> Option<RECT> {
    let both = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (both.left < both.right && both.top < both.bottom).then_some(both)
}

fn focus_id(app: &App) -> Option<String> {
    app.focused().map(|found| found.id())
}

fn rest_the_pointer(app: &App) {
    app.hover(&app.by_id("desk.title"));
    sleep(Duration::from_millis(200));
}

/// The keyboard goes down the list, and the tip comes over what is above.
#[test]
#[ignore = "needs a desktop"]
fn trial_1_a_tip_of_the_keyboard_and_the_mouse() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let app = desktop.open(args(&[folder.add("a.pdf", &lease(3))]));
    app.wait_files(1);
    rest_the_pointer(&app);
    app.focus(&app.by_id("search"));
    for _ in 0..4 {
        app.press(VK_DOWN);
    }
    println!("focus {:?}", focus_id(&app));
    let tip = until(3000, || app.window_of_class(TIP));
    println!("tip {:?}", tip.map(place));
    app.shot("trial-tip-window");
    let Some(tip) = tip else { return };
    let tip = place(tip);
    for id in [
        "tool.merge",
        "tool.split",
        "tool.organize",
        "tool.extract",
        "tool.rotate",
    ] {
        let Some(found) = app.look(id) else { continue };
        let row = found.place();
        println!("{id} {row:?} covered {:?}", meet(&row, &tip));
    }
    let covered = ["tool.organize", "tool.split", "tool.extract"]
        .into_iter()
        .find_map(|id| {
            let row = app.look(id)?.place();
            let both = meet(&row, &tip)?;
            (both.bottom - both.top > 8).then_some((id, both))
        });
    let Some((id, both)) = covered else {
        println!("nothing is covered");
        return;
    };
    let at = POINT {
        x: (both.left + both.right) / 2,
        y: (both.top + both.bottom) / 2,
    };
    crate::input::move_to(at.x, at.y);
    sleep(Duration::from_millis(100));
    println!(
        "a click on {id} at {at:?}: the window there is {}",
        class_of(unsafe { WindowFromPoint(at) })
    );
    crate::input::send(&[
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
        crate::input::mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
    ]);
    let gone = until(2000, || app.look(id).is_none().then_some(()));
    println!("the click has opened the tool: {}", gone.is_some());
    println!(
        "the tip is still there: {}",
        app.window_of_class(TIP).is_some()
    );
    app.close();
}

/// The window moves while the tip is there.
#[test]
#[ignore = "needs a desktop"]
fn trial_2_a_tip_and_a_window_that_moves() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = desktop.open(args(&[folder.add("a.pdf", &lease(3))]));
    app.wait_files(1);
    rest_the_pointer(&app);
    app.focus(&app.by_id("search"));
    app.press(VK_DOWN);
    app.press(VK_DOWN);
    let start = Instant::now();
    let Some(tip) = until(3000, || app.window_of_class(TIP)) else {
        println!("no tip");
        return;
    };
    println!("the tip comes after {:?}", start.elapsed());
    let shown = Instant::now();
    let id = focus_id(&app).unwrap();
    println!(
        "before: tip {:?}, {id} {:?}",
        place(tip),
        app.by_id(&id).place()
    );
    let now = place(app.main_window());
    unsafe {
        SetWindowPos(
            app.main_window(),
            None,
            now.left - 150,
            now.top + 120,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER,
        )
        .unwrap();
    }
    sleep(Duration::from_millis(600));
    match app.window_of_class(TIP) {
        Some(tip) => println!(
            "after: tip {:?}, {id} {:?}",
            place(tip),
            app.by_id(&id).place()
        ),
        None => println!("after: no tip"),
    }
    app.press(VK_ESCAPE);
    sleep(Duration::from_millis(300));
    println!("after Esc: tip {}", app.window_of_class(TIP).is_some());
    let gone = until(15000, || app.window_of_class(TIP).is_none().then_some(()));
    println!("gone {} after {:?}", gone.is_some(), shown.elapsed());
    app.close();
}

/// Tab to the menu and Space at once: is the tip then over the menu?
#[test]
#[ignore = "needs a desktop"]
fn trial_3_a_tip_and_a_menu() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    for is_high in [true, false] {
        let app = desktop.open(args(&[folder.add("a.pdf", &lease(3))]));
        app.wait_files(1);
        if is_high {
            app.fill_screen();
        }
        rest_the_pointer(&app);
        app.focus(&app.by_id("desk.add"));
        app.press(VK_TAB);
        app.wait_for_focus("desk.menu");
        app.press(VK_SPACE);
        let menu = until(3000, || app.window_of_class("#32768"));
        sleep(Duration::from_millis(1500));
        let tip = app.window_of_class(TIP);
        let (menu, tip) = (menu.map(place), tip.map(place));
        println!("at the top {is_high}: menu {menu:?} tip {tip:?}");
        if let (Some(menu), Some(tip)) = (menu, tip) {
            println!("both: {:?}", meet(&menu, &tip));
            if let Some(both) = meet(&menu, &tip) {
                let at = POINT {
                    x: (both.left + both.right) / 2,
                    y: (both.top + both.bottom) / 2,
                };
                let on = unsafe { WindowFromPoint(at) };
                println!("on top there is {}", class_of(on));
            }
        }
        app.shot_popup("#32768", &format!("trial-menu-{is_high}"));
        app.press(VK_ESCAPE);
        // A program asks to open it twice.
        let menu = app.by_id("desk.menu");
        menu.expand();
        menu.expand();
        sleep(Duration::from_millis(800));
        println!("menus after two times: {}", all_of(app.process(), "#32768"));
        menu.collapse();
        sleep(Duration::from_millis(500));
        println!(
            "after closing: {} and it answers {}",
            all_of(app.process(), "#32768"),
            app.answers()
        );
        if app.window_of_class("#32768").is_some() {
            menu.collapse();
        }
        app.close();
    }
}

/// Two dialogs of Windows, one right after the other, and the files of the first.
#[test]
#[ignore = "needs a desktop"]
fn trial_4_dialogs() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("a.pdf", &lease(3));
    let app = desktop.open(vec![]);
    for round in 0..4 {
        app.press_with(&[VK_CONTROL], VK_O);
        let dialog = until(15000, || app.window_of_class("#32770")).unwrap();
        unsafe { PostMessageW(Some(dialog), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
        let gone = until(15000, || {
            app.window_of_class("#32770").is_none().then_some(())
        });
        let start = Instant::now();
        app.press_with(&[VK_CONTROL], VK_O);
        app.press_with(&[VK_CONTROL], VK_O);
        let mut most = 0;
        let mut first = None;
        until::<()>(4000, || {
            let count = all_of(app.process(), "#32770");
            if count > 0 {
                first.get_or_insert(start.elapsed());
            }
            most = most.max(count);
            None
        });
        println!(
            "round {round}: gone {}, the next after {first:?}, at most {most} together",
            gone.is_some()
        );
        if let Some(dialog) = app.window_of_class("#32770") {
            unsafe { PostMessageW(Some(dialog), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
            until(15000, || {
                app.window_of_class("#32770").is_none().then_some(())
            });
        }
        sleep(Duration::from_millis(1500));
    }
    app.press_with(&[VK_CONTROL], VK_O);
    app.answer_dialog(&file);
    let start = Instant::now();
    app.wait_files(1);
    println!(
        "the file is there {:?} after its dialog has gone",
        start.elapsed()
    );
    println!("focus {:?}", focus_id(&app));
    app.close();
}

/// The test of the network, with a folder that answers after twelve seconds.
#[test]
#[ignore = "needs a desktop"]
fn trial_5_a_folder_that_keeps_the_dialog_for_twelve_seconds() {
    unsafe { std::env::set_var("PDFAPP_SLOW_FOLDER", "1") };
    let start = Instant::now();
    let result = std::panic::catch_unwind(crate::again::a_destination_on_a_network_that_is_gone);
    unsafe { std::env::remove_var("PDFAPP_SLOW_FOLDER") };
    println!(
        "the test passes: {} in {:?}",
        result.is_ok(),
        start.elapsed()
    );
}

/// The click that was lost, many times.
#[test]
#[ignore = "needs a desktop"]
fn trial_6_the_first_click_at_a_larger_scale() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let _theme = Theme::light();
    screen.set_scale(150);
    let folder = Folder::new();
    let report = folder.add("Quarterly report.pdf", &report_of(14));
    unsafe { std::env::set_var("PDFAPP_TRACE", "1") };
    let mut lost = 0;
    let start = Instant::now();
    let mut rounds = 0;
    while rounds < 60 && start.elapsed() < Duration::from_secs(150) {
        rounds += 1;
        let app = desktop.open(args(std::slice::from_ref(&report)));
        app.wait_files(1);
        let before = app.by_id("tool.organize").place();
        app.click(&app.by_id("tool.organize"));
        if until(3000, || app.look("tool.organize").is_none().then_some(())).is_none() {
            lost += 1;
            println!("round {rounds} lost: before {before:?}");
            println!("now {:?}", app.look("tool.organize").map(|row| row.place()));
            let trace = std::fs::read_to_string(format!("{PICTURES}/app-errors.txt"));
            println!("{}", trace.unwrap_or_default());
            app.shot(&format!("trial-lost-{rounds}"));
        } else if rounds == 1 {
            let trace = std::fs::read_to_string(format!("{PICTURES}/app-errors.txt"));
            println!("a good one:\n{}", trace.unwrap_or_default());
        }
        app.close();
    }
    unsafe { std::env::remove_var("PDFAPP_TRACE") };
    println!("lost {lost} of {rounds}");
    screen.set_scale(100);
}

fn has_reader() -> bool {
    let mut on = BOOL(0);
    unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .unwrap();
    on.as_bool()
}

/// The real Narrator is running.
#[test]
#[ignore = "needs a desktop"]
fn trial_7_with_narrator() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("a.pdf", &lease(3));
    println!("a reader before: {}", has_reader());
    let started = Command::new("cmd")
        .args(["/c", "start", "", "Narrator.exe"])
        .status();
    println!("started {started:?}");
    sleep(Duration::from_secs(10));
    let list = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq Narrator.exe"])
        .output();
    println!("{}", String::from_utf8_lossy(&list.unwrap().stdout));
    println!("a reader with Narrator: {}", has_reader());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app = desktop.open(args(&[file]));
        app.wait_files(1);
        rest_the_pointer(&app);
        app.focus(&app.by_id("search"));
        app.press(VK_DOWN);
        app.press(VK_DOWN);
        let tip = until(3000, || app.window_of_class(TIP));
        println!(
            "focus {:?}, tip with Narrator {:?}",
            focus_id(&app),
            tip.map(place)
        );
        app.close();
    }));
    println!("no panic {}", result.is_ok());
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "Narrator.exe"])
        .status();
}
