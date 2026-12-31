//! Tries of a reviewer: texts, images, ink, signature. They print what they find.
#![allow(warnings, clippy::all)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use pdfapp_core::Lang;
use pdfapp_desk::EngineService;
use pdfapp_testkit::{Page, PdfBuilder};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Pointer::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BSTR, PCWSTR, Ref, implement, w};

use crate::editing::*;
use crate::found::Found;
use crate::harness::{App, Desktop, screen_shot, worker};
use crate::image::Image;
use crate::input::{HeldButton, HeldKey, key, mouse, move_to, send};
use crate::outside::drop_files;
use crate::samples::{Folder, lease, photo};
use crate::screen::{CONTRAST_THEMES, HighContrast, Screen, TextSize, Theme};
use crate::tools::args;
use crate::writing::{Clipboard, begin, pattern, red_dib, use_keyboard, written};

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const ALTGR: [VIRTUAL_KEY; 2] = [VK_LCONTROL, VK_RMENU];

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn names(app: &App) -> Vec<String> {
    objects(app).iter().map(|one| one.name()).collect()
}

fn title(app: &App) -> String {
    let mut text = [0u16; 200];
    let count = unsafe { GetWindowTextW(app.window, &mut text) };
    String::from_utf16_lossy(&text[..count as usize])
}

fn selected(field: &Found) -> String {
    unsafe {
        let ranges = pattern(field).GetSelection().unwrap();
        ranges
            .GetElement(0)
            .unwrap()
            .GetText(-1)
            .unwrap()
            .to_string()
    }
}

fn toast(app: &App) -> Option<String> {
    app.look("desk.toast").map(|one| one.name())
}

fn there(app: &App) -> bool {
    unsafe { IsWindow(Some(app.window)) }.as_bool()
}

/// What a key writes on a keyboard, as Windows says.
fn expected(which: u16, shift: bool, altgr: bool, layout: HKL) -> Result<String, i32> {
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    if altgr {
        state[VK_CONTROL.0 as usize] = 0x80;
        state[VK_MENU.0 as usize] = 0x80;
    }
    let mut out = [0u16; 8];
    let scan = unsafe { MapVirtualKeyExW(which.into(), MAPVK_VK_TO_VSC, Some(layout)) };
    let count = unsafe { ToUnicodeEx(which.into(), scan, &state, &mut out, 4, Some(layout)) };
    if count > 0 {
        Ok(String::from_utf16_lossy(&out[..count as usize]))
    } else {
        Err(count)
    }
}

#[test]
#[ignore = "needs a desktop"]
fn t1_every_key_of_some_keyboards() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for (name, code) in [
        ("us-intl", w!("00020409")),
        ("fr", w!("0000040c")),
        ("es", w!("0000040a")),
    ] {
        let app = editing(&desktop, &file);
        println!("{name}: changed {}", use_keyboard(&app, code));
        let layout = unsafe { LoadKeyboardLayoutW(code, KLF_NOTELLSHELL) }.unwrap();
        let field = begin(&app);
        let mut wrong = Vec::new();
        let mut count = 0;
        let mut whole = String::new();
        let keys = (0x30..=0x39u16).chain(0x41..=0x5A).chain([
            0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE, 0xE2, 0x20, 0x60,
            0x65, 0x6B, 0x6E,
        ]);
        for which in keys {
            for (shift, altgr) in [(false, false), (true, false), (false, true), (true, true)] {
                let Ok(text) = expected(which, shift, altgr, layout) else {
                    continue;
                };
                if text.chars().any(char::is_control)
                    || (which >= 0x60 && which < 0x70 && (shift || altgr))
                {
                    continue;
                }
                let mut held: Vec<VIRTUAL_KEY> = Vec::new();
                if altgr {
                    held.extend(ALTGR);
                }
                if shift {
                    held.push(VK_SHIFT);
                }
                app.press_with(&held, VIRTUAL_KEY(which));
                count += 1;
                let start = Instant::now();
                let mut now = written(&field);
                while now != format!("{whole}{text}")
                    && start.elapsed() < Duration::from_millis(400)
                {
                    pause(5);
                    now = written(&field);
                }
                if now != format!("{whole}{text}") {
                    let new = now.strip_prefix(&whole).unwrap_or(&now).to_owned();
                    wrong.push(format!(
                        "{which:#x} shift {shift} altgr {altgr}: {text:?} but {new:?}"
                    ));
                    if objects(&app).is_empty() || app.look("dialog").is_some() {
                        println!("  SOMETHING ELSE HAPPENED");
                    }
                }
                whole = now;
            }
        }
        println!("{name}: {count} keys, {} wrong: {wrong:#?}", wrong.len());
        println!("  {whole:?}");
        // Two keys, and what comes between.
        let dead = match name {
            "us-intl" => VK_OEM_7,
            "de" => VK_OEM_5,
            "fr" => VK_OEM_6,
            "es" => VK_OEM_7,
            _ => continue,
        };
        app.press_with(&CTRL, VK_A);
        app.press(VK_DELETE);
        pause(200);
        for (what, next) in [
            ("e", vec![VK_E]),
            ("space", vec![VK_SPACE]),
            ("x", vec![VK_X]),
            ("itself", vec![dead]),
            ("left then e", vec![VK_LEFT, VK_E]),
            ("back then e", vec![VK_BACK, VK_E]),
            ("enter then e", vec![VK_RETURN, VK_E]),
        ] {
            app.press(dead);
            for one in next {
                app.press(one);
            }
            pause(250);
            println!("  dead key and {what}: {:?}", written(&field));
            app.press_with(&CTRL, VK_A);
            app.press(VK_DELETE);
            pause(150);
        }
        app.close_without_saving();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn t2_with_the_keyboard_alone_and_quickly() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for (number, wait_ms) in [0, 100, 1000].into_iter().enumerate() {
        let app = editing(&desktop, &file);
        app.use_it("editor.tool.text");
        let insert = app.by_id("property.do.Insert");
        app.focus(&insert);
        app.wait_for_focus("property.do.Insert");
        pause(1200);
        app.press(VK_RETURN);
        pause(wait_ms + 30);
        for which in [VK_A, VK_SPACE, VK_B, VK_SPACE, VK_C] {
            app.press(which);
        }
        pause(700);
        let text = app.focused().map(|one| written(&one));
        println!("{wait_ms} ms after Enter on the button: {text:?}");
        // The space bar does not press the button that had the keyboard.
        app.close_without_saving();
    }
    // The same after a click, as quickly.
    let app = editing(&desktop, &file);
    app.use_it("editor.tool.text");
    let on = sheet(&app, 612.0);
    click_at(&app, on.at(90.0, 60.0));
    for which in [VK_A, VK_SPACE, VK_B, VK_RETURN, VK_C] {
        app.press(which);
    }
    pause(500);
    println!(
        "after a click: {:?}",
        app.focused().map(|one| written(&one))
    );
    // A key held.
    app.press_with(&CTRL, VK_A);
    app.hold(VK_X);
    pause(300);
    println!(
        "a key held over what is selected: {:?}",
        app.focused().map(|one| written(&one))
    );
    app.press_with(&CTRL, VK_A);
    app.press(VK_DELETE);
    unsafe { PostMessageW(Some(app.window), WM_CHAR, WPARAM('q' as usize), LPARAM(5)) }.unwrap();
    pause(300);
    println!(
        "one message for a letter five times: {:?}",
        app.focused().map(|one| written(&one))
    );
    app.write("x");
    app.press(VK_TAB);
    app.press_with(&[VK_SHIFT], VK_TAB);
    pause(200);
    println!(
        "Tab and Shift+Tab: {:?} on {:?}",
        objects(&app).len(),
        app.focused().map(|one| one.id())
    );
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn t3_selecting_with_the_mouse() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    app.write("The quick brown fox jumps over the lazy dog and goes on for some lines more, without an end.");
    app.press(VK_RETURN);
    app.write("Second paragraph here.");
    pause(400);
    let where_is = |text: &str| -> RECT {
        unsafe {
            let all = pattern(&field).DocumentRange().unwrap();
            let found = all.FindText(&BSTR::from(text), false, false).unwrap();
            let mut place = std::ptr::null_mut();
            let array = found.GetBoundingRectangles().unwrap();
            let count = app
                .automation()
                .0
                .SafeArrayToRectNativeArray(array, &mut place)
                .unwrap();
            assert!(count > 0);
            *place
        }
    };
    let middle = |place: RECT| {
        (
            (place.left + place.right) / 2,
            (place.top + place.bottom) / 2,
        )
    };
    let brown = middle(where_is("brown"));
    for clicks in 1..=4 {
        app.come_to_front();
        pause(700);
        move_to(brown.0, brown.1);
        for _ in 0..clicks {
            drop(HeldButton::press());
        }
        pause(300);
        println!("{clicks} clicks on brown: {:?}", selected(&field));
    }
    pause(700);
    let (from, to) = (where_is("quick"), where_is("paragraph"));
    let drag_slowly = |a: (i32, i32), b: (i32, i32)| {
        move_to(a.0, a.1);
        let _held = HeldButton::press();
        for step in 1..=10 {
            move_to(a.0 + (b.0 - a.0) * step / 10, a.1 + (b.1 - a.1) * step / 10);
            pause(8);
        }
        pause(200);
    };
    drag_slowly(
        (from.left + 1, middle(from).1),
        (to.right - 1, middle(to).1),
    );
    println!("dragged over the lines: {:?}", selected(&field));
    app.shot("r-selected");
    // Backwards, and out of the text.
    drag_slowly(
        (to.right - 1, middle(to).1),
        (from.left - 300, middle(from).1 - 200),
    );
    println!("back and out: {:?}", selected(&field));
    pause(700);
    // Words with a double click and a drag.
    move_to(brown.0, brown.1);
    drop(HeldButton::press());
    {
        let _held = HeldButton::press();
        let lazy = middle(where_is("lazy"));
        for step in 1..=10 {
            move_to(
                brown.0 + (lazy.0 - brown.0) * step / 10,
                brown.1 + (lazy.1 - brown.1) * step / 10,
            );
            pause(8);
        }
    }
    pause(200);
    println!(
        "words with a double click and a drag: {:?}",
        selected(&field)
    );
    pause(700);
    click_at(&app, brown);
    let _shift = HeldKey::press(VK_SHIFT);
    click_at(&app, middle(where_is("dog")));
    drop(_shift);
    pause(200);
    println!("a click with Shift: {:?}", selected(&field));
    // The menu of the text.
    app.press(VK_APPS);
    pause(400);
    println!(
        "a menu in the text {}",
        app.window_of_class("#32768").is_some()
    );
    if app.window_of_class("#32768").is_some() {
        app.shot_popup("#32768", "r-text-menu");
        send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
        pause(200);
    }
    println!(
        "still writing {:?}, selected {:?}",
        written(&field).len(),
        selected(&field)
    );
    app.close_without_saving();
}

