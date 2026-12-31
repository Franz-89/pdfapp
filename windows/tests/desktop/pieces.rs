//! What was already in a document, changed in the window with the mouse, the keys and as a screen reader does.

use std::path::Path;
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, texts};
use pdfapp_desk::EngineService;
use windows::Win32::Foundation::{CloseHandle, HANDLE, RECT};
use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, GetCursorInfo, IDC_ARROW, IDC_IBEAM, IDC_SIZEALL, LoadCursorW, SetCursorPos,
};
use windows::core::{PCWSTR, w};

use crate::ears::Heard;
use crate::editing::{
    BOARD, LIMITS, click_at, drag, edit, editing, objects, page_by_engine, page_in_window, pieces,
    save, still, wait_objects,
};
use crate::found::Found;
use crate::harness::{App, Desktop, wait, worker};
use crate::image::Image;
use crate::input::move_to;
use crate::narrator::Narrator;
use crate::outside::drop_files;
use crate::samples::{Folder, LINES, WIDE, photo, scan, with_large_image, with_pieces};
use crate::screen::{Screen, Theme};
use crate::writing::{Clipboard, wait_written, written};

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];

/// The line that says this, or an image, by its name.
pub fn piece(app: &App, words: &str) -> Found {
    wait(&format!("{words:?} on the page"), || {
        let mut all = pieces(app).into_iter();
        all.find(|piece| piece.name().contains(words))
    })
}

pub fn center(place: RECT) -> (i32, i32) {
    (
        (place.left + place.right) / 2,
        (place.top + place.bottom) / 2,
    )
}

/// The line that is being written in, when it has the keyboard.
pub fn field(app: &App) -> Found {
    wait("the line with the keyboard", || {
        app.focused().filter(|found| {
            let role = unsafe { found.0.CurrentControlType() };
            role == Ok(UIA_EditControlTypeId) && found.id().starts_with("editor.object.")
        })
    })
}

fn write_in(app: &App, words: &str) -> Found {
    click_at(app, center(piece(app, words).place()));
    field(app)
}

/// Selected, and not written in.
fn select(app: &App, words: &str) -> Found {
    let line = write_in(app, words);
    app.press(VK_ESCAPE);
    wait("the line selected", || {
        piece(app, words).is_selected().then_some(())
    });
    line
}

fn far(one: RECT, other: RECT) -> i32 {
    let sides = [
        one.left - other.left,
        one.top - other.top,
        one.right - other.right,
        one.bottom - other.bottom,
    ];
    sides.map(i32::abs).into_iter().max().unwrap()
}

/// Everything that can be done with a line and with an image, each on one of its own. Gives where they were.
fn change_all(app: &App, folder: &Folder, rotation: i32) -> Vec<(&'static str, RECT)> {
    let was: Vec<RECT> = pieces(app).iter().map(Found::place).collect();
    // The first one is the number of the page, which is under the paper of these pages.
    let [
        _,
        corrected,
        moved,
        larger,
        red,
        deleted,
        _,
        image_moved,
        turned,
        replaced,
        gone,
    ] = was[..]
    else {
        panic!("{} pieces", was.len());
    };
    let page = app.by_id("editor.page.1").place();
    let wide = if rotation == 0 { 420.0 } else { 300.0 };
    let scale = f64::from(page.right - page.left) / wide;
    // From a distance on the page as it was made to one on the screen.
    let by = |x: f64, y: f64| {
        let (x, y) = if rotation == 0 { (x, y) } else { (-y, x) };
        ((x * scale) as i32, (y * scale) as i32)
    };
    let drag_by = |from: RECT, (x, y): (i32, i32)| {
        let from = center(from);
        drag(app, from, (from.0 + x, from.1 + y));
    };

    let line = write_in(app, LINES[0]);
    app.press(VK_END);
    app.write("0 euro");
    wait_written(&line, "Total 1000 euro");
    app.press(VK_RETURN);
    // What is added is beside where the line was, and only there is something new to see.
    let grown = piece(app, "Total 1000 euro").place();
    let corrected = RECT {
        left: corrected.left.min(grown.left),
        top: corrected.top.min(grown.top),
        right: corrected.right.max(grown.right),
        bottom: corrected.bottom.max(grown.bottom),
    };

    drag_by(moved, by(220.0, 130.0));
    wait("a line that has moved", || {
        (far(piece(app, LINES[1]).place(), moved) > 40).then_some(())
    });

    select(app, LINES[2]);
    app.by_id("property.size").set_value("24");
    app.press_enter_in("property.size");
    wait("a larger line", || {
        (far(piece(app, LINES[2]).place(), larger) > 5).then_some(())
    });

    select(app, LINES[3]);
    app.by_id("property.color.3").select();
    wait("another colour", || {
        app.by_id("property.color.3").is_selected().then_some(())
    });

    select(app, LINES[4]);
    app.press(VK_DELETE);
    wait("a line that is gone", || {
        let all = pieces(app);
        (!all.iter().any(|one| one.name().contains(LINES[4]))).then_some(())
    });

    drag_by(image_moved, by(-10.0, 190.0));
    click_at(app, center(turned));
    app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
    app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
    click_at(app, center(replaced));
    // The line that is gone is no longer before it.
    let image = pieces(app)[8].id();
    app.wait_for_focus(&image);
    app.use_it("property.do.ReplaceImage");
    app.answer_dialog(&folder.add("new.png", &photo(90, 60)));
    app.wait_for_focus(&image);
    click_at(app, center(gone));
    app.press(VK_DELETE);
    wait("the image gone", || (pieces(app).len() == 9).then_some(()));
    app.press(VK_ESCAPE);
    vec![
        ("corrected", corrected),
        ("moved", moved),
        ("larger", larger),
        ("coloured", red),
        ("deleted", deleted),
        ("an image moved", image_moved),
        ("turned", turned),
        ("replaced", replaced),
        ("an image deleted", gone),
    ]
}

