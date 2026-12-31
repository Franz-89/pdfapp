//! A document edited for real: with the mouse, the keys, two fingers and as a screen reader does.
//! What is seen is compared with the file that is saved.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pdfapp_core::{InputFile, Lang, ToolId, texts};
use pdfapp_desk::{EngineService, Service};
use pdfapp_testkit::{Page, PdfBuilder};
use pdfapp_windows::ui::palette::Color;
use windows::Win32::Foundation::{LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, ScreenToClient};
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Pointer::{
    InitializeTouchInjection, InjectSyntheticPointerInput, InjectTouchInput, POINTER_FLAG_DOWN,
    POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
    POINTER_FLAGS, POINTER_INFO, POINTER_PEN_INFO, POINTER_TOUCH_INFO, TOUCH_FEEDBACK_NONE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCaretBlinkTime, GetSystemMetrics, PEN_MASK_PRESSURE, PT_PEN, PT_TOUCH, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetCursorPos, SetWindowPos, WA_ACTIVE,
    WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_MOUSEMOVE,
};

use crate::found::Found;
use crate::harness::{App, Desktop, wait, worker};
use crate::image::{Image, Limits};
use crate::input::{HeldButton, HeldKey, key, move_to, send};
use crate::outside::drop_files;
use crate::samples::{Folder, lease, photo};
use crate::screen::{Screen, Theme};
use crate::tools::args;

pub const BOARD: &str = "editor.board";
const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
const ZERO: VIRTUAL_KEY = VK_0;

fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

/// Chooses the tool with a click, as a person does, and waits for the pages.
pub fn edit(app: &App) {
    app.click_away("tool.edit");
    app.by_id(BOARD);
    still(app);
}

pub fn editing<'a>(desktop: &'a Desktop, file: &PathBuf) -> App<'a> {
    let app = desktop.open(args(std::slice::from_ref(file)));
    app.resize(1180, 860);
    app.wait_files(1);
    edit(&app);
    app
}

/// The window when nothing has changed for a while: the sharp pictures come a little after a change
/// of the zoom, and nobody says when. A caret that blinks is not a change: it goes from one picture to the
/// other and back.
pub fn still(app: &App) -> Image {
    const WHILE: Duration = Duration::from_millis(500);
    let mut last = app.settled();
    let mut before = None;
    let mut since = Instant::now();
    wait("nothing more to draw", || {
        let now = app.client();
        if now != last {
            let is_back = before.as_ref() == Some(&now);
            before = Some(std::mem::replace(&mut last, now));
            if !is_back {
                since = Instant::now();
            }
        }
        (since.elapsed() > WHILE).then(|| last.clone())
    })
}

/// With nobody doing anything the window is drawn only for a caret that blinks: to draw for nothing eats a
/// battery.
pub fn check_rest(app: &App, what: &str, has_caret: bool) {
    const TIME: Duration = Duration::from_secs(3);
    still(app);
    let blink = unsafe { GetCaretBlinkTime() };
    let blinks = match blink {
        0 | u32::MAX => 0,
        _ if !has_caret => 0,
        _ => TIME.as_millis() as isize / blink as isize + 1,
    };
    let count = app.drawings_in(TIME);
    println!("{what}: {count} drawings in {TIME:?}, and the caret blinks {blinks} times");
    // One for something else of Windows, such as the light that goes over a window.
    assert!(count <= blinks + 1, "{what}: {count} drawings");
}

/// The first page, in the pixels of the screen, and how many of them are in a point of it.
pub struct Sheet {
    place: RECT,
    scale: f64,
}

pub fn sheet(app: &App, width: f64) -> Sheet {
    // Also the part that is out of sight counts, and nobody says where it is: the page must be whole
    // in the window, at least across.
    let place = app.by_id("editor.page.1").place();
    Sheet {
        place,
        scale: f64::from(place.right - place.left) / width,
    }
}

impl Sheet {
    pub fn at(&self, x: f64, y: f64) -> (i32, i32) {
        (
            self.place.left + (x * self.scale).round() as i32,
            self.place.top + (y * self.scale).round() as i32,
        )
    }
}

/// Drags from a point of the screen to another, in steps as a hand does.
pub fn drag(app: &App, from: (i32, i32), to: (i32, i32)) {
    app.come_to_front();
    move_to(from.0, from.1);
    let _held = HeldButton::press();
    for step in 1..=12 {
        let part = |a: i32, b: i32| a + (b - a) * step / 12;
        move_to(part(from.0, to.0), part(from.1, to.1));
    }
}

pub fn click_at(app: &App, at: (i32, i32)) {
    app.come_to_front();
    move_to(at.0, at.1);
    drop(HeldButton::press());
}

pub fn choose_shape(app: &App, lang: Lang, shape: &str) {
    app.use_it("editor.shapes");
    app.pick(texts::get(lang, &format!("app.editor.tool.{shape}")));
}

/// What a person can take on the first page, what was already there too.
fn things(app: &App) -> Vec<Found> {
    let Some(_) = app.look("editor.page.1") else {
        return Vec::new();
    };
    app.inside("editor.page.1", UIA_ListItemControlTypeId)
}

/// The numbers of what was already on the page begin from here.
fn is_of_page(thing: &Found) -> bool {
    let id = thing.id();
    let number = id.rsplit('.').next().and_then(|number| number.parse().ok());
    number.is_some_and(|number: u64| number >= 1 << 63)
}

/// What was added.
pub fn objects(app: &App) -> Vec<Found> {
    let mut things = things(app);
    things.retain(|thing| !is_of_page(thing));
    things
}

/// The lines and the images of the document.
pub fn pieces(app: &App) -> Vec<Found> {
    let mut things = things(app);
    things.retain(is_of_page);
    things
}

