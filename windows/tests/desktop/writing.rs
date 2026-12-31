//! Texts and images on the pages, with real keys, input methods, the clipboard and what is dragged
//! from another program.

use pdfapp_core::{Lang, texts};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, GetCursorInfo, GetWindowThreadProcessId, IDC_APPSTARTING, LoadCursorW,
    PostMessageW, SPI_GETCARETWIDTH, SPI_SETCARETWIDTH, SPIF_SENDCHANGE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SystemParametersInfoW, WM_APP, WM_CHAR,
    WM_INPUTLANGCHANGEREQUEST, WM_KEYDOWN,
};
use windows::core::{PCWSTR, w};

use crate::ears::Heard;
use crate::editing::{BOARD, check_rest, click_at, editing, objects, sheet, still, wait_objects};
use crate::found::Found;
use crate::harness::{App, Desktop, wait};
use crate::input::{key, send};
use crate::outside::drop_files;
use crate::pieces::{center, piece};
use crate::samples::{Folder, lease, photo};
use crate::screen::{Screen, Theme};

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const WIDTH: f64 = 612.0;

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

/// A new text where there is nothing on the page, and its element.
fn begin(app: &App) -> Found {
    app.use_it("editor.tool.text");
    let on = sheet(app, WIDTH);
    click_at(app, on.at(90.0, 60.0));
    wait("the text with the keyboard", || {
        app.focused().filter(|found| {
            let role = unsafe { found.0.CurrentControlType() };
            role == Ok(UIA_EditControlTypeId) && found.id().starts_with("editor.object.")
        })
    })
}

fn pattern(on: &Found) -> IUIAutomationTextPattern2 {
    unsafe { on.0.GetCurrentPatternAs(UIA_TextPattern2Id) }.unwrap()
}

pub fn written(on: &Found) -> String {
    let range = unsafe { pattern(on).DocumentRange() }.unwrap();
    unsafe { range.GetText(-1) }.unwrap().to_string()
}

pub fn wait_written(on: &Found, expected: &str) {
    let mut last = String::new();
    wait(&format!("the text {expected:?}"), || {
        let now = written(on);
        if now != last {
            println!("the text is {now:?}");
            last.clone_from(&now);
        }
        (now == expected).then_some(())
    });
}

/// The keyboard of the United States that writes accents.
const WITH_ACCENTS: PCWSTR = w!("00020409");

/// Asks the app to use another keyboard, as when a person chooses it in the task bar.
fn ask_for_keyboard(app: &App, name: PCWSTR) -> Option<HKL> {
    unsafe {
        let layout = LoadKeyboardLayoutW(name, KLF_NOTELLSHELL).ok()?;
        PostMessageW(
            Some(app.window),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.0 as isize),
        )
        .ok()?;
        Some(layout)
    }
}