fn dib(
    width: i32,
    height: i32,
    bits: u16,
    compression: u32,
    size_image: u32,
    colors: u32,
    rest: &[u8],
) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(40_i32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(bits.to_le_bytes());
    bytes.extend(compression.to_le_bytes());
    bytes.extend(size_image.to_le_bytes());
    bytes.extend([0; 8]);
    bytes.extend(colors.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(rest);
    bytes
}

/// A V5 header, 32 bits with alpha: the left half is red, the right half can be seen through.
fn dib_v5() -> Vec<u8> {
    let (width, height) = (40i32, 30i32);
    let mut head = vec![0u8; 124];
    let mut set = |at: usize, value: u32| head[at..at + 4].copy_from_slice(&value.to_le_bytes());
    set(0, 124);
    set(4, width as u32);
    set(8, height as u32);
    set(12, 1 | 32 << 16);
    set(16, 3);
    set(20, (width * height * 4) as u32);
    set(40, 0x00FF0000);
    set(44, 0x0000FF00);
    set(48, 0x000000FF);
    set(52, 0xFF000000);
    set(56, 0x73524742);
    for _ in 0..height {
        for x in 0..width {
            head.extend(if x < width / 2 {
                [0, 0, 255, 255]
            } else {
                [0, 0, 0, 0]
            });
        }
    }
    head
}

fn png_alpha(width: u32, height: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let alpha = (x * 255 / width.max(1)) as u8;
            pixels.extend([200, (y * 255 / height.max(1)) as u8, 30, alpha]);
        }
    }
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    file
}

/// Several forms at once, as other programs put them.
fn put_all(all: &[(u32, Vec<u8>)]) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Memory::*;
    let _open = Clipboard::open();
    unsafe {
        EmptyClipboard().unwrap();
        for (format, bytes) in all {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(*format, Some(HANDLE(memory.0))).unwrap();
        }
    }
}

/// At several sizes; and what a mistake of two pixels in the last thing looks like.
fn plain_check(app: &App, saved: &Path, name: &str) {
    let engine = EngineService::with_worker(worker(), Lang::En);
    for (zoom, which) in [
        ("whole", VK_0),
        ("larger", VK_ADD),
        ("larger still", VK_ADD),
        ("small", VK_2),
        ("fit", VK_1),
    ] {
        app.press_with(&CTRL, which);
        let seen = page_in_window(app);
        let drawn = page_by_engine(&engine, saved, &seen);
        if (seen.width, seen.height) != (drawn.width, drawn.height) {
            println!(
                "{name} {zoom}: {}x{} and {}x{}",
                seen.width, seen.height, drawn.width, drawn.height
            );
            continue;
        }
        println!(
            "{name} {zoom} {}: {} different",
            app.by_id("editor.zoom").name(),
            seen.different_from(&drawn, LIMITS).len()
        );
        seen.save(&format!("r-{name}-{zoom}-seen"));
        drawn.save(&format!("r-{name}-{zoom}-saved"));
    }
    for fault in 1..=5usize {
        unsafe { SendMessageW(app.window, WM_APP + 7, Some(WPARAM(fault)), None) };
        let seen = page_in_window(app);
        let drawn = page_by_engine(&engine, saved, &seen);
        if (seen.width, seen.height) == (drawn.width, drawn.height) {
            println!(
                "{name} mistake {fault}: {} different",
                seen.different_from(&drawn, LIMITS).len()
            );
        }
        unsafe { SendMessageW(app.window, WM_APP + 7, Some(WPARAM(0)), None) };
    }
}

/// Closes it, whatever is on the pages.
fn away(app: App) {
    app.ask_to_close();
    let start = Instant::now();
    while there(&app) && start.elapsed() < Duration::from_secs(8) {
        if let Some(discard) = app.look_safely("dialog.discard") {
            discard.invoke();
            break;
        }
        pause(100);
    }
    app.wait_end();
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn format(name: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(name) }
}

fn formats_now() -> Vec<String> {
    let _open = Clipboard::open();
    let mut all = Vec::new();
    let mut last = 0;
    loop {
        last = unsafe { EnumClipboardFormats(last) };
        if last == 0 {
            return all;
        }
        let mut name = [0u16; 80];
        let count = unsafe { GetClipboardFormatNameW(last, &mut name) };
        all.push(if count > 0 {
            String::from_utf16_lossy(&name[..count as usize])
        } else {
            format!("{last}")
        });
    }
}

/// The colour in the middle of the last thing, and in the middle of its right half.
fn colors_of(app: &App, one: &Found) -> String {
    let (picture, corner, place) = (still(app), app.corner(), one.place());
    let at = |share: i32| {
        let x = place.left + (place.right - place.left) * share / 100 - corner.0;
        let y = (place.top + place.bottom) / 2 - corner.1 + 3;
        let color = picture.at(x, y);
        (color.red, color.green, color.blue)
    };
    format!(
        "{}x{} left {:?} right {:?}",
        place.right - place.left,
        place.bottom - place.top,
        at(20),
        at(80)
    )
}

#[test]
#[ignore = "needs a desktop"]
fn t4_what_other_programs_copy() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let html = |body: &str| {
        format!("Version:0.9\r\nStartHTML:00000097\r\nEndHTML:00000200\r\nStartFragment:00000131\r\nEndFragment:00000160\r\n<html><body>{body}</body></html>\0").into_bytes()
    };
    let (text, dib_format) = (CF_UNICODETEXT.0 as u32, CF_DIB.0 as u32);
    let (rtf, html_format, png_format) = (
        format(w!("Rich Text Format")),
        format(w!("HTML Format")),
        format(w!("PNG")),
    );
    let rle = |size: u32, rest: &[u8]| {
        let mut table = vec![0u8; 1024];
        table[4..8].copy_from_slice(&[0, 0, 255, 0]);
        table.extend(rest);
        dib(400, 300, 8, 1, size, 0, &table)
    };
    let gray8 = {
        let mut rest: Vec<u8> = (0..=255u8).flat_map(|v| [v, v, v, 0]).collect();
        rest.extend(vec![128u8; 40 * 30]);
        dib(40, 30, 8, 0, 0, 0, &rest)
    };
    let one_bit = {
        let mut rest = vec![0, 0, 0, 0, 0, 0, 255, 0];
        rest.extend(vec![0xFFu8; 8 * 30]);
        dib(40, 30, 1, 0, 0, 2, &rest)
    };
    let packed565 = {
        let mut rest = Vec::new();
        for mask in [0xF800u32, 0x07E0, 0x001F] {
            rest.extend(mask.to_le_bytes());
        }
        for _ in 0..40 * 30 {
            rest.extend(0xF800u16.to_le_bytes());
        }
        dib(40, 30, 16, 3, 0, 0, &rest)
    };
    let from_above = dib(40, -30, 24, 0, 0, 0, &[0, 0, 255].repeat(1200));
    let cases: Vec<(&str, Vec<(u32, Vec<u8>)>)> = vec![
        (
            "Word",
            vec![
                (rtf, b"{\\rtf1 Hello from Word}\0".to_vec()),
                (html_format, html("Hello from <b>Word</b>")),
                (text, wide("Hello from Word\r\nsecond line\r\n")),
            ],
        ),
        (
            "Excel, cells as text and as a picture",
            vec![
                (text, wide("12\t34\r\n56\t78\r\n")),
                (html_format, html("<table></table>")),
                (dib_format, red_dib()),
            ],
        ),
        (
            "a browser, an image",
            vec![
                (html_format, html("<img src=x>")),
                (png_format, png_alpha(80, 40)),
                (CF_DIBV5.0 as u32, dib_v5()),
            ],
        ),
        (
            "an image with alpha, only in the V5 form",
            vec![(CF_DIBV5.0 as u32, dib_v5())],
        ),
        (
            "a browser, text",
            vec![(html_format, html("a <i>b</i>")), (text, wide("a b"))],
        ),
        ("8 bits", vec![(dib_format, gray8)]),
        ("1 bit", vec![(dib_format, one_bit)]),
        ("16 bits with masks", vec![(dib_format, packed565)]),
        ("from above", vec![(dib_format, from_above)]),
        (
            "RLE, whole",
            vec![(dib_format, rle(8, &[200, 1, 200, 1, 0, 0, 0, 1]))],
        ),
        (
            "RLE that says it is larger than it is",
            vec![(dib_format, rle(200_000_000, &[200, 1, 200, 1]))],
        ),
        (
            "RLE that goes on for ever",
            vec![(dib_format, rle(50_000_000, &[1, 1]))],
        ),
        (
            "a PNG cut in the middle",
            vec![(png_format, png_alpha(80, 40)[..120].to_vec())],
        ),
        (
            "a PNG that is not one",
            vec![(png_format, b"hello".to_vec()), (text, wide("hello"))],
        ),
        (
            "ours, damaged",
            vec![(
                format(w!("application/x-pdfapp-objects")),
                b"pdfapp objects 1\n\xff\xff\xff".to_vec(),
            )],
        ),
        (
            "nothing of use",
            vec![(format(w!("Something Else")), vec![1, 2, 3])],
        ),
    ];
    for (name, all) in cases {
        let app = editing(&desktop, &file);
        put_all(&all);
        app.press_with(&CTRL, VK_V);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(2500)
            && objects(&app).is_empty()
            && app.look("desk.toast").is_none()
            && there(&app)
        {
            pause(30);
        }
        if !there(&app) {
            println!("{name}: THE APP IS GONE");
            continue;
        }
        pause(200);
        let field = app
            .focused()
            .filter(|one| unsafe { one.0.CurrentControlType() } == Ok(UIA_EditControlTypeId));
        let all = objects(&app);
        println!(
            "{name}: things {:?} written {:?} toast {:?} {}",
            names(&app),
            field.map(|one| written(&one)),
            toast(&app),
            all.first()
                .map(|one| colors_of(&app, one))
                .unwrap_or_default()
        );
        away(app);
    }
    // While a text is written: only texts.
    let app = editing(&desktop, &file);
    let field = begin(&app);
    app.write("x");
    put_all(&[(dib_format, red_dib())]);
    app.press_with(&CTRL, VK_V);
    pause(500);
    println!(
        "an image in the middle of a text: {:?} toast {:?}",
        written(&field),
        toast(&app)
    );
    // An image that takes a while, and the person has begun to write.
    app.press(VK_ESCAPE);
    let large = dib(6000, 5000, 24, 0, 0, 0, &vec![90u8; 6000 * 3 * 5000]);
    put_all(&[(dib_format, large)]);
    app.press_with(&CTRL, VK_V);
    app.use_it("editor.tool.text");
    let on = sheet(&app, 612.0);
    click_at(&app, on.at(90.0, 300.0));
    pause(150);
    for letter in "Mario Rossi, Dublin 2026".chars() {
        app.write(&letter.to_string());
        pause(120);
    }
    pause(2500);
    println!(
        "written while a large image was read: {:?}; still writing {:?}",
        names(&app),
        app.focused().map(|one| one.id())
    );
    app.shot("r-image-while-writing");
    away(app);
}

