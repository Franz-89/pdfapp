//! How quick it is to change what is in a document. With `PDFAPP_MEASURE_PIECES=1` in the environment the
//! first document is edited by itself: some of the lines of its first page are written in and dragged. How
//! long each thing took, until the window had drawn it, is written in the file in
//! `PDFAPP_MEASURE_PIECES_FILE`, or on the standard error, and the program ends.

use std::ffi::OsString;
use std::io::Write as _;
use std::time::{Duration, Instant};

use pdfapp_desk::editor::{Key, Mark, SheetState};
use windows::Win32::Graphics::Gdi::UpdateWindow;

use super::measure::{milliseconds, told};
use super::{Shell, TIMER_PIECES};
use crate::ui::{Event, Held, Point, Typed, point};

/// How many lines are changed, how many letters are written in each, and through how many places it is dragged.
const TIMES: usize = 20;
const LETTERS: usize = 6;
const MOVEMENTS: usize = 30;
/// Whatever is wrong must not keep the computer busy for ever.
const PATIENCE: Duration = Duration::from_secs(60);
const NONE: Held = Held {
    ctrl: false,
    shift: false,
    alt: false,
};

pub struct MeasuredPieces {
    file: Option<OsString>,
    begun: Instant,
    stage: Stage,
    lines: String,
    carets: Vec<f64>,
    letters: Vec<f64>,
    written: Vec<f64>,
    movements: Vec<f64>,
    released: Vec<f64>,
}

#[derive(Clone, Copy)]
enum Stage {
    /// For the document, and then for its first page with its lines.
    Waiting,
    Opening,
    /// The line with this number is next.
    Next(usize),
    Clicked(usize, Instant),
    Writing(usize),
    Written(usize, Instant),
    Dragging(usize),
    Released(usize, Instant),
    Done,
}

impl MeasuredPieces {
    pub fn if_asked() -> Option<MeasuredPieces> {
        let asked = std::env::var_os("PDFAPP_MEASURE_PIECES").is_some_and(|value| value == "1");
        asked.then(|| MeasuredPieces {
            file: std::env::var_os("PDFAPP_MEASURE_PIECES_FILE"),
            begun: Instant::now(),
            stage: Stage::Waiting,
            lines: String::new(),
            carets: Vec::new(),
            letters: Vec::new(),
            written: Vec::new(),
            movements: Vec::new(),
            released: Vec::new(),
        })
    }

    fn report(&mut self) {
        let mut lines = std::mem::take(&mut self.lines);
        for (what, times) in [
            ("from the click on a line to the caret", &mut self.carets),
            ("a letter in it", &mut self.letters),
            ("from Enter to the page with it", &mut self.written),
            ("a movement of a line that is dragged", &mut self.movements),
            ("from the release to the page with it", &mut self.released),
        ] {
            told(&mut lines, what, std::mem::take(times));
        }
        let _ = match &self.file {
            Some(file) => std::fs::write(file, lines),
            None => std::io::stderr().write_all(lines.as_bytes()),
        };
    }
}

impl Shell {
    fn with_pieces(&self, how: impl FnOnce(&mut MeasuredPieces)) {
        if let Some(measured) = &mut *self.measured_pieces.borrow_mut() {
            how(measured);
        }
    }

    fn piece_stage(&self) -> Option<Stage> {
        self.measured_pieces.borrow().as_ref().map(|one| one.stage)
    }

    /// After every drawing: what was waited for may be in the window now.
    pub(super) fn measure_pieces(&self) {
        let Some(stage) = self.piece_stage() else {
            return;
        };
        if let Stage::Waiting = stage {
            // From here on time passes by itself: a message after the other would keep away the timers that
            // the window needs.
            self.set_timer(TIMER_PIECES, Some(10));
            return;
        }
        let (has_caret, has_something_in_hand) = {
            let view = self.view();
            let pages = view.seen().into_iter().flat_map(|seen| &seen.frame.pages);
            let marks: Vec<&Mark> = pages.flat_map(|page| &page.marks).collect();
            let has = |what: fn(&Mark) -> bool| marks.iter().any(|mark| what(mark));
            (
                has(|mark| matches!(mark, Mark::Caret { .. })),
                has(|mark| matches!(mark, Mark::Object { .. })),
            )
        };
        self.with_pieces(|measured| match stage {
            Stage::Clicked(number, start) if has_caret => {
                measured.carets.push(milliseconds(start.elapsed()));
                measured.stage = Stage::Writing(number);
            }
            Stage::Written(number, start) if !has_something_in_hand => {
                measured.written.push(milliseconds(start.elapsed()));
                measured.stage = Stage::Dragging(number);
            }
            Stage::Released(number, start) if !has_something_in_hand => {
                measured.released.push(milliseconds(start.elapsed()));
                measured.stage = Stage::Next(number + 1);
            }
            _ => {}
        });
    }