/// How many pixels of the page in the window are not as in a file.
fn different(app: &App, engine: &EngineService, file: &Path, name: &str) -> (Image, usize) {
    let seen = page_in_window(app);
    let drawn = page_by_engine(engine, file, &seen);
    seen.save(&format!("{name}-seen"));
    drawn.save(&format!("{name}-saved"));
    let count = seen.different_from(&drawn, LIMITS).len();
    (drawn, count)
}

#[test]
#[ignore = "needs a desktop"]
fn what_is_changed_of_a_document_is_seen_as_it_is_saved() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    for rotation in [0, 90] {
        let folder = Folder::new();
        let file = folder.add("pieces.pdf", &with_pieces(rotation));
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_0);
        still(&app);
        let page = app.by_id("editor.page.1").place();
        let changed = change_all(&app, &folder, rotation);
        let saved = save(&app, &folder);
        app.shot(&format!("pieces-changed-{rotation}"));
        let engine = EngineService::with_worker(worker(), Lang::En);
        for (key, zoom) in [(VK_ADD, "larger"), (VK_0, "whole")] {
            app.press_with(&CTRL, key);
            let name = format!("pieces-{rotation}-{zoom}");
            let (_, count) = different(&app, &engine, &saved, &name);
            println!("{name}: {count} pixels are different");
            assert_eq!(count, 0, "{name}");
        }
        // Or the comparison would be worth nothing: each of the changes is seen in it.
        let seen = page_in_window(&app);
        let before = page_by_engine(&engine, &file, &seen);
        for (what, place) in changed {
            let part = RECT {
                left: place.left - page.left,
                top: place.top - page.top,
                right: place.right - page.left,
                bottom: place.bottom - page.top,
            };
            let count = seen
                .part(part)
                .different_from(&before.part(part), LIMITS)
                .len();
            println!("{what}: {count} pixels are not as they were");
            assert!(count > 10, "{what} is not noticed");
        }
        app.close();
    }
}

fn pointer_is(shape: PCWSTR) -> bool {
    let mut now = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetCursorInfo(&mut now).unwrap();
        LoadCursorW(None, shape).is_ok_and(|shape| shape == now.hCursor)
    }
}

