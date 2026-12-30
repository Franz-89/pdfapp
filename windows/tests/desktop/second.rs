//! The last tries of a reviewer.
#![allow(warnings, clippy::all)]

use std::time::Duration;

use pdfapp_core::Lang;
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::editing::*;
use crate::harness::{App, Desktop, class_of};
use crate::input::{HeldButton, HeldKey, key, move_to, send};
use crate::review::*;
use crate::samples::{Folder, lease, report_of};
use crate::screen::{CONTRAST_THEMES, HighContrast, Screen, Theme};
use crate::tools::args;

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const ALT: [VIRTUAL_KEY; 1] = [VK_MENU];

fn escape() {
    send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
    pause(300);
}

#[test]
#[ignore = "needs a desktop"]
fn second_alt_and_space() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = desktop.open(args(std::slice::from_ref(&file)));
    app.resize(1000, 700);
    app.wait_files(1);
    let menu = |what: &str| {
        pause(1200);
        app.press_with(&ALT, VK_SPACE);
        pause(700);
        println!(
            "{what}: Alt+Space opens the menu of the window: {}",
            app.window_of_class("#32768").is_some()
        );
        escape();
        escape();
    };
    menu("the tools");
    edit(&app);
    app.focus(&app.by_id(BOARD));
    menu("the editor, nothing selected");
    one_rectangle(&app, 612.0);
    menu("the editor, something selected");
    println!("editing {} {:?}", app.look(BOARD).is_some(), places(&app));
    if app.look("dialog").is_some() {
        app.use_it("dialog.discard");
        app.wait_end();
    } else {
        app.close_without_saving();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn second_real_moves() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(6));
    for scale in [125, 100, 150, 175] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1700, 960, SWP_NOZORDER) };
        app.press_with(&CTRL, VK_1);
        still(&app);
        let on = sheet(&app, 612.0);
        for (shape, a, b) in [
            ("rectangle", (80.0, 100.0), (200.0, 180.0)),
            ("ellipse", (260.0, 150.0), (400.0, 260.0)),
        ] {
            let count = objects(&app).len();
            choose_shape(&app, Lang::En, shape);
            drag(&app, on.at(a.0, a.1), on.at(b.0, b.1));
            wait_objects(&app, count + 1);
            app.by_id("property.fill.5").select();
        }
        app.press(VK_ESCAPE);
        println!("{scale}: {:?}", places(&app));
        let hold = |what: &str, from: (f64, f64), to: (f64, f64), then: &dyn Fn()| {
            app.come_to_front();
            let (from, to) = (on.at(from.0, from.1), on.at(to.0, to.1));
            move_to(from.0, from.1);
            {
                let _held = HeldButton::press();
                carry(from, to);
                then();
                same(&app, &format!("m{scale}-{what}-held"));
                if scale == 125 {
                    app.shot(&format!("s-{what}"));
                }
            }
            same(&app, &format!("m{scale}-{what}"));
            println!("  after {what}: {:?}", places(&app));
        };
        // Its top in line with that of the other: inside, away from every handle.
        hold("guide", (330.0, 215.0), (330.0, 166.0), &|| {});
        hold("away", (300.0, 160.0), (330.0, 400.0), &|| {});
        hold("lost", (110.0, 150.0), (240.0, 330.0), &|| {
            app.lose_device()
        });
        hold("escape", (240.0, 350.0), (330.0, 500.0), &|| {
            send(&[key(VK_ESCAPE, 0, false), key(VK_ESCAPE, 0, true)]);
            pause(200);
            carry(on.at(330.0, 500.0), on.at(200.0, 500.0));
        });
        app.press_with(&CTRL, VK_A);
        hold("both", (240.0, 350.0), (260.0, 420.0), &|| {});
        app.press(VK_ESCAPE);
        // Out below: the pages scroll.
        let board = app.by_id(BOARD).place();
        let from = on.at(260.0, 440.0);
        move_to(from.0, from.1);
        {
            let _held = HeldButton::press();
            carry(from, (from.0, board.bottom + 20));
            pause(1500);
            same(&app, &format!("m{scale}-below-held"));
        }
        same(&app, &format!("m{scale}-below"));
        println!(
            "  after below: {:?} {:?}",
            app.by_id("editor.page").name(),
            places(&app)
        );
        if app.look("dialog").is_some() {
            println!("  A DIALOG");
        }
        app.close_without_saving();
    }
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn second_moves_that_end_badly() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(6));
    let app = editing(&desktop, &file);
    let on = one_rectangle(&app, 612.0);
    app.by_id("property.fill.5").select();
    let start = on.at(150.0, 170.0);
    let far = (start.0 + 90, start.1 + 70);
    println!("at first {:?}", places(&app));
    let bad = |what: &str, does: &dyn Fn()| {
        app.come_to_front();
        move_to(start.0, start.1);
        {
            let _held = HeldButton::press();
            carry(start, far);
            does();
            carry(far, (far.0 + 60, far.1 + 60));
        }
        pause(300);
        app.come_to_front();
        pause(200);
        println!("{what}: {:?} title {:?}", places(&app), title(&app));
        same(&app, &format!("bad-{}", what.replace(' ', "-")));
    };
    bad("another window", &|| {
        let mut other = std::process::Command::new("winver.exe").spawn().unwrap();
        pause(1500);
        println!(
            "  in front {:?}",
            class_of(unsafe { GetForegroundWindow() })
        );
        let _ = other.kill();
        let _ = other.wait();
        pause(300);
    });
    bad("made small", &|| {
        let _ = unsafe { ShowWindow(app.window, SW_MINIMIZE) };
        pause(300);
        let _ = unsafe { ShowWindow(app.window, SW_RESTORE) };
        pause(500);
    });
    bad("closed", &|| {
        app.ask_to_close();
        pause(700);
        println!("  a dialog {}", app.look("dialog").is_some());
    });
    if app.look("dialog").is_some() {
        app.use_it("dialog.cancel");
        app.wait_gone("dialog");
    }
    println!("after the question {:?}", places(&app));
    // To the left, out of everything.
    move_to(start.0, start.1);
    {
        let _held = HeldButton::press();
        carry(start, (0, start.1));
        pause(300);
    }
    pause(300);
    println!("let go at the left edge of the screen {:?}", places(&app));
    app.press_with(&CTRL, VK_Z);
    pause(300);
    println!("undone {:?}", places(&app));
    // The shape of the pointer after something was drawn, with the hand still.
    let shape = || {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut info) }.unwrap();
        for (name, id) in [
            ("arrow", IDC_ARROW),
            ("cross", IDC_CROSS),
            ("move", IDC_SIZEALL),
            ("nwse", IDC_SIZENWSE),
            ("hand", IDC_HAND),
        ] {
            if unsafe { LoadCursorW(None, id) }.unwrap() == info.hCursor {
                return name;
            }
        }
        "another"
    };
    choose_shape(&app, Lang::En, "ellipse");
    drag(&app, on.at(300.0, 300.0), on.at(400.0, 380.0));
    pause(300);
    let before = shape();
    let at = on.at(400.0, 380.0);
    move_to(at.0 + 1, at.1);
    pause(200);
    println!(
        "pointer after drawing {before}, after a movement {}",
        shape()
    );
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn second_seen_and_saved() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    for (rotation, scale) in [(180, 175), (90, 100), (270, 150)] {
        screen.set_scale(scale);
        let folder = Folder::new();
        let file = folder.add("difficult.pdf", &difficult(rotation));
        let app = editing(&desktop, &file);
        let _ = unsafe { SetWindowPos(app.window, None, 0, 0, 1850, 1010, SWP_NOZORDER) };
        app.press_with(&CTRL, VK_1);
        still(&app);
        let (width, height) = if rotation == 180 {
            (320.0, 240.0)
        } else {
            (240.0, 320.0)
        };
        let on = sheet(&app, width);
        for (shape, a, b, thick, opacity, fill, turns) in [
            (
                "rectangle",
                (0.1, 0.15),
                (0.5, 0.5),
                "0.5",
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
            ("arrow", (0.2, 0.65), (0.75, 0.93), "9", "50", None, 0),
        ] {
            let count = objects(&app).len();
            choose_shape(&app, Lang::En, shape);
            let point = |at: (f64, f64)| on.at(width * at.0, height * at.1);
            drag(&app, point(a), point(b));
            wait_objects(&app, count + 1);
            if app.look("property.width").is_none() {
                app.use_it("editor.show-panel");
            }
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
        if app.look("editor.show-panel").is_some() && app.look("panel").is_some() {
            app.use_it("editor.show-panel");
        }
        app.press(VK_ESCAPE);
        let saved = save(&app, &folder);
        pause(9000);
        let engine = engine();
        let zooms = [
            ("whole", VK_1),
            ("actual", VK_0),
            ("a", VK_ADD),
            ("b", VK_ADD),
            ("c", VK_ADD),
            ("d", VK_SUBTRACT),
            ("e", VK_SUBTRACT),
            ("f", VK_SUBTRACT),
            ("g", VK_SUBTRACT),
            ("h", VK_SUBTRACT),
        ];
        for (zoom, press) in zooms {
            app.press_with(&CTRL, press);
            still(&app);
            let words = app.by_id("editor.zoom").name();
            let (page, board) = (app.by_id("editor.page.1").place(), app.by_id(BOARD).place());
            let is_whole = page.left > board.left
                && page.right < board.right
                && page.top > board.top
                && page.bottom < board.bottom;
            if !is_whole {
                println!("  {zoom} {words}: larger than the window");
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
            println!(
                "  {rotation} at {scale}, {zoom} {words}: {} different of {}",
                seen.different_from(&drawn, 2, 40).len(),
                seen.width * seen.height
            );
            seen.save(&format!("s-same-{rotation}-{scale}-{zoom}-seen"));
            drawn.save(&format!("s-same-{rotation}-{scale}-{zoom}-saved"));
        }
        app.close();
    }
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn second_contrast() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    let app = editing(&desktop, &file);
    one_rectangle(&app, 612.0);
    let _contrast = HighContrast::on();
    for theme in CONTRAST_THEMES {
        theme.apply();
        pause(700);
        still(&app);
        app.shot(&format!("s-{}", theme.name));
    }
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn second_memory() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Thousand.pdf", &report_of(1000));
    let app = desktop.open(args(std::slice::from_ref(&file)));
    app.resize(1180, 860);
    app.wait_files(1);
    println!("tools: {}", resources(&app));
    app.use_it("tool.organize");
    let pages = app.by_id("desk.pages");
    for step in 0..=100 {
        pages.scroll_to_percent(f64::from(step));
        pause(60);
    }
    println!("the pages one by one, all scrolled: {}", resources(&app));
    app.use_it("back");
    pause(500);
    println!("tools again: {}", resources(&app));
    app.close();
    let app = editing(&desktop, &file);
    let board = app.by_id(BOARD);
    for step in 0..=100 {
        board.scroll_to_percent(f64::from(step));
        pause(60);
    }
    println!("editor, all scrolled: {}", resources(&app));
    app.use_it("back");
    app.by_id("tool.compress");
    pause(3000);
    println!("tools again: {}", resources(&app));
    app.use_it("tool.compress");
    pause(3000);
    println!("another tool: {}", resources(&app));
    app.close();
}
