//! Tries of a reviewer. They print what they find, and fail as little as they can.
#![allow(warnings, clippy::all)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pdfapp_core::Lang;
use pdfapp_desk::EngineService;
use pdfapp_testkit::{Page, PdfBuilder};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Pointer::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::ears::Heard;
use crate::editing::*;
use crate::harness::{App, Desktop, class_of, screen_shot, worker};
use crate::image::Image;
use crate::input::{HeldButton, HeldKey, key, mouse, move_to, send};
use crate::samples::{Folder, lease, report_of};
use crate::screen::{CONTRAST_THEMES, HighContrast, Screen, TextSize, Theme};
use crate::tools::args;

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const ALT: [VIRTUAL_KEY; 1] = [VK_MENU];

pub fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

pub fn places(app: &App) -> Vec<(String, (i32, i32, i32, i32))> {
    objects(app)
        .iter()
        .map(|one| {
            let RECT {
                left,
                top,
                right,
                bottom,
            } = one.place();
            (one.name(), (left, top, right - left, bottom - top))
        })
        .collect()
}

pub fn title(app: &App) -> String {
    let mut text = [0u16; 200];
    let count = unsafe { GetWindowTextW(app.window, &mut text) };
    String::from_utf16_lossy(&text[..count as usize])
}

pub fn one_rectangle(app: &App, width: f64) -> Sheet {
    let on = sheet(app, width);
    choose_shape(app, Lang::En, "rectangle");
    drag(app, on.at(100.0, 100.0), on.at(260.0, 200.0));
    wait_objects(app, 1);
    on
}

/// Whether drawing everything again changes what is there.
pub fn same(app: &App, what: &str) {
    let now = still(app);
    let _ = unsafe { RedrawWindow(Some(app.window), None, None, RDW_INVALIDATE | RDW_UPDATENOW) };
    let all = still(app);
    if now == all {
        println!("  same: {what}");
    } else {
        let count = now.count_different(&all);
        println!("  DIFFERENT: {what}, {count} pixels");
        now.save(&format!("r-part-{what}"));
        all.save(&format!("r-all-{what}"));
    }
}

pub fn engine() -> EngineService {
    EngineService::with_worker(worker(), Lang::En)
}

#[test]
#[ignore = "needs a desktop"]
fn a_number_typed_and_then_saved() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(1));
    let app = editing(&desktop, &file);
    app.press_with(&CTRL, VK_1);
    still(&app);
    one_rectangle(&app, 612.0);
    app.click(&app.by_id("property.width"));
    app.wait_for_focus("property.width");
    app.press_with(&CTRL, VK_A);
    app.write("12");
    still(&app);
    let before = folder.names();
    app.press_with(&CTRL, VK_S);
    app.by_id("result.title");
    still(&app);
    println!(
        "after the saving: title {:?}, field {:?}",
        title(&app),
        app.by_id("property.width").value()
    );
    app.shot("r-typed-saved");
    let saved = folder.new_since(&before).remove(0);
    app.use_it("result.close");
    app.wait_gone("result.title");
    app.press(VK_TAB);
    pause(300);
    still(&app);
    println!(
        "after Tab: title {:?}, field {:?}",
        title(&app),
        app.by_id("property.width").value()
    );
    app.focus(&app.by_id(BOARD));
    app.press(VK_ESCAPE);
    let seen = page_in_window(&app);
    let drawn = page_by_engine(&engine(), &saved, &seen);
    seen.save("r-typed-seen");
    drawn.save("r-typed-file");
    println!(
        "different from the saved file: {} pixels",
        seen.different_from(&drawn, 2, 40).len()
    );
    app.press_with(&CTRL, VK_S);
    app.by_id("result.title");
    app.use_it("result.close");
    app.wait_gone("result.title");
    app.focus(&objects(&app).remove(0));
    app.by_id("property.width");
    app.click(&app.by_id("property.width"));
    app.wait_for_focus("property.width");
    app.press_with(&CTRL, VK_A);
    app.write("3");
    pause(200);
    println!("typed again: title {:?}", title(&app));
    app.press_with(&ALT, VK_F4);
    pause(1500);
    let asks = unsafe { IsWindow(Some(app.window)) }.as_bool() && app.look("dialog").is_some();
    println!(
        "Alt+F4 with a number typed: asks {asks}, window there {}",
        unsafe { IsWindow(Some(app.window)) }.as_bool()
    );
    if asks {
        app.use_it("dialog.discard");
    }
    app.wait_end();
}

