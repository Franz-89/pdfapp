//! Changes what is already on the pages of real documents, with the real worker and without a window: lines are
//! clicked, written in, moved and deleted, images are moved, turned and replaced, something is undone, and it is
//! saved. What was seen at rest has to be what the saved file shows, pixel by pixel.
//!
//! ```sh
//! cargo build --release -p pdfapp-worker
//! cargo run --release -p pdfapp-desk --example existing -- some.pdf others/*.pdf
//! ```

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pdfapp_core::{Area, Bitmap, InputFile, Lang, Layer, Query, ToolId};
use pdfapp_desk::editor::{
    Answer, Change, Clip, Command, Editor, Event, Mark, Pointer, Screen, SheetState, Tile,
};
use pdfapp_desk::{EngineService, Service, Stage};
use pdfapp_page::{Action, Color, ObjectId, PageKey, Piece, Point, Rect};

#[allow(dead_code)]
#[path = "editor.rs"]
pub mod session;

use session::App;

/// Pixels in a unit of the window.
const PIXELS: f64 = 2.0;

#[allow(dead_code)]
fn main() {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let worker = session::worker();
    // What goes wrong with one is said, and the others are tried too.
    std::panic::set_hook(Box::new(|_| {}));
    let mut all = Times::default();
    let (mut same, mut others) = (0, 0);
    for file in files {
        let name = file.file_name().unwrap_or_default().display().to_string();
        let folder = tempfile::tempdir().expect("a temporary folder");
        let pages = pages(&worker, &file);
        for page in pages {
            let folder = folder.path().join(page.to_string());
            std::fs::create_dir(&folder).expect("a folder");
            let played = catch_unwind(AssertUnwindSafe(|| play(&worker, &file, page, &folder, 14)));
            match played {
                Ok(Some(played)) => {
                    let is_same = played.difference.is_none();
                    same += usize::from(is_same);
                    others += usize::from(!is_same);
                    let seen = played.difference.unwrap_or("the same".to_owned());
                    println!("{name} {}: {} | {seen}", page + 1, played.done.join(", "));
                    all.add(played.times);
                }
                Ok(None) => println!("{name} {}: nothing to change", page + 1),
                Err(why) => {
                    others += 1;
                    let words = why.downcast_ref::<String>().cloned();
                    let words = words.or(why.downcast_ref::<&str>().map(|one| one.to_string()));
                    println!("{name} {}: FAILED {}", page + 1, words.unwrap_or_default());
                }
            }
        }
    }
    println!("{same} pages the same, {others} not");
    all.print();
}

/// The first and the one in the middle.
fn pages(worker: &Path, file: &Path) -> Vec<u32> {
    let service = EngineService::with_worker(worker.to_owned(), Lang::En);
    let count = match service.inspect(&InputFile::new(file)) {
        Ok(document) => document.pages.len() as u32,
        Err(error) => {
            println!("{}: {:?}", file.display(), error.code);
            0
        }
    };
    let mut pages: Vec<u32> = [0, count / 2].into_iter().filter(|p| *p < count).collect();
    pages.dedup();
    pages
}

/// In milliseconds.
#[derive(Default)]
pub struct Times {
    /// From the click to the caret.
    letters: Vec<f64>,
    /// From the end of a change to the page that has it.
    settled: Vec<f64>,
    /// A movement or a letter, with its frame.
    moved: Vec<f64>,
    typed: Vec<f64>,
}

impl Times {
    fn add(&mut self, other: Times) {
        self.letters.extend(other.letters);
        self.settled.extend(other.settled);
        self.moved.extend(other.moved);
        self.typed.extend(other.typed);
    }

    fn print(&mut self) {
        for (name, all) in [
            ("from the click to the caret", &mut self.letters),
            ("from the end of a change to the page", &mut self.settled),
            ("a movement and its frame", &mut self.moved),
            ("a letter and its frame", &mut self.typed),
        ] {
            all.sort_by(f64::total_cmp);
            let at = |part: f64| all.get(((all.len() as f64) * part) as usize);
            if let (Some(middle), Some(late), Some(last)) = (at(0.5), at(0.95), all.last()) {
                let count = all.len();
                println!("{name}: {middle:.2} ms, 95 of 100 {late:.2}, most {last:.2} ({count})");
            }
        }
    }
}