#[test]
#[ignore = "needs a desktop"]
fn who_listens_finds_the_lines_and_the_images_and_reads_in_them() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    screen.set_scale(150);
    let app = editing(&desktop, &file);
    let page = || app.by_id("editor.page.1").place();
    let words = format!("Line: {}, page 1", LINES[1]);
    // It is where the page has it, at any size and wherever the pages are.
    let is_there = |what: &str| {
        wait(what, || {
            let (page, place) = (page(), piece(&app, &words).place());
            let scale = f64::from(page.right - page.left) / 420.0;
            let wanted = RECT {
                left: page.left + (20.0 * scale) as i32,
                top: page.top + (56.0 * scale) as i32,
                right: page.left + (115.0 * scale) as i32,
                bottom: page.top + (77.0 * scale) as i32,
            };
            (far(place, wanted) <= 4).then_some(())
        });
    };
    let line = piece(&app, &words);
    assert_eq!(line.name(), words);
    let images = pieces(&app);
    assert_eq!(images[7].name(), "Image of the document 1, page 1");
    is_there("the line in its place");
    app.press_with(&CTRL, VK_0);
    is_there("the line in its place on a page of another size");
    // Larger than the window, so that it scrolls: a line and an image go together.
    app.press_with(&CTRL, VK_ADD);
    still(&app);
    let (last, image) = (piece(&app, LINES[5]), &images[9]);
    let before = image.place();
    app.wheel(&app.by_id(BOARD), -1);
    wait("the image higher", || {
        (image.place().top < before.top - 10).then_some(())
    });
    // Not from the page: of one that is wider than the window only what is seen of it is told. The two images on
    // the right are 80 points apart, and the last line is 74 points under the lower one.
    still(&app);
    let (above, under) = (images[7].place(), image.place());
    let apart = last.place().top - under.top;
    let wanted = 74.0 * f64::from(under.top - above.top) / 80.0;
    assert!(
        (f64::from(apart) - wanted).abs() <= 4.0,
        "the line in its place after a scroll: {apart} pixels under the image, not {wanted}; line {:?}, images \
         {above:?} and {under:?}, page {:?}",
        last.place(),
        page(),
    );
    app.press_with(&CTRL, VK_0);
    still(&app);

    for (words, shape) in [(LINES[1], IDC_IBEAM), ("document 1,", IDC_SIZEALL)] {
        let at = center(piece(&app, words).place());
        app.come_to_front();
        wait("the shape of the pointer", || {
            move_to(at.0, at.1);
            pointer_is(shape).then_some(())
        });
    }
    let ears = app.listen(BOARD);
    let id = line.id();
    let field = write_in(&app, LINES[1]);
    assert_eq!(field.id(), id);
    ears.wait_for(&Heard::Focus(id));
    drop(ears);
    assert_eq!(written(&field), LINES[1]);
    let pattern: IUIAutomationTextPattern2 =
        unsafe { field.0.GetCurrentPatternAs(UIA_TextPattern2Id) }.unwrap();
    unsafe {
        let first = pattern.DocumentRange().unwrap();
        first.ExpandToEnclosingUnit(TextUnit_Word).unwrap();
        assert_eq!(first.GetText(-1).unwrap().to_string().trim(), "Moved");
        let size = first.GetAttributeValue(UIA_FontSizeAttributeId).unwrap();
        let size = f64::try_from(&size).unwrap();
        assert!((size - 16.0).abs() < 0.1, "{size}");
        assert!(!first.GetBoundingRectangles().unwrap().is_null());
    }

    // Inside a line the clipboard is of its text.
    app.press_with(&CTRL, VK_A);
    app.press_with(&CTRL, VK_C);
    wait("the words for the others", || {
        (Clipboard::open().text() == LINES[1]).then_some(())
    });
    app.press(VK_END);
    app.press_with(&CTRL, VK_V);
    let twice = LINES[1].repeat(2);
    wait_written(&field, &twice);
    // Two lines become one, and Enter ends it.
    app.press(VK_RETURN);
    let whole = piece(&app, &twice);
    assert!(whole.is_selected());
    app.press_with(&CTRL, VK_Z);
    piece(&app, &words);
    app.close();
    screen.set_scale(100);
}

/// What is said while a person changes a document with only the keys. It is left in a file, to be read.
#[test]
#[ignore = "needs a desktop"]
fn a_line_is_corrected_with_the_keys_and_told() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    let app = editing(&desktop, &file);
    let narrator = Narrator::of(&app, "spoken-pieces");
    narrator.chapter("From the pages to the lines of the document");
    let all = pieces(&app);
    narrator.press_with(&CTRL, VK_J);
    narrator.wait_for_focus(&all[0].id());
    narrator.press(VK_TAB);
    narrator.wait_for_focus(&all[1].id());
    narrator.wait_said(LINES[0]);
    narrator.chapter("The first one is corrected");
    narrator.press(VK_RETURN);
    let line = field(&app);
    narrator.press(VK_END);
    narrator.write("0");
    wait_written(&line, "Total 1000");
    narrator.press(VK_RETURN);
    piece(&app, "Total 1000");
    narrator.wait_said("Total 1000");
    narrator.chapter("It is moved, deleted and brought back");
    narrator.press(VK_RIGHT);
    narrator.press(VK_DELETE);
    wait("one less", || {
        (pieces(&app).len() == all.len() - 1).then_some(())
    });
    narrator.press_with(&CTRL, VK_Z);
    piece(&app, "Total 1000");
    narrator.chapter("An image is turned");
    let image = all[7].id();
    for _ in 0..12 {
        if app.focused().is_some_and(|now| now.id() == image) {
            break;
        }
        narrator.press(VK_TAB);
    }
    narrator.wait_for_focus(&image);
    narrator.press_with(&[VK_MENU], VK_RIGHT);
    narrator.press_with(&CTRL, VK_Z);
    drop(narrator);
    app.close_without_saving();
}

