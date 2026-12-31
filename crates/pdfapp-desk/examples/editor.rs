//! A whole session in the editor of the pages, without a window and with the real worker: a contract
//! is opened, written on, highlighted, given a logo, something is undone, and it is saved.
//!
//! ```sh
//! cargo build -p pdfapp-worker
//! cargo run -p pdfapp-desk --example editor
//! ```
//!
//! What an app does is in `App`: wait to be woken, `pump`, look at the changes and at the events,
//! ask for a frame and paint it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{Area, InputFile, Lang, Layer, Query, ToolId};
use pdfapp_desk::editor::{
    Change, Command, Editor, Event, Frame, Mark, Pointer, Screen, SheetState, Tool,
};
use pdfapp_desk::{Changes, Desk, EngineService, Preferences, Service, Stage};
use pdfapp_page::{Color, PageKey, Point};
use pdfapp_testkit::{Page, PdfBuilder};

#[allow(dead_code)]
fn main() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let saved = session(&worker(), folder.path());
    println!("saved {}", saved.display());
}

/// Beside this program, or beside the folder of the examples.
#[allow(dead_code)]
pub fn worker() -> PathBuf {
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    let program = std::env::current_exe().expect("this program has a path");
    let mut folders = program.ancestors();
    folders
        .find_map(|folder| Some(folder.join(&name)).filter(|path| path.is_file()))
        .expect("the worker is not built: cargo build -p pdfapp-worker")
}

/// A window without a window.
pub struct App {
    pub desk: Desk,
    woken: mpsc::Receiver<()>,
    /// The last one painted.
    pub frame: Option<Frame>,
    pub told: Vec<Event>,
}

impl App {
    pub fn new(service: Arc<EngineService>, settings: PathBuf) -> App {
        let (wake, woken) = mpsc::channel();
        let wake = Arc::new(move || {
            let _ = wake.send(());
        });
        let preferences = Preferences::load(settings);
        let mut desk = Desk::new(service, preferences, Lang::En, wake);
        desk.offer_editor();
        App {
            desk,
            woken,
            frame: None,
            told: Vec::new(),
        }
    }

    /// After every command and every time it is woken.
    pub fn look(&mut self) {
        if self.desk.take_changes().contains(Changes::EDITOR)
            && let Some(editor) = self.desk.editor()
        {
            let frame = editor.frame();
            let damage = self.frame.as_ref().map(|last| frame.changes_from(last));
            // Here an app paints `frame`, only where `damage` says. The first time, all of it.
            drop(damage);
            self.frame = Some(frame);
            let events = self.desk.edit(Editor::take_events);
            self.told.extend(events.unwrap_or_default());
        }
        for event in self.desk.take_events() {
            println!("the desk says {event:?}");
        }
    }

    pub fn edit<T>(&mut self, work: impl FnOnce(&mut Editor) -> T) -> T {
        let answer = self.desk.edit(work).expect("a document in the editor");
        self.look();
        answer
    }

    pub fn wait(&mut self, what: &str, is_done: impl Fn(&App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(60);
        while !is_done(self) {
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "it takes too long: {what}");
            let _ = self
                .woken
                .recv_timeout(left.min(Duration::from_millis(200)));
            self.desk.pump();
            self.look();
        }
    }

    /// Until something comes, or for a hundredth of a second.
    #[allow(dead_code)]
    pub fn wait_a_moment(&mut self) {
        let _ = self.woken.recv_timeout(Duration::from_millis(10));
        self.desk.pump();
        self.look();
    }

    /// Until nothing comes any more.
    pub fn wait_for_quiet(&mut self) {
        while self.woken.recv_timeout(Duration::from_millis(500)).is_ok() {
            self.desk.pump();
            self.look();
        }
    }

    /// Where a point of the first page is in the window.
    fn pointer(&self, x: f64, y: f64) -> Pointer {
        let editor = self.desk.editor().expect("a document in the editor");
        let to_window = editor.view().to_window(PageKey(0));
        let at = to_window.apply(Point::new(x, y));
        Pointer::new(at.x, at.y)
    }

    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (start, end) = (self.pointer(from.0, from.1), self.pointer(to.0, to.1));
        self.edit(|editor| editor.press(start));
        self.edit(|editor| editor.moved(end));
        self.edit(|editor| editor.release(end));
    }
}

/// 60 by 40, all green.
pub fn logo() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 60, 40);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().expect("a header");
    let pixels = [20, 160, 60].repeat(60 * 40);
    writer.write_image_data(&pixels).expect("the pixels");
    writer.finish().expect("the end");
    bytes
}