#[test]
#[ignore = "needs a desktop"]
fn t5_the_clipboard_of_somebody_else() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    // What is given to the others.
    let image = folder.add("alpha.png", &png_alpha(120, 60));
    let on = sheet(&app, 612.0);
    drop_files(&[image], on.at(300.0, 300.0), || {});
    wait_objects(&app, 1);
    app.press_with(&CTRL, VK_C);
    pause(500);
    println!("an image copied: {:?}", formats_now());
    app.press(VK_ESCAPE);
    put_all(&[(CF_UNICODETEXT.0 as u32, wide("before"))]);
    app.press_with(&CTRL, VK_A);
    pause(200);
    // Another program has it open.
    let open = Clipboard::open();
    app.press_with(&CTRL, VK_X);
    pause(1500);
    println!(
        "cut while another program has the clipboard: things {:?}, toast {:?}, answers {}",
        names(&app),
        toast(&app),
        app.answers()
    );
    drop(open);
    pause(200);
    println!("  in the clipboard there is {:?}", Clipboard::open().text());
    app.press_with(&CTRL, VK_V);
    pause(700);
    println!("  pasted: {:?}", names(&app));
    app.press(VK_ESCAPE);
    app.press(VK_ESCAPE);
    // A very long text.
    for length in [100_000usize, 300_000] {
        let words = "The quick brown fox jumps over the lazy dog. ".repeat(length / 45 + 1);
        put_all(&[(CF_UNICODETEXT.0 as u32, wide(&words[..length]))]);
        let field = begin(&app);
        let start = Instant::now();
        app.press_with(&CTRL, VK_V);
        while written(&field).is_empty() && start.elapsed() < Duration::from_secs(20) {
            pause(20);
        }
        println!(
            "{length} letters pasted: {} in {:?}, warning {:?}",
            written(&field).len(),
            start.elapsed(),
            app.look("editor.warning").map(|one| one.name())
        );
        app.shot(&format!("r-long-{length}"));
        let start = Instant::now();
        app.press_with(&CTRL, VK_HOME);
        for _ in 0..10 {
            app.press(VK_A);
        }
        while !written(&field).starts_with("aaaaaaaaaa")
            && start.elapsed() < Duration::from_secs(20)
        {
            pause(10);
        }
        println!(
            "  ten letters at the start: {:?} {:?} (debug build)",
            written(&field).get(..12).map(str::to_owned),
            start.elapsed()
        );
        app.press_with(&CTRL, VK_Z);
        app.press_with(&CTRL, VK_Z);
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        pause(500);
        println!("  things {}", objects(&app).len());
    }
    app.ask_to_close();
    pause(800);
    if there(&app) && app.look("dialog").is_some() {
        app.use_it("dialog.discard");
    }
    app.wait_end();
}

#[test]
#[ignore = "needs a desktop"]
fn t6_images_dropped() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &marked(0));
    let several = [
        folder.add("one.png", &png_alpha(90, 60)),
        folder.add("turned.jpg", include_bytes!("r56-turned.jpg")),
        folder.add("photo.png", &photo(300, 200)),
    ];
    let bad = [
        folder.add("cut.png", &png_alpha(300, 200)[..700]),
        folder.add("words.png", b"hello"),
        folder.add("empty.jpg", b""),
    ];
    let huge = folder.add("huge.png", &png_alpha(12_000, 9_000));
    let app = editing(&desktop, &file);
    app.press_with(&CTRL, VK_0);
    still(&app);
    let on = sheet(&app, 360.0);
    drop_files(&several, on.at(180.0, 130.0), || {});
    wait_objects(&app, 3);
    pause(300);
    for one in objects(&app) {
        println!(
            "dropped: {:?} {:?} {}",
            one.name(),
            one.place(),
            colors_of(&app, &one)
        );
    }
    app.shot("r-several");
    app.press(VK_ESCAPE);
    let saved = save(&app, &folder);
    plain_check(&app, &saved, "images");
    let on = sheet(&app, 360.0);
    drop_files(&bad, on.at(100.0, 100.0), || {});
    pause(1500);
    println!(
        "bad ones: things {} toast {:?}",
        objects(&app).len(),
        toast(&app)
    );
    app.shot("r-bad");
    let start = Instant::now();
    drop_files(&[huge], on.at(100.0, 100.0), || {});
    while objects(&app).len() < 4 && start.elapsed() < Duration::from_secs(60) {
        pause(50);
    }
    println!(
        "108 million pixels: things {} in {:?} toast {:?} answers {}",
        objects(&app).len(),
        start.elapsed(),
        toast(&app),
        app.answers()
    );
    app.ask_to_close();
    pause(500);
    if there(&app) && app.look("dialog").is_some() {
        app.use_it("dialog.discard");
    }
    app.wait_end();
}

#[implement(IUIAutomationEventHandler)]
struct TextEvents {
    tell: Sender<i32>,
}

impl IUIAutomationEventHandler_Impl for TextEvents_Impl {
    fn HandleAutomationEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        event: UIA_EVENT_ID,
    ) -> windows::core::Result<()> {
        let _ = self.tell.send(event.0);
        Ok(())
    }
}