/// The image of the document that is selected says that it will be replaced, and is. Another program gets what
/// is copied of a document.
#[test]
#[ignore = "needs a desktop"]
fn an_image_is_replaced_by_one_that_is_left_on_it_and_copied() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    let new = folder.add("new.png", &photo(90, 60));
    let app = editing(&desktop, &file);
    let count = pieces(&app).len();
    let at = center(piece(&app, "document 1,").place());
    click_at(&app, at);
    app.press_with(&CTRL, VK_C);
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    wait("the image for the others", || {
        unsafe { IsClipboardFormatAvailable(png) }.ok()
    });
    let before = still(&app);
    let is_taken = drop_files(std::slice::from_ref(&new), at, || {
        std::thread::sleep(Duration::from_millis(200));
        app.shot("pieces-held-over-an-image");
    });
    assert!(is_taken);
    app.come_to_front();
    app.press(VK_ESCAPE);
    wait("another image", || (still(&app) != before).then_some(()));
    assert_eq!((pieces(&app).len(), objects(&app).len()), (count, 0));
    // It is no longer selected: the next one is added.
    assert!(drop_files(&[new], at, || {}));
    wait_objects(&app, 1);
    select(&app, LINES[5]);
    app.press_with(&CTRL, VK_X);
    wait("the words for the others", || {
        let format = CF_UNICODETEXT.0 as u32;
        unsafe { IsClipboardFormatAvailable(format) }.ok()?;
        (Clipboard::open().text() == LINES[5]).then_some(())
    });
    wait("a line less", || {
        (pieces(&app).len() == count - 1).then_some(())
    });
    app.close_without_saving();
}

/// The other programs get all the pixels of an image, and not only as many as the window shows.
#[test]
#[ignore = "needs a desktop"]
fn a_large_image_is_copied_whole() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("large.pdf", &with_large_image());
    let app = editing(&desktop, &file);
    let image = piece(&app, texts::get(Lang::En, "app.editor.piece.picture"));
    click_at(&app, center(image.place()));
    app.press_with(&CTRL, VK_C);
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    wait("the image for the others", || {
        unsafe { IsClipboardFormatAvailable(png) }.ok()
    });
    let clipboard = Clipboard::open();
    let file = clipboard.bytes(png);
    assert_eq!(file[16..20], WIDE.to_be_bytes(), "the width of the PNG");
    let old = clipboard.bytes(CF_DIB.0 as u32);
    assert_eq!(old[4..8], WIDE.to_le_bytes(), "the width of the old form");
    // From below, blue, green, red and nothing: black on the left, white on the right.
    let row = &old[40..][..WIDE as usize * 4];
    assert!(row[0] < 6 && row[row.len() - 4] > 249, "{:?}", &row[..8]);
    drop(clipboard);
    app.close();
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// The engine of the app, which does nothing until this is dropped. It has several processes, and which one
/// gets the next thing to do is not known.
struct Asleep(Vec<HANDLE>);

impl Asleep {
    fn engine_of(app: &App) -> Asleep {
        unsafe {
            let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut process = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut engines = Vec::new();
            let mut is_there = Process32FirstW(all, &mut process).is_ok();
            while is_there {
                if process.th32ParentProcessID == app.process() {
                    let id = process.th32ProcessID;
                    let engine = OpenProcess(PROCESS_SUSPEND_RESUME, false, id).unwrap();
                    assert_eq!(NtSuspendProcess(engine), 0);
                    engines.push(engine);
                }
                is_there = Process32NextW(all, &mut process).is_ok();
            }
            let _ = CloseHandle(all);
            assert!(!engines.is_empty(), "the app has no engine");
            Asleep(engines)
        }
    }
}

impl Drop for Asleep {
    fn drop(&mut self) {
        for &engine in &self.0 {
            unsafe {
                NtResumeProcess(engine);
                let _ = CloseHandle(engine);
            }
        }
    }
}