pub struct Played {
    pub done: Vec<String>,
    pub times: Times,
    /// `None` when what was seen is what was saved.
    pub difference: Option<String>,
}

struct Session {
    app: App,
    page: PageKey,
    times: Times,
    done: Vec<String>,
}

impl Session {
    fn editor(&self) -> &Editor {
        self.app.desk.editor().expect("a document in the editor")
    }

    fn pointer(&self, at: Point) -> Pointer {
        let at = self.editor().view().to_window(self.page).apply(at);
        Pointer::new(at.x, at.y)
    }

    fn has_in_hand(&self) -> bool {
        let frame = self.app.frame.as_ref().expect("a frame");
        let mut marks = frame.pages.iter().flat_map(|page| &page.marks);
        marks.any(|mark| matches!(mark, Mark::Object { .. } | Mark::Caret { .. }))
    }

    /// A change is over: until the page has it, and nothing is different any more.
    fn settle(&mut self, what: &str) {
        let start = Instant::now();
        let mut last = start;
        let mut before = self.app.frame.clone();
        while last.elapsed() < Duration::from_millis(400)
            && start.elapsed() < Duration::from_secs(20)
        {
            self.app.wait_a_moment();
            if self.app.frame != before {
                (last, before) = (Instant::now(), self.app.frame.clone());
            }
        }
        let time = (last - start).as_secs_f64() * 1000.0;
        self.times.settled.push(time);
        let still = if self.has_in_hand() {
            " and it never came"
        } else {
            ""
        };
        self.done.push(format!("{what} {time:.0} ms{still}"));
        self.app.wait_for_quiet();
        let told = std::mem::take(&mut self.app.told);
        for event in told {
            if let Event::Tell(words) = event {
                self.done.push(format!("told \"{words}\""));
            }
        }
    }

    fn click(&mut self, at: Point) {
        let pointer = self.pointer(at);
        self.app.edit(|editor| editor.press(pointer));
        self.app.edit(|editor| editor.release(pointer));
    }

    fn is_selected(&self, piece: &Piece) -> bool {
        self.editor().selected() == [number(piece)]
    }