#[test]
#[ignore = "needs a desktop"]
fn t7_a_text_for_who_listens() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(6));
    for scale in [100, 150] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_1);
        still(&app);
        let field = begin(&app);
        app.write("One two. Three àè four five six seven eight nine ten eleven twelve");
        app.press(VK_RETURN);
        app.press(VK_RETURN);
        app.write("last line");
        pause(500);
        let (tell, heard) = channel();
        let handler: IUIAutomationEventHandler = TextEvents { tell }.into();
        let (automation, root) = app.automation();
        unsafe {
            for event in [
                UIA_Text_TextChangedEventId,
                UIA_Text_TextSelectionChangedEventId,
            ] {
                automation
                    .AddAutomationEventHandler(event, &root, TreeScope_Subtree, None, &handler)
                    .unwrap();
            }
        }
        pause(300);
        let hear = |what: &str| {
            pause(600);
            let all: Vec<i32> = heard.try_iter().collect();
            let count = |id: UIA_EVENT_ID| all.iter().filter(|one| **one == id.0).count();
            println!(
                "  {what}: {} of the text, {} of the selection",
                count(UIA_Text_TextChangedEventId),
                count(UIA_Text_TextSelectionChangedEventId)
            );
        };
        hear("before");
        pause(3000);
        hear("three seconds of blinking");
        app.press(VK_LEFT);
        hear("one arrow");
        app.press(VK_X);
        hear("one letter");
        app.press_with(&CTRL, VK_Z);
        hear("undone");
        app.wheel(&app.by_id(BOARD), -1);
        hear("the wheel");
        app.press_with(&CTRL, VK_B);
        hear("bold");
        let _ = unsafe { automation.RemoveAllEventHandlers() };

        // By parts.
        let all = unsafe { pattern(&field).DocumentRange() }.unwrap();
        let text =
            |range: &IUIAutomationTextRange| unsafe { range.GetText(-1) }.unwrap().to_string();
        for (name, unit) in [
            ("character", TextUnit_Character),
            ("format", TextUnit_Format),
            ("word", TextUnit_Word),
            ("line", TextUnit_Line),
            ("paragraph", TextUnit_Paragraph),
            ("page", TextUnit_Page),
            ("document", TextUnit_Document),
        ] {
            unsafe {
                let range = pattern(&field).DocumentRange().unwrap();
                range.ExpandToEnclosingUnit(unit).unwrap();
                let mut parts = vec![text(&range)];
                while parts.len() < 200 && range.Move(unit, 1).unwrap() == 1 {
                    parts.push(text(&range));
                }
                let joined = parts.concat();
                let mut back = 0;
                while back < 300 && range.Move(unit, -1).unwrap() == -1 {
                    back += 1;
                }
                println!(
                    "  {name}: {} parts, together the whole {}, back {back}, first {:?}, {:?}",
                    parts.len(),
                    joined == text(&all),
                    parts.first(),
                    if parts.len() < 30 {
                        parts.clone()
                    } else {
                        Vec::new()
                    }
                );
            }
        }
        unsafe {
            let caret = pattern(&field).DocumentRange().unwrap();
            let two = caret.FindText(&BSTR::from("wo"), false, false).unwrap();
            two.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &two,
                TextPatternRangeEndpoint_Start,
            )
            .unwrap();
            let before = two
                .CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    &caret,
                    TextPatternRangeEndpoint_Start,
                )
                .unwrap();
            let moved = two.Move(TextUnit_Word, 0).unwrap();
            let after = two
                .CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    &caret,
                    TextPatternRangeEndpoint_Start,
                )
                .unwrap();
            println!(
                "  moved by no words from the middle of one: says {moved}, from {before} to {after}"
            );
        }
        // Where the letters are: the dark pixels in the place that is said.
        let check = |what: &str| unsafe {
            let (picture, corner) = (still(&app), app.corner());
            let all = pattern(&field).DocumentRange().unwrap();
            for word in ["Three", "twelve", "last"] {
                let Ok(found) = all.FindText(&BSTR::from(word), false, false) else {
                    continue;
                };
                let mut place = std::ptr::null_mut();
                let array = found.GetBoundingRectangles().unwrap();
                let count = automation
                    .SafeArrayToRectNativeArray(array, &mut place)
                    .unwrap();
                if count == 0 {
                    println!("    {what} {word}: no place");
                    continue;
                }
                let r = *place;
                // How far the dark goes inside and just beside.
                let dark = |x: i32| {
                    (r.top..r.bottom).any(|y| {
                        let (x, y) = (x - corner.0, y - corner.1);
                        (0..picture.width).contains(&x) && (0..picture.height).contains(&y) && {
                            let c = picture.at(x, y);
                            c.red < 110 && c.green < 110 && c.blue < 110
                        }
                    })
                };
                let first = (r.left - 6..r.right + 6).find(|x| dark(*x));
                let last = (r.left - 6..r.right + 6).rev().find(|x| dark(*x));
                println!(
                    "    {what} {word}: said {}..{}, dark {first:?}..{last:?}, {} high",
                    r.left,
                    r.right,
                    r.bottom - r.top
                );
                let at = POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                };
                let under = pattern(&field).RangeFromPoint(at).unwrap();
                under.ExpandToEnclosingUnit(TextUnit_Word).unwrap();
                if text(&under).trim() != word {
                    println!("    under it there is {:?}", text(&under));
                }
            }
        };
        app.shot(&format!("r-places-{scale}"));
        println!(
            "  the text is at {:?}, the pages at {:?}, zoom {}",
            field.place(),
            app.by_id(BOARD).place(),
            app.by_id("editor.zoom").name()
        );
        check("whole");
        for _ in 0..3 {
            app.press_with(&CTRL, VK_ADD);
        }
        println!(
            "  after three times larger the text is at {:?}, off screen {}",
            field.place(),
            field.is_offscreen()
        );
        unsafe {
            pattern(&field)
                .DocumentRange()
                .unwrap()
                .ScrollIntoView(true)
        }
        .unwrap();
        pause(300);
        println!("  after ScrollIntoView {:?}", field.place());
        app.shot(&format!("r-larger-{scale}"));
        check("larger");
        app.wheel(&app.by_id(BOARD), -1);
        check("scrolled");
        app.close_without_saving();
    }
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn t8_the_caret() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let before = unsafe { GetCaretBlinkTime() };
    println!("blinks every {before} ms");
    let field = begin(&app);
    app.write("ab");
    let changes = |app: &App, ms: u64| {
        let start = Instant::now();
        let mut last = app.client();
        let mut count = 0;
        while start.elapsed() < Duration::from_millis(ms) {
            pause(25);
            let now = app.client();
            if now != last {
                count += 1;
            }
            last = now;
        }
        count
    };
    println!("changes in 4 s: {}", changes(&app, 4000));
    unsafe { SetCaretBlinkTime(u32::MAX) }.unwrap();
    app.write("c");
    pause(300);
    println!(
        "when it must not blink: {} changes in 3 s",
        changes(&app, 3000)
    );
    for (name, keys) in [("small", vec![VK_SUBTRACT; 6]), ("large", vec![VK_ADD; 14])] {
        for which in keys {
            app.press_with(&CTRL, which);
        }
        still(&app);
        app.shot(&format!("r-caret-{name}"));
        println!(
            "{name}: {} the caret is told at {:?}",
            app.by_id("editor.zoom").name(),
            field.place()
        );
    }
    app.press_with(&CTRL, VK_1);
    let _ = unsafe { SetCaretBlinkTime(if before == 0 { 530 } else { before }) };
    let _contrast = HighContrast::on();
    for theme in CONTRAST_THEMES {
        theme.apply();
        pause(600);
        app.press_with(&CTRL, VK_A);
        app.shot(&format!("r-text-{}", theme.name));
    }
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn t9_signing() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    app.use_it("editor.tool.signature");
    app.wait_for_focus("dialog.image");
    let mut stops = Vec::new();
    for _ in 0..7 {
        stops.push(app.focused().map(|one| one.id()));
        app.press(VK_TAB);
        pause(60);
    }
    println!("Tab in the dialog: {stops:?}");
    let pad = app.by_id("dialog.pad").place();
    let at = |x: i32, y: i32| {
        (
            pad.left + (pad.right - pad.left) * x / 100,
            pad.top + (pad.bottom - pad.top) * y / 100,
        )
    };
    drag(&app, at(20, 70), at(60, 30));
    // Out of the sheet and back.
    app.come_to_front();
    move_to(at(60, 30).0, at(60, 30).1);
    {
        let _held = HeldButton::press();
        for (x, y) in [(80, 50), (120, 70), (90, 150), (70, 60)] {
            move_to(at(x, y).0, at(x, y).1);
            pause(20);
        }
    }
    still(&app);
    app.shot("r-sign-out");
    // Escape with the button down.
    move_to(at(20, 20).0, at(20, 20).1);
    {
        let _held = HeldButton::press();
        move_to(at(40, 20).0, at(40, 20).1);
        app.press(VK_ESCAPE);
        pause(200);
        println!(
            "Escape in a line: the dialog is there {}",
            app.look("dialog.pad").is_some()
        );
        move_to(at(60, 20).0, at(60, 20).1);
    }
    still(&app);
    app.shot("r-sign-escape");
    app.press_with(&[VK_MENU], VK_F4);
    pause(700);
    println!(
        "Alt+F4 with a signature begun and nothing on the page: the window is there {}",
        there(&app)
    );
    if there(&app) {
        if app.look("dialog.discard").is_some() {
            app.use_it("dialog.discard");
        } else {
            app.ask_to_close();
        }
    }
    app.wait_end();

    // With the keyboard: remembered, from an image.
    let app = editing(&desktop, &file);
    app.use_it("editor.tool.signature");
    let pad = app.by_id("dialog.pad").place();
    let at = |x: i32, y: i32| {
        (
            pad.left + (pad.right - pad.left) * x / 100,
            pad.top + (pad.bottom - pad.top) * y / 100,
        )
    };
    drag(&app, at(20, 70), at(60, 30));
    app.focus(&app.by_id("dialog.remember"));
    app.wait_for_focus("dialog.remember");
    app.press(VK_SPACE);
    pause(200);
    println!("remember {:?}", app.by_id("dialog.remember").toggle_state());
    app.focus(&app.by_id("dialog.sign"));
    app.press(VK_RETURN);
    app.wait_gone("dialog");
    wait_objects(&app, 1);
    pause(700);
    println!(
        "signed: {:?}, the keyboard on {:?}, tool {:?}",
        names(&app),
        app.focused().map(|one| one.id()),
        app.by_id("editor.tool.signature").toggle_state()
    );
    let kept = app.habits_folder();
    let out = std::process::Command::new("cmd")
        .args(["/C", "dir", "/s", "/b"])
        .arg(&kept)
        .output()
        .unwrap();
    println!("kept: {}", String::from_utf8_lossy(&out.stdout));
    let find = |folder: &Path| -> Option<PathBuf> {
        std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .flat_map(|one| {
                std::fs::read_dir(one.path())
                    .into_iter()
                    .flatten()
                    .flatten()
            })
            .map(|one| one.path())
            .find(|one| one.file_name().is_some_and(|n| n == "signature"))
    };
    if let Some(signature) = find(&kept) {
        let out = std::process::Command::new("icacls")
            .arg(&signature)
            .output()
            .unwrap();
        println!("{}", String::from_utf8_lossy(&out.stdout));
        let ours = std::env::var_os("APPDATA").map(PathBuf::from).unwrap();
        let out = std::process::Command::new("icacls")
            .arg(&ours)
            .output()
            .unwrap();
        println!(
            "the folder of a real person: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.signature");
    app.use_it("property.do.ForgetSignature");
    pause(700);
    println!("forgotten: the file is there {:?}", find(&kept));
    app.close_without_saving();
}