/// Steps with the button down, without letting go.
pub fn carry(from: (i32, i32), to: (i32, i32)) {
    for step in 1..=12 {
        let part = |a: i32, b: i32| a + (b - a) * step / 12;
        move_to(part(from.0, to.0), part(from.1, to.1));
        pause(8);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn drags_that_end_badly() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(12));
    let app = editing(&desktop, &file);
    let on = one_rectangle(&app, 612.0);
    let start = on.at(180.0, 100.0);
    println!("at first {:?}", places(&app));
    // Out of the window, and let go there.
    app.come_to_front();
    move_to(start.0, start.1);
    {
        let _held = HeldButton::press();
        carry(start, (1700, start.1 + 60));
    }
    pause(300);
    println!(
        "let go outside, to the right {:?} title {:?}",
        places(&app),
        title(&app)
    );
    app.shot("r-outside");
    app.press_with(&CTRL, VK_Z);
    pause(300);
    println!("undone {:?}", places(&app));
    // Another window comes.
    move_to(start.0, start.1);
    let mut other = None;
    {
        let _held = HeldButton::press();
        carry(start, (start.0 + 100, start.1 + 60));
        println!("in the middle {:?}", places(&app));
        other = std::process::Command::new("winver.exe").spawn().ok();
        pause(1500);
        println!(
            "in front there is {:?}",
            class_of(unsafe { GetForegroundWindow() })
        );
        println!("another window came {:?}", places(&app));
        carry((start.0 + 100, start.1 + 60), (start.0 + 150, start.1 + 90));
    }
    if let Some(mut other) = other {
        let _ = other.kill();
        let _ = other.wait();
    }
    app.come_to_front();
    pause(300);
    println!("after it {:?}", places(&app));
    // Made small in the middle.
    move_to(start.0, start.1);
    {
        let _held = HeldButton::press();
        carry(start, (start.0 + 100, start.1 + 60));
        let _ = unsafe { ShowWindow(app.window, SW_MINIMIZE) };
        pause(300);
        let _ = unsafe { ShowWindow(app.window, SW_RESTORE) };
        pause(500);
        carry((start.0 + 100, start.1 + 60), (start.0 + 150, start.1 + 90));
        println!("small and back, button still down {:?}", places(&app));
    }
    app.come_to_front();
    println!("after {:?}", places(&app));
    same(&app, "small-and-back");
    // The other button in the middle.
    move_to(start.0, start.1);
    {
        let _held = HeldButton::press();
        carry(start, (start.0 + 100, start.1 + 60));
        send(&[
            mouse(0, 0, 0, MOUSEEVENTF_RIGHTDOWN),
            mouse(0, 0, 0, MOUSEEVENTF_RIGHTUP),
        ]);
        pause(500);
        println!(
            "right button in a drag: a menu {:?}",
            app.window_of_class("#32768").is_some()
        );
        screen_shot("r-right-in-drag");
    }
    pause(300);
    println!(
        "after the right button: menu {:?}, {:?}",
        app.window_of_class("#32768").is_some(),
        places(&app)
    );
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(300);
    // The wheel in the middle.
    println!(
        "before the wheel {:?} selected {:?}",
        places(&app),
        objects(&app)[0].is_selected()
    );
    move_to(start.0, start.1);
    {
        let _held = HeldButton::press();
        carry(start, (start.0 + 20, start.1 + 120));
        send(&[mouse(0, 0, -240, MOUSEEVENTF_WHEEL)]);
        pause(500);
        app.shot("r-wheel-in-drag");
    }
    pause(400);
    println!(
        "wheel in a drag, the pointer at {:?}: {:?}",
        (start.0 + 20, start.1 + 120),
        places(&app)
    );
    app.press_with(&CTRL, VK_Z);
    pause(300);
    println!("title at the end {:?}", title(&app));
    // A double click, and three.
    app.press_with(&CTRL, VK_1);
    still(&app);
    let on = sheet(&app, 612.0);
    for times in [2, 3] {
        move_to(on.at(180.0, 100.0).0, on.at(180.0, 100.0).1);
        for _ in 0..times {
            drop(HeldButton::press());
        }
        pause(300);
        println!(
            "{times} clicks on it {:?} selected {}",
            places(&app),
            objects(&app)[0].is_selected()
        );
    }
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn parts_and_all_of_it() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    for scale in [100, 150, 175, 200] {
        screen.set_scale(scale);
        let start = Instant::now();
        let app = editing(&desktop, &file);
        let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1700, 1000, SWP_NOZORDER) };
        app.press_with(&CTRL, VK_1);
        still(&app);
        let on = sheet(&app, 612.0);
        for (shape, a, b) in [
            ("rectangle", (80.0, 100.0), (200.0, 180.0)),
            ("ellipse", (260.0, 120.0), (400.0, 230.0)),
            ("arrow", (100.0, 300.0), (380.0, 420.0)),
        ] {
            let count = objects(&app).len();
            choose_shape(&app, Lang::En, shape);
            drag(&app, on.at(a.0, a.1), on.at(b.0, b.1));
            wait_objects(&app, count + 1);
        }
        same(&app, &format!("{scale}-made"));
        // Its end.
        let hold = |what: &str, from: (f64, f64), to: (f64, f64), then: &dyn Fn()| {
            app.come_to_front();
            let (from, to) = (on.at(from.0, from.1), on.at(to.0, to.1));
            move_to(from.0, from.1);
            {
                let _held = HeldButton::press();
                carry(from, to);
                then();
                same(&app, &format!("{scale}-{what}-held"));
            }
            same(&app, &format!("{scale}-{what}"));
        };
        hold("end-of-arrow", (380.0, 420.0), (300.0, 500.0), &|| {});
        // Aligned with the first one: with a guide.
        hold(
            "moved-to-a-guide",
            (260.0 + 70.0, 120.0),
            (260.0 + 70.0, 101.0),
            &|| {},
        );
        hold("moved-away", (330.0, 101.0), (410.0, 333.0), &|| {});
        hold("lost-device", (410.0, 333.0), (330.0, 211.0), &|| {
            app.lose_device();
        });
        app.press_with(&CTRL, VK_A);
        hold("all-moved", (140.0, 100.0), (170.0, 160.0), &|| {});
        app.press(VK_ESCAPE);
        app.press_with(&CTRL, VK_Z);
        still(&app);
        // Its rotation, which is above it.
        let one = objects(&app).remove(0);
        app.focus(&one);
        still(&app);
        app.shot(&format!("r-scale-{scale}"));
        app.press_with(&ALT, VK_RIGHT);
        app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
        same(&app, &format!("{scale}-turned"));
        app.press_with(&CTRL, VK_RIGHT);
        same(&app, &format!("{scale}-grown"));
        // The bars under the pointer.
        app.press_with(&CTRL, VK_ADD);
        app.press_with(&CTRL, VK_ADD);
        app.press_with(&CTRL, VK_ADD);
        still(&app);
        let board = app.by_id(BOARD).place();
        move_to(board.right - 4, (board.top + board.bottom) / 2);
        still(&app);
        move_to((board.left + board.right) / 2, board.bottom - 4);
        still(&app);
        move_to((board.left + board.right) / 2, board.top + 60);
        same(&app, &format!("{scale}-bars"));
        // Quickly larger and smaller.
        for step in 0..40 {
            let by = (step * 37) % 300;
            let _ = unsafe {
                SetWindowPos(
                    app.window,
                    None,
                    0,
                    0,
                    1300 + by,
                    800 + by / 2,
                    SWP_NOZORDER,
                )
            };
        }
        same(&app, &format!("{scale}-resized"));
        let _ = unsafe { ShowWindow(app.window, SW_MAXIMIZE) };
        same(&app, &format!("{scale}-maximised"));
        let _ = unsafe { ShowWindow(app.window, SW_RESTORE) };
        same(&app, &format!("{scale}-restored"));
        if scale == 100 {
            // To another scale while it is open.
            for other in [150, 125, 100] {
                screen.set_scale(other);
                pause(700);
                println!("  dpi {} places {:?}", app.dpi(), places(&app));
                same(&app, &format!("changed-to-{other}"));
                app.shot(&format!("r-changed-to-{other}"));
            }
        }
        println!("scale {scale}: {:?}", start.elapsed());
        app.close_without_saving();
    }
    screen.set_scale(100);
}