    /// Where the lines of the document are in the window.
    fn line_places(&self) -> Vec<Point> {
        let Some(board) = self.view().board_place() else {
            return Vec::new();
        };
        let app = self.app.borrow();
        let objects = app.editor().map_or_else(Vec::new, |one| one.objects());
        let places = objects.into_iter().map(|object| {
            let middle = object.place.center();
            point(board.x + middle.x as f32, board.y + middle.y as f32)
        });
        places.filter(|at| board.contains(*at)).collect()
    }

    fn draw_at_once(&self) {
        // SAFETY: a window of ours, of which nothing is borrowed now.
        let _ = unsafe { UpdateWindow(self.window()) };
    }

    /// Time passes.
    pub(super) fn go_on_with_pieces(&self) {
        let Some(stage) = self.piece_stage() else {
            return;
        };
        let is_late = {
            let measured = self.measured_pieces.borrow();
            measured
                .as_ref()
                .is_some_and(|one| one.begun.elapsed() > PATIENCE)
        };
        let put = |stage: Stage| self.with_pieces(|measured| measured.stage = stage);
        match stage {
            Stage::Done => {}
            _ if is_late => {
                self.with_pieces(|measured| measured.lines.push_str("it took too long\n"));
                self.end_pieces();
            }
            Stage::Waiting => {
                if self.is_ready_to_edit() {
                    put(Stage::Opening);
                    self.tell(Event::Pressed("tool.edit".into()));
                }
            }
            Stage::Opening => {
                let is_drawn = self.view().seen().is_some_and(|seen| {
                    let mut pages = seen.frame.pages.iter();
                    pages.all(|page| page.sheet == SheetState::Drawn)
                });
                let count = self.line_places().len();
                if is_drawn && count > 0 {
                    self.with_pieces(|measured| {
                        measured.lines = format!("{count} lines are in sight\n");
                    });
                    put(Stage::Next(0));
                }
            }
            Stage::Next(TIMES) => {
                let times = (0..TIMES).map(|_| {
                    let start = Instant::now();
                    self.rebuild();
                    self.draw_at_once();
                    milliseconds(start.elapsed())
                });
                let times = times.collect();
                self.with_pieces(|measured| {
                    told(
                        &mut measured.lines,
                        "all of the window, asked for again",
                        times,
                    );
                });
                self.end_pieces();
            }
            Stage::Next(number) => {
                let places = self.line_places();
                // Far from each other, and never the same twice.
                let at = places[(number * 89) % places.len()];
                put(Stage::Clicked(number, Instant::now()));
                self.change(|view| view.pointer_down(at, NONE));
                self.change(|view| view.pointer_up(at, NONE));
                self.draw_at_once();
            }
            Stage::Writing(number) => {
                for _ in 0..LETTERS {
                    let start = Instant::now();
                    self.type_on_board(Typed::Letters("1".to_owned()));
                    self.draw_at_once();
                    let time = milliseconds(start.elapsed());
                    self.with_pieces(|measured| measured.letters.push(time));
                }
                put(Stage::Written(number, Instant::now()));
                self.key_on_page(Key::Enter, NONE);
                self.draw_at_once();
            }
            Stage::Dragging(number) => {
                let place = {
                    let app = self.app.borrow();
                    let editor = app.editor();
                    let selected = editor.and_then(|one| {
                        let mut objects = one.objects().into_iter();
                        objects.find(|object| object.is_selected)
                    });
                    selected.map(|object| object.place.center())
                };
                let board = self.view().board_place();
                let Some((middle, board)) = place.zip(board) else {
                    self.with_pieces(|measured| measured.lines.push_str("nothing is selected\n"));
                    self.end_pieces();
                    return;
                };
                let from = point(board.x + middle.x as f32, board.y + middle.y as f32);
                let to = |step: usize| point(from.x + step as f32 * 2.0, from.y + step as f32);
                self.change(|view| view.pointer_down(from, NONE));
                for step in 1..=MOVEMENTS {
                    let start = Instant::now();
                    self.change(|view| view.pointer_moved(to(step), NONE));
                    self.draw_at_once();
                    let time = milliseconds(start.elapsed());
                    self.with_pieces(|measured| measured.movements.push(time));
                }
                put(Stage::Released(number, Instant::now()));
                self.change(|view| view.pointer_up(to(MOVEMENTS), NONE));
                self.draw_at_once();
            }
            // The engine is at work.
            Stage::Clicked(..) | Stage::Written(..) | Stage::Released(..) => self.redraw(),
        }
    }

    fn end_pieces(&self) {
        self.set_timer(TIMER_PIECES, None);
        self.with_pieces(|measured| {
            measured.stage = Stage::Done;
            measured.report();
        });
        // Without asking about what is on the pages.
        self.leave();
    }
}