/// What another program copies while the pixels of an image are on their way is newer: it stays in the clipboard,
/// and an image that was to be cut stays in the document.
#[test]
#[ignore = "needs a desktop"]
fn an_image_that_comes_late_leaves_the_clipboard_to_what_is_newer() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    let app = editing(&desktop, &file);
    let count = pieces(&app).len();
    click_at(&app, center(piece(&app, "document 1,").place()));
    let words: Vec<u8> = "newer\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let unicode = CF_UNICODETEXT.0 as u32;
    for key in [VK_C, VK_X] {
        let asleep = Asleep::engine_of(&app);
        app.press_with(&CTRL, key);
        // A window answers what is sent to it before the keys that wait for it: the app must have had this one, or
        // what is copied next is not newer than what it asked for.
        std::thread::sleep(Duration::from_millis(500));
        assert!(app.answers());
        Clipboard::open().put(unicode, &words);
        drop(asleep);
        app.wait_name(
            "desk.toast",
            texts::get(Lang::En, "app.editor.image-not-copied-meanwhile"),
        );
        assert_eq!(Clipboard::open().text(), "newer");
        assert_eq!(pieces(&app).len(), count);
        app.wait_gone("desk.toast");
    }
    app.close();
}

/// The letters of the line and the page without it come late. Nothing that is typed is lost, and the window
/// answers all the time.
#[test]
#[ignore = "needs a desktop"]
fn an_engine_that_is_slow_loses_nothing() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    let app = editing(&desktop, &file);
    let line = piece(&app, LINES[0]);
    let asleep = Asleep::engine_of(&app);
    click_at(&app, center(line.place()));
    app.press(VK_END);
    app.write("0 euro");
    let start = Instant::now();
    assert!(app.answers());
    assert!(start.elapsed() < Duration::from_millis(500));
    std::thread::sleep(Duration::from_millis(600));
    app.shot("pieces-waiting");
    drop(asleep);
    wait_written(&field(&app), "Total 1000 euro");
    // A line that is left before its letters come has them all the same.
    app.press(VK_RETURN);
    let other = center(piece(&app, LINES[5]).place());
    let asleep = Asleep::engine_of(&app);
    click_at(&app, other);
    app.press(VK_END);
    app.write("!");
    let _ = unsafe { SetCursorPos(0, 0) };
    app.press(VK_ESCAPE);
    drop(asleep);
    piece(&app, &format!("{}!", LINES[5]));

    // Half written, and the window is closed: it is asked, and saved with the rest.
    click_at(&app, center(piece(&app, LINES[1]).place()));
    let line = field(&app);
    app.press(VK_HOME);
    app.write("Not ");
    // Windows gives the message that closes before the keys that wait.
    wait_written(&line, &format!("Not {}", LINES[1]));
    app.ask_to_close();
    app.wait_for_focus("dialog.save");
    let before = folder.names();
    wait("the question answered with Enter", || {
        app.press(VK_RETURN);
        app.look("dialog").is_none().then_some(())
    });
    app.wait_end();
    let saved = folder.new_since(&before);
    assert_eq!(saved.len(), 1, "{saved:?}");
    let app = editing(&desktop, &saved[0]);
    for words in [
        "Total 1000 euro".to_owned(),
        format!("Not {}", LINES[1]),
        format!("{}!", LINES[5]),
    ] {
        piece(&app, &words);
    }
    app.close();
}

/// A scan is taken only with two clicks, and in the words over it that nobody sees one cannot write.
#[test]
#[ignore = "needs a desktop"]
fn a_scan_is_not_in_the_way() {
    let desktop = Desktop::take();
    // These pictures are for people too: in Italian, and dark.
    let _theme = Theme::dark();
    let folder = Folder::new();
    let file = folder.add("scan.pdf", &scan());
    let app = desktop.open(vec!["--lang".into(), "it".into(), file.into()]);
    app.resize(1180, 860);
    app.wait_files(1);
    edit(&app);
    let whole = piece(&app, texts::get(Lang::It, "app.editor.piece.picture"));
    let at = center(whole.place());
    app.come_to_front();
    wait("the pointer of always over a scan", || {
        move_to(at.0, at.1);
        pointer_is(IDC_ARROW).then_some(())
    });
    click_at(&app, at);
    still(&app);
    assert!(!whole.is_selected(), "one click is not enough");
    std::thread::sleep(Duration::from_millis(600));
    click_at(&app, at);
    click_at(&app, at);
    wait("the scan selected", || whole.is_selected().then_some(()));
    app.press(VK_ESCAPE);
    click_at(&app, center(piece(&app, "Unseen words").place()));
    let toast = app.by_id("desk.toast");
    assert_eq!(app.by_id("property.note.0").name(), toast.name());
    app.shot("pieces-refused");
    let focused = app.focused().map(|on| on.is_selected());
    assert_eq!(focused, Some(true), "the reason is about what is selected");
    app.close();
}
