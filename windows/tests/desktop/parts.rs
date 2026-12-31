//! Of a change only the parts of the window that are different are drawn, and it has to be the same as when
//! all of it is drawn: random sessions of who draws, writes and drags, long texts and long lines.

use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use pdfapp_core::Lang;
use windows::Win32::Foundation::{RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{RDW_UPDATENOW, RedrawWindow};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCaretBlinkTime, SWP_NOZORDER, SendMessageW, SetCaretBlinkTime, SetWindowPos, WM_APP,
};

use crate::editing::{BOARD, choose_shape, click_at, editing, marked, still, wait_objects};
use crate::harness::{App, Desktop, errors, wait};
use crate::image::{Image, Limits};
use crate::input::{HeldButton, move_to};
use crate::samples::{Folder, lease};
use crate::screen::{Screen, Theme};
use crate::writing::{Clipboard, written};

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
/// How long a session is.
const STEPS: usize = 18;
/// How far soft edges can be.
const EDGES: Limits = Limits {
    flat: 2,
    edge: 40,
    around: 48,
};
/// By their numbers in the app.
const RIGHT: usize = 0;
/// The parts are drawn twelve units too narrow on each side.
const NARROW: usize = 7;

fn pause(milliseconds: u64) {
    sleep(Duration::from_millis(milliseconds));
}

/// A caret that does not blink, until this is dropped: it would be there in one picture and not in the other.
struct StillCaret(u32);

impl StillCaret {
    fn new() -> StillCaret {
        unsafe {
            let before = GetCaretBlinkTime();
            SetCaretBlinkTime(u32::MAX).unwrap();
            StillCaret(before)
        }
    }
}

impl Drop for StillCaret {
    fn drop(&mut self) {
        let _ = unsafe { SetCaretBlinkTime(self.0) };
    }
}

/// The same numbers each time.
struct Chance(u64);

impl Chance {
    fn new(seed: u64) -> Chance {
        Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u64) as usize]
    }

    fn between(&mut self, from: i32, to: i32) -> i32 {
        from + self.below((to - from).max(1) as u64) as i32
    }
}

/// Compares what is on the screen with the same window when all of it is drawn.
struct Watch<'a> {
    app: &'a App<'a>,
    name: String,
    fault: usize,
    compared: usize,
    different: usize,
    /// Something else happened meanwhile, such as a sharper picture of the page that arrived.
    disturbed: usize,
}