/// The points of the circle that have ink near.
fn inked(picture: &Image, corner: (i32, i32), middle: (i32, i32), far: f64, near: i32) -> f64 {
    let is_ink = |x: i32, y: i32| {
        let (x, y) = (x - corner.0, y - corner.1);
        let color = picture.at(x, y);
        color.blue > 90 && color.red < 90 || (color.red < 90 && color.green < 90)
    };
    let mut found = 0;
    for step in 0..360 {
        let turn = f64::from(step).to_radians();
        let (x, y) = (
            f64::from(middle.0) + turn.cos() * far,
            f64::from(middle.1) + turn.sin() * far,
        );
        let (x, y) = (x.round() as i32, y.round() as i32);
        if (-near..=near).any(|dy| (-near..=near).any(|dx| is_ink(x + dx, y + dy))) {
            found += 1;
        }
    }
    f64::from(found) / 3.6
}

struct Pen(HSYNTHETICPOINTERDEVICE);

impl Pen {
    fn tell(&self, at: (i32, i32), flags: POINTER_FLAGS, pressure: u32) {
        let mut info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            ..Default::default()
        };
        info.Anonymous.penInfo = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerFlags: flags,
                ptPixelLocation: POINT { x: at.0, y: at.1 },
                ..Default::default()
            },
            penMask: PEN_MASK_PRESSURE,
            pressure,
            ..Default::default()
        };
        if let Err(error) = unsafe { InjectSyntheticPointerInput(self.0, &[info]) } {
            println!("the pen was refused: {error}");
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn t10_ink_quickly_and_with_a_pen() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let blank = PdfBuilder::new()
        .page(Page::new(" ").size(600, 600))
        .build();
    let file = folder.add("blank.pdf", &blank);
    let circle = |middle: (i32, i32), far: f64, steps: usize| -> Vec<(i32, i32)> {
        (0..=steps)
            .map(|step| {
                let turn = step as f64 / steps as f64 * std::f64::consts::TAU;
                (
                    (f64::from(middle.0) + turn.cos() * far).round() as i32,
                    (f64::from(middle.1) + turn.sin() * far).round() as i32,
                )
            })
            .collect()
    };
    let (width, height) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) - 1,
            GetSystemMetrics(SM_CYSCREEN) - 1,
        )
    };
    for (name, together, wait_us) in [("all at once", 200, 0)] {
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_1);
        still(&app);
        app.use_it("editor.tool.ink");
        let on = sheet(&app, 600.0);
        let middle = on.at(300.0, 300.0);
        let far = 200.0;
        let points = circle(middle, far, 100);
        app.come_to_front();
        move_to(points[0].0, points[0].1);
        let held = HeldButton::press();
        for part in points.chunks(together) {
            let all: Vec<INPUT> = part
                .iter()
                .map(|(x, y)| {
                    mouse(
                        (x * 65535 + width / 2) / width,
                        (y * 65535 + height / 2) / height,
                        0,
                        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
                    )
                })
                .collect();
            send(&all);
            if wait_us > 0 {
                std::thread::sleep(Duration::from_micros(wait_us));
            }
        }
        drop(held);
        wait_objects(&app, 1);
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        let _ = unsafe { SetCursorPos(0, 0) };
        let picture = still(&app);
        app.shot(&format!("r-circle-{}", name.replace(' ', "-")));
        println!(
            "a circle of 101 points with the mouse, {name}: {:.0}% of it has ink within 2 pixels, {:.0}% within 6",
            inked(&picture, app.corner(), middle, far, 2),
            inked(&picture, app.corner(), middle, far, 6)
        );
        app.close_without_saving();
    }
    let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
    let Ok(device) = device else {
        println!("no pen: {device:?}");
        return;
    };
    let pen = Pen(device);
    for (name, wait_us) in [("a point each 4 ms", 4000), ("as quickly as it goes", 0)] {
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_1);
        still(&app);
        app.use_it("editor.tool.ink");
        let on = sheet(&app, 600.0);
        let middle = on.at(300.0, 300.0);
        let points = circle(middle, 200.0, 300);
        app.come_to_front();
        let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
        pen.tell(points[0], touching | POINTER_FLAG_DOWN, 100);
        for (number, at) in points.iter().enumerate().skip(1) {
            pen.tell(*at, touching | POINTER_FLAG_UPDATE, 100 + number as u32 * 3);
            if wait_us > 0 {
                std::thread::sleep(Duration::from_micros(wait_us));
            }
        }
        pen.tell(points[300], POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0);
        pause(100);
        pen.tell((1, 1), POINTER_FLAG_UPDATE, 0);
        pause(700);
        println!("with a pen, {name}: things {:?}", names(&app));
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        let picture = still(&app);
        app.shot(&format!("r-pen-{}", name.replace(' ', "-")));
        println!(
            "  {:.0}% of the circle has ink within 2 pixels",
            inked(&picture, app.corner(), middle, 200.0, 2)
        );
        app.ask_to_close();
        pause(600);
        if app.look("dialog").is_some() {
            app.use_it("dialog.discard");
        }
        app.wait_end();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn t11_seen_and_saved() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _screen = Screen::large();
    for rotation in [270, 180] {
        let folder = Folder::new();
        let file = folder.add("marked.pdf", &marked(rotation));
        let (width, height) = if rotation == 180 {
            (360.0, 260.0)
        } else {
            (260.0, 360.0)
        };
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_0);
        still(&app);
        let at = |x: f64, y: f64| sheet(&app, width).at(width * x, height * y);
        // Three texts in different ways.
        for (number, (x, y)) in [(0.08, 0.06), (0.1, 0.4), (0.3, 0.7)]
            .into_iter()
            .enumerate()
        {
            app.use_it("editor.tool.text");
            click_at(&app, at(x, y));
            pause(200);
            app.write("Così è: AV fi 12,50 €");
            app.press(VK_RETURN);
            app.write("second line, right?");
            match number {
                0 => {
                    app.use_it("property.bold");
                    app.use_it("property.align.2");
                }
                1 => {
                    app.use_it("property.italic");
                    app.use_it("property.font");
                    app.pick("Serif");
                    app.use_it("property.align.1");
                }
                _ => {}
            }
            app.press(VK_ESCAPE);
            wait_objects(&app, number + 1);
            if number == 2 {
                app.by_id("property.opacity").set_value("40");
                app.press_enter_in("property.opacity");
                for _ in 0..2 {
                    app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
                }
            }
            app.press(VK_ESCAPE);
        }
        app.use_it("editor.tool.highlight");
        drag(&app, at(0.2, 0.3), at(0.75, 0.62));
        pause(300);
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        let image = folder.add("alpha.png", &png_alpha(90, 60));
        drop_files(&[image], at(0.7, 0.25), || {});
        let count = wait_objects(&app, 5).len();
        println!("{rotation}: {count} {:?}", names(&app));
        app.press(VK_ESCAPE);
        pause(7000);
        let saved = save(&app, &folder);
        plain_check(&app, &saved, &format!("review-{rotation}"));
        app.close();
    }
}

fn in_lang<'a>(desktop: &'a Desktop, file: &Path, lang: Lang) -> App<'a> {
    let app = desktop.open(vec!["--lang".into(), lang.code().into(), file.into()]);
    app.wait_files(1);
    app
}

fn walk(app: &App, name: &str) {
    let _ = unsafe { SetCaretBlinkTime(u32::MAX) };
    edit(app);
    app.shot(&format!("r-{name}-1"));
    app.use_it("editor.tool.text");
    still(app);
    if app.look("property.do.Insert").is_none() {
        app.use_it("editor.show-panel");
    }
    app.shot(&format!("r-{name}-2-text-panel"));
    app.use_it("property.do.Insert");
    pause(1000);
    app.write("Francesca Bianchi, 30/12/2026");
    app.write("😀");
    pause(300);
    if app.look("editor.show-panel").is_some() && app.look("panel").is_some() {
        app.use_it("editor.show-panel");
    }
    still(app);
    app.shot(&format!("r-{name}-3-writing"));
    app.press(VK_ESCAPE);
    app.press(VK_ESCAPE);
    app.use_it("editor.tool.signature");
    let pad = app.by_id("dialog.pad");
    app.shot(&format!("r-{name}-4-sign-empty"));
    let pad = pad.place();
    let at = |x: i32, y: i32| {
        (
            pad.left + (pad.right - pad.left) * x / 100,
            pad.top + (pad.bottom - pad.top) * y / 100,
        )
    };
    if pad.bottom - pad.top > 40 {
        drag(app, at(20, 70), at(60, 30));
    }
    still(app);
    app.shot(&format!("r-{name}-5-signed"));
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.use_it("editor.tool.highlight");
    still(app);
    app.shot(&format!("r-{name}-6-highlight"));
}