/// The same, and waits until it is in use.
fn use_keyboard(app: &App, name: PCWSTR) -> bool {
    let Some(layout) = ask_for_keyboard(app, name) else {
        return false;
    };
    unsafe {
        let thread = GetWindowThreadProcessId(app.window, None);
        let start = Instant::now();
        while GetKeyboardLayout(thread) != layout && start.elapsed().as_secs() < 2 {
            sleep(Duration::from_millis(5));
        }
        let now = GetKeyboardLayout(thread);
        println!("the keyboard is {now:?} after {:?}", start.elapsed());
        app.answers()
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_text_is_written_on_the_page_and_read_by_who_listens() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    assert_eq!(field.name(), text("app.editor.tool.text"));
    let ears = app.listen(BOARD);
    app.write("Perché così? àñé €");
    wait_written(&field, "Perché così? àñé €");
    app.press(VK_RETURN);
    app.write("Mario Rossi");
    wait_written(&field, "Perché così? àñé €\nMario Rossi");
    drop(ears);

    let pattern = pattern(&field);
    unsafe {
        let all = pattern.DocumentRange().unwrap();
        // Word by word from the start.
        all.ExpandToEnclosingUnit(TextUnit_Word).unwrap();
        assert_eq!(all.GetText(-1).unwrap().to_string().trim(), "Perché");
        assert_eq!(all.Move(TextUnit_Line, 1).unwrap(), 1);
        assert_eq!(all.GetText(-1).unwrap().to_string().trim(), "Mario Rossi");
        // Where the line is on the screen: under the pointer there is that line.
        let mut place = std::ptr::null_mut();
        let rectangles = all.GetBoundingRectangles().unwrap();
        let automation = app.automation().0;
        let count = automation
            .SafeArrayToRectNativeArray(rectangles, &mut place)
            .unwrap();
        assert_eq!(count, 1);
        let line = *place;
        CoTaskMemFree(Some(place.cast()));
        let inside = field.place();
        assert!(
            line.left >= inside.left - 2 && line.bottom <= inside.bottom + 2,
            "{line:?} in {inside:?}"
        );

        let mut is_active = false.into();
        let caret = pattern.GetCaretRange(&mut is_active).unwrap();
        assert!(is_active.as_bool());
        assert!(caret.GetText(-1).unwrap().is_empty());
    }
    // With Shift and Ctrl a word at a time.
    app.press_with(&[VK_CONTROL, VK_SHIFT], VK_LEFT);
    let selected = || unsafe {
        let selection = pattern.GetSelection().unwrap();
        selection
            .GetElement(0)
            .unwrap()
            .GetText(-1)
            .unwrap()
            .to_string()
    };
    wait("a word selected", || (selected() == "Rossi").then_some(()));
    app.shot("editor-writing");
    app.press(VK_BACK);
    wait_written(&field, "Perché così? àñé €\nMario ");
    // A word is one step, also among the letters.
    app.press_with(&CTRL, VK_Z);
    wait_written(&field, "Perché così? àñé €\nMario Rossi");
    app.press(VK_ESCAPE);
    let only = wait_objects(&app, 1).remove(0);
    assert!(only.name().contains("Mario Rossi"), "{}", only.name());

    // A double click writes in it again, with the word selected.
    let on = sheet(&app, WIDTH);
    let place = only.place();
    let _ = on;
    let at = (place.left + 12, place.top + 8);
    click_at(&app, at);
    click_at(&app, at);
    wait("the text again", || {
        let focused = app.focused()?;
        (unsafe { focused.0.CurrentControlType() } == Ok(UIA_EditControlTypeId)).then_some(())
    });
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn accents_with_two_keys_and_letters_that_cannot_be_saved() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    assert!(use_keyboard(&app, WITH_ACCENTS));
    still(&app);
    app.press(VK_OEM_7);
    app.press(VK_E);
    app.press_with_shift(VK_OEM_3);
    app.press(VK_N);
    wait_written(&field, "éñ");
    app.write("😀");
    let warning = app.by_id("editor.warning");
    assert!(warning.name().contains('😀'), "{}", warning.name());
    app.shot("editor-warning");
    wait_written(&field, "éñ");
    app.write("a");
    app.wait_gone("editor.warning");
    app.close_without_saving();
}

/// Where the input method was installed for this test, it has to be there.
pub fn not_tried(why: &str) {
    assert!(std::env::var_os("PDFAPP_HAS_JAPANESE").is_none(), "{why}");
    println!("not tried: {why}");
}

#[test]
#[ignore = "needs a desktop"]
fn a_word_composed_in_japanese() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    // Until a text is written the keys are shortcuts, and no input method may keep them.
    let opens = || unsafe { SendMessageW(app.window, WM_APP + 6, None, None) }.0 != 0;
    assert!(!opens(), "an input method is on before any text");
    let field = begin(&app);
    // The app itself opens it: from another program it stays closed.
    let has_opened = unsafe { SendMessageW(app.window, WM_APP + 6, None, None) };
    if has_opened.0 == 0 {
        not_tried("this machine has no Japanese input method, or it does not open");
        // Nothing is written yet, so there is nothing to ask.
        return app.close();
    }
    app.press(VK_N);
    let start = std::time::Instant::now();
    let mut now = String::new();
    while start.elapsed() < std::time::Duration::from_secs(5) && now.is_empty() {
        now = written(&field);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if now.is_empty() || now.is_ascii() {
        not_tried(&format!(
            "the input method of this machine does not start, and wrote {now:?}"
        ));
        return if now.is_empty() {
            app.close()
        } else {
            app.close_without_saving()
        };
    }
    for key in [VK_I, VK_H, VK_O, VK_N, VK_N] {
        app.press(key);
    }
    wait_written(&field, "にほん");
    check_rest(&app, "a word being composed", true);
    app.shot("editor-composing");
    // Decided: the fonts do not have them, and it is said.
    app.press(VK_RETURN);
    let warning = app.by_id("editor.warning");
    assert!(warning.name().contains('に'), "{}", warning.name());
    wait_written(&field, "");
    // A click elsewhere in the middle of a word: what can be saved of it stays, and does not come
    // twice. Of this one nothing can.
    app.press(VK_N);
    app.press(VK_I);
    wait_written(&field, "に");
    let on = sheet(&app, WIDTH);
    click_at(&app, on.at(400.0, 60.0));
    wait("the input method to have finished", || {
        objects(&app).is_empty().then_some(())
    });

    // In a line of the document, right after the click: the input method is on before its letters are there.
    click_at(&app, center(piece(&app, "1. Section").place()));
    app.press(VK_N);
    app.press(VK_I);
    let line = crate::pieces::field(&app);
    wait("a word being composed in the line", || {
        written(&line).contains('に').then_some(())
    });
    still(&app);
    app.shot("pieces-composing");
    app.press(VK_RETURN);
    let warning = app.by_id("editor.warning");
    assert!(warning.name().contains('に'), "{}", warning.name());
    wait_written(&line, "1. Section");
    app.press(VK_ESCAPE);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn images_are_left_on_the_page_and_drawn_where_they_are() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let image = folder.add("logo.png", &photo(300, 200));
    let app = editing(&desktop, &file);
    let on = sheet(&app, WIDTH);
    let before = still(&app);
    let at = on.at(300.0, 180.0);
    assert!(drop_files(&[image], at, || {}), "it can be left there");
    let only = wait_objects(&app, 1).remove(0);
    assert_eq!(only.name(), "Image, page 1");
    let place = only.place();
    let middle = |a: i32, b: i32| (a + b) / 2;
    let near = |a: i32, b: i32| (a - b).abs() <= 4;
    assert!(
        near(middle(place.left, place.right), at.0) && near(middle(place.top, place.bottom), at.1),
        "{place:?} around {at:?}"
    );
    assert!(still(&app) != before);
    app.shot("editor-image");
    app.close_without_saving();
}

/// The clipboard, open for this test.
pub struct Clipboard;

impl Clipboard {
    pub fn open() -> Clipboard {
        wait("the clipboard", || unsafe { OpenClipboard(None) }.ok());
        Clipboard
    }

    pub fn text(&self) -> String {
        unsafe {
            let memory = GetClipboardData(CF_UNICODETEXT.0 as u32).unwrap();
            let memory = HGLOBAL(memory.0);
            let text = PCWSTR(GlobalLock(memory) as *const u16)
                .to_string()
                .unwrap();
            let _ = GlobalUnlock(memory);
            text
        }
    }

    pub fn bytes(&self, format: u32) -> Vec<u8> {
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).unwrap().0);
            let start = GlobalLock(memory) as *const u8;
            let bytes = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            bytes
        }
    }

    fn has(&self, format: u32) -> bool {
        unsafe { GetClipboardData(format) }.is_ok()
    }

    pub fn put(&self, format: u32, bytes: &[u8]) {
        unsafe { EmptyClipboard() }.unwrap();
        self.add(format, bytes);
    }

    fn add(&self, format: u32, bytes: &[u8]) {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
                let _ = GlobalFree(Some(memory));
                panic!("the clipboard did not take it");
            }
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Forty by thirty, all red.
fn red_dib() -> Vec<u8> {
    let mut bytes = Vec::new();
    for number in [40_i32, 40, 30] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(24_u16.to_le_bytes());
    bytes.extend([0; 24]);
    bytes.extend([0, 0, 255].repeat(40 * 30));
    bytes
}