pub fn wait_objects(app: &App, count: usize) -> Vec<Found> {
    wait(&format!("{count} things on the page"), || {
        let found = objects(app);
        (found.len() == count).then_some(found)
    })
}

/// A page with words, and two marks of other programs that tint what is under them.
pub fn marked(rotation: i32) -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 100 100]";
    let tint = |pdf: &mut PdfBuilder, color: &str| {
        pdf.stream(
            &format!("{form} /Resources << /ExtGState << /M << /BM /Multiply >> >> >>"),
            format!("/M gs {color} rg 0 0 100 100 re f").as_bytes(),
        )
    };
    let yellow = tint(&mut pdf, "1 1 0");
    let pink = tint(&mut pdf, "1 0.5 0.8");
    let solid = pdf.stream(form, b"0 0.5 0.7 rg 0 0 100 100 re f");
    let mark = |pdf: &mut PdfBuilder, kind: &str, look: usize, place: &str| {
        pdf.object(format!(
            "<< /Type /Annot /Subtype /{kind} /Rect [{place}] /F 4 /AP << /N {look} 0 R >> >>"
        ))
    };
    let marks = [
        mark(&mut pdf, "Highlight", yellow, "60 60 200 110"),
        mark(&mut pdf, "Highlight", pink, "150 80 300 130"),
        mark(&mut pdf, "Stamp", solid, "300 20 340 60"),
    ];
    let marks = marks.map(|number| format!("{number} 0 R")).join(" ");
    let page = Page::new("1")
        .size(360, 260)
        .rotate(rotation)
        .entry(&format!("/Annots [{marks}]"))
        .draw("0.8 0.9 1 rg 20 20 120 80 re f 0 g")
        .draw("BT /F1 20 Tf 60 80 Td (Signed on the first of May) Tj ET");
    pdf.page(page).build()
}

/// The first page as it is in the window, all of it: the pixels that a person sees.
pub fn page_in_window(app: &App) -> Image {
    let image = still(app);
    let (place, corner) = (app.by_id("editor.page.1").place(), app.corner());
    image.part(RECT {
        left: place.left - corner.0,
        top: place.top - corner.1,
        right: place.right - corner.0,
        bottom: place.bottom - corner.1,
    })
}

/// The first page of a file drawn by the engine, with no part of the app: as large as the other.
pub fn page_by_engine(engine: &EngineService, file: &Path, like: &Image) -> Image {
    let longest = like.width.max(like.height) as u32;
    let bitmap = engine
        .render(&InputFile::new(file), 0, longest)
        .expect("the engine draws the saved file");
    Image::of(&bitmap)
}

/// What is lost in rounding, and what two programs that draw the same make different. The mistakes made
/// on purpose are far over them.
pub const LIMITS: Limits = Limits {
    flat: 2,
    edge: 40,
    around: 48,
};

/// The page in the window is the saved one, at two sizes. Then it is drawn wrong in all the ways
/// that a person would mind, and each time that is noticed: or the comparison would be worth
/// nothing.
pub fn check_saved(app: &App, saved: &Path, name: &str) {
    let engine = EngineService::with_worker(worker(), Lang::En);
    let compare = |what: &str| {
        let seen = page_in_window(app);
        let drawn = page_by_engine(&engine, saved, &seen);
        seen.save(&format!("same-{name}-{what}-seen"));
        drawn.save(&format!("same-{name}-{what}-saved"));
        seen.different_from(&drawn, LIMITS)
    };
    for (key, zoom) in [(VK_ADD, "larger"), (ZERO, "whole")] {
        app.press_with(&CTRL, key);
        let different = compare(zoom);
        assert!(
            different.is_empty(),
            "{name} {zoom}: {} pixels, such as {:?}",
            different.len(),
            &different[..different.len().min(10)]
        );
    }
    let faults = [
        "a tint that covers",
        "a colour three levels away",
        "a thing two pixels away",
        "a thing that is missing",
        "another order",
        "the whole page one pixel away",
    ];
    for (number, fault) in (1..).zip(faults) {
        let draw = |number: usize| unsafe {
            SendMessageW(app.window, WM_APP + 7, Some(WPARAM(number)), None)
        };
        draw(number);
        let different = compare(&format!("wrong-{number}"));
        println!("{name}: {fault} is noticed in {} pixels", different.len());
        assert!(!different.is_empty(), "{name}: {fault} is not noticed");
        draw(0);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn what_is_seen_is_what_is_saved() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    for rotation in [0, 90] {
        let folder = Folder::new();
        let file = folder.add("marked.pdf", &marked(rotation));
        let (width, height) = if rotation == 0 {
            (360.0, 260.0)
        } else {
            (260.0, 360.0)
        };
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, ZERO);
        still(&app);
        // Over the tints, and the last one, which is opaque, over another.
        for (shape, from, to) in [
            ("rectangle", (0.08, 0.1), (0.45, 0.42)),
            ("ellipse", (0.5, 0.12), (0.92, 0.45)),
            ("line", (0.1, 0.55), (0.45, 0.9)),
            ("arrow", (0.55, 0.92), (0.9, 0.52)),
            ("rectangle", (0.6, 0.3), (0.8, 0.6)),
        ] {
            let count = objects(&app).len();
            let sheet = sheet(&app, width);
            choose_shape(&app, Lang::En, shape);
            let point = |at: (f64, f64)| sheet.at(width * at.0, height * at.1);
            drag(&app, point(from), point(to));
            wait_objects(&app, count + 1);
            let is_last = count == 4;
            app.by_id("property.width").set_value("6");
            app.press_enter_in("property.width");
            let opacity = if is_last { "100" } else { "70" };
            app.by_id("property.opacity").set_value(opacity);
            app.press_enter_in("property.opacity");
            if shape == "ellipse" {
                app.by_id("property.fill.5").select();
            } else if is_last {
                app.by_id("property.fill.8").select();
            }
        }
        // An image and a text are the same too. The text is the last, for the mistake of one thing that
        // is elsewhere: it is small and faint, and it is noticed all the same.
        let image = folder.add("logo.png", &photo(90, 60));
        let at = sheet(&app, width).at(width * 0.75, height * 0.75);
        assert!(drop_files(&[image], at, || {}));
        wait_objects(&app, 6);
        app.use_it("editor.tool.text");
        click_at(&app, sheet(&app, width).at(width * 0.1, height * 0.44));
        app.write("Così è: AV To 12,50 €");
        app.press(VK_ESCAPE);
        wait_objects(&app, 7);
        app.by_id("property.opacity").set_value("40");
        app.press_enter_in("property.opacity");
        app.press(VK_ESCAPE);
        let saved = save(&app, &folder);
        check_saved(&app, &saved, &format!("shapes-{rotation}"));
        app.close();
    }
}