/// Plays it, checks the saved file, and gives its path.
pub fn session(worker: &Path, folder: &Path) -> PathBuf {
    let contract = folder.join("contract.pdf");
    let words = "BT /F1 24 Tf 60 700 Td (The parties agree) Tj ET";
    let original = PdfBuilder::new()
        .page(Page::new("one").draw(words))
        .page(Page::new("two"))
        .build();
    std::fs::write(&contract, &original).expect("the contract");
    std::fs::write(folder.join("logo.png"), logo()).expect("the logo");

    let service = Arc::new(EngineService::with_worker(worker.to_owned(), Lang::En));
    let mut app = App::new(service.clone(), folder.join("settings/settings.json"));
    app.desk.add(vec![contract.clone()], None);
    app.desk.choose(ToolId::Edit);
    app.wait("the document", |app| app.desk.editor().is_some());

    // The window has a size, and the first page comes.
    app.edit(|editor| {
        editor.set_screen(Screen {
            width: 900.0,
            height: 1000.0,
            pixels: 2.0,
            per_point: 1.0,
        });
    });
    app.wait("the page", |app| {
        let frame = app.frame.as_ref();
        frame.is_some_and(|frame| frame.pages[0].sheet == SheetState::Drawn)
    });

    // A click, and some words.
    app.edit(|editor| editor.choose_tool(Tool::Text));
    let place = app.pointer(60.0, 400.0);
    app.edit(|editor| editor.press(place));
    app.edit(|editor| editor.release(place));
    for letter in "Agreed, Mario Rossi".chars() {
        app.edit(|editor| editor.type_text(&letter.to_string()));
    }
    let has_caret = |frame: &Frame| {
        let mut marks = frame.pages[0].marks.iter();
        marks.any(|mark| matches!(mark, Mark::Caret { .. }))
    };
    assert!(app.frame.as_ref().is_some_and(has_caret));
    assert!(app.edit(|editor| editor.run(Command::Escape)).is_for_us());

    // The words of the page are highlighted: the tool asks where they are.
    app.edit(|editor| editor.choose_tool(Tool::Highlight));
    app.edit(|editor| editor.change(Change::Color(Color(255, 230, 0))));
    // The text of the page comes a moment later. Until then a person would draw a rectangle, which
    // becomes the words as soon as they are known.
    app.wait_for_quiet();
    app.drag((58.0, 136.0), (300.0, 136.0));

    // A logo, and a rectangle that is taken back.
    let middle = app.pointer(400.0, 600.0).at;
    let file = folder.join("logo.png");
    app.edit(|editor| editor.add_images(vec![file], Some(middle)));
    app.wait("the logo", |app| {
        app.desk.editor().is_some_and(|editor| !editor.is_loading())
    });
    app.edit(|editor| editor.choose_tool(Tool::Rectangle));
    app.edit(|editor| editor.change(Change::Fill(Some(Color(200, 0, 0)))));
    app.drag((100.0, 500.0), (200.0, 550.0));
    assert!(app.edit(|editor| editor.run(Command::Undo)).is_for_us());

    let editor = app.desk.editor().expect("a document in the editor");
    let names: Vec<String> = editor.objects().into_iter().map(|one| one.name).collect();
    let expected = [
        "Highlight, page 1",
        "Text: Agreed, Mario Rossi, page 1",
        "Image, page 1",
        // What was in the document comes after.
        "Line: one, page 1",
        "Line: The parties agree, page 1",
    ];
    assert_eq!(names, expected);

    // Saved beside the original, and the editor is still there.
    assert!(app.desk.can_run(), "{:?}", app.desk.what_is_missing());
    app.desk.start();
    app.wait("the job", |app| app.desk.stage() == Stage::Results);
    let summary = app.desk.summary().expect("the results");
    assert_eq!(summary.problems(), []);
    let saved = summary.created()[0].clone();
    assert_eq!(
        saved.file_name().and_then(|name| name.to_str()),
        Some("contract-edited.pdf")
    );
    assert!(!app.desk.has_unsaved_edits() && app.desk.editor().is_some());

    check(&*service, &saved);
    assert!(
        std::fs::read(&contract).expect("the original") == original,
        "untouched"
    );
    saved
}

/// What was added is in the file, and what was undone is not.
fn check(service: &dyn Service, saved: &Path) {
    let input = InputFile::new(saved);
    let text = service.text_lines(&input, 0).expect("the text");
    let lines: Vec<&str> = text.lines.iter().map(|line| line.text.trim()).collect();
    assert!(lines.contains(&"Agreed, Mario Rossi"), "{lines:?}");
    assert!(lines.contains(&"The parties agree"), "{lines:?}");
    let color = |x: u32, y: u32| {
        let area = Area {
            page: 0,
            scale: 1.0,
            x,
            y,
            width: 1,
            height: 1,
            layer: Layer::Page,
        };
        let drawn = service.render_area(&input, area, &Query::new());
        let pixel = drawn.expect("a pixel").expect("nobody gave it up").rgba;
        [pixel[0], pixel[1], pixel[2]]
    };
    let near = |seen: [u8; 3], wanted: [u8; 3]| {
        let mut pairs = seen.iter().zip(wanted);
        assert!(
            pairs.all(|(one, other)| one.abs_diff(other) < 8),
            "{seen:?}, not {wanted:?}"
        );
    };
    near(color(400, 600), [20, 160, 60]);
    near(color(150, 525), [255, 255, 255]);
    // Just above the letters of the line, which is highlighted for its whole length and no more.
    let highlighted = (60..260)
        .filter(|&x| color(x, 123) == [255, 230, 0])
        .count();
    assert!((150..200).contains(&highlighted), "{highlighted}");
    near(color(320, 123), [255, 255, 255]);
}