#[test]
#[ignore = "needs a desktop"]
fn the_clipboard_takes_and_gives() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    Clipboard::open().put(CF_DIB.0 as u32, &red_dib());
    app.press_with(&CTRL, VK_V);
    let image = wait_objects(&app, 1).remove(0);
    let (picture, corner, place) = (still(&app), app.corner(), image.place());
    let at = |a: i32, b: i32, from: i32| (a + b) / 2 - from;
    let color = picture.at(
        at(place.left, place.right, corner.0),
        at(place.top, place.bottom, corner.1),
    );
    assert!(
        color.red > 240 && color.green < 15 && color.blue < 15,
        "{color:?}"
    );
    // It goes to the other programs as an image.
    app.press_with(&CTRL, VK_C);
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    wait("the image for the others", || {
        unsafe { IsClipboardFormatAvailable(png) }.ok()
    });
    let clipboard = Clipboard::open();
    assert!(clipboard.has(png) && clipboard.has(CF_DIB.0 as u32));
    drop(clipboard);
    app.press(VK_ESCAPE);

    let field = begin(&app);
    app.write("Mario Rossi");
    wait_written(&field, "Mario Rossi");
    app.press_with(&CTRL, VK_A);
    app.press_with(&CTRL, VK_C);
    wait("the text for the others", || {
        let is_there = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32) }.is_ok();
        (is_there && Clipboard::open().text() == "Mario Rossi").then_some(())
    });
    app.press(VK_ESCAPE);
    wait_objects(&app, 2);
    // All of it, in another window: also when this one has gone.
    app.press_with(&CTRL, VK_A);
    app.press_with(&CTRL, VK_C);
    let ours = unsafe { RegisterClipboardFormatW(w!("application/x-pdfapp-objects")) };
    wait("what is on the page for another window", || {
        unsafe { IsClipboardFormatAvailable(ours) }.ok()
    });
    app.close_without_saving();
    let app = editing(&desktop, &file);
    assert!(objects(&app).is_empty());
    app.press_with(&CTRL, VK_V);
    wait_objects(&app, 2);
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn writing_quickly_again_and_again() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let ears = app.listen(BOARD);
    for time in 0..10 {
        let field = begin(&app);
        ears.wait_for(&Heard::Focus(field.id()));
        // Nobody waits for one letter before the next.
        app.write("The quick brown fox");
        app.press(VK_RETURN);
        app.write("jumps over the lazy dog");
        wait_written(&field, "The quick brown fox\njumps over the lazy dog");
        app.press(VK_ESCAPE);
        wait_objects(&app, 1);
        app.press(VK_DELETE);
        wait_objects(&app, 0);
        println!("written {time}");
    }
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_window_rests_when_nobody_does_anything() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    check_rest(&app, "a document", false);
    let field = begin(&app);
    app.write("Mario Rossi");
    wait_written(&field, "Mario Rossi");
    check_rest(&app, "a text being written", true);
    app.press_with(&CTRL, VK_A);
    check_rest(&app, "a selected text", true);
    app.press(VK_ESCAPE);
    check_rest(&app, "a selected thing", false);
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn nothing_is_lost_while_another_program_has_the_clipboard() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    app.write("Mario");
    wait_written(&field, "Mario");
    app.press(VK_ESCAPE);
    let held = Clipboard::open();
    app.press_with(&CTRL, VK_X);
    app.wait_name("desk.toast", text("app.editor.cannot-copy"));
    assert_eq!(objects(&app).len(), 1, "it is still on the page");
    drop(held);
    app.press_with(&CTRL, VK_X);
    wait_objects(&app, 0);
    app.press_with(&CTRL, VK_V);
    let back = wait_objects(&app, 1).remove(0);
    assert!(back.name().contains("Mario"), "{}", back.name());
    app.close_without_saving();
}