/// With nothing selected, and gives the new file.
pub fn save(app: &App, folder: &Folder) -> PathBuf {
    wait("nothing selected", || {
        let is_free = things(app).iter().all(|object| !object.is_selected());
        is_free.then_some(())
    });
    let _ = unsafe { SetCursorPos(0, 0) };
    let before = folder.names();
    app.press_with(&CTRL, VK_S);
    app.by_id("result.title");
    let saved = folder.new_since(&before);
    assert_eq!(saved.len(), 1, "{saved:?}");
    app.use_it("result.close");
    app.wait_gone("result.title");
    saved.into_iter().next().unwrap()
}

#[test]
#[ignore = "needs a desktop"]
fn a_mark_of_another_program_tints_what_is_added() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("marked.pdf", &marked(0));
    let app = editing(&desktop, &file);
    app.press_with(&CTRL, ZERO);
    still(&app);
    let sheet = sheet(&app, 360.0);
    // Where the yellow is, 90 points from the bottom.
    let at = sheet.at(80.0, 260.0 - 105.0);
    let color = |at: (i32, i32)| {
        let (image, corner) = (still(&app), app.corner());
        image.at(at.0 - corner.0, at.1 - corner.1)
    };
    let before = color(at);
    assert!(
        before.red > 200 && before.green > 200 && before.blue < 40,
        "yellow over light blue: {before:?}"
    );
    choose_shape(&app, Lang::En, "rectangle");
    drag(&app, sheet.at(70.0, 140.0), sheet.at(130.0, 175.0));
    wait_objects(&app, 1);
    // Red under yellow stays red: yellow over it would hide it.
    app.by_id("property.fill.4").select();
    app.press(VK_ESCAPE);
    let after = color(at);
    assert!(
        after.red > 190 && after.green < 80 && after.blue < 40,
        "{after:?}"
    );
    app.shot("editor-tint");
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn only_what_changes_is_drawn_and_it_is_the_same_as_all_of_it() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    for scale in [100, 125] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        let on = sheet(&app, 612.0);
        choose_shape(&app, Lang::En, "ellipse");
        drag(&app, on.at(100.0, 100.0), on.at(260.0, 200.0));
        wait_objects(&app, 1);
        app.by_id("property.fill.5").select();
        let same = |what: &str| {
            app.wait_at_rest();
            let now = app.on_screen();
            let _ = unsafe {
                RedrawWindow(Some(app.window), None, None, RDW_INVALIDATE | RDW_UPDATENOW)
            };
            app.wait_at_rest();
            let all = app.on_screen();
            if now.count_unlike(&all) > 0 {
                now.save(&format!("part-{scale}-{what}"));
                all.save(&format!("all-{scale}-{what}"));
            }
            assert_eq!(now.count_unlike(&all), 0, "{what} at {scale}%");
        };
        same("drawn");
        for (from, to) in [
            ((180.0, 150.0), (300.0, 210.0)),
            ((300.0, 210.0), (200.0, 133.0)),
            ((200.0, 133.0), (353.0, 251.0)),
        ] {
            drag(&app, on.at(from.0, from.1), on.at(to.0, to.1));
        }
        same("moved");
        // Selecting with a rectangle, and giving up in the middle.
        app.come_to_front();
        let (start, end) = (on.at(40.0, 60.0), on.at(500.0, 330.0));
        move_to(start.0, start.1);
        {
            let _held = HeldButton::press();
            for step in 1..=6 {
                let part = |a: i32, b: i32| a + (b - a) * step / 6;
                move_to(part(start.0, end.0), part(start.1, end.1));
            }
            app.press(VK_ESCAPE);
        }
        same("given-up");
        // A line that is seen through and goes over itself, while it is drawn: of what is there already
        // only what the end touches is drawn again.
        app.use_it("editor.tool.ink");
        for (which, value) in [("property.opacity", "40"), ("property.width", "9")] {
            app.by_id(which).set_value(value);
            app.press_enter_in(which);
        }
        app.come_to_front();
        let start = on.at(120.0, 300.0);
        move_to(start.0, start.1);
        {
            let _held = HeldButton::press();
            for step in 1..=60 {
                let turn = f64::from(step) * 0.35;
                let far = 30.0 + f64::from(step);
                let to = on.at(220.0 + turn.cos() * far, 300.0 + turn.sin() * far);
                move_to(to.0, to.1);
                std::thread::sleep(std::time::Duration::from_millis(6));
            }
            same("being-drawn");
        }
        same("let-go");
        app.press(VK_ESCAPE);
        app.press_with(&CTRL, VK_Z);
        // What changes while it is out of the screen is there when it comes back.
        let put = |x: i32, y: i32| {
            unsafe { SetWindowPos(app.window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) }
                .unwrap();
        };
        let (width, height) =
            unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        put(width - 500, height - 400);
        app.press_with(&CTRL, VK_ADD);
        app.press_with(&CTRL, VK_Z);
        still(&app);
        put(0, 0);
        same("back");
        app.lose_device();
        same("another-device");
        app.close_without_saving();
    }
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn the_keyboard_is_enough_to_edit() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(3));
    let app = desktop.open(args(std::slice::from_ref(&file)));
    app.wait_files(1);
    app.press_with(&CTRL, VK_F);
    app.wait_for_focus("search");
    app.write("edit");
    app.by_id("tool.edit");
    app.press(VK_DOWN);
    app.wait_for_focus("tool.edit");
    app.press(VK_RETURN);
    app.wait_for_focus(BOARD);
    let board = app.by_id(BOARD);
    assert_eq!(board.name(), "Lease agreement.pdf");

    app.press_with_shift(VK_TAB);
    // The number of the page, the small pages, the buttons of the bar.
    app.wait_for_focus("editor.page");
    let shapes = app.by_id("editor.shapes");
    app.focus(&shapes);
    app.wait_for_focus("editor.shapes");
    app.press(VK_RETURN);
    app.pick(text("app.editor.tool.rectangle"));
    app.wait_for_focus(BOARD);
    app.use_it("property.do.Insert");
    let only = wait_objects(&app, 1).remove(0);
    let id = only.id();
    // What was added has the keyboard, for who listens.
    app.wait_for_focus(&id);
    assert_eq!(only.name(), "Rectangle, page 1");
    assert!(only.is_selected());
    let before = only.place();
    app.press_with_shift(VK_RIGHT);
    wait("ten points to the right", || {
        (only.place().left > before.left + 5).then_some(())
    });
    app.press_with(&CTRL, VK_RIGHT);
    let moved = only.place();
    wait("wider", || {
        let now = only.place();
        (now.right - now.left >= moved.right - moved.left).then_some(())
    });
    app.press_with(&CTRL, VK_D);
    let two = wait_objects(&app, 2);
    let other = two.iter().find(|one| one.id() != id).unwrap().id();
    app.wait_for_focus(&other);
    app.press(VK_DELETE);
    wait_objects(&app, 1);
    app.press_with(&CTRL, VK_Z);
    wait_objects(&app, 2);
    app.press(VK_ESCAPE);
    app.wait_for_focus(BOARD);
    // The two things, then each line of the document, and then out of the pages.
    let lines = pieces(&app);
    assert!(lines.len() > 5, "{} lines", lines.len());
    for _ in 0..2 {
        app.press(VK_TAB);
    }
    for line in &lines {
        app.press(VK_TAB);
        app.wait_for_focus(&line.id());
    }
    app.press(VK_TAB);
    app.wait_for_focus("editor.zoom-out");

    // The menu of the keyboard, and one inside another.
    app.focus(&app.by_id(&id));
    app.wait_for_focus(&id);
    app.press(VK_APPS);
    app.shot_popup("#32768", "editor-menu");
    app.press(VK_ESCAPE);
    app.wait_for_focus(&id);
    app.press(VK_F10);
    app.shot_popup("#32768", "editor-main-menu");
    app.press(VK_ESCAPE);

    let before = folder.names();
    app.press_with(&CTRL, VK_S);
    app.wait_name("result.title", text("app.result.done"));
    assert_eq!(folder.new_since(&before).len(), 1);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn closing_with_something_not_saved_asks() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    choose_shape(&app, Lang::En, "line");
    drag(&app, on.at(100.0, 100.0), on.at(260.0, 200.0));
    wait_objects(&app, 1);
    app.ask_to_close();
    let dialog = app.by_id("dialog");
    assert!(dialog.is_dialog() && dialog.name().contains("Lease agreement"));
    app.wait_for_focus("dialog.save");
    app.shot("editor-question");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.press_with(&[VK_MENU], VK_F4);
    app.wait_for_focus("dialog.save");
    let before = folder.names();
    // For a moment after it has come nothing answers to Enter, which could be for something else.
    wait("the question answered with Enter", || {
        app.press(VK_RETURN);
        app.look("dialog").is_none().then_some(())
    });
    app.wait_end();
    assert_eq!(folder.new_since(&before).len(), 1);
}

