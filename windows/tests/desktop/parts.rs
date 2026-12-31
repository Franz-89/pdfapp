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
                    1..=6 => 0,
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