impl<'a> Watch<'a> {
    fn new(app: &'a App<'a>, name: String, fault: usize) -> Watch<'a> {
        let watch = Watch {
            app,
            name,
            fault,
            compared: 0,
            different: 0,
            disturbed: 0,
        };
        still(app);
        // To show what is around the pages draws all of the window, a moment after each change.
        watch.tell(9, 1);
        watch.tell(7, fault);
        watch.draw_now();
        watch
    }

    fn tell(&self, message: u32, what: usize) {
        let what = Some(WPARAM(what));
        unsafe { SendMessageW(self.app.window, WM_APP + message, what, None) };
    }

    fn draw_now(&self) {
        let _ = unsafe { RedrawWindow(Some(self.app.window), None, None, RDW_UPDATENOW) };
    }

    /// What is on the screen when it is still: menus go away slowly, and pictures of the pages arrive.
    fn still(&self) -> Option<Image> {
        let start = Instant::now();
        let mut last = self.app.on_screen();
        while start.elapsed() < Duration::from_secs(3) {
            pause(100);
            let now = self.app.on_screen();
            if now.count_unlike(&last) == 0 {
                return Some(now);
            }
            last = now;
        }
        None
    }

    fn look(&mut self, what: &str) {
        let parts = self.still();
        // All of it, without the mistake.
        self.tell(7, RIGHT);
        self.draw_now();
        let all = self.app.on_screen();
        // Still the same a little later, or something else has happened meanwhile.
        pause(100);
        let is_still = all.count_unlike(&self.app.on_screen()) == 0;
        self.tell(7, self.fault);
        self.draw_now();
        let Some(parts) = parts.filter(|_| is_still) else {
            self.disturbed += 1;
            if self.disturbed <= 2 {
                let said = errors();
                let lines: Vec<&str> = said.lines().collect();
                let last = &lines[lines.len().saturating_sub(30)..];
                println!(
                    "{}, after {what}: disturbed; the app says:\n{}",
                    self.name,
                    last.join("\n")
                );
            }
            return;
        };
        self.compared += 1;
        // Of a line that is drawn the small pieces become a large one after a while, and where they met its soft
        // edge changes a little: as much as between two programs is not something old.
        let different = parts
            .place_unlike(&all)
            .map_or(0, |[left, top, right, bottom]| {
                // Only there, and a little around: to look at every pixel of the window takes seconds.
                let place = RECT {
                    left: (left - 2).max(0),
                    top: (top - 2).max(0),
                    right: (right + 3).min(all.width),
                    bottom: (bottom + 3).min(all.height),
                };
                let (parts, all) = (parts.part(place), all.part(place));
                match parts.different_from(&all, EDGES).len() {
                    // A few of all the edges in the window.
                    few @ 1..=6 => {
                        println!(
                            "  {}, after {what}: {few} pixels are let go, in {:?}",
                            self.name,
                            [left, top, right, bottom]
                        );
                        let name = format!("let-go-{}-{}", self.name, self.compared);
                        parts.save(&format!("{name}-parts"));
                        all.save(&format!("{name}-all"));
                        0
                    }
                    count => count,
                }
            });
        if different > 0 {
            self.different += 1;
            if self.fault == RIGHT {
                println!(
                    "{}, after {what}: {different} pixels are old, in {:?}",
                    self.name,
                    parts.place_unlike(&all)
                );
                if self.different <= 3 {
                    let name = format!("old-{}-{}", self.name, self.different);
                    parts.save(&format!("{name}-parts"));
                    all.save(&format!("{name}-all"));
                }
            }
        }
    }

    /// What was found is told, and looked at.
    fn ends(self) {
        let Watch {
            name,
            fault,
            compared,
            different,
            disturbed,
            ..
        } = &self;
        println!(
            "{name}, with the mistake {fault}: {compared} compared, {different} different, \
             {disturbed} disturbed"
        );
        self.tell(7, RIGHT);
        self.tell(9, 0);
        assert!(*compared > *disturbed, "{name}: too much was disturbed");
        if *fault == RIGHT {
            assert_eq!(*different, 0, "{name}: parts of the window stay old");
        } else {
            // Not each time: what is near the side of a part can be the same as before.
            assert!(
                different * 8 >= *compared,
                "{name}: the mistake is noticed only {different} times of {compared}"
            );
        }
    }
}

fn close(app: App) {
    app.press(VK_ESCAPE);
    app.press(VK_ESCAPE);
    // Windows gives a message that is sent before the keys that are waiting: the question would come first, and
    // the keys would answer it.
    pause(300);
    assert!(app.answers());
    app.close_without_saving();
}

/// Draws, writes, drags, takes away and scrolls, and looks after each, also with the button down.
fn random_session(desktop: &Desktop, file: &PathBuf, seed: u64, steps: usize, fault: usize) {
    let mut chance = Chance::new(seed);
    let app = editing(desktop, file);
    unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
    let mut watch = Watch::new(&app, format!("session-{seed}"), fault);
    for step in 0..steps {
        let board = app.by_id(BOARD).place();
        // Not where the pages scroll by themselves while something is dragged.
        const EDGE: i32 = 70;
        let mut spot = || {
            (
                chance.between(board.left + EDGE, board.right - EDGE),
                chance.between(board.top + EDGE, board.bottom - EDGE),
            )
        };
        let (from, to) = (spot(), spot());
        // The first one draws something, or there would be nothing to drag.
        let which = if step == 0 { 0 } else { chance.below(12) };
        let what = match which {
            0..=2 => {
                let shape = chance.one_of(&["rectangle", "ellipse", "arrow", "line"]);
                choose_shape(&app, Lang::En, shape);
                // The menu of Windows goes away slowly, over the window.
                pause(400);
                "drawing a shape"
            }
            3..=5 => {
                app.use_it("editor.tool.ink");
                for (id, all) in [
                    ("property.opacity", ["30", "60", "100"]),
                    ("property.width", ["0.5", "3", "14"]),
                ] {
                    app.by_id(id).set_value(chance.one_of(&all));
                    app.press_enter_in(id);
                }
                "drawing a line"
            }
            6 => {
                app.use_it("editor.tool.highlight");
                "drawing a highlight"
            }
            7 | 8 => {
                app.use_it("editor.tool.text");
                click_at(&app, from);
                for letters in [
                    "Mario Rossi, 12,50 €",
                    "W",
                    "i",
                    "one two three four five six ",
                ] {
                    app.write(letters);
                    pause(60);
                    watch.look("letters");
                }
                app.press(VK_HOME);
                app.write("à");
                pause(60);
                watch.look("a letter at the start of a line");
                app.press(VK_ESCAPE);
                continue;
            }
            // Whatever is there: a thing, one of its handles, or nothing, and then a rectangle selects.
            9 | 10 => {
                app.press(VK_ESCAPE);
                "dragging"
            }
            _ => {
                match chance.below(5) {
                    0 => app.press_with(&CTRL, VK_Z),
                    1 => app.press_with(&CTRL, VK_A),
                    2 => app.press_with(&CTRL, VK_ADD),
                    3 => app.press_with(&CTRL, VK_0),
                    _ => app.wheel(&app.by_id(BOARD), chance.one_of(&[-1, 1])),
                }
                pause(120);
                watch.look("a key or the wheel");
                continue;
            }
        };
        app.come_to_front();
        move_to(from.0, from.1);
        {
            let _held = HeldButton::press();
            const PARTS: i32 = 12;
            for part in 1..=PARTS {
                let bend = if what == "drawing a line" {
                    chance.between(-40, 40)
                } else {
                    0
                };
                move_to(
                    from.0 + (to.0 - from.0) * part / PARTS,
                    from.1 + (to.1 - from.1) * part / PARTS + bend,
                );
                pause(8);
                if part % 6 == 0 {
                    pause(60);
                    watch.look(what);
                }
            }
        }
    }
    watch.ends();
    close(app);
}

