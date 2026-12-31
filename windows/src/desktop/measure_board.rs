//! How quick the editor of the pages is. With `PDFAPP_MEASURE_EDITOR=1` in the environment the
//! first document is edited by itself: how long until its page is seen, something is dragged over
//! it for some seconds, it is made larger until it is sharp, it scrolls, long lines are drawn and a letter
//! is written in a long text, and large images are pasted. What was measured is written in the file in
//! `PDFAPP_MEASURE_EDITOR_FILE`, or on the standard error, and the program ends.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::time::{Duration, Instant};

use pdfapp_desk::editor::{Key, Mark, SheetState};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::UpdateWindow;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::measure::{milliseconds, told};
use super::painter::Times;
use super::{Shell, WM_NEXT_FRAME};
use crate::ui::board::Hand;
use crate::ui::{Event, Held, Point, Seen, Typed, point};

const DRAGGING: Duration = Duration::from_secs(5);
const SCROLLING: Duration = Duration::from_secs(5);
/// How many things are on the page while one of them is dragged.
const THINGS: usize = 20;
const ZOOMS: usize = 6;
/// The images that are pasted: of a good camera, and of a very large scan.
const PASTED: [(u32, u32); 2] = [(6000, 5000), (12000, 9000)];
/// The lines that are drawn: how strong, in hundredths, and how many points they have when they are measured.
const LINES: [(u32, usize); 6] = [
    (100, 100),
    (100, 6_000),
    (100, 20_000),
    (40, 100),
    (40, 6_000),
    (40, 20_000),
];
/// How many letters the long text has.
const LETTERS: usize = 99_000;
/// How many movements, or letters, are measured.
const TIMES: usize = 20;
/// Whatever is wrong must not keep the computer busy for ever.
const PATIENCE: Duration = Duration::from_secs(150);
const NONE: Held = Held {
    ctrl: false,
    shift: false,
    alt: false,
};

pub struct MeasuredBoard {
    file: Option<OsString>,
    begun: Instant,
    stage: Stage,
    last: Instant,
    /// The next frame was asked for, and has not begun.
    is_asked: bool,
    apart: Vec<f64>,
    drawing: Vec<f64>,
    /// From a movement to the end of its drawing.
    following: Vec<f64>,
    /// How many movements have changed nothing since the last drawing.
    unchanged: usize,
    /// About the frames that took too long.
    late: String,
    answers: Vec<f64>,
    sharp: Vec<f64>,
    lines: String,
}

#[derive(Clone, Copy)]
enum Stage {
    /// For the document.
    Waiting,
    /// The tool was chosen; whether its page has been drawn already.
    Opening(Instant, bool),
    Dragging(Instant),
    /// Made larger, for the time with this number; whether it has been drawn larger already.
    Zooming(usize, Instant, bool),
    Scrolling(Instant),
    /// The line with this number is next, and after them the long text.
    Long(usize),
    /// An image is pasted, the one with this number, when there were so many things.
    Pasting(usize, Instant, usize),
    Done,
}

impl MeasuredBoard {
    pub fn if_asked() -> Option<MeasuredBoard> {
        let asked = std::env::var_os("PDFAPP_MEASURE_EDITOR").is_some_and(|value| value == "1");
        let now = Instant::now();
        asked.then(|| MeasuredBoard {
            file: std::env::var_os("PDFAPP_MEASURE_EDITOR_FILE"),
            begun: now,
            stage: Stage::Waiting,
            last: now,
            is_asked: false,
            apart: Vec::new(),
            drawing: Vec::new(),
            following: Vec::new(),
            unchanged: 0,
            late: String::new(),
            answers: Vec::new(),
            sharp: Vec::new(),
            lines: String::new(),
        })
    }

    fn end_of(&mut self, what: &str) {
        let apart = std::mem::take(&mut self.apart);
        let drawing = std::mem::take(&mut self.drawing);
        told(
            &mut self.lines,
            &format!("{what}, from a frame to the next"),
            apart,
        );
        told(&mut self.lines, &format!("{what}, drawing"), drawing);
        let following = std::mem::take(&mut self.following);
        told(
            &mut self.lines,
            &format!("{what}, from a movement to its drawing"),
            following,
        );
        self.lines.push_str(&std::mem::take(&mut self.late));
    }

