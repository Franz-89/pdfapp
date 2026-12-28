//! The window among the other programs: files that arrive, files that others hold, closing.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use pdfapp_core::{Lang, texts};
use pdfapp_testkit::rotations;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::harness::{App, Desktop, wait};
use crate::outside::drop_files;
use crate::samples::Folder;

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

fn open<'a>(desktop: &'a Desktop, files: &[PathBuf]) -> App<'a> {
    let files = files.iter().map(|file| file.clone().into_os_string());
    let args = ["--lang".into(), "en".into()].into_iter().chain(files);
    desktop.open(args.collect())
}

/// A job that takes many seconds, in progress.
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

#[test]
#[ignore = "needs a desktop"]
fn a_long_job_stops_and_leaves_nothing_behind() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    assert!(app.answers(), "the window goes on during a job");
    app.shot("progress-light-en");
    // Held down it only stops: it does not go on to leave the page.
    app.hold_until(VK_ESCAPE, || app.look("start").is_some());
    // Nothing was made, so there is nothing to show: the person can start again.
    app.settled();
    app.by_id("start");
    assert_eq!(folder.names(), ["long.pdf"]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn closing_during_a_job_asks_and_then_stops() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    app.ask_to_close();
    app.wait_name("dialog.title", text("app.close.title"));
    app.wait_for_focus("dialog.cancel");
    app.shot("stop-question-light-en");
    // Not at once: who was writing when it appeared has not read it.
    wait("the question to go", || {
        app.press(VK_RETURN);
        app.look("dialog").is_none().then_some(())
    });
    app.by_id("progress");
    // Files that come now have to wait, and it is told.
    app.start_again(&[&folder.numbered("later.pdf", 1)]);
    app.wait_name("desk.toast", text("app.adding.later"));
    app.shot("message-light-en");
    app.ask_to_close();
    app.use_it("dialog.stop");
    app.wait_end();
    assert_eq!(folder.names(), ["later.pdf", "long.pdf"]);
}

#[test]
#[ignore = "needs a desktop"]
fn windows_can_end_the_session_during_a_job() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = long_job(&desktop, &folder);
    let send = |message, yes| unsafe {
        SendMessageW(app.window, message, Some(WPARAM(yes)), Some(LPARAM(0))).0
    };
    assert_eq!(send(WM_QUERYENDSESSION, 0), 0, "not yet");
    app.by_id("dialog.stop");
    // The person ends everything all the same: when the answer comes nothing is left.
    let start = Instant::now();
    send(WM_ENDSESSION, 1);
    assert!(start.elapsed().as_secs() < 5);
    assert_eq!(folder.names(), ["long.pdf"]);
    drop(app);

    let app = open(&desktop, &[]);
    let answer = unsafe { SendMessageW(app.window, WM_QUERYENDSESSION, None, None).0 };
    assert_eq!(answer, 1, "without a job there is nothing to wait for");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_second_start_gives_its_files_to_the_first() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let first = folder.numbered("a.pdf", 1);
    let app = open(&desktop, &[first]);
    app.wait_files(1);
    unsafe {
        let _ = ShowWindow(app.window, SW_MINIMIZE);
    }
    let odd = folder.numbered("b è & c.pdf", 1);
    app.start_again(&[&odd]);
    let files = app.wait_files(2);
    assert!(files[1].name().contains("b è & c.pdf"));
    wait("the window back in front", || {
        let is_small = unsafe { IsIconic(app.window) }.as_bool();
        (!is_small && unsafe { GetForegroundWindow() } == app.window).then_some(())
    });
    // Without files it only comes to the front.
    app.start_again(&[]);
    assert_eq!(app.files().len(), 2);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn files_are_dropped_from_another_program() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = open(&desktop, &[]);
    let desk = app.by_id("desk").place();
    let middle = ((desk.left + desk.right) / 2, (desk.top + desk.bottom) / 2);
    let two = [folder.numbered("a.pdf", 1), folder.numbered("b.pdf", 1)];
    let is_taken = drop_files(&two, middle, || app.shot("drop-light-en"));
    assert!(is_taken);
    app.wait_files(2);

    // Where the order matters they go where they are left.
    app.use_it("tool.merge");
    let second = app.wait_files(2)[1].place();
    let between = (second.left + 4, (second.top + second.bottom) / 2);
    let third = [folder.numbered("c.pdf", 1)];
    drop_files(&third, between, || app.shot("drop-between-light-en"));
    let names: Vec<String> = app.wait_files(3).iter().map(|file| file.name()).collect();
    assert!(names[1].starts_with("2. c.pdf"), "{names:?}");

    // Another kind of file is refused.
    let other = [folder.add("notes.exe", b"")];
    let is_taken = drop_files(&other, middle, || app.shot("drop-refused-light-en"));
    assert!(!is_taken);
    assert_eq!(app.files().len(), 3);
    app.close();
}

/// A path longer than what most programs of Windows take.
fn deep_folder(folder: &Folder) -> PathBuf {
    let mut deep = folder.path().to_path_buf();
    while deep.as_os_str().len() < 300 {
        deep.push("a folder with a rather long name");
    }
    std::fs::create_dir_all(&deep).unwrap();
    deep
}