/// Who uses only the keyboard begins to write at once, also with a space or a new line.
#[test]
#[ignore = "needs a desktop"]
fn the_first_keys_of_a_text_are_in_it() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let whole = [VK_A, VK_SPACE, VK_B, VK_SPACE, VK_C];
    for (keys, expected) in [
        (&whole[..], "a b c"),
        (&[VK_SPACE, VK_A], " a"),
        (&[VK_RETURN, VK_A], "\na"),
    ] {
        let app = editing(&desktop, &file);
        app.use_it("editor.tool.text");
        app.focus(&app.by_id("property.do.Insert"));
        app.wait_for_focus("property.do.Insert");
        app.press(VK_RETURN);
        let field = wait("the text with the keyboard", || {
            app.focused()
                .filter(|found| found.id().starts_with("editor.object."))
        });
        for key in keys {
            app.press(*key);
        }
        wait_written(&field, expected);
        app.close_without_saving();
    }
}

/// How wide the caret is in all of Windows, until the end of the test.
pub struct CaretWidth(u32);

impl CaretWidth {
    pub fn set(width: u32) -> CaretWidth {
        let mut before = 1_u32;
        let place = Some((&raw mut before).cast());
        let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        unsafe { SystemParametersInfoW(SPI_GETCARETWIDTH, 0, place, flags) }.unwrap();
        CaretWidth::put(width);
        let mut now = 0_u32;
        let place = Some((&raw mut now).cast());
        unsafe { SystemParametersInfoW(SPI_GETCARETWIDTH, 0, place, flags) }.unwrap();
        println!("the caret was {before} wide, and is {now}");
        CaretWidth(before)
    }