    fn report(&mut self) {
        for (what, times) in [
            (
                "larger, until it answers",
                std::mem::take(&mut self.answers),
            ),
            ("larger, until it is sharp", std::mem::take(&mut self.sharp)),
        ] {
            told(&mut self.lines, what, times);
        }
        let lines = std::mem::take(&mut self.lines);
        let _ = match &self.file {
            Some(file) => std::fs::write(file, lines),
            None => std::io::stderr().write_all(lines.as_bytes()),
        };
    }
}

/// Every page in sight has its picture, with as many pixels as the screen.
fn is_sharp(seen: &Seen) -> bool {
    let pixels = seen.frame.screen.pixels;
    let mut pages = seen.frame.pages.iter();
    pages.all(|page| {
        let mut tiles = page.marks.iter().filter_map(|mark| match mark {
            Mark::Tile(tile) => Some(tile),
            _ => None,
        });
        page.sheet == SheetState::Drawn
            && tiles.all(|tile| {
                let (from, to) = (tile.from.size().width, tile.to.size().width * pixels);
                (from - to).abs() < 1.5
            })
    })
}

impl Shell {
    fn board_stage(&self) -> Option<Stage> {
        self.measured_board.borrow().as_ref().map(|one| one.stage)
    }

    fn with_board(&self, how: impl FnOnce(&mut MeasuredBoard)) {
        if let Some(measured) = &mut *self.measured_board.borrow_mut() {
            how(measured);
        }
    }

    /// After every drawing.
    pub(super) fn measure_board(&self, times: Times) {
        let Some(stage) = self.board_stage() else {
            return;
        };
        let now = Instant::now();
        let is_drawn = self.view().seen().is_some_and(is_sharp);
        self.with_board(|measured| {
            let since = milliseconds(now - measured.last);
            measured.last = now;
            match stage {
                Stage::Opening(start, false) if is_drawn => {
                    let time = milliseconds(start.elapsed());
                    let _ = writeln!(measured.lines, "the page is seen: {time:.1} ms");
                    measured.stage = Stage::Opening(start, true);
                }
                Stage::Dragging(start) | Stage::Scrolling(start) => {
                    let unchanged = std::mem::take(&mut measured.unchanged);
                    if since > 33.4 {
                        let _ = writeln!(
                            measured.late,
                            "  {since:.1} ms after {:.0} ms, with {unchanged} movements that changed nothing",
                            milliseconds(start.elapsed())
                        );
                    }
                    measured.apart.push(since);
                    measured
                        .drawing
                        .push(milliseconds(times.asking + times.drawing));
                }
                Stage::Zooming(number, start, false) => {
                    measured.answers.push(milliseconds(start.elapsed()));
                    measured.stage = Stage::Zooming(number, start, true);
                }
                _ => {}
            }
        });
        // Those ask for the next one by themselves.
        if !matches!(stage, Stage::Dragging(_) | Stage::Scrolling(_)) {
            self.ask_for_a_frame();
        }
    }

    fn ask_for_a_frame(&self) {
        let is_asked = {
            let mut measured = self.measured_board.borrow_mut();
            measured
                .as_mut()
                .is_none_or(|one| std::mem::replace(&mut one.is_asked, true))
        };
        if is_asked {
            return;
        }
        // SAFETY: a message to a window of ours.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_NEXT_FRAME, WPARAM(0), LPARAM(0)) };
    }

    /// Draws what a movement has changed, if it has, and asks for the next one. To wait for the
    /// drawing would not do: when nothing is different there is none.
    fn draw_now(&self, begun: Instant) {
        let frames = |shell: &Shell| {
            let measured = shell.measured_board.borrow();
            measured.as_ref().map_or(0, |one| one.apart.len())
        };
        let before = frames(self);
        // SAFETY: a window of ours, of which nothing is borrowed now.
        let _ = unsafe { UpdateWindow(self.window()) };
        let is_drawn = frames(self) > before;
        self.with_board(|measured| {
            if is_drawn {
                measured.following.push(milliseconds(begun.elapsed()));
            } else {
                measured.unchanged += 1;
            }
        });
        self.ask_for_a_frame();
    }