#[test]
#[ignore = "needs a desktop"]
fn in_random_sessions_nothing_stays_old() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let files = [
        folder.add("marked.pdf", &marked(0)),
        folder.add("Lease agreement.pdf", &lease(4)),
    ];
    // One that is new in every round. It can be done again with its number, which is told.
    let round = std::env::var("GITHUB_RUN_NUMBER").ok();
    let new = round
        .and_then(|number| number.parse::<u64>().ok())
        .unwrap_or(5);
    for (scale, seed) in [(100, 1), (150, 2), (100, 1_000 + new)] {
        screen.set_scale(scale);
        random_session(&desktop, &files[seed as usize % 2], seed, STEPS, RIGHT);
    }
    screen.set_scale(100);
}

/// The same with parts that are too narrow: if this were not noticed, the sessions would prove nothing.
#[test]
#[ignore = "needs a desktop"]
fn in_random_sessions_a_mistake_is_noticed() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(4));
    random_session(&desktop, &file, 1, STEPS, NARROW);
}

#[test]
#[ignore = "needs a desktop"]
fn in_long_texts_and_long_lines_nothing_stays_old() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for fault in [RIGHT, NARROW] {
        let app = editing(&desktop, &file);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
        let mut watch = Watch::new(&app, "long".into(), fault);
        let board = app.by_id(BOARD).place();
        let middle = (
            (board.left + board.right) / 2,
            (board.top + board.bottom) / 2,
        );
        for (strength, width) in [("40", "9"), ("100", "2")] {
            app.use_it("editor.tool.ink");
            for (id, value) in [("property.opacity", strength), ("property.width", width)] {
                app.by_id(id).set_value(value);
                app.press_enter_in(id);
            }
            let at = |step: i32| {
                let turn = f64::from(step) * 0.09;
                let far = 150.0 + 90.0 * (turn * 0.17).sin();
                (
                    middle.0 + (turn.cos() * far) as i32,
                    middle.1 + (turn.sin() * far) as i32,
                )
            };
            app.come_to_front();
            move_to(at(0).0, at(0).1);
            {
                let _held = HeldButton::press();
                for step in 1..=1_500 {
                    move_to(at(step).0, at(step).1);
                    if step % 4 == 0 {
                        pause(1);
                    }
                    if step % 250 == 0 {
                        watch.look("a long line");
                    }
                }
            }
            app.press(VK_ESCAPE);
            app.press_with(&CTRL, VK_Z);
        }
        wait_objects(&app, 0);

        app.use_it("editor.tool.text");
        click_at(&app, (board.left + 200, board.top + 120));
        let words = "The quick brown fox jumps over the lazy dog. ".repeat(130);
        let field = wait("the text with the keyboard", || {
            app.focused()
                .filter(|found| found.id().starts_with("editor.object."))
        });
        let units = words.encode_utf16().chain([0]);
        let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
        Clipboard::open().put(CF_UNICODETEXT.0 as u32, &bytes);
        app.press_with(&CTRL, VK_V);
        wait("the end of a long text", || {
            (written(&field).len() == words.len()).then_some(())
        });
        app.press_with(&CTRL, VK_HOME);
        for step in 0..16 {
            app.write(["a", "W", " ", "i"][step % 4]);
            pause(200);
            watch.look("a letter in a long text");
        }
        watch.ends();
        close(app);
    }
}