#[test]
#[ignore = "needs a desktop"]
fn t12_looks() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    for (theme, size, small, lang, name) in [
        ("dark", 225, true, Lang::It, "225-small-dark-it"),
        ("light", 225, false, Lang::It, "225-light-it"),
        ("light", 100, true, Lang::It, "small-light-it"),
        ("dark", 100, false, Lang::En, "dark-en"),
    ] {
        let _theme = Theme::named(theme);
        let _larger = (size != 100).then(|| TextSize::percent(size));
        let app = in_lang(&desktop, &file, lang);
        if small {
            app.make_smallest();
        }
        walk(&app, name);
        app.close_without_saving();
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
#[ignore = "needs a desktop"]
fn t13_axe() {
    let desktop = Desktop::take();
    let audit = crate::audit::Audit::new();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    for (theme, small) in [("dark", true), ("light", false)] {
        let _theme = Theme::named(theme);
        let app = in_lang(&desktop, &file, Lang::It);
        if small {
            app.make_smallest();
        }
        edit(&app);
        let field = begin_here(&app);
        app.write("Mario 😀");
        still(&app);
        audit.look(&app, &format!("r-{theme}-{small}-writing"));
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        for tool in ["highlight", "ink", "signature"] {
            app.use_it(&format!("editor.tool.{tool}"));
            still(&app);
            audit.look(&app, &format!("r-{theme}-{small}-{tool}"));
        }
        app.press(VK_ESCAPE);
        app.wait_gone("dialog");
        app.close_without_saving();
    }
    println!(
        "{}",
        std::fs::read_to_string(format!("{}/axe.txt", crate::harness::PICTURES))
            .unwrap_or_default()
    );
}

fn begin_here(app: &App) {
    app.use_it("editor.tool.text");
    if app.look("property.do.Insert").is_none() {
        app.use_it("editor.show-panel");
    }
    app.use_it("property.do.Insert");
    pause(900);
}

#[test]
#[ignore = "needs a desktop"]
fn t14_the_emoji_panel() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let field = begin(&app);
    app.write("a");
    app.press_with(&[VK_LWIN], VK_OEM_PERIOD);
    pause(4000);
    screen_shot("r-emoji-panel");
    send(&[key(VK_RETURN, 0, false), key(VK_RETURN, 0, true)]);
    pause(1500);
    screen_shot("r-emoji-chosen");
    println!(
        "written {:?} warning {:?}",
        written(&field),
        app.look("editor.warning").map(|one| one.name())
    );
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(500);
    app.ask_to_close();
    pause(800);
    if there(&app) && app.look("dialog").is_some() {
        app.use_it("dialog.discard");
    }
    app.wait_end();
}

/// With the Japanese input method: letters that the fonts have, made with F10.
#[test]
#[ignore = "needs a desktop"]
fn japanese_and_what_interrupts_it() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let interrupt: Vec<(&str, Box<dyn Fn(&App)>)> = vec![
        (
            "undo with the button",
            Box::new(|app: &App| app.use_it("desk.undo")),
        ),
        ("Escape", Box::new(|app: &App| app.press(VK_ESCAPE))),
        ("Ctrl+Z", Box::new(|app: &App| app.press_with(&CTRL, VK_Z))),
        ("zoom", Box::new(|app: &App| app.use_it("editor.zoom-in"))),
    ];
    for (what, does) in interrupt {
        let app = editing(&desktop, &file);
        let field = begin(&app);
        app.write("ab ");
        crate::harness::wait("the first letters", || {
            (written(&field) == "ab ").then_some(())
        });
        let has_opened = unsafe { SendMessageW(app.window, WM_APP + 6, None, None) };
        if has_opened.0 == 0 {
            println!("no input method here");
            app.close_without_saving();
            return;
        }
        for which in [VK_S, VK_U, VK_S, VK_I] {
            app.press(which);
            pause(60);
        }
        pause(500);
        let composing = written(&field);
        app.press(VK_F10);
        pause(500);
        println!(
            "{what}: composing {composing:?}, after F10 {:?}",
            written(&field)
        );
        does(&app);
        pause(900);
        let text = objects(&app)
            .iter()
            .map(|one| one.name())
            .collect::<Vec<_>>();
        let now = app
            .focused()
            .filter(|one| unsafe { one.0.CurrentControlType() } == Ok(UIA_EditControlTypeId))
            .map(|one| written(&one));
        println!(
            "   -> written {now:?}, things {text:?}, menu {} window {}",
            app.window_of_class("#32768").is_some(),
            there(&app)
        );
        // And what is written next.
        if now.is_some() {
            app.write("Z");
            pause(400);
            println!(
                "   -> and then {:?}",
                app.focused().map(|one| written(&one))
            );
        }
        app.shot(&format!("r-ja-{}", what.replace([' ', ',', '+'], "-")));
        app.ask_to_close();
        pause(700);
        if there(&app) && app.look("dialog.discard").is_some() {
            app.use_it("dialog.discard");
        }
        app.wait_end();
    }
}

/// What each undo takes away, of letters that come one by one.
#[test]
#[ignore = "needs a desktop"]
fn u1_undo_of_letters() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for keys in [false, true] {
        let app = editing(&desktop, &file);
        let field = begin(&app);
        if keys {
            for which in [VK_A, VK_B, VK_SPACE, VK_C, VK_D] {
                app.press(which);
                pause(60);
            }
        } else {
            app.write("ab cd");
        }
        pause(400);
        let mut seen = vec![written(&field)];
        for _ in 0..3 {
            app.use_it("desk.undo");
            pause(300);
            let field = app
                .focused()
                .filter(|one| unsafe { one.0.CurrentControlType() } == Ok(UIA_EditControlTypeId));
            seen.push(field.map_or("nothing".to_owned(), |one| written(&one)));
        }
        println!("keys {keys}: {seen:?}");
        app.ask_to_close();
        pause(700);
        if there(&app) && app.look("dialog.discard").is_some() {
            app.use_it("dialog.discard");
        }
        app.wait_end();
    }
}

/// A pen that draws while the mouse lies on the page, still, and then moved a little.
#[test]
#[ignore = "needs a desktop"]
fn v1_a_pen_and_a_mouse() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let blank = PdfBuilder::new()
        .page(Page::new(" ").size(600, 600))
        .build();
    let file = folder.add("blank.pdf", &blank);
    let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) }.unwrap();
    let pen = Pen(device);
    for (name, moves, wait_us) in [
        ("still, slow", false, 4000),
        ("moved, slow", true, 4000),
        ("still, quick", false, 0),
    ] {
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_1);
        still(&app);
        app.use_it("editor.tool.ink");
        let on = sheet(&app, 600.0);
        app.come_to_front();
        let mouse_at = on.at(560.0, 40.0);
        move_to(mouse_at.0, mouse_at.1);
        pause(200);
        let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
        let at = |step: i32| on.at(100.0 + f64::from(step) * 2.0, 400.0);
        pen.tell(at(0), touching | POINTER_FLAG_DOWN, 300);
        for step in 1..=150 {
            pen.tell(at(step), touching | POINTER_FLAG_UPDATE, 300);
            if moves && step == 75 {
                move_to(mouse_at.0 + 5, mouse_at.1 + 5);
            }
            if wait_us > 0 {
                std::thread::sleep(Duration::from_micros(wait_us));
            }
        }
        pen.tell(at(150), POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0);
        pause(700);
        let place = objects(&app).first().map(|one| one.place());
        println!(
            "a straight line with a pen, the mouse {name}: {place:?}, from {:?} to {:?}, the mouse at {mouse_at:?}",
            at(0),
            at(150)
        );
        app.shot(&format!("r-pen-mouse-{}", name.replace([' ', ','], "-")));
        let said = std::fs::read_to_string(format!("{}/app-errors.txt", crate::harness::PICTURES))
            .unwrap_or_default();
        let lines: Vec<&str> = said.lines().filter(|line| line.contains(" pen ")).collect();
        println!(
            "  {} messages of the pen; the last: {:?}",
            lines.len(),
            lines
                .last()
                .map(|line| line.chars().take(200).collect::<String>())
        );
        for line in lines
            .iter()
            .filter(|line| line.contains("known false"))
            .take(3)
        {
            println!("  {line}");
        }
        away(app);
    }
}

// ---------------------------------------------------------------------- what is drawn only in part

struct Chance(u64);

impl Chance {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn part(&mut self) -> f64 {
        self.below(10_000) as f64 / 10_000.0
    }
}

/// Nothing has changed for this long.
fn quiet(app: &App, ms: u64) -> Image {
    let mut last = app.client();
    let mut since = Instant::now();
    let start = Instant::now();
    while since.elapsed() < Duration::from_millis(ms) && start.elapsed() < Duration::from_secs(8) {
        pause(20);
        let now = app.client();
        if now != last {
            last = now;
            since = Instant::now();
        }
    }
    last
}

struct Watch {
    name: String,
    compared: usize,
    different: usize,
    late: usize,
}