    fn wait_for_letters(&mut self) {
        let start = Instant::now();
        while self.editor().is_writing() && self.editor().typing().is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "no letters");
            self.app.wait_a_moment();
        }
    }

    fn write(&mut self, piece: &Piece) {
        let start = Instant::now();
        self.click(center(piece));
        if !self.is_selected(piece) {
            self.app.edit(|editor| editor.run(Command::Escape));
            return self.done.push("a line under something else".to_owned());
        }
        self.wait_for_letters();
        if !self.editor().is_writing() {
            return self.settle("not written in");
        }
        self.times
            .letters
            .push(start.elapsed().as_secs_f64() * 1000.0);
        let place = self.editor().typing().map(|typing| typing.text().len() / 2);
        let place = place.unwrap_or(0);
        self.app.edit(|editor| editor.select_text(place, place));
        for letter in ["a", "e", " ", "n", "o"] {
            let start = Instant::now();
            self.app.edit(|editor| editor.type_text(letter));
            self.times
                .typed
                .push(start.elapsed().as_secs_f64() * 1000.0);
        }
        self.app.edit(|editor| editor.run(Command::Escape));
        self.settle("written");
    }

    /// As an app does: when the picture is not there yet it is told to do it again.
    fn copy(&mut self, piece: &Piece) {
        self.click(center(piece));
        self.app.wait_for_quiet();
        self.app.told.clear();
        let start = Instant::now();
        self.app.edit(|editor| editor.run(Command::Copy));
        let mut clip = self.app.edit(Editor::copy);
        while clip.is_none() && start.elapsed() < Duration::from_secs(20) {
            self.app.wait_a_moment();
            if self.app.told.contains(&Event::Answer(Answer::Copy)) {
                clip = self.app.edit(Editor::copy);
            }
        }
        let time = start.elapsed().as_secs_f64() * 1000.0;
        let picture = clip.as_ref().and_then(Clip::picture);
        self.done
            .push(match picture.map(|picture| &picture.bitmap) {
                Some(Bitmap { width, height, .. }) => {
                    format!("copied {width} x {height} {time:.0} ms")
                }
                None => "not copied".to_owned(),
            });
    }

    fn drag(&mut self, piece: &Piece, by: Point, what: &str) {
        let start = center(piece);
        let pointer = self.pointer(start);
        self.app.edit(|editor| editor.press(pointer));
        for step in 1..=20 {
            let at = self.pointer(start + by * (f64::from(step) / 20.0));
            let begun = Instant::now();
            self.app.edit(|editor| editor.moved(at));
            self.times
                .moved
                .push(begun.elapsed().as_secs_f64() * 1000.0);
            self.app.wait_a_moment();
        }
        let is_it = self.is_selected(piece);
        let end = self.pointer(start + by);
        self.app.edit(|editor| editor.release(end));
        self.settle(if is_it { what } else { "something else moved" });
    }

    /// Whatever a person could do, one thing after the other. The same each time for a page.
    fn anything(&mut self, pieces: &[Piece], times: usize) {
        let mut seed = 0x9e37_79b9_u64 + u64::from(self.page.0) + pieces.len() as u64;
        let mut below = |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        for _ in 0..times {
            let piece = &pieces[below(pieces.len())];
            let id = number(piece);
            let place = |one: &pdfapp_desk::editor::ObjectView| one.place.center();
            let objects = self.editor().objects();
            let Some(at) = objects.iter().find(|one| one.id == id).map(place) else {
                continue;
            };
            let what = below(9);
            if what < 2 {
                self.run(
                    [Command::Undo, Command::Redo][what],
                    ["undone", "again"][what],
                );
                continue;
            }
            let is_line = piece.line().is_some();
            let pointer = Pointer::new(at.x, at.y);
            self.app.edit(|editor| editor.press(pointer));
            if what == 2 {
                let by = Point::new(below(80) as f64 - 40.0, below(80) as f64 - 40.0);
                let end = Pointer::new(at.x + by.x, at.y + by.y);
                self.app.edit(|editor| editor.moved(end));
                self.app.edit(|editor| editor.release(end));
                self.settle("dragged");
                continue;
            }
            self.app.edit(|editor| editor.release(pointer));
            self.wait_for_letters();
            if self.editor().is_writing() {
                let long = self
                    .editor()
                    .typing()
                    .map_or(0, |typing| typing.text().len());
                let (from, to) = (below(long + 1), below(long + 1));
                let words = ["", "x", "one two", "éà", "€ 12,50", "日", "WWW", " "][below(8)];
                self.app
                    .edit(|editor| editor.select_text(from.min(to), from.max(to)));
                if what < 6 {
                    self.app.edit(|editor| editor.type_text(words));
                }
                if what == 5 {
                    let red = Change::Color(Color(200, 30, 30));
                    self.app.edit(|editor| editor.change(red));
                }
                self.app.edit(|editor| editor.run(Command::Escape));
                self.settle("written");
            }
            match (what, is_line) {
                (6, true) => {
                    let green = Change::Color(Color(20, 140, 40));
                    self.app.edit(|editor| editor.change(green));
                    self.settle("colored");
                }
                (6, false) => self.run(Command::Turn(45.0), "turned"),
                (7, _) => self.run(Command::Grow(12.0, 0.0), "larger"),
                (8, _) => self.run(Command::Delete, "deleted"),
                _ => {}
            }
        }
    }

    fn run(&mut self, command: Command, what: &str) {
        let is_done = self.app.edit(|editor| editor.run(command)).is_for_us();
        self.settle(if is_done { what } else { "nothing" });
    }
}

/// The number of a line or an image of the document, for an app.
fn number(piece: &Piece) -> ObjectId {
    ObjectId(1 << 63 | u64::from(piece.id.page.0) << 32 | u64::from(piece.id.index))
}

fn center(piece: &Piece) -> Point {
    let around = Rect::around(piece.quad.0);
    around.unwrap_or_default().center()
}