/// Turned, cut, with a field to fill and what other programs tint.
pub fn difficult(rotation: i32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 100 100]";
    let tint = |pdf: &mut PdfBuilder, color: &str, blend: &str| {
        pdf.stream(
            &format!("{form} /Resources << /ExtGState << /M << /BM /{blend} /ca 0.6 >> >> >>"),
            format!("/M gs {color} rg 0 0 100 100 re f").as_bytes(),
        )
    };
    let green = tint(&mut pdf, "0.4 1 0.4", "Multiply");
    let pink = tint(&mut pdf, "1 0.5 0.8", "Multiply");
    let field = pdf.stream(
        form,
        b"0.85 0.9 1 rg 0 0 100 100 re f 0 0 0.6 RG 4 w 2 2 96 96 re S",
    );
    let mark = |pdf: &mut PdfBuilder, what: &str, look: usize, place: &str| {
        pdf.object(format!(
            "<< /Type /Annot {what} /Rect [{place}] /F 4 /AP << /N {look} 0 R >> >>"
        ))
    };
    let marks = [
        mark(&mut pdf, "/Subtype /Highlight", green, "60 60 200 110"),
        mark(&mut pdf, "/Subtype /Highlight", pink, "150 80 300 130"),
        mark(
            &mut pdf,
            "/Subtype /Widget /FT /Tx /T (name) /V (x)",
            field,
            "200 150 320 180",
        ),
    ];
    let list = marks.map(|number| format!("{number} 0 R")).join(" ");
    let cut = if rotation == 0 {
        "31.5 22.25 351 262"
    } else {
        "30 20 350 260"
    };
    let page = Page::new("1")
        .size(420, 300)
        .rotate(rotation)
        .entry(&format!("/CropBox [{cut}] /Annots [{list}]"))
        .draw("0.8 0.9 1 rg 20 20 120 80 re f 1 0.9 0.6 rg 100 140 200 60 re f 0 g")
        .draw("BT /F1 20 Tf 60 80 Td (Signed on the first of May) Tj ET");
    pdf.catalog(&format!("/AcroForm << /Fields [{} 0 R] >>", marks[2]))
        .page(page)
        .build()
}