impl Watch {
    /// What is on the screen, and all of it drawn again.
    fn look(&mut self, app: &App, what: &str, ms: u64) {
        let now = quiet(app, ms);
        let _ = unsafe {
            windows::Win32::Graphics::Gdi::RedrawWindow(
                Some(app.window),
                None,
                None,
                windows::Win32::Graphics::Gdi::RDW_INVALIDATE
                    | windows::Win32::Graphics::Gdi::RDW_UPDATENOW,
            )
        };
        let all = app.client();
        self.compared += 1;
        if now != all {
            self.different += 1;
            let number = self.different;
            println!(
                "  {} DIFFERENT {number} after {what}: {} pixels in {:?}",
                self.name,
                now.count_different(&all),
                now.box_of_different(&all)
            );
            if number <= 4 {
                now.save(&format!("d-{}-{number}-part", self.name));
                all.save(&format!("d-{}-{number}-all", self.name));
            }
        }
    }

    /// What is on the screen after a while, and after the window has been made again.
    fn look_around(&mut self, app: &App, what: &str) {
        let now = quiet(app, 700);
        let mut place = RECT::default();
        unsafe { GetClientRect(app.window, &mut place) }.unwrap();
        let size = LPARAM(((place.bottom as isize) << 16) | place.right as isize);
        unsafe { SendMessageW(app.window, WM_SIZE, Some(WPARAM(0)), Some(size)) };
        let all = quiet(app, 200);
        if now != all {
            self.late += 1;
            println!(
                "  {} LEFT BEHIND {} after {what}: {} pixels in {:?}",
                self.name,
                self.late,
                now.count_different(&all),
                now.box_of_different(&all)
            );
            if self.late <= 3 {
                now.save(&format!("l-{}-{}-before", self.name, self.late));
                all.save(&format!("l-{}-{}-after", self.name, self.late));
            }
        }
    }
}

fn drawings_said() -> String {
    let said = std::fs::read_to_string(format!("{}/app-errors.txt", crate::harness::PICTURES))
        .unwrap_or_default();
    let (mut shares, mut most, mut asked) = (Vec::new(), 0, 0);
    for line in said.lines() {
        let Some((_, rest)) = line.split_once(" draws ") else {
            continue;
        };
        let numbers: Vec<f64> = rest
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|word| word.parse().ok())
            .collect();
        if let [parts, of, share] = numbers[..] {
            shares.push(share);
            most = most.max(parts as usize);
            asked = asked.max(of as usize);
        }
    }
    shares.sort_by(f64::total_cmp);
    let count = shares.len().max(1);
    shares.retain(|share| *share < 99.0);
    let count = shares.len().max(1);
    let small = shares.iter().filter(|share| **share < 50.0).count();
    format!(
        "{} drawings in parts, at most {most} parts of {asked}, {small} under half of the window, the middle one {:.1}%",
        shares.len(),
        shares.get(count / 2).copied().unwrap_or_default()
    )
}

fn random_session(
    desktop: &Desktop,
    file: &PathBuf,
    seed: u64,
    steps: usize,
    name: String,
) -> (usize, usize, usize) {
    let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let app = editing(desktop, file);
    let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) };
    let _ = unsafe { SetCaretBlinkTime(u32::MAX) };
    app.press_with(&CTRL, VK_1);
    quiet(&app, 400);
    let mut watch = Watch {
        name,
        compared: 0,
        different: 0,
        late: 0,
    };
    let mut said = Vec::new();
    for step in 0..steps {
        if app.look("dialog").is_some() {
            app.press(VK_ESCAPE);
            pause(200);
        }
        let board = app.by_id(BOARD).place();
        let mut spot = |chance: &mut Chance| {
            (
                board.left + 12 + ((board.right - board.left - 24) as f64 * chance.part()) as i32,
                board.top + 12 + ((board.bottom - board.top - 24) as f64 * chance.part()) as i32,
            )
        };
        let which = chance.below(26);
        let what: String = match which {
            0..=2 => {
                let shape = ["rectangle", "ellipse", "arrow", "line"][chance.below(4) as usize];
                app.use_it("editor.shapes");
                app.pick(pdfapp_core::texts::get(
                    Lang::En,
                    &format!("app.editor.tool.{shape}"),
                ));
                let (a, b) = (spot(&mut chance), spot(&mut chance));
                app.come_to_front();
                move_to(a.0, a.1);
                {
                    let _held = HeldButton::press();
                    for part in 1..=6 {
                        move_to(a.0 + (b.0 - a.0) * part / 6, a.1 + (b.1 - a.1) * part / 6);
                        pause(6);
                    }
                    watch.look(&app, &format!("{step} drawing a {shape}"), 60);
                }
                if chance.below(2) == 0 && app.look("property.fill.3").is_some() {
                    app.by_id(&format!("property.fill.{}", 1 + chance.below(8)))
                        .select();
                }
                format!("a {shape}")
            }
            3..=5 => {
                app.use_it("editor.tool.ink");
                pause(60);
                if chance.below(2) == 0
                    && app.look("property.opacity").is_some()
                    && app.look("property.width").is_some()
                {
                    app.by_id("property.opacity")
                        .set_value(["30", "100", "60"][chance.below(3) as usize]);
                    app.press_enter_in("property.opacity");
                    app.by_id("property.width")
                        .set_value(["0.5", "3", "14"][chance.below(3) as usize]);
                    app.press_enter_in("property.width");
                }
                let mut at = spot(&mut chance);
                app.come_to_front();
                move_to(at.0, at.1);
                {
                    let _held = HeldButton::press();
                    let count = 20 + chance.below(120);
                    let mut turn = chance.part() * 6.0;
                    for _ in 0..count {
                        turn += chance.part() - 0.45;
                        at = (
                            (at.0 + (turn.cos() * 14.0) as i32)
                                .clamp(board.left + 4, board.right - 4),
                            (at.1 + (turn.sin() * 14.0) as i32)
                                .clamp(board.top + 4, board.bottom - 4),
                        );
                        move_to(at.0, at.1);
                        if chance.below(3) == 0 {
                            pause(3);
                        }
                    }
                    watch.look(&app, &format!("{step} drawing a line"), 60);
                }
                "a line by hand".into()
            }
            6 => {
                app.use_it("editor.tool.highlight");
                drag(&app, spot(&mut chance), spot(&mut chance));
                "a highlight".into()
            }
            7..=9 => {
                app.use_it("editor.tool.text");
                click_at(&app, spot(&mut chance));
                pause(60);
                app.write(
                    [
                        "Mario Rossi, 12,50 € ",
                        "àèìòù AV To fi ",
                        "one two three four five six seven eight nine ten eleven twelve ",
                    ][chance.below(3) as usize],
                );
                for _ in 0..chance.below(6) {
                    app.press(
                        [VK_LEFT, VK_BACK, VK_RETURN, VK_HOME, VK_X, VK_SPACE]
                            [chance.below(6) as usize],
                    );
                    watch.look(&app, &format!("{step} a key in a text"), 40);
                }
                if chance.below(2) == 0 {
                    app.press_with(&[VK_CONTROL, VK_SHIFT], VK_LEFT);
                }
                if chance.below(3) == 0 {
                    app.write("😀");
                }
                "a text".into()
            }
            10 | 11 => {
                app.press(VK_ESCAPE);
                "Escape".into()
            }
            12 => {
                app.press_with(&CTRL, VK_Z);
                "undo".into()
            }
            13 => {
                app.press_with(&CTRL, VK_Y);
                "redo".into()
            }
            14 => {
                app.press_with(&CTRL, VK_A);
                "all".into()
            }
            15 | 16 => {
                let (a, b) = (spot(&mut chance), spot(&mut chance));
                app.come_to_front();
                move_to(a.0, a.1);
                {
                    let _held = HeldButton::press();
                    for part in 1..=8 {
                        move_to(a.0 + (b.0 - a.0) * part / 8, a.1 + (b.1 - a.1) * part / 8);
                        pause(5);
                    }
                    watch.look(&app, &format!("{step} a drag"), 60);
                    if chance.below(3) == 0 {
                        app.lose_device();
                        watch.look(&app, &format!("{step} another device in a drag"), 100);
                    }
                }
                "a drag".into()
            }
            17 => {
                app.wheel(&app.by_id(BOARD), if chance.below(2) == 0 { 1 } else { -1 });
                "the wheel".into()
            }
            18 => {
                app.press_with(
                    &CTRL,
                    [VK_ADD, VK_SUBTRACT, VK_1, VK_0][chance.below(4) as usize],
                );
                "a zoom".into()
            }
            19 => {
                app.press(VK_DELETE);
                "Delete".into()
            }
            20 => {
                app.press_with(&CTRL, VK_D);
                "a copy".into()
            }
            21 => {
                for _ in 0..1 + chance.below(4) {
                    app.press([VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN][chance.below(4) as usize]);
                }
                "arrows".into()
            }
            22 => {
                app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
                "a turn".into()
            }
            23 | 24 => {
                app.come_to_front();
                let at = [
                    (board.right - 4, (board.top + board.bottom) / 2),
                    ((board.left + board.right) / 2, board.bottom - 4),
                    (board.left - 60, board.top + 90),
                    (board.right + 100, board.top + 200),
                    spot(&mut chance),
                ][chance.below(5) as usize];
                move_to(at.0, at.1);
                "the pointer elsewhere".into()
            }
            _ => {
                let (width, height) = (
                    [1500, 1180, 860, 720][chance.below(4) as usize],
                    [980, 760][chance.below(2) as usize],
                );
                let _ =
                    unsafe { SetWindowPos(app.window, None, 0, 0, width, height, SWP_NOZORDER) };
                "another size".into()
            }
        };
        said.push(what.clone());
        watch.look(
            &app,
            &format!(
                "{step} {what} (before it {:?})",
                said.iter().rev().skip(1).take(3).collect::<Vec<_>>()
            ),
            120,
        );
        if step % 6 == 5 {
            watch.look_around(&app, &format!("{step} {what}"));
        }
    }
    println!(
        "{}: {} compared, {} different, {} left behind; {}",
        watch.name,
        watch.compared,
        watch.different,
        watch.late,
        drawings_said()
    );
    let answer = (watch.compared, watch.different, watch.late);
    away(app);
    answer
}

