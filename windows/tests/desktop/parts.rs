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

use crate::editing::{
    BOARD, choose_shape, click_at, drag, editing, marked, pieces, sheet, still, wait_objects,
};
use crate::harness::{App, Desktop, errors, wait};
use crate::image::{Image, Limits};
use crate::input::{HeldButton, move_to};
use crate::pieces::{center, field, piece};
use crate::samples::{Folder, LINES, lease, with_pieces};
use crate::screen::{Screen, Theme};
use crate::writing::{CaretWidth, Clipboard, written};

const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];
/// How long a session is.
const STEPS: usize = 18;
/// How far soft edges can be.
const EDGES: Limits = Limits {
    flat: 2,
    edge: 40,
    around: 48,
};
/// A few of all the edges in the window.
const SOFT: usize = 6;
/// A line of many pieces that goes over itself is another matter. While it is drawn the editor joins its small
/// pieces into large ones, and says that nothing is different: the shape is the same. But where two stretches
/// nearly touch, their soft edges are not the same when they are drawn one after the other and when they are
/// drawn as one. On the screen is what the small pieces gave, and the whole window is drawn with the large one.
/// The small ones are no longer there to draw it with, and to draw it before the first picture would hide what
/// is looked for. How many such pixels there are depends on where the pieces met: up to 35 were seen beyond the
/// limits. But each was at most 71 levels away, and a stretch that is missing, or was not taken away, is as far
/// as the line is from the paper: this many levels for one that lets nothing through. So there only what is
/// further away than half of it counts.
const LINE_FROM_PAPER: i32 = 229;
/// Of what is drawn over the pages, in the light theme.
const GREEN: [u8; 3] = [0x1F, 0x6F, 0x5C];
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

    /// What is on the screen when it is still: menus go away slowly, and pictures of the pages arrive. And how
    /// many times all was laid out until then. That is asked before each picture, and has to be the same for the
    /// two that are compared: what happens right after the last one counts as something new, and what was laid
    /// out has had the time to be drawn.
    fn still(&self) -> Option<(Image, usize)> {
        let start = Instant::now();
        let look = || {
            let laid_out = self.times_laid_out();
            (self.app.on_screen(), laid_out)
        };
        let mut last = look();
        while start.elapsed() < Duration::from_secs(3) {
            pause(100);
            let now = look();
            if now.1 == last.1 && now.0.count_unlike(&last.0) == 0 {
                return Some(now);
            }
            last = now;
        }
        None
    }

    /// How many times the app was asked for all of the window, and not only for the pages.
    fn times_laid_out(&self) -> usize {
        errors().matches("all is asked for again").count()
    }

    fn look(&mut self, what: &str) {
        self.look_beyond(what, 0);
    }

    /// Without the pixels that are at most `levels` away.
    fn look_beyond(&mut self, what: &str, levels: i32) {
        let parts = self.still();
        // All of it, without the mistake.
        self.tell(7, RIGHT);
        self.draw_now();
        let all = self.app.on_screen();
        // Still the same a little later, or something else has happened meanwhile.
        pause(100);
        let is_still = all.count_unlike(&self.app.on_screen()) == 0;
        // As when a message ends by itself between the two pictures: then both are right, and different.
        let laid_out = self.times_laid_out();
        let is_alone = |before: &(Image, usize)| is_still && before.1 == laid_out;
        self.tell(7, self.fault);
        self.draw_now();
        let Some((parts, _)) = parts.filter(is_alone) else {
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
                let different = parts.different_from(&all, EDGES);
                let is_beyond = |&&at: &&(i32, i32)| parts.how_far(&all, at) > levels;
                match different.iter().filter(is_beyond).count() {
                    count if (1..=SOFT).contains(&count) => {
                        println!("{}, after {what}: {count} pixels of soft edges", self.name);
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
                    let name = format!("old-{}-{}", self.name.replace(' ', "-"), self.different);
                    parts.save(&format!("{name}-parts"));
                    all.save(&format!("{name}-all"));
                    // What was drawn, and with what on the pages.
                    let said = errors();
                    let lines: Vec<&str> = said.lines().collect();
                    let last = &lines[lines.len().saturating_sub(60)..];
                    println!("{}", last.join("\n"));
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
fn random_session(desktop: &Desktop, file: &PathBuf, (scale, seed): (u32, u64), fault: usize) {
    let name = format!("session {scale}-{seed}");
    // Seen when anything fails in it.
    println!("{name} begins; to do only this one: PDFAPP_SESSION={scale}-{seed}");
    let mut chance = Chance::new(seed);
    let app = editing(desktop, file);
    unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
    let mut watch = Watch::new(&app, name, fault);
    for step in 0..STEPS {
        let board = app.by_id(BOARD).place();
        // Not where the pages scroll by themselves while something is dragged.
        const EDGE: i32 = 70;
        let mut spot = || {
            (
                chance.between(board.left + EDGE, board.right - EDGE),
                chance.between(board.top + EDGE, board.bottom - EDGE),
            )
        };
        let (mut from, to) = (spot(), spot());
        // The first one draws something, or there would be nothing to drag.
        let which = if step == 0 { 0 } else { chance.below(15) };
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
            // What was already in the document: a line is written in, and any piece is dragged.
            11..=13 => {
                app.press(VK_ESCAPE);
                app.press(VK_ESCAPE);
                let is_in_sight = |place: &RECT| {
                    let (x, y) = center(*place);
                    (board.left + EDGE..board.right - EDGE).contains(&x)
                        && (board.top + EDGE..board.bottom - EDGE).contains(&y)
                };
                let writes = which < 13;
                let places = pieces(&app).into_iter().filter_map(|piece| {
                    let place = Some(piece.place()).filter(is_in_sight)?;
                    (!writes || piece.name().starts_with("Line")).then_some(center(place))
                });
                let places: Vec<(i32, i32)> = places.collect();
                if places.is_empty() {
                    continue;
                }
                from = chance.one_of(&places);
                if writes {
                    click_at(&app, from);
                    pause(100);
                    // The font of these documents does not have the last one: it is lent, with dots under it.
                    for letters in ["one two", "W", "i", "ę"] {
                        app.write(letters);
                        pause(60);
                        watch.look("letters in a line of the document");
                    }
                    app.press(VK_HOME);
                    app.write("à");
                    pause(60);
                    watch.look("a letter at the start of a line of the document");
                    app.press(VK_RETURN);
                    pause(60);
                    watch.look("a line that goes back into the page");
                    continue;
                }
                "dragging what is in the document"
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
        folder.add("pieces.pdf", &with_pieces(0)),
    ];
    // One that is new in every round. It can be done again with its number, which is told.
    let round = std::env::var("GITHUB_RUN_NUMBER").ok();
    let new = round
        .and_then(|number| number.parse::<u64>().ok())
        .unwrap_or(5);
    let asked = std::env::var("PDFAPP_SESSION").ok();
    let asked = asked.map(|asked| {
        let (scale, seed) = asked.split_once('-').expect("such as 100-1589");
        vec![(scale.parse().unwrap(), seed.parse().unwrap())]
    });
    for (scale, seed) in asked.unwrap_or(vec![(100, 1), (150, 2), (100, 1_000 + new)]) {
        screen.set_scale(scale);
        random_session(&desktop, &files[seed as usize % 3], (scale, seed), RIGHT);
    }
    screen.set_scale(100);
}

/// Right, and with the mistake. On GitHub the x64 machines are the slowest, and there it is not made: what it
/// proves is about the tests, and not about the machine.
fn right_and_narrow() -> &'static [usize] {
    let is_slow = cfg!(target_arch = "x86_64") && std::env::var_os("GITHUB_ACTIONS").is_some();
    if is_slow { &[RIGHT] } else { &[RIGHT, NARROW] }
}

/// The same with parts that are too narrow: if this were not noticed, the sessions would prove nothing.
#[test]
#[ignore = "needs a desktop"]
fn in_random_sessions_a_mistake_is_noticed() {
    if !right_and_narrow().contains(&NARROW) {
        println!("not tried: the machine is slow, and another one does it");
        return;
    }
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(4));
    random_session(&desktop, &file, (100, 1), NARROW);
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
    for &fault in right_and_narrow() {
        let app = editing(&desktop, &file);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
        let mut watch = Watch::new(&app, "long".into(), fault);
        let board = app.by_id(BOARD).place();
        let middle = (
            (board.left + board.right) / 2,
            (board.top + board.bottom) / 2,
        );
        for (strength, width) in [(40, "9"), (100, "2")] {
            let half = LINE_FROM_PAPER * strength / 100 / 2;
            app.use_it("editor.tool.ink");
            let strength = strength.to_string();
            for (id, value) in [
                ("property.opacity", strength.as_str()),
                ("property.width", width),
            ] {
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
                        watch.look_beyond("a long line", half);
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

/// What is drawn over the pages and moves: the handles of a thing that is made larger, the lines that say that
/// two things are aligned, and the caret alone.
#[test]
#[ignore = "needs a desktop"]
fn handles_guides_and_a_caret_leave_nothing_behind() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    for &fault in right_and_narrow() {
        let app = editing(&desktop, &file);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
        still(&app);
        let on = sheet(&app, 612.0);
        // The second one is lower, to the right and of another size.
        for (from, to) in [
            ((90.0, 110.0), (190.0, 170.0)),
            ((300.0, 300.0), (430.0, 380.0)),
        ] {
            choose_shape(&app, Lang::En, "rectangle");
            pause(400);
            drag(&app, on.at(from.0, from.1), on.at(to.0, to.1));
        }
        let place = |which: usize| wait_objects(&app, 2).remove(which).place();
        let mut watch = Watch::new(&app, "over the pages".into(), fault);

        // The last one is selected: a corner of it, a little and then more, and back.
        let corner = (place(1).right, place(1).bottom);
        app.come_to_front();
        move_to(corner.0, corner.1);
        {
            let _held = HeldButton::press();
            for (x, y) in [(7, 5), (60, 40), (20, 12)] {
                move_to(corner.0 + x, corner.1 + y);
                pause(60);
                watch.look("a handle that is dragged");
            }
        }
        wait("a larger thing", || {
            (place(1).right > corner.0 + 10).then_some(())
        });

        // By its border, but not where a handle is, until it is under the first one, and beyond.
        let (above, below) = (place(0), place(1));
        let from = (below.left + (below.right - below.left) / 4, below.top);
        let aligned = above.left + 2 - below.left;
        let guide = |app: &App| {
            let (image, corner) = (app.on_screen(), app.corner());
            let rows = above.bottom + 12..below.top - 12;
            let has_line = |y: &i32| {
                (above.left - 5..above.left + 6).any(|x| {
                    let color = image.at(x - corner.0, y - corner.1);
                    [color.red, color.green, color.blue] == GREEN
                })
            };
            rows.clone().filter(has_line).count() * 2 > rows.count()
        };
        app.come_to_front();
        move_to(from.0, from.1);
        {
            let _held = HeldButton::press();
            for part in 1..=6 {
                move_to(from.0 + aligned * part / 6, from.1);
                pause(15);
            }
            pause(60);
            // Or there would be nothing to look at. With the mistake the line itself is left out.
            assert!(
                fault == NARROW || guide(&app),
                "no line says that they are aligned"
            );
            watch.look("two things that are aligned");
            move_to(from.0 + aligned + 45, from.1);
            pause(60);
            watch.look("no longer aligned");
            assert!(fault == NARROW || !guide(&app), "the line is still there");
        }

        app.use_it("editor.tool.text");
        click_at(&app, on.at(100.0, 480.0));
        app.write("Mario Rossi");
        pause(100);
        for (key, what) in [
            (VK_LEFT, "the caret one letter back"),
            (VK_LEFT, "and one more"),
            (VK_HOME, "the caret at the start"),
            (VK_RIGHT, "the caret one letter on"),
            (VK_END, "the caret at the end"),
        ] {
            app.press(key);
            pause(80);
            watch.look(what);
        }
        watch.ends();
        close(app);
    }
}

/// A line of the document while it is written in, moved and made larger, and an image. While they are in hand the
/// page is drawn without them, and they are drawn over it.
#[test]
#[ignore = "needs a desktop"]
fn lines_and_images_of_the_document_leave_nothing_behind() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(0));
    for &fault in right_and_narrow() {
        let app = editing(&desktop, &file);
        unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
        still(&app);
        // Before what is around the pages is left as it is: who listens would not hear of the line.
        click_at(&app, center(piece(&app, LINES[0]).place()));
        field(&app);
        let mut watch = Watch::new(&app, "pieces".into(), fault);
        app.press(VK_END);
        for letters in ["0", "W", "ę", " euro"] {
            app.write(letters);
            pause(100);
            watch.look("letters in a line");
        }
        for (key, what) in [
            (VK_LEFT, "the caret one letter back"),
            (VK_HOME, "the caret at the start"),
            (VK_DELETE, "a letter less at the start"),
        ] {
            app.press(key);
            pause(100);
            watch.look(what);
        }
        app.press(VK_RETURN);
        pause(100);
        watch.look("the line in the page");
        for (words, what) in [
            (LINES[3], "a line that is dragged"),
            ("document 2,", "an image that is dragged"),
        ] {
            let from = center(piece(&app, words).place());
            app.come_to_front();
            move_to(from.0, from.1);
            let held = HeldButton::press();
            for (x, y) in [(20, 9), (75, 60), (60, 90)] {
                move_to(from.0 + x, from.1 + y);
                pause(100);
                watch.look(what);
            }
            drop(held);
            pause(100);
            watch.look("where it was left");
        }
        // The image is selected: the handle of a corner.
        let place = piece(&app, "document 2,").place();
        app.come_to_front();
        move_to(place.right, place.bottom);
        let held = HeldButton::press();
        for by in [15, 60, 30] {
            move_to(place.right + by, place.bottom + by);
            pause(100);
            watch.look("an image that is made larger");
        }
        drop(held);
        pause(100);
        watch.look("the larger image in the page");
        watch.ends();
        close(app);
    }
}

/// On a page that is turned the lines go down, and the caret lies on its side: a wide one grows downwards.
#[test]
#[ignore = "needs a desktop"]
fn a_wide_caret_on_a_turned_page_leaves_nothing_behind() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let _caret = StillCaret::new();
    let _screen = Screen::large();
    let _wide = CaretWidth::set(9);
    let folder = Folder::new();
    let file = folder.add("pieces.pdf", &with_pieces(90));
    let app = editing(&desktop, &file);
    unsafe { SetWindowPos(app.window, None, 0, 0, 1500, 980, SWP_NOZORDER) }.unwrap();
    still(&app);
    click_at(&app, center(piece(&app, LINES[0]).place()));
    field(&app);
    let mut watch = Watch::new(&app, "a wide caret".into(), RIGHT);
    for (key, what) in [
        (VK_END, "the caret at the end"),
        (VK_LEFT, "the caret one letter back"),
        (VK_HOME, "the caret at the start"),
    ] {
        app.press(key);
        pause(100);
        watch.look(what);
    }
    app.write("a");
    pause(100);
    watch.look("a letter");
    watch.ends();
    close(app);
}

/// While a rectangle selects, what is beside the pages is about what is in it: not at every movement, but as
/// soon as the hand is still, with the button down.
#[test]
#[ignore = "needs a desktop"]
fn the_panel_follows_a_hand_that_is_still() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let folder = Folder::new();
    let file = folder.add("Lease agreement.pdf", &lease(2));
    let app = editing(&desktop, &file);
    let on = sheet(&app, 612.0);
    for (from, to) in [
        ((100.0, 110.0), (180.0, 160.0)),
        ((220.0, 200.0), (320.0, 260.0)),
    ] {
        choose_shape(&app, Lang::En, "rectangle");
        pause(400);
        drag(&app, on.at(from.0, from.1), on.at(to.0, to.1));
    }
    wait_objects(&app, 2);
    // On nothing: neither of them is selected.
    click_at(&app, on.at(450.0, 60.0));
    let title = || app.by_id("property.title").name();
    wait("nothing that is selected", || {
        (title() == "Select").then_some(())
    });
    app.come_to_front();
    let (from, to) = (on.at(60.0, 80.0), on.at(400.0, 290.0));
    move_to(from.0, from.1);
    {
        let _held = HeldButton::press();
        for part in 1..=6 {
            move_to(
                from.0 + (to.0 - from.0) * part / 6,
                from.1 + (to.1 - from.1) * part / 6,
            );
            pause(12);
        }
        let start = Instant::now();
        let mut said = title();
        while said != "2 objects" && start.elapsed() < Duration::from_secs(1) {
            pause(10);
            said = title();
        }
        let time = start.elapsed();
        println!("with the button down the panel says {said:?} after {time:?}");
        assert_eq!(said, "2 objects", "the button is still down");
    }
    close(app);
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