#[test]
#[ignore = "needs a desktop"]
fn seen_and_saved_in_my_way() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    for (rotation, scale) in [(270, 125), (0, 150), (180, 200), (90, 100)] {
        screen.set_scale(scale);
        let folder = Folder::new();
        let file = folder.add("difficult.pdf", &difficult(rotation));
        let app = editing(&desktop, &file);
        let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1850, 1010, SWP_NOZORDER) };
        app.press_with(&CTRL, VK_1);
        still(&app);
        let (width, height) = match rotation {
            0 => (319.5, 239.75),
            180 => (320.0, 240.0),
            _ => (240.0, 320.0),
        };
        let on = sheet(&app, width);
        let made = [
            (
                "rectangle",
                (0.1, 0.15),
                (0.5, 0.5),
                "0,5",
                "35",
                Some("property.fill.6"),
                3,
            ),
            (
                "ellipse",
                (0.45, 0.3),
                (0.95, 0.8),
                "10",
                "60",
                Some("property.fill.3"),
                1,
            ),
            ("line", (0.05, 0.9), (0.9, 0.12), "1.5", "100", None, 0),
            ("arrow", (0.2, 0.65), (0.75, 0.93), "9", "50", None, 0),
        ];
        for (shape, a, b, thick, opacity, fill, turns) in made {
            let count = objects(&app).len();
            choose_shape(&app, Lang::En, shape);
            let point = |at: (f64, f64)| on.at(width * at.0, height * at.1);
            drag(&app, point(a), point(b));
            wait_objects(&app, count + 1);
            app.by_id("property.width").set_value(thick);
            app.press_enter_in("property.width");
            app.by_id("property.opacity").set_value(opacity);
            app.press_enter_in("property.opacity");
            if let Some(fill) = fill {
                app.by_id(fill).select();
            }
            for _ in 0..turns {
                app.press_with(&[VK_MENU, VK_SHIFT], VK_RIGHT);
            }
        }
        app.press(VK_ESCAPE);
        still(&app);
        println!("{rotation} at {scale}: {:?}", places(&app));
        let saved = save(&app, &folder);
        let engine = engine();
        for (zoom, press) in [
            ("whole", VK_1),
            ("actual", VK_0),
            ("a", VK_ADD),
            ("b", VK_ADD),
            ("small", VK_SUBTRACT),
        ] {
            app.press_with(&CTRL, press);
            if zoom == "small" {
                for _ in 0..5 {
                    app.press_with(&CTRL, press);
                }
            }
            still(&app);
            let words = app.by_id("editor.zoom").name();
            let (page, board) = (app.by_id("editor.page.1").place(), app.by_id(BOARD).place());
            let is_whole = page.left >= board.left
                && page.right <= board.right
                && page.top >= board.top
                && page.bottom <= board.bottom;
            if !is_whole {
                println!("  {zoom} {words}: the page is larger than the window");
                continue;
            }
            let seen = page_in_window(&app);
            let drawn = page_by_engine(&engine, &saved, &seen);
            if (seen.width, seen.height) != (drawn.width, drawn.height) {
                println!(
                    "  {zoom} {words}: sizes {:?} {:?}",
                    (seen.width, seen.height),
                    (drawn.width, drawn.height)
                );
                continue;
            }
            let different = seen.different_from(&drawn, 2, 40);
            println!(
                "  {zoom} {words}: {} different of {}, exactly different {}",
                different.len(),
                seen.width * seen.height,
                seen.count_different(&drawn)
            );
            seen.save(&format!("r-same-{rotation}-{scale}-{zoom}-seen"));
            drawn.save(&format!("r-same-{rotation}-{scale}-{zoom}-saved"));
        }
        app.close();
    }
    screen.set_scale(100);
}