/// Changes one thing of each kind, and then so many more. `None` when there is nothing on the page that can be
/// changed.
pub fn play(worker: &Path, file: &Path, page: u32, folder: &Path, more: usize) -> Option<Played> {
    let copy = folder.join("document.pdf");
    std::fs::copy(file, &copy).expect("a copy of the document");
    let logo = folder.join("logo.png");
    std::fs::write(&logo, session::logo()).expect("an image");
    let service = Arc::new(EngineService::with_worker(worker.to_owned(), Lang::En));
    let mut app = App::new(service.clone(), folder.join("settings/settings.json"));
    app.desk.add(vec![copy.clone()], None);
    app.desk.choose(ToolId::Edit);
    app.wait("the document", |app| app.desk.editor().is_some());
    app.edit(|editor| {
        editor.set_screen(Screen {
            width: 900.0,
            height: 1000.0,
            pixels: PIXELS,
            per_point: 1.0,
        });
        editor.go_to(PageKey(page));
        editor.run(Command::FitPage);
        editor.go_to(PageKey(page));
    });
    app.wait("the page", |app| {
        let frame = app.frame.as_ref();
        let mut pages = frame.into_iter().flat_map(|frame| &frame.pages);
        let found = pages.find(|one| one.page == PageKey(page));
        found.is_some_and(|page| page.sheet != SheetState::Waiting)
    });
    app.wait_for_quiet();

    let input = InputFile::new(&copy);
    // A page that is broken has none.
    let pieces = service.pieces(&input, page).ok()?.pieces;
    let may = |piece: &&Piece, action| piece.may(action);
    let lines: Vec<&Piece> = pieces.iter().filter(|one| one.line().is_some()).collect();
    let images: Vec<&Piece> = pieces.iter().filter(|one| one.line().is_none()).collect();
    if pieces.is_empty() {
        return None;
    }
    let mut play = Session {
        app,
        page: PageKey(page),
        times: Times::default(),
        done: vec![format!("{} lines, {} images", lines.len(), images.len())],
    };
    let writable: Vec<&&Piece> = lines
        .iter()
        .filter(|one| may(one, Action::Retype))
        .collect();
    if let Some(line) = writable.get(writable.len() / 3) {
        play.write(line);
    }
    let can_go: Vec<&&Piece> = lines.iter().filter(|one| may(one, Action::Move)).collect();
    if let Some(line) = can_go.get(can_go.len() * 2 / 3) {
        play.drag(line, Point::new(13.0, 9.0), "moved");
    }
    if let Some(line) = can_go.first() {
        play.click(center(line));
        play.wait_for_letters();
        if play.editor().is_writing() {
            play.app.edit(|editor| editor.run(Command::Escape));
        }
        if play.is_selected(line) {
            play.run(Command::Delete, "deleted");
        }
    }
    if let Some(image) = images.iter().find(|one| may(one, Action::Move)) {
        play.copy(image);
        play.drag(image, Point::new(16.0, -11.0), "image moved");
        play.run(Command::Grow(-10.0, 0.0), "image smaller");
        play.run(Command::Turn(90.0), "image turned");
    }
    if let Some(image) = images.last().filter(|one| may(one, Action::Replace)) {
        let start = Instant::now();
        play.click(center(image));
        if play
            .app
            .edit(|editor| editor.run(Command::ReplaceImage))
            .is_for_us()
        {
            play.app.edit(|editor| editor.add_images(vec![logo], None));
            play.app.wait("the new image", |app| {
                app.desk.editor().is_some_and(|editor| !editor.is_loading())
            });
            play.settle("image replaced");
            let time = start.elapsed().as_secs_f64();
            assert!(time < 20.0, "a new image takes too long");
        }
    }
    play.run(Command::Undo, "undone");
    play.run(Command::Redo, "done again");
    play.anything(&pieces, more);
    play.app.edit(|editor| editor.run(Command::Escape));
    play.app.wait_for_quiet();
    if !play.app.desk.can_run() {
        play.done.push("nothing to save".to_owned());
        return Some(Played {
            done: play.done,
            times: play.times,
            difference: None,
        });
    }

    let seen = seen(&play);
    play.app.desk.start();
    play.app
        .wait("the job", |app| app.desk.stage() == Stage::Results);
    let summary = play.app.desk.summary().expect("the results");
    let problems = summary.problems();
    assert!(problems.is_empty(), "not saved: {problems:?}");
    let saved = InputFile::new(&summary.created()[0]);
    let difference = compare(&*service, &saved, &seen);
    if compare(&*service, &input, &seen).is_none() {
        play.done.push("NOTHING IS SEEN TO CHANGE".to_owned());
    }
    if difference.is_some()
        && let Some(kept) = std::env::var_os("KEEP")
    {
        let name = file.file_stem().unwrap_or_default().display().to_string();
        let to = Path::new(&kept).join(format!("{name}-{}.pdf", page + 1));
        std::fs::copy(&saved.path, to).expect("a copy of what was saved");
    }
    Some(Played {
        done: play.done,
        times: play.times,
        difference,
    })
}