#[test]
#[ignore = "needs a desktop"]
fn the_wheel_the_bars_and_two_fingers() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(12));
    let app = editing(&desktop, &file);
    let board = app.by_id(BOARD);
    let page = || app.by_id("editor.page").name();
    let zoom = || app.by_id("editor.zoom").name();
    let other = |what: &str, look: &dyn Fn() -> String, before: &str| {
        wait(what, || (look() != before).then_some(()));
    };
    let first = page();
    // Who listens is told where a thing is now, also after a scroll.
    app.use_it("editor.shapes");
    app.pick(text("app.editor.tool.rectangle"));
    app.use_it("property.do.Insert");
    let added = wait_objects(&app, 1).remove(0);
    let thing = added.place();
    app.wheel(&board, -1);
    wait("the thing to be said higher", || {
        let now = added.place();
        (now.top < thing.top && now.bottom - now.top == thing.bottom - thing.top).then_some(())
    });
    app.press_with(&CTRL, VK_Z);
    wait_objects(&app, 0);
    app.wheel(&board, -30);
    other("another page", &page, &first);
    let before = zoom();
    app.press_down(VK_CONTROL, || app.wheel(&board, 3));
    other("a larger page", &zoom, &before);
    board.scroll_to_percent(100.0);
    let last = texts::format(Lang::En, "app.editor.page-of", &["12", "12"]);
    app.wait_name("editor.page", &last);
    board.scroll_to_percent(0.0);
    app.wait_name("editor.page", &first);

    // The screens of the machines of the tests have no fingers: Windows makes them.
    if unsafe { InitializeTouchInjection(2, TOUCH_FEEDBACK_NONE) }.is_err() {
        println!("no fingers on this machine");
        app.close();
        return;
    }
    app.press_with(&CTRL, ZERO);
    still(&app);
    let on = sheet(&app, 612.0);
    app.come_to_front();
    choose_shape(&app, Lang::En, "rectangle");
    let start = on.at(150.0, 200.0);
    let mut hand = Hand::down(&[start]);
    for step in 1..=10 {
        hand.move_to(&[(start.0 + step * 10, start.1 + step * 6)]);
    }
    hand.up();
    wait_objects(&app, 1);
    app.press(VK_ESCAPE);
    let before = zoom();
    let middle = on.at(300.0, 300.0);
    let apart = |far: i32| [(middle.0 - far, middle.1), (middle.0 + far, middle.1)];
    let mut hand = Hand::down(&apart(60));
    for far in (70..=150).step_by(10) {
        hand.move_to(&apart(far));
    }
    hand.up();
    other("a larger page with two fingers", &zoom, &before);
    wait_objects(&app, 1);
    // One that stays opens the menu.
    let hand = Hand::down(&[middle]);
    wait("the menu of a finger", || {
        hand.stay();
        app.window_of_class("#32768")
    });
    drop(hand);
    app.press(VK_ESCAPE);
    app.close_without_saving();
}

