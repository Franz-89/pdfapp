//! How smooth many pages are. With `PDFAPP_MEASURE_PAGES=1` in the environment the first document
//! is put together page by page, and scrolls by itself over a thousand pages. Then all of its
//! pages are selected, turned and put back. How long the frames took is written in the file in
//! `PDFAPP_MEASURE_PAGES_FILE`, or on the standard error, and the program ends.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::UpdateWindow;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::painter::Times;
use super::{Shell, WM_NEXT_FRAME};
use crate::ui::{Content, Event, Held, Id, Item, Sheets, Shortcut, ShortcutKey};

/// How long it takes to go over the pages. It is about two screens a second.
const TIME: Duration = Duration::from_secs(30);
const PAGES: f32 = 1000.0;
const CTRL: Held = Held {
    ctrl: true,
    shift: false,
    alt: false,
};

pub struct Measured {
    file: Option<OsString>,
    stage: Stage,
    /// Milliseconds from the end of a frame to the end of the next.
    apart: Vec<f64>,
    /// Finding the places and filling them with other pages.
    placing: Vec<f64>,
    asking: Vec<f64>,
    drawing: Vec<f64>,
    /// What was measured of single things.
    lines: String,
}

enum Stage {
    /// For the document, and then for the pictures that are in sight.
    Waiting,
    Scrolling {
        start: Instant,
        last: Instant,
    },
    Done,
}

pub(super) fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

pub(super) fn told(lines: &mut String, name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    if times.is_empty() {
        return;
    }
    let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
    let _ = writeln!(
        lines,
        "{name}: {} frames, middle {:.1} ms, 99% {:.1} ms, longest {:.1} ms, over 33 ms: {}",
        times.len(),
        at(0.5),
        at(0.99),
        at(1.0),
        times.iter().filter(|&&time| time > 33.4).count()
    );
}

impl Measured {
    pub fn if_asked() -> Option<Measured> {
        let asked = std::env::var_os("PDFAPP_MEASURE_PAGES").is_some_and(|value| value == "1");
        asked.then(|| Measured {
            file: std::env::var_os("PDFAPP_MEASURE_PAGES_FILE"),
            stage: Stage::Waiting,
            apart: Vec::new(),
            placing: Vec::new(),
            asking: Vec::new(),
            drawing: Vec::new(),
            lines: String::new(),
        })
    }

    fn report(&mut self) {
        let mut lines = std::mem::take(&mut self.lines);
        told(
            &mut lines,
            "from a frame to the next",
            std::mem::take(&mut self.apart),
        );
        told(&mut lines, "placing", std::mem::take(&mut self.placing));
        told(
            &mut lines,
            "asking to draw",
            std::mem::take(&mut self.asking),
        );
        told(&mut lines, "drawing", std::mem::take(&mut self.drawing));
        let _ = match &self.file {
            Some(file) => std::fs::write(file, lines),
            None => std::io::stderr().write_all(lines.as_bytes()),
        };
    }
}

impl Shell {
    /// After every drawing. The first ones wait for the pages.
    pub(super) fn measure_drawing(&self, times: Times) {
        let mut measured = self.measured.borrow_mut();
        let Some(measured) = &mut *measured else {
            return;
        };
        match &mut measured.stage {
            Stage::Waiting => {}
            Stage::Scrolling { last, .. } => {
                let now = Instant::now();
                measured.apart.push(milliseconds(now - *last));
                *last = now;
                measured.asking.push(milliseconds(times.asking));
                measured.drawing.push(milliseconds(times.drawing));
            }
            Stage::Done => return,
        }
        // SAFETY: a message to a window of ours.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_NEXT_FRAME, WPARAM(0), LPARAM(0)) };
    }

    pub(super) fn next_frame(&self) {
        if self.next_board_frame() {
            return;
        }
        let start = match self.measured.borrow().as_ref().map(|one| &one.stage) {
            Some(Stage::Waiting) => None,
            Some(Stage::Scrolling { start, .. }) => Some(*start),
            Some(Stage::Done) | None => return,
        };
        let Some(start) = start else {
            if self.is_ready_to_measure() {
                let now = Instant::now();
                self.set_stage(Stage::Scrolling {
                    start: now,
                    last: now,
                });
            }
            self.redraw();
            return;
        };
        let share = start.elapsed().as_secs_f32() / TIME.as_secs_f32();
        let Some((grid, end)) = self.pages_to_measure() else {
            return;
        };
        if share >= 1.0 {
            self.set_stage(Stage::Done);
            self.measure_changes();
            return;
        }
        let before = Instant::now();
        self.change(|view| view.scroll_to(&grid, end * share));
        let placing = milliseconds(before.elapsed());
        if let Some(measured) = &mut *self.measured.borrow_mut() {
            measured.placing.push(placing);
        }
        self.redraw();
    }

    fn set_stage(&self, stage: Stage) {
        if let Some(measured) = &mut *self.measured.borrow_mut() {
            measured.stage = stage;
        }
    }

    /// The grid of the pages, and how far down the last of those to measure is.
    fn pages_to_measure(&self) -> Option<(Id, f32)> {
        let view = self.view();
        let is_pages = |item: &&Item| {
            let grid = item.element().and_then(|element| element.as_grid());
            grid.is_some_and(|grid| matches!(grid.sheets, Sheets::Pages { .. }))
        };
        let item = view.items().iter().find(is_pages)?;
        let count = item.plan?.count.max(1) as f32;
        let id = item.element()?.id().clone();
        Some((id, item.scroll_range() * (PAGES / count).min(1.0)))
    }

    /// The pages are there with their pictures. Until then it does what a person would.
    fn is_ready_to_measure(&self) -> bool {
        const ORGANIZE: &str = "tool.organize";
        if self.pages_to_measure().is_none() {
            let can_choose = {
                let view = self.view();
                let is_known = |item: &Item| {
                    let element = item.element();
                    element
                        .and_then(|element| element.as_sheet())
                        .is_some_and(|sheet| sheet.picture.is_some())
                };
                view.items().iter().any(is_known) && view.element(&ORGANIZE.into()).is_some()
            };
            if can_choose {
                self.tell(Event::Pressed(ORGANIZE.into()));
            }
            return false;
        }
        let view = self.view();
        let mut sheets = view.items().iter().filter(|item| {
            let content = item.element().map(|element| element.content());
            matches!(content, Some(Content::Page(_))) && !item.visible().is_empty()
        });
        sheets.all(|item| {
            let sheet = item.element().and_then(|element| element.as_sheet());
            sheet.is_some_and(|sheet| sheet.picture.is_some())
        })
    }

    /// What is done to all the pages together, until it is on the screen.
    fn measure_changes(&self) {
        for (name, letter) in [
            ("selecting all", 'A'),
            ("turning all", 'R'),
            ("putting them back", 'Z'),
        ] {
            let start = Instant::now();
            self.tell(Event::Pressing(Shortcut {
                key: ShortcutKey::Letter(letter),
                held: CTRL,
                in_field: false,
            }));
            // SAFETY: draws a window of ours now.
            let _ = unsafe { UpdateWindow(self.window()) };
            let time = milliseconds(start.elapsed());
            if let Some(measured) = &mut *self.measured.borrow_mut() {
                let _ = writeln!(measured.lines, "{name}: {time:.1} ms");
            }
        }
        if let Some(measured) = &mut *self.measured.borrow_mut() {
            measured.report();
        }
        // SAFETY: a message to a window of ours.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}