    /// The document is known, and its first page has been seen.
    pub(super) fn is_ready_to_edit(&self) -> bool {
        let view = self.view();
        let sheet = |item: &crate::ui::Item| {
            let sheet = item.element().and_then(|element| element.as_sheet());
            sheet.is_some_and(|sheet| sheet.picture.is_some())
        };
        view.element(&"tool.edit".into()).is_some() && view.items().iter().any(sheet)
    }

    /// Goes on with the next thing. Returns whether this is what is being measured.
    pub(super) fn next_board_frame(&self) -> bool {
        let Some(stage) = self.board_stage() else {
            return false;
        };
        self.with_board(|measured| measured.is_asked = false);
        let is_late = self
            .measured_board
            .borrow()
            .as_ref()
            .is_some_and(|measured| measured.begun.elapsed() > PATIENCE);
        let is_drawn = self.view().seen().is_some_and(is_sharp);
        let next = match stage {
            Stage::Done => return true,
            _ if is_late => {
                self.with_board(|measured| measured.lines.push_str("it took too long\n"));
                Stage::Done
            }
            Stage::Waiting => {
                if self.is_ready_to_edit() {
                    let now = Instant::now();
                    self.with_board(|measured| measured.stage = Stage::Opening(now, false));
                    self.tell(Event::Pressed("tool.edit".into()));
                }
                self.redraw();
                return true;
            }
            Stage::Opening(_, true) => {
                self.add_things();
                Stage::Dragging(Instant::now())
            }
            Stage::Dragging(start) if start.elapsed() < DRAGGING => {
                let begun = Instant::now();
                let turn = start.elapsed().as_secs_f32() * 4.0;
                // Out of the condition, or the view would still be read while it changes.
                let place = self.view().board_place();
                if let Some(middle) = place.map(|place| place.center()) {
                    let at = point(middle.x + turn.cos() * 160.0, middle.y + turn.sin() * 160.0);
                    self.change(|view| view.pointer_moved(at, NONE));
                }
                self.draw_now(begun);
                return true;
            }
            Stage::Dragging(_) => {
                self.with_board(|measured| measured.end_of("dragging"));
                self.show_the_rest_while_held();
                self.zoom_board(0)
            }
            Stage::Zooming(number, start, true) if is_drawn => {
                let time = milliseconds(start.elapsed());
                self.with_board(|measured| measured.sharp.push(time));
                if number + 1 < ZOOMS {
                    self.zoom_board(number + 1)
                } else {
                    Stage::Scrolling(Instant::now())
                }
            }
            Stage::Scrolling(start) if start.elapsed() < SCROLLING => {
                let begun = Instant::now();
                self.tell_board(Hand::ScrollTo(0.0, start.elapsed().as_secs_f64() * 1500.0));
                self.draw_now(begun);
                return true;
            }
            Stage::Scrolling(_) => {
                self.with_board(|measured| measured.end_of("scrolling"));
                Stage::Long(0)
            }
            Stage::Long(number) => {
                if let Some((strength, points)) = LINES.get(number) {
                    self.draw_long_line(*strength, *points);
                    Stage::Long(number + 1)
                } else {
                    self.write_long_text();
                    self.paste_large(0)
                }
            }
            Stage::Pasting(number, start, before) if self.things() > before => {
                let time = milliseconds(start.elapsed());
                let (width, height) = PASTED[number];
                let size = f64::from(width) * f64::from(height) / 1e6;
                self.with_board(|measured| {
                    let words =
                        format!("an image of {size:.0} million pixels is pasted: {time:.0} ms");
                    let _ = writeln!(measured.lines, "{words}");
                });
                if number + 1 < PASTED.len() {
                    self.paste_large(number + 1)
                } else {
                    Stage::Done
                }
            }
            // The pictures are on their way.
            Stage::Opening(..) | Stage::Zooming(..) | Stage::Pasting(..) => {
                self.redraw();
                return true;
            }
        };
        self.with_board(|measured| measured.stage = next);
        if let Stage::Done = next {
            self.with_board(MeasuredBoard::report);
            // Without asking about what is on the pages.
            self.leave();
        }
        self.redraw();
        // The first of those that do not wait for a drawing.
        self.ask_for_a_frame();
        true
    }