pub fn resources(app: &App) -> String {
    unsafe {
        let process = OpenProcess(
            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
            false,
            app.process(),
        )
        .unwrap();
        let (gdi, user) = (
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        );
        let mut handles = 0;
        let _ = GetProcessHandleCount(process, &mut handles);
        let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let _ = GetProcessMemoryInfo(process, (&raw mut memory).cast(), size);
        let _ = CloseHandle(process);
        format!(
            "gdi {gdi}, user {user}, handles {handles}, private {} MB, working {} MB",
            memory.PrivateUsage >> 20,
            memory.WorkingSetSize >> 20
        )
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_thousand_pages_and_back() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Thousand.pdf", &report_of(1000));
    let app = editing(&desktop, &file);
    println!("begun: {}", resources(&app));
    let board = app.by_id(BOARD);
    for step in 0..=100 {
        board.scroll_to_percent(f64::from(step));
        pause(60);
        if step % 25 == 0 {
            println!(
                "at {step}%: {} {}",
                app.by_id("editor.page").name(),
                resources(&app)
            );
        }
    }
    for step in (0..60).rev() {
        board.scroll_to_percent(f64::from(step) * 1.7);
        pause(30);
    }
    println!("again: {}", resources(&app));
    for round in 0..12 {
        app.use_it("back");
        app.by_id("tool.edit");
        app.settled();
        if round % 4 == 0 {
            println!("out {round}: {}", resources(&app));
        }
        app.use_it("tool.edit");
        app.by_id(BOARD);
        still(&app);
        if round % 4 == 0 {
            println!("in {round}: {}", resources(&app));
        }
    }
    app.use_it("back");
    app.by_id("tool.edit");
    pause(1000);
    println!("at the end: {}", resources(&app));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn what_a_screen_reader_gets() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(12));
    for scale in [100, 150] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, VK_1);
        still(&app);
        let on = one_rectangle(&app, 612.0);
        still(&app);
        let tree = app.tree().join("\n");
        let _ = std::fs::write(
            format!("{}/r-tree-{scale}.txt", crate::harness::PICTURES),
            tree,
        );
        // Where the red is, and where it is said to be.
        let check = |what: &str| {
            still(&app);
            let (image, corner) = (still(&app), app.corner());
            let board = app.by_id(BOARD).place();
            let one = objects(&app).remove(0);
            let place = one.place();
            println!(
                "  {what}: said {:?}, red {:?}, off screen {}",
                (place.left, place.top, place.right, place.bottom),
                image
                    .red_box(board.left - corner.0, board.right - corner.0)
                    .map(|(a, b, c, d)| (a + corner.0, b + corner.1, c + corner.0, d + corner.1)),
                one.is_offscreen()
            );
            if !one.is_offscreen() {
                let at = POINT {
                    x: (place.left + place.right) / 2,
                    y: place.top,
                };
                let (automation, _) = app.automation();
                let found = unsafe { automation.ElementFromPoint(at) }.ok();
                println!(
                    "    at its edge there is {:?}",
                    found.map(|one| unsafe { one.CurrentAutomationId() }
                        .unwrap_or_default()
                        .to_string())
                );
            }
        };
        app.press(VK_ESCAPE);
        // The panel has a red of its own: only the pages.
        check("whole");
        app.wheel(&app.by_id(BOARD), -1);
        check("scrolled");
        app.press_with(&CTRL, VK_ADD);
        app.press_with(&CTRL, VK_ADD);
        check("larger");
        app.press_with(&CTRL, VK_1);
        still(&app);
        let ears = app.listen("editor.tool.select");
        pause(300);
        let hear = |what: &str| {
            pause(700);
            let all: Vec<Heard> = ears.heard.try_iter().collect();
            let count = |is: fn(&Heard) -> bool| all.iter().filter(|one| is(one)).count();
            println!(
                "  {what}: {} focus, {} structure, {} said; {:?}",
                count(|one| matches!(one, Heard::Focus(_))),
                count(|one| matches!(one, Heard::Structure)),
                count(|one| matches!(one, Heard::Said(_))),
                all.iter()
                    .filter(|one| !matches!(one, Heard::Structure))
                    .collect::<Vec<_>>()
            );
        };
        app.come_to_front();
        hear("nothing");
        let start = on.at(180.0, 100.0);
        move_to(start.0, start.1);
        {
            let _held = HeldButton::press();
            for _ in 0..5 {
                carry(start, (start.0 + 100, start.1 + 60));
                carry((start.0 + 100, start.1 + 60), start);
            }
            hear("sixty movements in a drag");
            carry(start, (start.0 + 100, start.1 + 60));
        }
        hear("let go");
        app.press(VK_RIGHT);
        app.press(VK_RIGHT);
        app.press(VK_RIGHT);
        hear("three arrows");
        for _ in 0..30 {
            app.wheel(&app.by_id(BOARD), -1);
            pause(20);
        }
        hear("thirty steps of the wheel");
        app.press_with(&CTRL, VK_D);
        hear("another");
        app.press(VK_TAB);
        hear("the next");
        app.press(VK_DELETE);
        hear("deleted");
        println!(
            "  now on {:?}",
            app.focused().map(|one| (one.id(), one.name()))
        );
        for one in objects(&app) {
            println!(
                "  {:?} help {:?} set {:?}",
                one.name(),
                one.help(),
                one.place_in_set()
            );
        }
        drop(ears);
        app.close_without_saving();
    }
    screen.set_scale(100);
}

fn walk(app: &App, lang: Lang, name: &str) {
    edit(app);
    app.shot(&format!("r-{name}-1"));
    if app.look("editor.shapes").is_some() {
        choose_shape(app, lang, "arrow");
        app.shot(&format!("r-{name}-2-arrow"));
        app.press(VK_ESCAPE);
        choose_shape(app, lang, "rectangle");
    }
    if app.look("property.do.Insert").is_none() {
        app.use_it("editor.show-panel");
    }
    app.use_it("property.do.Insert");
    still(app);
    app.shot(&format!("r-{name}-3-panel"));
    if app.look("editor.show-sheets").is_some() {
        app.use_it("editor.show-sheets");
        still(app);
        app.shot(&format!("r-{name}-4-sheets"));
        app.use_it("editor.show-sheets");
    }
    app.ask_to_close();
    app.by_id("dialog");
    app.shot(&format!("r-{name}-5-question"));
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.press(VK_F1);
    app.by_id("dialog");
    app.shot(&format!("r-{name}-6-keys"));
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.press_with(&CTRL, VK_S);
    app.by_id("result.title");
    app.shot(&format!("r-{name}-7-saved"));
}