/// Some fingers on the screen. They go up in the end, also when a test fails.
struct Hand {
    at: Vec<(i32, i32)>,
    is_down: bool,
}

impl Hand {
    fn down(at: &[(i32, i32)]) -> Hand {
        let hand = Hand {
            at: at.to_vec(),
            is_down: true,
        };
        hand.tell(POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT);
        hand
    }

    fn move_to(&mut self, at: &[(i32, i32)]) {
        self.at = at.to_vec();
        self.stay();
    }

    /// Windows wants to hear of a finger all the time that it is there.
    fn stay(&self) {
        self.tell(POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT);
        std::thread::sleep(Duration::from_millis(8));
    }

    fn up(mut self) {
        self.lift();
    }

    fn lift(&mut self) {
        if std::mem::take(&mut self.is_down) {
            self.tell(POINTER_FLAG_UP);
        }
    }

    fn tell(&self, flags: POINTER_FLAGS) {
        let fingers = self.at.iter().zip(0..);
        let fingers: Vec<POINTER_TOUCH_INFO> = fingers
            .map(|(&(x, y), number)| POINTER_TOUCH_INFO {
                pointerInfo: POINTER_INFO {
                    pointerType: PT_TOUCH,
                    pointerId: number,
                    pointerFlags: flags,
                    ptPixelLocation: POINT { x, y },
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        if let Err(error) = unsafe { InjectTouchInput(&fingers) } {
            println!("a finger was refused: {error}");
        }
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        self.lift();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_colour_of_ones_own() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    choose_shape(&app, Lang::En, "rectangle");
    drag(&app, on.at(100.0, 100.0), on.at(260.0, 200.0));
    wait_objects(&app, 1);
    let color = |app: &App| -> Color {
        let (image, corner) = (still(app), app.corner());
        let (x, y) = on.at(180.0, 150.0);
        image.at(x - corner.0, y - corner.1)
    };
    let before = color(&app);
    app.use_it("property.fill.other");
    wait("the colours of Windows in front", || {
        let dialog = app.window_of_class("#32770")?;
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        (dialog == front).then_some(())
    });
    app.shot_popup("#32770", "editor-colours");
    // Black, from which it starts.
    send(&[key(VK_RETURN, 0, false), key(VK_RETURN, 0, true)]);
    wait("the colour", || {
        let now = color(&app);
        (now != before && now.red < 40).then_some(())
    });
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn again_and_again_nothing_is_lost() {
    /// What gets lost does so seldom.
    const WINDOWS: usize = 10;
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for _ in 0..WINDOWS {
        draw_and_move_quickly(&desktop, &file);
    }
}

fn draw_and_move_quickly(desktop: &Desktop, file: &PathBuf) {
    /// As many as there is room for on the page.
    const TIMES: usize = 12;
    let app = editing(desktop, file);
    for time in 0..TIMES {
        let on = sheet(&app, 612.0);
        let (x, y) = (
            60.0 + (time % 4) as f64 * 120.0,
            60.0 + (time / 4) as f64 * 90.0,
        );
        choose_shape(&app, Lang::En, "rectangle");
        drag(&app, on.at(x, y), on.at(x + 80.0, y + 50.0));
        wait_objects(&app, time + 1);
        // At once: the first click selects, and the keys go to it.
        click_at(&app, on.at(x + 40.0, y));
        let _shift = HeldKey::press(VK_SHIFT);
        send(&[key(VK_DOWN, 0, false), key(VK_DOWN, 0, true)]);
    }
    for time in (0..TIMES).rev() {
        // Drawing and moving.
        app.press_with(&CTRL, VK_Z);
        app.press_with(&CTRL, VK_Z);
        wait_objects(&app, time);
    }
    // The window recovers by itself: it is told, or nobody would know how often it happens.
    let lost = app.lost_releases();
    if lost > 0 {
        println!("releases of the button that never came: {lost}");
    }
    app.close();
}

/// The sheet is white and what is around it is not: who is told where it is finds its first pixels there.
#[test]
#[ignore = "needs a desktop"]
fn a_page_is_told_where_it_is_drawn() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("marked.pdf", &marked(0));
    for scale in [100, 125, 150, 175] {
        screen.set_scale(scale);
        let app = editing(&desktop, &file);
        app.resize(1850, 1000);
        for key in [ZERO, VK_ADD, VK_SUBTRACT, VK_SUBTRACT] {
            app.press_with(&CTRL, key);
            let image = still(&app);
            let (corner, page) = (app.corner(), app.by_id("editor.page.1").place());
            let board = app.by_id(BOARD).place();
            let (middle, below) = ((page.left + page.right) / 2, page.top + 3);
            let is_paper = |x: i32, y: i32| image.at(x - corner.0, y - corner.1).red == 255;
            let mut edges = Vec::new();
            if page.left > board.left {
                edges.push((is_paper(page.left, below), is_paper(page.left - 1, below)));
                let last = page.right - 1;
                edges.push((is_paper(last, below), is_paper(last + 1, below)));
            }
            if page.top > board.top {
                edges.push((is_paper(middle, page.top), is_paper(middle, page.top - 1)));
            }
            assert!(!edges.is_empty(), "no edge in sight at {scale}");
            assert!(
                edges.iter().all(|edge| *edge == (true, false)),
                "at {scale}: {page:?} {edges:?}"
            );
        }
        app.close();
    }
    screen.set_scale(100);
}

/// The keyboard has just come to the pages, and Alt and Space are not for them.
#[test]
#[ignore = "needs a desktop"]
fn the_menu_of_the_window_opens_at_once() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = desktop.open(args(std::slice::from_ref(&file)));
    app.wait_files(1);
    app.use_it("tool.edit");
    app.by_id(BOARD);
    app.press_with(&[VK_MENU], VK_SPACE);
    wait("the menu of the window", || app.window_of_class("#32768"));
    app.press(VK_ESCAPE);
    wait("the menu to have gone", || {
        app.window_of_class("#32768").is_none().then_some(())
    });
    app.close();
}

/// A pen that is not there.
pub struct Pen(HSYNTHETICPOINTERDEVICE);

impl Pen {
    pub fn new() -> Pen {
        let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
        Pen(device.expect("a pen made by Windows"))
    }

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
        unsafe { InjectSyntheticPointerInput(self.0, &[info]) }.expect("the pen is taken");
    }

    /// From one point to the other in a straight line. `meanwhile` is called in the middle of it.
    pub fn draw(&self, from: (i32, i32), to: (i32, i32), meanwhile: impl FnOnce()) {
        const STEPS: i32 = 60;
        let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
        let at = |step: i32| {
            let part = |a: i32, b: i32| a + (b - a) * step / STEPS;
            (part(from.0, to.0), part(from.1, to.1))
        };
        self.tell(from, touching | POINTER_FLAG_DOWN, 300);
        let mut meanwhile = Some(meanwhile);
        for step in 1..=STEPS {
            self.tell(at(step), touching | POINTER_FLAG_UPDATE, 300);
            if step == STEPS / 2
                && let Some(meanwhile) = meanwhile.take()
            {
                meanwhile();
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        self.tell(to, POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0);
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe { DestroySyntheticPointerDevice(self.0) };
    }
}

/// Windows tells the window of the mouse also while a pen touches it.
#[test]
#[ignore = "needs a desktop"]
fn a_mouse_on_the_page_does_not_touch_what_a_pen_draws() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    let pen = Pen::new();
    let mouse = on.at(500.0, 40.0);
    let near = |place: RECT, from: (i32, i32), to: (i32, i32)| {
        let far = [
            place.left - from.0,
            place.top - from.1,
            place.right - to.0,
            place.bottom - to.1,
        ];
        assert!(
            far.iter().all(|far| far.abs() <= 4),
            "{place:?}, and not from {from:?} to {to:?}"
        );
    };
    let whats: [(&str, &dyn Fn()); 3] = [
        ("still", &|| {}),
        ("moved", &|| move_to(mouse.0 + 5, mouse.1 + 9)),
        ("pressed", &|| drop(HeldButton::press())),
    ];
    for (number, (what, meanwhile)) in whats.into_iter().enumerate() {
        let y = 90.0 + number as f64 * 90.0;
        let (from, to) = (on.at(80.0, y), on.at(260.0, y + 60.0));
        choose_shape(&app, Lang::En, "rectangle");
        app.come_to_front();
        move_to(mouse.0, mouse.1);
        pen.draw(from, to, meanwhile);
        let place = wait_objects(&app, number + 1).remove(number).place();
        println!("with a mouse that is {what}: {place:?}");
        near(place, from, to);
    }
    // Then the mouse draws again.
    let (from, to) = (on.at(320.0, 200.0), on.at(420.0, 260.0));
    choose_shape(&app, Lang::En, "rectangle");
    drag(&app, from, to);
    // They are told from the top of the page down.
    let all = wait_objects(&app, 4);
    let on_the_right = all.iter().map(Found::place).max_by_key(|place| place.left);
    near(on_the_right.unwrap(), from, to);
    app.close_without_saving();
}

/// The messages of a mouse, of which some are missing: the real one does not lose them when asked.
struct FalseMouse<'a>(&'a App<'a>);

impl FalseMouse<'_> {
    fn tell(&self, message: u32, buttons: usize, at: (i32, i32)) {
        let mut at = POINT { x: at.0, y: at.1 };
        let _ = unsafe { ScreenToClient(self.0.window, &mut at) };
        let place = LPARAM(((at.y as isize) << 16) | (at.x as isize & 0xFFFF));
        unsafe { SendMessageW(self.0.window, message, Some(WPARAM(buttons)), Some(place)) };
    }

    /// Up to where the button is still down.
    fn drag(&self, from: (i32, i32), to: (i32, i32)) {
        const DOWN: usize = MK_LBUTTON.0 as usize;
        self.tell(WM_LBUTTONDOWN, DOWN, from);
        let middle = ((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        for at in [middle, to] {
            self.tell(WM_MOUSEMOVE, DOWN, at);
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_release_that_never_comes_is_noticed() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    let mouse = FalseMouse(&app);
    let next: [(&str, &dyn Fn()); 4] = [
        // It is not where the pointer is now, but where the button was last down.
        ("a movement without the button", &|| {
            mouse.tell(WM_MOUSEMOVE, 0, on.at(400.0, 600.0));
        }),
        ("nothing", &|| {}),
        ("the mouse taken away", &|| {
            unsafe { SendMessageW(app.window, WM_CAPTURECHANGED, None, None) };
        }),
        ("the window in front again", &|| {
            let active = WPARAM(WA_ACTIVE as usize);
            unsafe { SendMessageW(app.window, WM_ACTIVATE, Some(active), None) };
        }),
    ];
    for (number, (what, then)) in next.into_iter().enumerate() {
        let y = 60.0 + number as f64 * 90.0;
        let (from, to) = (on.at(100.0, y), on.at(220.0, y + 60.0));
        choose_shape(&app, Lang::En, "rectangle");
        // When something has closed under it, Windows tells the window where the real mouse is, and that it
        // has no button down: away from the window it is not told.
        unsafe { SetCursorPos(1800, 900) }.unwrap();
        still(&app);
        mouse.drag(from, to);
        then();
        let place = wait_objects(&app, number + 1).remove(number).place();
        let far = [
            place.left - from.0,
            place.top - from.1,
            place.right - to.0,
            place.bottom - to.1,
        ];
        // The line is half outside.
        assert!(
            far.iter().all(|far| far.abs() <= 4),
            "after {what}: {place:?}, and not from {from:?} to {to:?}"
        );
        assert_eq!(app.lost_releases(), number + 1, "after {what}");
    }

    // With the button still down it was not lost: somebody else has the mouse, and nothing is drawn.
    choose_shape(&app, Lang::En, "rectangle");
    app.come_to_front();
    let (from, to) = (on.at(300.0, 60.0), on.at(420.0, 120.0));
    move_to(from.0, from.1);
    let held = HeldButton::press();
    move_to((from.0 + to.0) / 2, (from.1 + to.1) / 2);
    move_to(to.0, to.1);
    std::thread::sleep(std::time::Duration::from_millis(200));
    unsafe { SendMessageW(app.window, WM_CAPTURECHANGED, None, None) };
    drop(held);
    still(&app);
    assert_eq!(objects(&app).len(), 4, "given up");
    app.close_without_saving();
}

#[test]
#[ignore = "needs a desktop"]
fn the_tool_is_the_first_of_the_list() {
    let desktop = Desktop::take();
    let app = desktop.start(&["--lang", "en"]);
    let row = app.by_id("tool.edit");
    assert_eq!(row.name(), texts::tool_name(Lang::En, ToolId::Edit));
    row.invoke();
    // Without a document it waits for one.
    app.by_id("tool.description");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn lines_a_highlight_and_a_signature_are_saved_as_they_are_seen() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    for rotation in [0, 90] {
        let folder = Folder::new();
        let file = folder.add("marked.pdf", &marked(rotation));
        let (width, height) = if rotation == 0 {
            (360.0, 260.0)
        } else {
            (260.0, 360.0)
        };
        let app = editing(&desktop, &file);
        app.press_with(&CTRL, ZERO);
        still(&app);
        let on = sheet(&app, width);
        let at = |x: f64, y: f64| on.at(width * x, height * y);
        app.use_it("editor.tool.highlight");
        drag(&app, at(0.2, 0.62), at(0.8, 0.72));
        wait("the highlight", || {
            (!objects(&app).is_empty()).then_some(())
        });
        app.use_it("editor.tool.ink");
        app.by_id("property.width").set_value("8");
        app.press_enter_in("property.width");
        // The last one is under the signature.
        for (from, to) in [
            ((0.1, 0.1), (0.5, 0.3)),
            ((0.5, 0.1), (0.1, 0.35)),
            ((0.35, 0.5), (0.65, 0.5)),
        ] {
            drag(&app, at(from.0, from.1), at(to.0, to.1));
        }
        app.press(VK_ESCAPE);
        app.use_it("editor.tool.signature");
        let pad = app.by_id("dialog.pad").place();
        let inside = |x: i32, y: i32| {
            let part = |a: i32, b: i32, share: i32| a + (b - a) * share / 100;
            (part(pad.left, pad.right, x), part(pad.top, pad.bottom, y))
        };
        drag(&app, inside(30, 80), inside(33, 15));
        drag(&app, inside(33, 15), inside(75, 65));
        app.shot(&format!("editor-signing-{rotation}"));
        app.use_it("dialog.sign");
        app.wait_gone("dialog");
        wait("the signature", || {
            let mut objects = objects(&app).into_iter();
            objects
                .any(|one| one.name().starts_with(text("app.editor.object.signature")))
                .then_some(())
        });
        app.press(VK_ESCAPE);
        app.press(VK_ESCAPE);
        let saved = save(&app, &folder);
        check_saved(&app, &saved, &format!("ink-{rotation}"));
        app.close();
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_line_is_where_the_hand_has_been() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    app.use_it("editor.tool.ink");
    let near = |what: &str, place: RECT, wanted: [i32; 4], far: i32| {
        let sides = [place.left, place.top, place.right, place.bottom];
        println!("{what}: {sides:?}, and it was drawn in {wanted:?}");
        let is_near = sides
            .iter()
            .zip(wanted)
            .all(|(side, wanted)| (side - wanted).abs() <= far);
        assert!(is_near, "{what}: {sides:?} and not {wanted:?}");
    };
    // A pen, with a mouse that lies on the page.
    let pen = Pen::new();
    let mouse = on.at(500.0, 40.0);
    app.come_to_front();
    move_to(mouse.0, mouse.1);
    let (from, to) = (on.at(80.0, 120.0), on.at(300.0, 120.0));
    pen.draw(from, to, || move_to(mouse.0 + 5, mouse.1 + 9));
    let line = wait_objects(&app, 1).remove(0).place();
    near("a pen", line, [from.0, from.1, to.0, to.1], 6);
    // While it is over the screen Windows keeps the pointer where it is, and would press there.
    drop(pen);

    // A circle in one moment, back to where it began: Windows makes few messages of it.
    let (middle, radius) = (on.at(300.0, 260.0), 70.0_f64);
    let at = |step: i32| {
        let turn = f64::from(step) * std::f64::consts::TAU / 48.0;
        let (x, y) = (turn.cos() * radius, turn.sin() * radius);
        (middle.0 + x.round() as i32, middle.1 + y.round() as i32)
    };
    let start = at(0);
    move_to(start.0, start.1);
    still(&app);
    let press = |flags| crate::input::mouse(0, 0, 0, flags);
    let turns = (1..=48).map(|step| {
        let (x, y) = at(step);
        crate::input::movement(x, y)
    });
    let begin = crate::input::movement(start.0, start.1);
    let all: Vec<INPUT> = [begin, press(MOUSEEVENTF_LEFTDOWN)]
        .into_iter()
        .chain(turns)
        .chain([press(MOUSEEVENTF_LEFTUP)])
        .collect();
    send(&all);
    let circle = wait_objects(&app, 2).remove(1).place();
    let far = radius as i32;
    let wanted = [
        middle.0 - far,
        middle.1 - far,
        middle.0 + far,
        middle.1 + far,
    ];
    near("a circle in one moment", circle, wanted, 8);
    app.close_without_saving();
}

/// Of a change only the parts that are different are drawn, and it must be the same as all of the window. A
/// moment later all of it is drawn anyway, which would hide a mistake: here it is not. And a mistake made on
/// purpose, parts that are drawn too narrow, must be noticed each time. These are the changes that are drawn
/// so: a key that is not a letter draws all of the window.
#[test]
#[ignore = "needs a desktop"]
fn a_part_that_is_drawn_too_narrow_is_noticed() {
    const RIGHT: usize = 0;
    const NARROW: usize = 7;
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for fault in [RIGHT, NARROW] {
        let app = editing(&desktop, &file);
        let tell = |message: u32, what: usize| unsafe {
            SendMessageW(app.window, WM_APP + message, Some(WPARAM(what)), None)
        };
        let draw_now = || {
            let _ = unsafe { RedrawWindow(Some(app.window), None, None, RDW_UPDATENOW) };
        };
        // From here on all is drawn with this mistake, and all of the window without it.
        let begin = || {
            still(&app);
            tell(7, fault);
            tell(9, 1);
            draw_now();
        };
        let check = |what: &str| {
            // The app has to hear of it first.
            std::thread::sleep(Duration::from_millis(150));
            assert!(app.answers());
            draw_now();
            let parts = app.on_screen();
            tell(7, RIGHT);
            draw_now();
            // A caret can have gone meanwhile, or come: then it is the same a little later.
            let start = Instant::now();
            let different = loop {
                let different = parts.count_unlike(&app.on_screen());
                if different == 0 || start.elapsed() > Duration::from_millis(1300) {
                    break different;
                }
                std::thread::sleep(Duration::from_millis(40));
            };
            println!("{what}, with the mistake {fault}: {different} pixels");
            if (different > 0) != (fault == NARROW) {
                parts.save(&format!("narrow-{fault}-{}", what.replace(' ', "-")));
            }
            assert_eq!(different > 0, fault == NARROW, "{what}: {different} pixels");
            tell(9, 0);
        };
        still(&app);
        app.wait_at_rest();
        let drawings = |picture: &dyn Fn() -> Image| {
            let before = app.drawings();
            for _ in 0..5 {
                picture();
            }
            app.drawings() - before
        };
        let (asked, seen) = (drawings(&|| app.client()), drawings(&|| app.on_screen()));
        println!("for 5 pictures the window is drawn {asked} times, and {seen} from the screen");
        // Or every picture would be of all of the window.
        assert_eq!(seen, 0);
        let on = sheet(&app, 612.0);
        choose_shape(&app, Lang::En, "ellipse");
        drag(&app, on.at(100.0, 100.0), on.at(260.0, 200.0));
        wait_objects(&app, 1);

        still(&app);
        app.come_to_front();
        let from = on.at(180.0, 101.0);
        move_to(from.0, from.1);
        {
            begin();
            let _held = HeldButton::press();
            for step in 1..=5 {
                move_to(from.0 + step * 9, from.1 + step * 6);
                std::thread::sleep(Duration::from_millis(20));
            }
            check("a shape that is dragged");
        }

        app.use_it("editor.tool.ink");
        still(&app);
        app.come_to_front();
        let start = on.at(120.0, 330.0);
        move_to(start.0, start.1);
        {
            begin();
            let _held = HeldButton::press();
            for step in 1..=30 {
                let turn = f64::from(step) * 0.4;
                let to = on.at(120.0 + turn * 14.0, 330.0 + turn.sin() * 40.0);
                move_to(to.0, to.1);
                std::thread::sleep(Duration::from_millis(12));
            }
            check("a line that is drawn");
        }
        app.press(VK_ESCAPE);

        app.use_it("editor.tool.text");
        click_at(&app, on.at(100.0, 420.0));
        app.write("Mario Rossi");
        app.press(VK_HOME);
        begin();
        app.write("W");
        check("a letter at the start of a text");
        app.close_without_saving();
    }
}