    /// What is around the pages is shown when the hand is still for a moment, with the button down: for the
    /// thing that is dragged, and for a rectangle that selects many and then none, where all of the panel is
    /// another one each time.
    fn show_the_rest_while_held(&self) {
        let Some(place) = self.view().board_place() else {
            return;
        };
        let middle = place.center();
        let rest = |shell: &Shell, to: &dyn Fn(usize) -> Point| {
            let times = (0..TIMES).map(|number| {
                shell.change(|view| view.pointer_moved(to(number), NONE));
                // SAFETY: a window of ours, of which nothing is borrowed now.
                let _ = unsafe { UpdateWindow(shell.window()) };
                let start = Instant::now();
                shell.rebuild();
                // SAFETY: as above.
                let _ = unsafe { UpdateWindow(shell.window()) };
                milliseconds(start.elapsed())
            });
            times.collect::<Vec<f64>>()
        };
        let times = rest(self, &|number| {
            point(middle.x + number as f32 * 7.0, middle.y + 40.0)
        });
        self.note_times("the rest, while a thing is held", times);
        self.change(|view| {
            view.pointer_cancelled();
        });
        self.key_on_page(Key::Escape, NONE);
        let corner = point(place.x + 24.0, place.y + 24.0);
        self.change(|view| view.pointer_down(corner, NONE));
        let times = rest(self, &|number| {
            if number % 2 == 0 {
                point(middle.x + 180.0, middle.y + 160.0)
            } else {
                point(corner.x + 12.0, corner.y + 12.0)
            }
        });
        self.note_times(
            "the rest, while a rectangle selects many and then none",
            times,
        );
        self.change(|view| {
            view.pointer_cancelled();
        });
    }

    /// So many times, from the start of it until the window has drawn it.
    fn until_drawn(&self, mut how: impl FnMut(usize)) -> Vec<f64> {
        let times = (0..TIMES).map(|number| {
            let start = Instant::now();
            how(number);
            // SAFETY: a window of ours, of which nothing is borrowed now.
            let _ = unsafe { UpdateWindow(self.window()) };
            milliseconds(start.elapsed())
        });
        times.collect()
    }

    fn note_times(&self, what: &str, times: Vec<f64>) {
        self.with_board(|measured| told(&mut measured.lines, what, times));
    }

    /// Without letting it go until it has so many points: then some more movements are measured.
    fn draw_long_line(&self, strength: u32, points: usize) {
        self.tell(Event::Pressed("editor.tool.ink".into()));
        self.tell(Event::Edited(
            "property.opacity".into(),
            strength.to_string(),
        ));
        self.tell(Event::Submitted("property.opacity".into()));
        let place = self.view().board_place();
        let Some(middle) = place.map(|place| place.center()) else {
            return;
        };
        // Round and round, a little larger and smaller, as who fills a place.
        let at = |number: usize| {
            let turn = number as f32 * 0.05;
            let far = 90.0 + 60.0 * (turn * 0.13).sin();
            point(middle.x + turn.cos() * far, middle.y + turn.sin() * far)
        };
        self.change(|view| view.pointer_down(at(0), NONE));
        self.change(|view| {
            for number in 1..points {
                view.pointer_moved(at(number), NONE);
            }
        });
        // SAFETY: a window of ours, of which nothing is borrowed now.
        let _ = unsafe { UpdateWindow(self.window()) };
        let times = self.until_drawn(|number| {
            self.change(|view| view.pointer_moved(at(points + number), NONE));
        });
        let what = format!("a line of {points} points, {strength}% strong: a movement");
        self.note_times(&what, times);
        let start = Instant::now();
        self.change(|view| view.pointer_up(at(points + TIMES), NONE));
        // SAFETY: a window of ours, of which nothing is borrowed now.
        let _ = unsafe { UpdateWindow(self.window()) };
        self.note_times("  until it is let go", vec![milliseconds(start.elapsed())]);
        // It must not be in the way of the next one.
        self.key_on_page(Key::Escape, NONE);
        self.key_on_page(Key::Character('z'), Held { ctrl: true, ..NONE });
    }

    pub(super) fn key_on_page(&self, key: Key, held: Held) {
        self.app.borrow_mut().board_key(key, held);
        self.follow();
    }