fn sessions(scales: &[u32], seeds: std::ops::Range<u64>, steps: usize) {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let marked = folder.add("marked.pdf", &marked(0));
    let lease = folder.add("Lease agreement.pdf", &lease(4));
    for scale in scales {
        screen.set_scale(*scale);
        for seed in seeds.clone() {
            let file = if seed % 2 == 0 { &marked } else { &lease };
            random_session(
                &desktop,
                file,
                seed * 31 + u64::from(*scale),
                steps,
                format!("s{scale}-{seed}"),
            );
        }
    }
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn y1_random_sessions_at_100() {
    sessions(&[100], 1..8, 60);
}

#[test]
#[ignore = "needs a desktop"]
fn y2_random_sessions_at_other_scales() {
    sessions(&[125, 150, 175], 11..14, 60);
}

/// The same with one of the parts left out: it has to be seen.
#[test]
#[ignore = "needs a desktop"]
fn y3_with_a_mistake() {
    // SAFETY: this test is alone.
    unsafe { std::env::set_var("PDFAPP_R69_FAULT", "1") };
    sessions(&[100], 1..2, 25);
    unsafe { std::env::remove_var("PDFAPP_R69_FAULT") };
}

/// A text of many letters and a line of many points, at every key and in the middle of the line.
#[test]
#[ignore = "needs a desktop"]
fn y4_long_texts_and_long_lines() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) };
    let _ = unsafe { SetCaretBlinkTime(u32::MAX) };
    app.press_with(&CTRL, VK_1);
    quiet(&app, 400);
    let mut watch = Watch {
        name: "long".into(),
        compared: 0,
        different: 0,
        late: 0,
    };
    let field = begin(&app);
    let words = "The quick brown fox jumps over the lazy dog. ".repeat(130);
    put_all(&[(CF_UNICODETEXT.0 as u32, wide(&words))]);
    app.press_with(&CTRL, VK_V);
    crate::harness::wait("the long text", || {
        (written(&field).len() == words.len()).then_some(())
    });
    app.press_with(&CTRL, VK_HOME);
    quiet(&app, 600);
    let mut chance = Chance(77);
    for step in 0..70 {
        let (held, which): (&[VIRTUAL_KEY], VIRTUAL_KEY) = match chance.below(12) {
            0..=3 => (&[], VK_A),
            4 => (&[], VK_BACK),
            5 => (&[], VK_RETURN),
            6 => (&[], VK_DOWN),
            7 => (&[VK_SHIFT], VK_DOWN),
            8 => (&[VK_CONTROL, VK_SHIFT], VK_RIGHT),
            9 => (&CTRL, VK_Z),
            10 => (&CTRL, VK_HOME),
            _ => (&[], VK_RIGHT),
        };
        app.press_with(held, which);
        watch.look(
            &app,
            &format!("{step} the key {:#x} with {held:?}", which.0),
            60,
        );
        if step % 10 == 9 {
            watch.look_around(&app, &format!("{step} in a long text"));
        }
    }
    // What is said of the place, after the wheel: it follows later here.
    let place = |app: &App| app.by_id("editor.page.1").place().top;
    quiet(&app, 700);
    let before = place(&app);
    app.wheel(&app.by_id(BOARD), -1);
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < Duration::from_millis(900) {
        let now = place(&app);
        if seen.last().map(|(_, top)| *top) != Some(now) {
            seen.push((start.elapsed().as_millis(), now));
        }
        pause(10);
    }
    println!("the wheel in a long text: the page was said at {before}, then {seen:?}");
    // What the fonts do not have, and then something else: how long the words stay.
    app.write("😀");
    let start = Instant::now();
    while app.look("editor.warning").is_none() && start.elapsed() < Duration::from_secs(4) {
        pause(10);
    }
    println!("the warning is there after {:?}", start.elapsed());
    let start = Instant::now();
    app.press_with(&CTRL, VK_HOME);
    app.press(VK_A);
    let mut shot = false;
    while app.look("editor.warning").is_some() && start.elapsed() < Duration::from_secs(4) {
        if !shot {
            app.client().save("r-warning-late");
            shot = true;
        }
        pause(10);
    }
    println!("and is gone after {:?}", start.elapsed());
    app.press(VK_ESCAPE);
    app.press(VK_ESCAPE);
    quiet(&app, 700);
    for (strength, width) in [("40", "9"), ("100", "2")] {
        app.use_it("editor.tool.ink");
        app.by_id("property.opacity").set_value(strength);
        app.press_enter_in("property.opacity");
        app.by_id("property.width").set_value(width);
        app.press_enter_in("property.width");
        let board = app.by_id(BOARD).place();
        let middle = (
            (board.left + board.right) / 2,
            (board.top + board.bottom) / 2,
        );
        let at = |step: i32| {
            let turn = f64::from(step) * 0.09;
            let far = 150.0 + 90.0 * (turn * 0.17).sin();
            (
                (f64::from(middle.0) + turn.cos() * far) as i32,
                (f64::from(middle.1) + turn.sin() * far) as i32,
            )
        };
        app.come_to_front();
        move_to(at(0).0, at(0).1);
        {
            let _held = HeldButton::press();
            for step in 1..=2400 {
                move_to(at(step).0, at(step).1);
                if step % 4 == 0 {
                    pause(1);
                }
                if step % 300 == 0 {
                    watch.look(&app, &format!("{step} points at {strength}%"), 60);
                }
            }
        }
        watch.look(&app, &format!("a line of 2400 at {strength}%, let go"), 200);
        app.press(VK_ESCAPE);
        watch.look(&app, "Escape", 200);
        app.press_with(&CTRL, VK_Z);
        watch.look(&app, "undone", 200);
    }
    println!(
        "long: {} compared, {} different, {} left behind; {}",
        watch.compared,
        watch.different,
        watch.late,
        drawings_said()
    );
    away(app);
}

/// The sheet to sign on, and the small pages while something is drawn.
#[test]
#[ignore = "needs a desktop"]
fn y5_the_sheet_to_sign_on() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for scale in [100, 150] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        app.use_it("editor.tool.signature");
        let pad = app.by_id("dialog.pad").place();
        let mut watch = Watch {
            name: format!("pad{scale}"),
            compared: 0,
            different: 0,
            late: 0,
        };
        let middle = ((pad.left + pad.right) / 2, (pad.top + pad.bottom) / 2);
        app.come_to_front();
        for line in 0..3 {
            let at = |step: i32| {
                let turn = f64::from(step) * 0.15 + f64::from(line);
                (
                    (f64::from(middle.0) + turn.cos() * (60.0 + f64::from(step) * 0.1)) as i32,
                    (f64::from(middle.1) + turn.sin() * 50.0) as i32,
                )
            };
            move_to(at(0).0, at(0).1);
            {
                let _held = HeldButton::press();
                for step in 1..=400 {
                    move_to(at(step).0, at(step).1);
                    if step % 5 == 0 {
                        pause(1);
                    }
                    if step % 100 == 0 {
                        watch.look(&app, &format!("line {line}, {step} points"), 60);
                    }
                }
            }
            watch.look(&app, &format!("line {line} let go"), 100);
        }
        let drawn = quiet(&app, 200);
        app.use_it("dialog.undo");
        watch.look(&app, "the last line taken away", 100);
        println!(
            "pad {scale}: {} compared, {} different",
            watch.compared, watch.different
        );
        app.use_it("dialog.sign");
        app.wait_gone("dialog");
        watch.look_around(&app, "signed");
        away(app);
    }
    screen.set_scale(100);
}

/// The row of the digits, with Ctrl, on some keyboards.
#[test]
#[ignore = "needs a desktop"]
fn y6_digits_with_ctrl() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for (name, code) in [
        ("fr", w!("0000040c")),
        ("it", w!("00000410")),
        ("de", w!("00000407")),
    ] {
        let app = editing(&desktop, &file);
        println!("{name}: changed {}", use_keyboard(&app, code));
        let layout = unsafe { LoadKeyboardLayoutW(code, KLF_NOTELLSHELL) }.unwrap();
        let writes: Vec<char> = (0x30..=0x39u32)
            .filter_map(|which| {
                char::from_u32(
                    unsafe { MapVirtualKeyExW(which, MAPVK_VK_TO_CHAR, Some(layout)) } & 0xFFFF,
                )
            })
            .collect();
        let zoom = || {
            pause(250);
            app.by_id("editor.zoom").name()
        };
        let mut line = Vec::new();
        for which in [VK_0, VK_1, VK_2, VK_0, VK_ADD, VK_1] {
            app.press_with(&CTRL, which);
            line.push(format!("{:#x} {}", which.0, zoom()));
        }
        app.press_with(&[VK_CONTROL, VK_SHIFT], VK_0);
        line.push(format!("shift 0 {}", zoom()));
        println!("  the keys write {writes:?}; {line:?}");
        let field = begin(&app);
        for which in [VK_0, VK_1, VK_2, VK_7] {
            app.press_with(&ALTGR, which);
        }
        pause(300);
        println!(
            "  AltGr and 0, 1, 2, 7 write {:?}, zoom {}",
            written(&field),
            zoom()
        );
        away(app);
    }
}