pub fn in_lang<'a>(desktop: &'a Desktop, file: &Path, lang: Lang) -> App<'a> {
    let app = desktop.open(vec!["--lang".into(), lang.code().into(), file.into()]);
    app.wait_files(1);
    app
}

#[test]
#[ignore = "needs a desktop"]
fn looks() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add(
        "Contratto di locazione di via Garibaldi 12 (copia firmata).pdf",
        &lease(6),
    );
    {
        let _theme = Theme::dark();
        let _larger = TextSize::percent(225);
        for small in [true, false] {
            let app = in_lang(&desktop, &file, Lang::It);
            if small {
                app.make_smallest();
            }
            walk(
                &app,
                Lang::It,
                if small { "text225-small" } else { "text225" },
            );
            app.close();
        }
    }
    {
        let _theme = Theme::light();
        let app = in_lang(&desktop, &file, Lang::It);
        app.make_smallest();
        walk(&app, Lang::It, "small");
        app.close();
        let _contrast = HighContrast::on();
        for theme in CONTRAST_THEMES {
            if !["desert", "night-sky"].contains(&theme.name) {
                continue;
            }
            theme.apply();
            let app = in_lang(&desktop, &file, Lang::En);
            walk(&app, Lang::En, theme.name);
            app.close();
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
#[ignore = "needs a desktop"]
fn axe_in_other_looks() {
    let desktop = Desktop::take();
    let audit = crate::audit::Audit::new();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(6));
    for (theme, small) in [("dark", true), ("light", true), ("dark", false)] {
        let _theme = Theme::named(theme);
        let app = in_lang(&desktop, &file, Lang::It);
        if small {
            app.make_smallest();
        }
        let name = |what: &str| format!("r-{theme}-{small}-{what}");
        edit(&app);
        app.settled();
        audit.look(&app, &name("start"));
        choose_shape(&app, Lang::It, "rectangle");
        if app.look("property.do.Insert").is_none() {
            app.use_it("editor.show-panel");
        }
        app.use_it("property.do.Insert");
        still(&app);
        audit.look(&app, &name("panel"));
        if app.look("editor.show-sheets").is_some() {
            app.use_it("editor.show-sheets");
            still(&app);
            audit.look(&app, &name("sheets"));
        }
        app.use_it("editor.page");
        app.wait_for_focus("editor.page-number");
        audit.look(&app, &name("number"));
        app.press(VK_ESCAPE);
        app.ask_to_close();
        app.by_id("dialog");
        audit.look(&app, &name("question"));
        app.use_it("dialog.discard");
        app.wait_end();
    }
    println!(
        "{}",
        std::fs::read_to_string(format!("{}/axe.txt", crate::harness::PICTURES))
            .unwrap_or_default()
    );
}

#[test]
#[ignore = "needs a desktop"]
fn the_end_of_windows_and_other_files() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let other = folder.add("Another.pdf", &lease(2));
    let app = editing(&desktop, &file);
    one_rectangle(&app, 612.0);
    app.start_again(&[&other]);
    pause(500);
    println!(
        "another file: {:?} toast {:?}, in front {}",
        title(&app),
        app.look("desk.toast").map(|one| one.name()),
        app.has_front()
    );
    app.shot("r-another-file");
    let ask = |message: u32, ends: usize| unsafe {
        let mut result = 0;
        let sent = SendMessageTimeoutW(
            app.window,
            message,
            WPARAM(ends),
            LPARAM(0),
            SMTO_NORMAL,
            8000,
            Some(&mut result),
        );
        (sent != LRESULT(0), result)
    };
    println!("may Windows end? {:?}", ask(WM_QUERYENDSESSION, 0));
    pause(300);
    println!("a question {:?}", app.look("dialog").map(|one| one.name()));
    println!("it does not {:?}", ask(WM_ENDSESSION, 0));
    app.use_it("dialog.cancel");
    app.wait_gone("dialog");
    println!("things {:?}, takes files again:", places(&app));
    println!("may Windows end? {:?}", ask(WM_QUERYENDSESSION, 0));
    let start = Instant::now();
    println!(
        "it does {:?} in {:?}",
        ask(WM_ENDSESSION, 1),
        start.elapsed()
    );
    pause(500);
    println!(
        "the window is there {}",
        unsafe { IsWindow(Some(app.window)) }.as_bool()
    );
    drop(app);

    // The file goes, and then it is to be saved.
    let app = editing(&desktop, &file);
    one_rectangle(&app, 612.0);
    std::fs::rename(&file, folder.path().join("gone.pdf")).unwrap();
    app.ask_to_close();
    app.by_id("dialog");
    app.shot("r-gone-question");
    println!("can be saved {}", app.by_id("dialog.save").is_enabled());
    if app.by_id("dialog.save").is_enabled() {
        app.use_it("dialog.save");
        pause(3000);
        println!(
            "after the saving that fails: window {}, dialog {}, title {:?}, result {:?}",
            unsafe { IsWindow(Some(app.window)) }.as_bool(),
            app.look("dialog").is_some(),
            title(&app),
            app.look("result.title").map(|one| one.name())
        );
        app.shot("r-gone-failed");
        println!("focus {:?}", app.focused().map(|one| one.id()));
        std::fs::rename(folder.path().join("gone.pdf"), &file).unwrap();
        pause(500);
    } else {
        app.use_it("dialog.cancel");
    }
    drop(app);
}