    fn put(width: u32) {
        let value = Some(std::ptr::without_provenance_mut(width as usize));
        unsafe { SystemParametersInfoW(SPI_SETCARETWIDTH, 0, value, SPIF_SENDCHANGE) }.unwrap();
    }
}

impl Drop for CaretWidth {
    fn drop(&mut self) {
        CaretWidth::put(self.0);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn the_caret_is_as_wide_as_the_person_wants() {
    const WIDE: i32 = 9;
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    // The lines of ink across the middle of the text, by how long they are.
    let inks = |place: RECT| {
        let (image, corner) = (app.client(), app.corner());
        let y = (place.top + place.bottom) / 2 - corner.1;
        let row = (place.left..place.right).map(|x| image.at(x - corner.0, y).red < 60);
        let row: Vec<bool> = row.collect();
        let runs = row.chunk_by(|one, next| one == next);
        let inks = runs.filter(|run| run[0]).map(|run| run.len() as i32);
        inks.collect::<Vec<i32>>()
    };
    let wide = |inks: &[i32]| inks.iter().filter(|ink| **ink >= WIDE - 1).count();
    let field = begin(&app);
    app.write("i");
    wait_written(&field, "i");
    // Beside the letter: there, and then not there.
    let beside = |picture: &str| {
        let (image, corner, place) = (app.client(), app.corner(), field.place());
        let y = (place.top + place.bottom) / 2 - corner.1;
        let from = place.left - corner.0 + 1;
        let row: Vec<u8> = (from..from + 24).map(|x| image.at(x, y).red).collect();
        image.save(picture);
        row
    };
    let first = beside("caret-first");
    let other = wait("a caret that blinks", || {
        let now = beside("caret-other");
        (now != first).then_some(now)
    });
    println!("beside the letter: {first:?}, and then {other:?}");
    let before = inks(field.place());
    assert_eq!(wide(&before), 0, "as thin as always, and not {before:?}");
    // Also while the text is being written.
    let _wide = CaretWidth::set(WIDE as u32);
    let one = |what: &str| {
        let mut last = Vec::new();
        wait(what, || {
            let now = inks(field.place());
            if now != last {
                println!(
                    "the lines of ink are {now:?}, beside {:?}",
                    beside("caret-wide")
                );
                last = now;
            }
            (wide(&last) == 1).then_some(())
        });
        // The letter before can touch it.
        assert!(last.iter().all(|ink| *ink <= WIDE + 4), "{what}: {last:?}");
    };
    one("a wide caret");
    // Moved, it leaves nothing behind: there is never more than one.
    for key in [VK_HOME, VK_END, VK_HOME, VK_END] {
        app.press(key);
        one("one caret where it is now");
    }
    app.write("                    i");
    wait_written(&field, "i                    i");
    one("one caret far from there");
    app.close_without_saving();
}

/// An image as the oldest programs give it: every pixel of this colour.
fn plain_dib(width: i32, height: i32, color: [u8; 3]) -> Vec<u8> {
    let row = (width * 3 + 3) / 4 * 4;
    let mut bytes = vec![0_u8; 40];
    bytes[0..4].copy_from_slice(&40_i32.to_le_bytes());
    bytes[4..8].copy_from_slice(&width.to_le_bytes());
    bytes[8..12].copy_from_slice(&height.to_le_bytes());
    bytes[12..16].copy_from_slice(&(1_u32 | 24 << 16).to_le_bytes());
    let mut line: Vec<u8> = color.repeat(width as usize);
    line.resize(row as usize, 0);
    bytes.extend(line.repeat(height as usize));
    bytes
}

/// The image is still being read when the person has already begun to write.
#[test]
#[ignore = "needs a desktop"]
fn an_image_that_comes_late_does_not_end_what_is_written() {
    const WORDS: &str = "Mario Rossi, Dublin 2026";
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    Clipboard::open().put(CF_DIB.0 as u32, &plain_dib(6000, 5000, [0, 0, 255]));
    app.press_with(&CTRL, VK_V);
    let field = begin(&app);
    for letter in WORDS.chars() {
        app.write(&letter.to_string());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    wait_written(&field, WORDS);
    // The image comes, and the text goes on: it is a field, and not among the things.
    wait_objects(&app, 1);
    app.write("!");
    wait_written(&field, "Mario Rossi, Dublin 2026!");
    app.press(VK_ESCAPE);
    let names: Vec<String> = wait_objects(&app, 2).iter().map(Found::name).collect();
    let is_there = |words: &str| names.iter().any(|name| name.contains(words));
    assert!(is_there("Dublin 2026!") && is_there("Image"), "{names:?}");
    app.close_without_saving();
}

/// Several forms of the same thing, as another program puts them, in this order.
fn put_all(forms: &[(u32, Vec<u8>)]) {
    let clipboard = Clipboard::open();
    unsafe { EmptyClipboard() }.unwrap();
    for (format, bytes) in forms {
        clipboard.add(*format, bytes);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn what_other_programs_copy_comes_as_they_mean_it() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let wide = |words: &str| -> Vec<u8> {
        let units = words.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect()
    };
    let (text, dib) = (CF_UNICODETEXT.0 as u32, CF_DIB.0 as u32);

    // Cells: a text, and a picture of them.
    put_all(&[
        (dib, plain_dib(80, 40, [0, 0, 255])),
        (text, wide("Rent\t950")),
    ]);
    app.press_with(&CTRL, VK_V);
    // A pasted text can be gone on with, as one that is being written.
    let field = wait("a text with the keyboard", || {
        app.focused()
            .filter(|found| found.id().starts_with("editor.object."))
    });
    assert!(written(&field).contains("950"), "{}", written(&field));
    app.press(VK_ESCAPE);
    let one = wait_objects(&app, 1).remove(0);
    assert!(one.name().contains("950"), "{}", one.name());
    app.press(VK_DELETE);
    wait_objects(&app, 0);
    // A picture with an empty text beside it.
    put_all(&[(text, wide("")), (dib, plain_dib(80, 40, [0, 0, 255]))]);
    app.press_with(&CTRL, VK_V);
    let one = wait_objects(&app, 1).remove(0);
    assert!(one.name().starts_with("Image"), "{}", one.name());
    app.press(VK_DELETE);
    wait_objects(&app, 0);

    // Only in the newest form: red on the left, and nothing on the right.
    let (width, height) = (80_u32, 60_u32);
    let mut clear = vec![0_u8; 124];
    let known = [
        (0, 124),
        (4, width),
        (8, height),
        (12, 1 | 32 << 16),
        (16, 3),
        (40, 0xFF_0000),
        (44, 0xFF00),
        (48, 0xFF),
        (52, 0xFF00_0000),
        (56, 0x7352_4742),
    ];
    for (at, value) in known {
        clear[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    for index in 0..width * height {
        let is_left = index % width < width / 2;
        clear.extend(if is_left { [0, 0, 255, 255] } else { [0; 4] });
    }
    put_all(&[(CF_DIBV5.0 as u32, clear)]);
    app.press_with(&CTRL, VK_V);
    let place = wait_objects(&app, 1).remove(0).place();
    app.press(VK_ESCAPE);
    let (image, corner) = (still(&app), app.corner());
    let color = |share: i32| {
        let x = place.left + (place.right - place.left) * share / 100;
        let y = place.top + (place.bottom - place.top) / 2;
        let color = image.at(x - corner.0, y - corner.1);
        [color.red, color.green, color.blue]
    };
    assert_eq!(color(25), [255, 0, 0]);
    let right = color(75);
    // The page is under it, with its grey lines: it is not black.
    assert!(right.iter().all(|part| *part > 100), "{right:?}");
    app.close_without_saving();
}

/// While the window is busy Windows makes one message of a key that is held down, with how many times.
#[test]
#[ignore = "needs a desktop"]
fn a_key_that_is_held_down_counts_every_time() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    let tell = |message: u32, which: usize, times: isize| {
        unsafe { PostMessageW(Some(app.window), message, WPARAM(which), LPARAM(times)) }.unwrap();
    };
    tell(WM_CHAR, 'x' as usize, 5);
    wait_written(&field, "xxxxx");
    tell(WM_KEYDOWN, VK_BACK.0 as usize, 3);
    wait_written(&field, "xx");
    app.close_without_saving();
}

/// Whether the pointer says that something goes on meanwhile.
fn pointer_waits() -> bool {
    let mut now = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetCursorInfo(&mut now).unwrap();
        LoadCursorW(None, IDC_APPSTARTING).is_ok_and(|waits| waits == now.hCursor)
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_large_image_shows_that_it_is_coming() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let middle = sheet(&app, WIDTH).at(300.0, 300.0);
    app.come_to_front();
    crate::input::move_to(middle.0, middle.1);
    assert!(!pointer_waits());
    Clipboard::open().put(CF_DIB.0 as u32, &plain_dib(6000, 5000, [0, 0, 255]));
    let start = std::time::Instant::now();
    app.press_with(&CTRL, VK_V);
    let has_come = || !objects(&app).is_empty();
    let seen = wait("a sign or the image", || {
        pointer_waits()
            .then_some(true)
            .or_else(|| has_come().then_some(false))
    });
    let time = start.elapsed();
    println!("the pointer waits: {seen}, after {time:?}");
    assert!(
        seen || time.as_millis() < 1500,
        "a long time without a word"
    );
    wait_objects(&app, 1);
    println!("the image is there after {:?}", start.elapsed());
    wait("the pointer of always", || (!pointer_waits()).then_some(()));
    app.close_without_saving();
}

/// An accent and its letter are two keys, and Windows keeps the first until the second: whoever writes
/// Spanish, Portuguese or French so must not lose one.
#[test]
#[ignore = "needs a desktop"]
fn no_accent_is_lost() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    assert!(use_keyboard(&app, WITH_ACCENTS));
    still(&app);
    let settled = |field: &Found, letters: usize| {
        let start = Instant::now();
        loop {
            let now = written(field);
            if now.chars().count() >= letters || start.elapsed().as_secs() >= 5 {
                break now;
            }
            sleep(Duration::from_millis(10));
        }
    };
    let the_text = || {
        wait("the text with the keyboard", || {
            app.focused()
                .filter(|found| found.id().starts_with("editor.object."))
        })
    };

    // At the very start of a text: in the same moment as the click, or as soon as it is there.
    let mut lost = Vec::new();
    for number in 0..30 {
        app.use_it("editor.tool.text");
        let at = sheet(&app, WIDTH).at(90.0, 60.0);
        app.come_to_front();
        crate::input::move_to(at.0, at.1);
        let press = |flags| crate::input::mouse(0, 0, 0, flags);
        let click = [press(MOUSEEVENTF_LEFTDOWN), press(MOUSEEVENTF_LEFTUP)];
        let keys = [VK_OEM_7, VK_E].map(|which| [key(which, 0, false), key(which, 0, true)]);
        if number % 2 == 0 {
            send(&[click, keys[0], keys[1]].concat());
        } else {
            send(&click);
            the_text();
            send(&keys.concat());
        }
        let now = settled(&the_text(), 1);
        if now != "é" {
            println!(
                "text {number} is {now:?}; the app says:\n{}",
                crate::harness::errors()
            );
            lost.push((number, now));
        }
        app.press(VK_ESCAPE);
        app.press(VK_DELETE);
        wait_objects(&app, 0);
    }
    println!("lost at the start of a text: {lost:?}");

    // One after the other, for some seconds: the caret blinks meanwhile, and the text is told.
    let field = begin(&app);
    for _ in 0..200 {
        app.press(VK_OEM_7);
        app.press(VK_E);
    }
    let now = settled(&field, 200);
    let right = now.chars().filter(|letter| *letter == 'é').count();
    println!("one after the other: {right} of 200");
    // The accent waits for its letter while the caret blinks.
    app.press_with(&CTRL, VK_A);
    for _ in 0..5 {
        app.press(VK_OEM_7);
        sleep(Duration::from_millis(1300));
        app.press(VK_E);
    }
    let slow = settled(&field, 5);
    println!("with a caret that blinks between the two: {slow:?}");

    // The keyboard is changed, and the accent comes at once. Not of the app: only to know it.
    let mut lost_after_a_change = 0;
    for _ in 0..20 {
        app.press_with(&CTRL, VK_A);
        app.press(VK_BACK);
        wait("an empty text", || written(&field).is_empty().then_some(()));
        use_keyboard(&app, w!("00000409"));
        use_keyboard(&app, WITH_ACCENTS);
        send(
            &[VK_OEM_7, VK_E]
                .map(|which| [key(which, 0, false), key(which, 0, true)])
                .concat(),
        );
        let now = settled(&field, 1);
        lost_after_a_change += usize::from(now != "é");
    }
    println!("lost just after a change of keyboard: {lost_after_a_change} of 20");
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(right, 200, "{now}");
    assert_eq!(slow, "ééééé");
    app.close_without_saving();
}

/// The first text of an app that has just started, when Windows gets its input ready.
///
/// Seen once, on Windows Server 2025 for x64: "eñ" in the place of "éñ". The app had just started, its first
/// text had begun, the keyboard had been changed for the first time, and the accent came 16 ms after the
/// click; the second accent was right. It was not seen again, and why it was lost is not known.
///
/// What it was not, as far as reading and [`no_accent_is_lost`] say: the app does not ask Windows what a key
/// would write in a way that takes the accent away (`ToUnicode`); it calls nothing about input methods at a
/// key or when the caret blinks, but only when a text begins or ends, in the same message; and in an app that
/// has already used the keyboard none was lost, neither at the start of a text nor across a blink. What is
/// left is Windows itself, which gets the input methods ready or changes the keyboard a little after it was
/// asked to: that is what is counted here.
#[test]
#[ignore = "needs a desktop"]
fn no_accent_is_lost_in_the_first_text() {
    const APPS: usize = 10;
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let accent = || {
        let keys = [VK_OEM_7, VK_E].map(|which| [key(which, 0, false), key(which, 0, true)]);
        send(&keys.concat());
    };
    let mut lost = [0; 2];
    for number in 0..2 * APPS {
        // Whoever has this keyboard has it before writing. The other way is not of a person: the
        // keyboard changes when the text is already there, and the accent comes at once.
        let is_late = number % 2 == 1;
        let app = editing(&desktop, &file);
        let field = if is_late {
            let field = begin(&app);
            assert!(ask_for_keyboard(&app, WITH_ACCENTS).is_some());
            assert!(app.answers());
            field
        } else {
            assert!(use_keyboard(&app, WITH_ACCENTS));
            begin(&app)
        };
        accent();
        let start = Instant::now();
        let now = loop {
            let now = written(&field);
            if !now.is_empty() || start.elapsed().as_secs() >= 5 {
                break now;
            }
            sleep(Duration::from_millis(10));
        };
        if now != "é" {
            lost[usize::from(is_late)] += 1;
            println!(
                "app {number}, changed late {is_late}: {now:?}; the app says:\n{}",
                crate::harness::errors()
            );
        }
        app.close_without_saving();
    }
    let [before, late] = lost;
    println!("lost with the keyboard of before: {before} of {APPS}");
    println!("lost when it has just been changed: {late} of {APPS}");
    assert_eq!(before, 0);
}