/// The tiles of the page at rest, and what of the page each of them shows.
fn seen(play: &Session) -> Vec<(Area, Tile)> {
    let scale = play.editor().view().scale() * PIXELS;
    let frame = play.app.frame.as_ref().expect("a frame");
    let mut pages = frame.pages.iter();
    let page = pages.find(|one| one.page == play.page).expect("the page");
    let mut all: Vec<(Area, Tile)> = Vec::new();
    for mark in &page.marks {
        let (tile, layer) = match mark {
            Mark::Multiply(tile) => (tile, Layer::Multiply),
            // What is over the page comes after it, in the same places.
            Mark::Tile(tile)
                if all
                    .iter()
                    .any(|(area, other)| area.layer == Layer::Page && other.to == tile.to) =>
            {
                (tile, Layer::Above)
            }
            Mark::Tile(tile) => (tile, Layer::Page),
            _ => continue,
        };
        let side = |length: f64| (length * PIXELS).round() as u32;
        let area = Area {
            page: page.page.0,
            scale,
            x: side(tile.to.left - page.place.left),
            y: side(tile.to.top - page.place.top),
            width: side(tile.to.size().width),
            height: side(tile.to.size().height),
            layer,
        };
        all.push((area, tile.clone()));
    }
    all
}

/// The first pixels that are not the same in the saved file.
fn compare(service: &dyn Service, saved: &InputFile, seen: &[(Area, Tile)]) -> Option<String> {
    let (mut count, mut most, mut around) = (0, 0, None);
    for (area, tile) in seen {
        let drawn = service.render_area(saved, *area, &Query::new());
        let drawn = drawn.expect("the page").expect("nobody gave it up");
        for y in 0..area.height {
            for x in 0..area.width {
                let (one, other) = (
                    pixel(&tile.picture.bitmap, area, x, y),
                    pixel(&drawn, area, x, y),
                );
                let far = one.iter().zip(other).map(|(a, b)| a.abs_diff(b)).max();
                let far = far.unwrap_or(0);
                if far > 0 {
                    count += 1;
                    most = most.max(far);
                    let at = Point::new(f64::from(area.x + x), f64::from(area.y + y));
                    let at = at * (1.0 / area.scale);
                    let at = Rect::new(at.x, at.y, at.x, at.y);
                    around = Some(around.map_or(at, |before: Rect| before.and(at)));
                }
            }
        }
    }
    let around = around?;
    Some(format!(
        "DIFFERENT: {count} pixels, by {most} at most, from ({:.0}, {:.0}) to ({:.0}, {:.0})",
        around.left, around.top, around.right, around.bottom
    ))
}

/// A plain picture has one pixel for all.
fn pixel(bitmap: &Bitmap, area: &Area, x: u32, y: u32) -> [u8; 4] {
    let is_plain = (bitmap.width, bitmap.height) != (area.width, area.height);
    let place = if is_plain {
        0
    } else {
        (y * bitmap.width + x) as usize * 4
    };
    let found = bitmap.rgba[place..place + 4].try_into();
    found.expect("four bytes")
}