#[test]
#[ignore = "needs a desktop"]
fn keyboards_of_other_countries() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    let app = editing(&desktop, &file);
    let zoom = || {
        pause(250);
        app.by_id("editor.zoom").name()
    };
    for (name, code) in [
        ("us", w!("00000409")),
        ("it", w!("00000410")),
        ("de", w!("00000407")),
        ("fr", w!("0000040c")),
    ] {
        let layout = unsafe { LoadKeyboardLayoutW(code, KLF_ACTIVATE) };
        let Ok(layout) = layout else {
            println!("{name}: {layout:?}");
            continue;
        };
        unsafe {
            PostMessageW(
                Some(app.window),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(layout.0 as isize),
            )
        }
        .unwrap();
        pause(500);
        let thread = unsafe { GetWindowThreadProcessId(app.window, None) };
        println!(
            "{name}: {:?} wanted {:?}",
            unsafe { GetKeyboardLayout(thread) },
            layout
        );
        app.press_with(&CTRL, VK_1);
        let mut line = vec![zoom()];
        for which in [
            VK_OEM_PLUS,
            VK_OEM_MINUS,
            VK_ADD,
            VK_SUBTRACT,
            VK_0,
            VK_NUMPAD0,
            VK_1,
            VK_NUMPAD2,
            VK_1,
        ] {
            app.press_with(&CTRL, which);
            line.push(format!("{:#x} {}", which.0, zoom()));
        }
        println!("  {line:?}");
        choose_shape(&app, Lang::En, "rectangle");
        app.use_it("property.do.Insert");
        wait_objects(&app, 1);
        let before = (places(&app), zoom());
        for which in [
            VK_Q,
            VK_E,
            VK_OEM_PLUS,
            VK_OEM_3,
            VK_OEM_1,
            VK_OEM_4,
            VK_OEM_6,
            VK_OEM_102,
            VK_7,
            VK_0,
            VK_M,
            VK_A,
            VK_D,
            VK_Z,
            VK_X,
        ] {
            app.press_with(&[VK_LCONTROL, VK_RMENU], which);
            pause(120);
            if objects(&app).len() != 1
                || (places(&app), zoom()) != before
                || app.look("dialog").is_some()
            {
                println!(
                    "  AltGr+{:#x} did something: {:?} {}",
                    which.0,
                    places(&app),
                    zoom()
                );
                app.press(VK_ESCAPE);
            }
        }
        // Alone.
        for which in [VK_A, VK_D, VK_OEM_PLUS, VK_OEM_MINUS, VK_OEM_1] {
            app.press(which);
        }
        pause(200);
        println!(
            "  letters alone: {}",
            if (places(&app), zoom()) == before {
                "nothing"
            } else {
                "SOMETHING"
            }
        );
        for which in [VK_OEM_4, VK_OEM_6, VK_OEM_1, VK_OEM_PLUS] {
            app.press_with(&CTRL, which);
            pause(100);
            if (places(&app), zoom()) != before {
                println!("  Ctrl+{:#x}: {}", which.0, zoom());
                app.press_with(&CTRL, VK_1);
                pause(200);
            }
        }
        app.focus(&objects(&app).remove(0));
        app.press(VK_DELETE);
        wait_objects(&app, 0);
    }
    let us = unsafe { LoadKeyboardLayoutW(w!("00000409"), KLF_ACTIVATE) };
    println!("{us:?}");
    // Alt and a left arrow: with something selected, and with nothing.
    choose_shape(&app, Lang::En, "rectangle");
    app.use_it("property.do.Insert");
    wait_objects(&app, 1);
    println!("before {:?}", places(&app));
    app.press_with(&ALT, VK_LEFT);
    pause(300);
    println!(
        "Alt+Left with it selected: {:?} editing {}",
        places(&app),
        app.look(BOARD).is_some()
    );
    app.press(VK_ESCAPE);
    app.press_with(&ALT, VK_LEFT);
    pause(500);
    println!(
        "Alt+Left with nothing selected: editing {}",
        app.look(BOARD).is_some()
    );
    if app.look(BOARD).is_some() {
        app.use_it("back");
    }
    app.use_it("tool.edit");
    app.by_id(BOARD);
    println!("and again in: {:?}", places(&app));
    // The menu of the window.
    app.press_with(&ALT, VK_SPACE);
    pause(400);
    println!(
        "Alt+Space opens the menu of the window {}",
        app.window_of_class("#32768").is_some()
    );
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(200);
    app.close_without_saving();
}