/// With the button down and a hand that is still nothing is drawn, as with nobody there.
#[test]
#[ignore = "needs a desktop"]
fn the_window_rests_under_a_hand_that_is_still() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let board = app.by_id(BOARD).place();
    let from = (board.left + 200, board.top + 200);
    for what in ["a shape", "a line"] {
        match what {
            "a shape" => choose_shape(&app, Lang::En, "ellipse"),
            _ => app.use_it("editor.tool.ink"),
        }
        pause(400);
        app.come_to_front();
        move_to(from.0, from.1);
        let _held = HeldButton::press();
        for step in 1..=10 {
            move_to(from.0 + step * 12, from.1 + step * 9);
            pause(10);
        }
        pause(300);
        let count = app.drawings_in(Duration::from_secs(2));
        println!("under a hand that is still, drawing {what}: {count} drawings in 2 s");
        assert!(count <= 1, "{what}: {count}; the app says:\n{}", errors());
    }
    close(app);
}

/// Each movement draws all of the window here: nothing may stay old, and there is no part to be too narrow.
#[test]
#[ignore = "needs a desktop"]
fn on_the_sheet_to_sign_nothing_stays_old() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    app.use_it("editor.tool.signature");
    let pad = app.by_id("dialog.pad").place();
    let mut watch = Watch::new(&app, "signing".into(), RIGHT);
    let middle = ((pad.left + pad.right) / 2, (pad.top + pad.bottom) / 2);
    app.come_to_front();
    for line in 0..2 {
        let at = |step: i32| {
            let turn = f64::from(step) * 0.15 + f64::from(line);
            let far = 60.0 + f64::from(step) * 0.1;
            (
                middle.0 + (turn.cos() * far) as i32,
                middle.1 + (turn.sin() * 50.0) as i32,
            )
        };
        move_to(at(0).0, at(0).1);
        let _held = HeldButton::press();
        for step in 1..=300 {
            move_to(at(step).0, at(step).1);
            if step % 5 == 0 {
                pause(1);
            }
            if step % 100 == 0 {
                watch.look("a line on the sheet");
            }
        }
    }
    app.use_it("dialog.undo");
    pause(100);
    watch.look("a line that is taken away");
    watch.ends();
    app.use_it("dialog.cancel");
    app.wait_gone("dialog");
    app.close();
}

// Tries of a reviewer, never to be merged. They print.

/// Still for so long, on the screen.
fn quiet(app: &App, ms: u64) -> Image {
    let start = Instant::now();
    let mut last = app.on_screen();
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(ms) && start.elapsed() < Duration::from_secs(6) {
        pause(30);
        let now = app.on_screen();
        if now.count_unlike(&last) > 0 {
            last = now;
            since = Instant::now();
        }
    }
    last
}