    fn write_long_text(&self) {
        self.tell(Event::Pressed("editor.tool.text".into()));
        let place = self.view().board_place();
        let Some(middle) = place.map(|place| place.center()) else {
            return;
        };
        self.drag_on_board(middle, middle);
        let words = "Mario Rossi, Dublin ".repeat(LETTERS / 20);
        self.tell(Event::Typed(Typed::Letters(words)));
        let ctrl = Held { ctrl: true, ..NONE };
        for (key, wheres) in [(Key::End, "at the end"), (Key::Home, "at the start")] {
            self.key_on_page(key, ctrl);
            // SAFETY: a window of ours, of which nothing is borrowed now.
            let _ = unsafe { UpdateWindow(self.window()) };
            let times = self.until_drawn(|_| {
                self.type_on_board(Typed::Letters("a".to_owned()));
            });
            self.note_times(&format!("a letter {wheres} of {LETTERS}"), times);
            let times = self.until_drawn(|_| self.rebuild());
            self.note_times("what is around the pages, after a pause", times);
        }
        self.key_on_page(Key::Escape, NONE);
        self.key_on_page(Key::Delete, NONE);
    }

    fn things(&self) -> usize {
        let app = self.app.borrow();
        // Not what is in the document, which comes when the engine has read it.
        app.editor().map_or(0, |editor| {
            let objects = editor.objects().into_iter();
            let added = objects.filter(|object| editor.object(object.id).is_some());
            added.count()
        })
    }

    /// As the clipboard gives it, in the form that has to be turned into a file.
    fn paste_large(&self, number: usize) -> Stage {
        let (width, height) = PASTED[number];
        let row = (width as usize * 3).div_ceil(4) * 4;
        let mut bytes = vec![0_u8; 40 + row * height as usize];
        let known = [(0, 40), (4, width), (8, height), (12, 1 | 24 << 16)];
        for (at, value) in known {
            bytes[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        }
        // As a photo: it changes slowly, and every point of it is a little different. A pattern would be
        // read sooner.
        let mut chance = 1_u32;
        for (y, line) in bytes[40..].chunks_exact_mut(row).enumerate() {
            for (x, pixel) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (chance >> 29) as u8;
                *pixel = [x / 40, y / 30, (x + y) / 60].map(|slow| slow as u8 ^ noise);
            }
        }
        let before = self.things();
        let start = Instant::now();
        self.read_image(bytes);
        Stage::Pasting(number, start, before)
    }

    fn tell_board(&self, hand: Hand) {
        self.change(|view| view.tell(Event::Board(hand)));
    }

    fn drag_on_board(&self, from: Point, to: Point) {
        self.change(|view| view.pointer_down(from, NONE));
        self.change(|view| view.pointer_moved(to, NONE));
        self.change(|view| view.pointer_up(to, NONE));
    }

    /// Some shapes on the page, one of which is then taken.
    fn add_things(&self) {
        let Some(place) = self.view().board_place() else {
            return;
        };
        let middle = place.center();
        for number in 0..THINGS {
            let (column, row) = ((number % 5) as f32, (number / 5) as f32);
            let from = point(
                middle.x - 170.0 + column * 60.0,
                middle.y - 130.0 + row * 60.0,
            );
            self.tell(Event::Pressed("editor.tool.ellipse".into()));
            self.drag_on_board(from, point(from.x + 50.0, from.y + 40.0));
        }
        // The border of the first one. The last one is selected, and at the middle of a side it has a
        // handle, which would make it larger instead.
        let first = point(middle.x - 170.0 + 25.0, middle.y - 130.0);
        self.with_board(|measured| measured.last = Instant::now());
        self.change(|view| view.pointer_down(first, NONE));
    }

    /// Larger, and the other times as before.
    fn zoom_board(&self, number: usize) -> Stage {
        let start = Instant::now();
        let place = self.view().board_place();
        if let Some(place) = place {
            let factor = if number.is_multiple_of(2) {
                1.6
            } else {
                1.0 / 1.6
            };
            let middle = pdfapp_page::Point::new(
                f64::from(place.width / 2.0),
                f64::from(place.height / 2.0),
            );
            self.tell_board(Hand::Pinch {
                factor,
                at: middle,
                x: 0.0,
                y: 0.0,
            });
        }
        Stage::Zooming(number, start, false)
    }
}