struct Pen(HSYNTHETICPOINTERDEVICE);

impl Pen {
    fn tell(&self, at: (i32, i32), flags: POINTER_FLAGS, pen: u32) {
        let mut info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            ..Default::default()
        };
        info.Anonymous.penInfo = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerId: 0,
                pointerFlags: flags,
                ptPixelLocation: POINT { x: at.0, y: at.1 },
                ..Default::default()
            },
            penFlags: pen,
            penMask: PEN_MASK_PRESSURE,
            pressure: 500,
            ..Default::default()
        };
        if let Err(error) = unsafe { InjectSyntheticPointerInput(self.0, &[info]) } {
            println!("the pen was refused: {error}");
        }
        pause(10);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn with_a_pen() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    let app = editing(&desktop, &file);
    let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT) };
    let Ok(device) = device else {
        println!("no pen: {device:?}");
        app.close();
        return;
    };
    let pen = Pen(device);
    let on = sheet(&app, 612.0);
    choose_shape(&app, Lang::En, "rectangle");
    let (from, to) = (on.at(100.0, 100.0), on.at(260.0, 200.0));
    let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
    pen.tell(from, POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE, 0);
    pen.tell(from, touching | POINTER_FLAG_DOWN, 0);
    for step in 1..=10 {
        let part = |a: i32, b: i32| a + (b - a) * step / 10;
        pen.tell(
            (part(from.0, to.0), part(from.1, to.1)),
            touching | POINTER_FLAG_UPDATE,
            0,
        );
    }
    pen.tell(to, POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0);
    pause(400);
    println!("drawn with a pen {:?}", places(&app));
    // Taken by its edge at once.
    let (from, to) = (on.at(180.0, 100.0), on.at(200.0, 160.0));
    pen.tell(from, touching | POINTER_FLAG_DOWN, 0);
    for step in 1..=10 {
        let part = |a: i32, b: i32| a + (b - a) * step / 10;
        pen.tell(
            (part(from.0, to.0), part(from.1, to.1)),
            touching | POINTER_FLAG_UPDATE,
            0,
        );
    }
    pen.tell(to, POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0);
    pause(400);
    println!("moved with a pen {:?}", places(&app));
    // Its other button.
    let at = on.at(300.0, 300.0);
    let second = touching | POINTER_FLAG_SECONDBUTTON;
    pen.tell(
        at,
        POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
        PEN_FLAG_BARREL,
    );
    pen.tell(at, second | POINTER_FLAG_DOWN, PEN_FLAG_BARREL);
    pause(200);
    println!(
        "a menu with the button down {}",
        app.window_of_class("#32768").is_some()
    );
    pen.tell(at, POINTER_FLAG_INRANGE | POINTER_FLAG_UP, PEN_FLAG_BARREL);
    pause(400);
    println!(
        "a menu with the button up {}",
        app.window_of_class("#32768").is_some()
    );
    screen_shot("r-pen-menu");
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(400);
    println!(
        "after Escape a second menu {}",
        app.window_of_class("#32768").is_some()
    );
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(200);
    pen.tell((0, 0), POINTER_FLAG_UPDATE, 0);
    println!("at the end {:?}", places(&app));
    app.close_without_saving();
}

/// A window at the right of the screen, as Windows puts it there, with a larger page.
#[test]
#[ignore = "needs a desktop"]
fn dragged_to_the_edge_of_the_screen() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    // The border that is not seen goes out of the screen, as Windows does.
    let border = 8;
    let _ = unsafe {
        SetWindowPos(
            app.window,
            None,
            width - 690 + border,
            0,
            690,
            height - 40,
            SWP_NOZORDER,
        )
    };
    still(&app);
    one_rectangle(&app, 612.0);
    app.press(VK_ESCAPE);
    for _ in 0..4 {
        app.press_with(&CTRL, VK_ADD);
    }
    still(&app);
    let board = app.by_id(BOARD).place();
    println!(
        "screen {width}, board {:?}, page {:?}",
        (board.left, board.right),
        app.by_id("editor.page.1").place()
    );
    app.shot("r-edge");
    app.focus(&objects(&app).remove(0));
    still(&app);
    let place = objects(&app)[0].place();
    let from = ((place.left + place.right) / 2 + 40, place.top);
    println!("it is at {place:?}");
    app.come_to_front();
    move_to(from.0, from.1);
    {
        let _held = HeldButton::press();
        carry(from, (from.0 - 60, from.1 + 40));
        carry((from.0 - 60, from.1 + 40), (width - 1, from.1 + 40));
        pause(1500);
        app.shot("r-edge-held");
    }
    pause(400);
    println!(
        "after a second and a half at the edge the page is at {:?}",
        app.by_id("editor.page.1").place()
    );
    app.close_without_saving();
}