/// Turns the only file, finds the result beside it, and looks at a copy of it: the library that
/// checks takes only short paths that are texts.
fn turn(app: &App, folder: &Path) {
    let before = crate::samples::names_in(folder);
    app.wait_files(1);
    app.use_it("tool.rotate");
    app.use_it("start");
    app.wait_name("page.title", text("app.result.done"));
    let entries = std::fs::read_dir(folder).unwrap();
    let mut paths = entries.map(|entry| entry.unwrap().path());
    let is_new = |path: &PathBuf| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        !before.contains(&name)
    };
    let checked = Folder::new();
    let copy = checked.path().join("copy.pdf");
    std::fs::copy(paths.find(is_new).unwrap(), &copy).unwrap();
    assert_eq!(rotations(&copy, None), [90]);
}

#[test]
#[ignore = "needs a desktop"]
fn paths_of_any_length_and_names_that_are_not_texts() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let deep = deep_folder(&folder);
    let file = deep.join("a.pdf");
    std::fs::write(&file, pdfapp_testkit::numbered(1)).unwrap();
    assert!(file.as_os_str().len() > 260);
    let app = open(&desktop, &[]);
    app.start_again(&[&file]);
    turn(&app, &deep);
    app.close();

    // Half of a pair of UTF-16: Windows takes it.
    let mut name: Vec<u16> = "odd ".encode_utf16().collect();
    name.push(0xD800);
    name.extend(".pdf".encode_utf16());
    let odd = Folder::new();
    let file = odd.path().join(OsString::from_wide(&name));
    std::fs::write(&file, pdfapp_testkit::numbered(1)).unwrap();
    let app = open(&desktop, &[]);
    app.start_again(&[&file]);
    turn(&app, odd.path());
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_file_that_another_program_holds() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("held.pdf", 1);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let app = open(&desktop, &[file]);
    let reason = text("error.file-in-use");
    wait("the reason", || {
        app.wait_files(1)[0].name().contains(reason).then_some(())
    });
    app.use_it("tool.rotate");
    app.wait_name("note.0.text", reason);
    app.shot("held-light-en");
    drop(held);
    app.use_it("notes.retry");
    app.wait_gone("note.0.text");
    app.use_it("start");
    app.wait_name("page.title", text("app.result.done"));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_folder_where_nothing_can_be_written() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.numbered("a.pdf", 1);
    let closed = folder.path().display().to_string();
    let access = |args: &[&str]| {
        let done = Command::new("icacls")
            .arg(&closed)
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    let everyone = "*S-1-1-0";
    access(&["/deny", &format!("{everyone}:(WD,AD)")]);
    let app = open(&desktop, &[file]);
    app.wait_files(1);
    app.use_it("tool.rotate");
    app.use_it("start");
    let reason = text("error.destination-not-writable");
    wait("the reason", || {
        let places = ["problem.0.text", "note.0.text"];
        let mut said = places.iter().filter_map(|id| app.look(id));
        said.any(|note| note.name() == reason).then_some(())
    });
    access(&["/remove:d", everyone]);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn three_hundred_files_at_once() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    for number in 1..=300 {
        folder.numbered(&format!("file {number:03}.pdf"), 1);
    }
    // A folder gives the files inside it.
    let app = open(&desktop, &[folder.path().to_path_buf()]);
    let mut slowest = 0;
    wait("300 files", || {
        let start = Instant::now();
        assert!(app.answers(), "the window waits for something");
        slowest = slowest.max(start.elapsed().as_millis());
        (app.look("desk.title")?.name() == "300 files").then_some(())
    });
    println!("the slowest answer while the files arrive: {slowest} ms");
    let start = Instant::now();
    let files = app.wait_files(300);
    println!(
        "all of them for a screen reader: {} ms",
        start.elapsed().as_millis()
    );
    // One that cannot be seen is there all the same.
    let last = &files[299];
    assert!(last.name().starts_with("file 300.pdf"));
    assert!(last.is_offscreen());
    last.scroll_into_view();
    assert!(!last.is_offscreen());
    app.shot("many-light-en");
    app.focus(&files[0]);
    app.press(VK_END);
    app.wait_for_focus(&last.id());
    app.press(VK_HOME);
    app.wait_for_focus(&files[0].id());
    app.press_with(&[VK_CONTROL], VK_A);
    let desk = app.by_id("desk.files");
    wait("all selected", || {
        (desk.selected_count() == 300).then_some(())
    });
    app.press(VK_DELETE);
    app.wait_gone("desk.files");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_window_follows_the_size_of_the_texts() {
    let desktop = Desktop::take();
    let app = open(&desktop, &[]);
    let row = app.by_id("tool.merge");
    let before = row.height();
    let larger = crate::screen::TextSize::percent(150);
    wait("larger texts", || (row.height() > before).then_some(()));
    drop(larger);
    wait("the usual texts", || (row.height() == before).then_some(()));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_program_has_its_icon() {
    let desktop = Desktop::take();
    let app = open(&desktop, &[]);
    let icon = unsafe { GetClassLongPtrW(app.window, GCLP_HICON) };
    assert_ne!(icon, 0);
    app.close();
}