/// The window is laid out again, and all of it is drawn.
fn made_again(app: &App) -> Image {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::RDW_INVALIDATE;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_SIZE};
    let mut place = RECT::default();
    unsafe {
        GetClientRect(app.window, &mut place).unwrap();
        let size = ((place.bottom as isize) << 16) | place.right as isize;
        SendMessageW(app.window, WM_SIZE, Some(WPARAM(0)), Some(LPARAM(size)));
        let _ = RedrawWindow(Some(app.window), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
    quiet(app, 200)
}

struct Rest {
    name: String,
    compared: usize,
    behind: usize,
}

impl Rest {
    fn new(name: &str) -> Rest {
        Rest {
            name: name.to_owned(),
            compared: 0,
            behind: 0,
        }
    }

    fn look(&mut self, app: &App, what: &str, ms: u64) {
        let now = quiet(app, ms);
        let all = made_again(app);
        self.compared += 1;
        if now.count_unlike(&all) > 0 {
            self.behind += 1;
            println!(
                "  {} LEFT BEHIND {} {what}: {} pixels in {:?}",
                self.name,
                self.behind,
                now.count_unlike(&all),
                now.place_unlike(&all)
            );
            if self.behind <= 4 {
                now.save(&format!("left-{}-{}-before", self.name, self.behind));
                all.save(&format!("left-{}-{}-after", self.name, self.behind));
            }
        }
    }

    fn ends(&self) {
        println!(
            "{}: {} compared, {} left behind",
            self.name, self.compared, self.behind
        );
    }
}

/// The marks of one kind do not say where they were and are.
#[test]
#[ignore = "needs a desktop"]
fn r1_thin_things_that_stay_old() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(4));
    for kind in ["none", "outline", "handle", "caret", "sweep", "guide"] {
        unsafe { std::env::set_var("PDFAPP_R69B", kind) };
        println!("== {kind}");
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            random_session(&desktop, &file, 1, STEPS, RIGHT);
        }));
        println!(
            "== {kind}: {}",
            if ended.is_ok() {
                "NOT NOTICED"
            } else {
                "noticed"
            }
        );
    }
    unsafe { std::env::remove_var("PDFAPP_R69B") };
}

#[test]
#[ignore = "needs a desktop"]
fn r2_more_sessions() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let files = [
        folder.add("marked.pdf", &marked(0)),
        folder.add("Lease agreement.pdf", &lease(4)),
    ];
    for (scale, seed) in [
        (100, 21),
        (125, 22),
        (175, 23),
        (100, 24),
        (150, 25),
        (125, 27),
    ] {
        screen.set_scale(scale);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            random_session(&desktop, &files[seed as usize % 2], seed, 24, RIGHT);
        }));
        println!(
            "r2 {scale}% {seed}: {}",
            if ended.is_ok() {
                "nothing old"
            } else {
                "SOMETHING OLD"
            }
        );
    }
    screen.set_scale(100);
}

/// What the app shows a while after each thing is what it shows when it is laid out again.
#[test]
#[ignore = "needs a desktop"]
fn r3_nothing_is_owed_after_a_while() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let mut screen = Screen::large();
    let folder = Folder::new();
    let files = [
        folder.add("marked.pdf", &marked(0)),
        folder.add("Lease agreement.pdf", &lease(4)),
    ];
    for (scale, seed) in [(100, 31_u64), (150, 32), (100, 33), (125, 34)] {
        screen.set_scale(scale);
        let mut chance = Chance::new(seed);
        let app = editing(&desktop, &files[seed as usize % 2]);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
        let mut rest = Rest::new(&format!("rest-{seed}"));
        for step in 0..26 {
            let board = app.by_id(BOARD).place();
            let mut spot = || {
                (
                    chance.between(board.left + 20, board.right - 20),
                    chance.between(board.top + 20, board.bottom - 20),
                )
            };
            let (from, to) = (spot(), spot());
            let what = match chance.below(10) {
                0 | 1 => {
                    choose_shape(&app, Lang::En, "arrow");
                    pause(400);
                    "a shape"
                }
                2 => {
                    app.use_it("editor.tool.ink");
                    "a line"
                }
                3 | 4 => {
                    app.use_it("editor.tool.text");
                    click_at(&app, from);
                    app.write("Mario 😀 Rossi");
                    rest.look(&app, &format!("{step} a text with a warning"), 700);
                    app.wheel(&app.by_id(BOARD), chance.one_of(&[-1, 1]));
                    rest.look(&app, &format!("{step} the wheel under a warning"), 700);
                    app.press(VK_ESCAPE);
                    rest.look(&app, &format!("{step} the end of a text"), 700);
                    continue;
                }
                5 => {
                    match chance.below(4) {
                        0 => app.press_with(&CTRL, VK_Z),
                        1 => app.press_with(&CTRL, VK_A),
                        2 => app.press_with(&CTRL, VK_ADD),
                        _ => app.wheel(&app.by_id(BOARD), chance.one_of(&[-3, 3])),
                    }
                    rest.look(&app, &format!("{step} a key or the wheel"), 700);
                    continue;
                }
                _ => {
                    app.press(VK_ESCAPE);
                    "a drag"
                }
            };
            app.come_to_front();
            move_to(from.0, from.1);
            {
                let _held = HeldButton::press();
                for part in 1..=10 {
                    move_to(
                        from.0 + (to.0 - from.0) * part / 10,
                        from.1 + (to.1 - from.1) * part / 10,
                    );
                    pause(8);
                }
                match chance.below(5) {
                    // Out of the window, and let go there.
                    0 => {
                        move_to(board.right + 900, board.bottom + 200);
                        pause(300);
                    }
                    // Somebody takes the pointer.
                    1 => {
                        app.press(VK_ESCAPE);
                        pause(50);
                    }
                    2 => {
                        use windows::Win32::UI::WindowsAndMessaging::{
                            SW_MINIMIZE, SW_RESTORE, ShowWindow,
                        };
                        let _ = unsafe { ShowWindow(app.window, SW_MINIMIZE) };
                        pause(300);
                        let _ = unsafe { ShowWindow(app.window, SW_RESTORE) };
                        pause(300);
                    }
                    _ => {}
                }
            }
            app.come_to_front();
            rest.look(&app, &format!("{step} {what}"), 700);
        }
        rest.ends();
        close(app);
    }
    screen.set_scale(100);
}

/// What changes around the pages while the button is held.
#[test]
#[ignore = "needs a desktop"]
fn r4_things_that_happen_in_a_drag() {
    let desktop = Desktop::take();
    let light = Theme::light();
    let _caret = StillCaret::new();
    let mut screen = Screen::large();
    let folder = Folder::new();
    for what in [
        "nothing",
        "a message ends",
        "the theme",
        "the file is another one",
        "the scale",
        "smallest and back",
        "a window above",
    ] {
        let file = folder.add("Lease agreement.pdf", &lease(4));
        let app = editing(&desktop, &file);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1300, 900, SWP_NOZORDER) }.unwrap();
        let board = app.by_id(BOARD).place();
        let from = (board.left + 200, board.top + 200);
        if what == "a message ends" {
            app.use_it("editor.tool.text");
            click_at(&app, (from.0, from.1 + 200));
            app.write("Mario 😀 Rossi");
            app.press(VK_ESCAPE);
            pause(100);
            println!(
                "r4 the message is there: {}",
                app.look("desk.toast").is_some()
            );
        }
        app.use_it("editor.tool.ink");
        app.come_to_front();
        move_to(from.0, from.1);
        let mut rest = Rest::new(&format!("drag-{}", what.replace(' ', "-")));
        let mut dark = None;
        {
            let _held = HeldButton::press();
            for step in 1..=10 {
                move_to(from.0 + step * 12, from.1 + step * 9);
                pause(10);
            }
            let before = quiet(&app, 300);
            match what {
                "a message ends" => pause(9_000),
                "the theme" => dark = Some(Theme::dark()),
                "the file is another one" => {
                    println!("r4 written: {:?}", std::fs::write(&file, lease(2)));
                    pause(2_500);
                }
                "the scale" => screen.set_scale(125),
                "smallest and back" => {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SW_MINIMIZE, SW_RESTORE, ShowWindow,
                    };
                    let _ = unsafe { ShowWindow(app.window, SW_MINIMIZE) };
                    pause(400);
                    let _ = unsafe { ShowWindow(app.window, SW_RESTORE) };
                }
                "a window above" => {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_POPUP,
                        WS_VISIBLE,
                    };
                    let above = unsafe {
                        CreateWindowExW(
                            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                            windows::core::w!("STATIC"),
                            windows::core::w!("above"),
                            WS_POPUP | WS_VISIBLE,
                            300,
                            250,
                            500,
                            400,
                            None,
                            None,
                            None,
                            None,
                        )
                    }
                    .unwrap();
                    pause(300);
                    move_to(from.0 + 150, from.1 + 120);
                    pause(200);
                    unsafe { DestroyWindow(above) }.unwrap();
                }
                _ => {}
            }
            pause(600);
            let now = quiet(&app, 300);
            if (now.width, now.height) == (before.width, before.height) {
                println!(
                    "r4 {what}, held: {} pixels are different, in {:?}; the message is there: {}",
                    now.count_unlike(&before),
                    now.place_unlike(&before),
                    app.look("desk.toast").is_some()
                );
            }
            rest.look(&app, "still held", 500);
            move_to(from.0 + 160, from.1 + 40);
            pause(100);
        }
        app.come_to_front();
        rest.look(&app, "let go", 900);
        println!(
            "r4 {what}: a strip about the file: {}",
            app.look("editor.outdated").is_some()
        );
        rest.ends();
        drop(dark);
        screen.set_scale(100);
        close(app);
    }
    drop(light);
}
