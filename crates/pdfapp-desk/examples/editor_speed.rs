//! How long the editor takes at every frame, without painting and without the engine:
//! `cargo run --release -p pdfapp-desk --example editor_speed`. See docs/bench.md.
//!
//! The document has 1,000 pages and 500 objects on the page in sight. Each time is of all that an
//! app does after an event: the event, the frame, and what changed since the one before.

use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pdfapp_core::{
    Area, Bitmap, DocInfo, InputFile, JobEvent, JobSpec, Lang, PageLayers, PageSize, PdfError,
    Query, ToolId,
};
use pdfapp_desk::editor::{Command, Frame, Mark, Pointer, Screen, Tool};
use pdfapp_desk::{Background, Desk, Preferences, RunningJob, Service};
use pdfapp_page::{Draw, PageKey, Point};

/// Pages of noise, at once.
struct Noise;

impl Service for Noise {
    fn inspect(&self, _: &InputFile) -> Result<DocInfo, PdfError> {
        let page = PageSize {
            width: 595.0,
            height: 842.0,
        };
        Ok(DocInfo {
            pages: vec![page; 1000],
            encrypted: false,
            restricted: false,
            damaged: false,
            signed: false,
            pdfa: false,
            tagged: false,
            needs_adobe: false,
        })
    }

    fn render(&self, _: &InputFile, _: u32, _: u32) -> Result<Bitmap, PdfError> {
        Err(PdfError::internal("not used"))
    }

    fn render_area(
        &self,
        _: &InputFile,
        area: Area,
        _: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        let bytes = area.width * area.height * 4;
        Ok(Some(Bitmap {
            width: area.width,
            height: area.height,
            rgba: (0..bytes).map(|i| (i % 251) as u8).collect(),
        }))
    }

    fn page_layers(&self, _: &InputFile, _: u32) -> Result<PageLayers, PdfError> {
        Ok(PageLayers {
            multiply: true,
            above: true,
            exact: true,
        })
    }

    fn submit(
        &self,
        _: JobSpec,
        _: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Box<dyn RunningJob>, PdfError> {
        Err(PdfError::internal("not used"))
    }

    fn release(&self, _: &Path) {}
}

const RUNS: usize = 200;

struct App {
    desk: Desk,
    background: Background,
    frame: Frame,
}

impl App {
    fn settle(&mut self) {
        for _ in 0..4 {
            self.background.run_all();
            self.background.advance(Duration::from_millis(100));
            self.desk.pump();
        }
    }

    /// Says the median and the longest of many times, in milliseconds.
    fn measure(&mut self, name: &str, mut event: impl FnMut(&mut Desk, usize)) {
        let mut times: Vec<Duration> = Vec::new();
        for i in 0..RUNS {
            let start = Instant::now();
            event(&mut self.desk, i);
            let editor = self.desk.editor().expect("a document in the editor");
            let frame = editor.frame();
            black_box(frame.changes_from(&self.frame));
            times.push(start.elapsed());
            self.frame = frame;
            self.settle();
        }
        times.sort();
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let (middle, longest) = (ms(times[RUNS / 2]), ms(times[RUNS - 1]));
        println!("{name:<58} {middle:>8.3} ms {longest:>8.3} ms");
    }
}

fn pointer(x: f64, y: f64) -> Pointer {
    Pointer::new(x, y)
}

fn main() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let background = Background::by_hand();
    let mut desk = Desk::with_background(
        Arc::new(Noise),
        Preferences::load(folder.path().join("settings.json")),
        Lang::En,
        Arc::new(|| {}),
        background.clone(),
    );
    desk.add(vec!["a.pdf".into()], None);
    desk.choose(ToolId::Edit);
    while desk.editor().is_none() {
        background.run_all();
        desk.pump();
    }
    desk.edit(|editor| {
        editor.set_screen(Screen {
            width: 1500.0,
            height: 900.0,
            pixels: 2.0,
            per_point: 1.0,
        });
        editor.zoom_to(1.0, Point::new(0.0, 0.0));
        editor.go_to(PageKey(0));
    });
    let frame = desk.editor().expect("a document in the editor").frame();
    let mut app = App {
        desk,
        background,
        frame,
    };
    app.settle();

    // The page is in the middle of the window.
    let left = (1500.0 - 595.0) / 2.0;
    let tools = [
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Arrow,
        Tool::Ink,
        Tool::Text,
    ];
    let count = |app: &App| app.desk.editor().map_or(0, |editor| editor.objects().len());
    // A press on a text already there writes in it.
    let mut i = 0_usize;
    while count(&app) < 500 {
        let tool = tools[i % tools.len()];
        let (x, y) = ((i % 20) as f64 * 27.0 + 10.0, (i / 20) as f64 * 30.0 + 30.0);
        app.desk.edit(|editor| {
            editor.choose_tool(tool);
            editor.press(pointer(left + x, y));
            for step in 1..40 {
                let along = f64::from(step) / 2.0;
                editor.moved(pointer(
                    left + x + along,
                    y + (along / 3.0).sin() * 8.0 + along,
                ));
            }
            editor.release(pointer(left + x + 20.0, y + 20.0));
            if tool == Tool::Text {
                editor.type_text("Approved");
                editor.run(Command::Escape);
            }
            editor.run(Command::Escape);
        });
        i += 1;
    }
    app.settle();

    println!("{:<58} {:>11} {:>11}", "", "median", "longest");
    let spread = |i: usize| (i % 90) as f64;
    app.measure("the pointer moves, nothing pressed", |desk, i| {
        let at = Point::new(left + spread(i) * 5.0, 100.0 + spread(i) * 7.0);
        black_box(desk.editor().map(|editor| editor.cursor(at)));
    });
    app.desk.edit(|editor| {
        editor.press(pointer(left + 20.0, 32.0));
    });
    app.measure("one of 500 objects dragged", |desk, i| {
        desk.edit(|editor| editor.moved(pointer(left + 30.0 + spread(i), 60.0 + spread(i))));
    });
    app.desk
        .edit(|editor| editor.release(pointer(left + 60.0, 60.0)));
    app.desk.edit(|editor| {
        editor.run(Command::SelectAll);
        editor.press(pointer(left + 300.0, 332.0));
    });
    app.measure("all the 500 objects dragged together", |desk, i| {
        desk.edit(|editor| editor.moved(pointer(left + 330.0 + spread(i), 360.0)));
    });
    app.desk.edit(|editor| editor.give_up());
    app.desk.edit(|editor| {
        editor.run(Command::Escape);
        editor.choose_tool(Tool::Ink);
        editor.press(pointer(left + 100.0, 100.0));
    });
    app.measure("a line drawn by hand, up to 2,000 points", |desk, i| {
        desk.edit(|editor| {
            for step in 0..10 {
                let along = (i * 10 + step) as f64;
                let at = pointer(left + 100.0 + along % 300.0, 100.0 + along / 5.0);
                editor.moved(at);
            }
        });
    });
    app.desk.edit(|editor| editor.give_up());
    app.desk.edit(|editor| editor.paste_text("Approved by"));
    app.measure("a letter written in a text", |desk, _| {
        desk.edit(|editor| editor.type_text("a"));
    });
    app.desk.edit(|editor| editor.run(Command::Escape));
    // A text as long as a chapter: its lines, and how many letters the app has to make again.
    let sentence = "A line of text that goes on to the next one by itself when it is too long. ";
    let chapter = (sentence.repeat(5) + "\n").repeat(265);
    app.desk.edit(|editor| editor.paste_text(&chapter));
    app.desk.edit(|editor| editor.select_text(500, 500));
    let mut known = std::collections::HashSet::new();
    let (mut most, mut letters) = (0, 0);
    app.measure("a letter in a text of 100,000", |desk, _| {
        desk.edit(|editor| editor.type_text("a"));
    });
    for i in 0..RUNS {
        app.desk.edit(|editor| editor.type_text("a"));
        let frame = app.desk.editor().expect("a document in the editor").frame();
        let mut new = 0;
        for mark in frame.pages.iter().flat_map(|page| &page.marks) {
            if let Mark::Object { look, .. } = mark
                && known.insert(look.id)
            {
                let glyphs = look.draws.iter().map(|draw| match draw {
                    Draw::Glyphs { glyphs, .. } => glyphs.len(),
                    _ => 0,
                });
                new += glyphs.sum::<usize>();
            }
        }
        letters = letters.max(new * usize::from(i > 0));
        most = most.max(frame.pages.iter().map(|page| page.marks.len()).sum());
    }
    println!(
        "  at each of them at most {letters} letters are to be made again, and {most} marks painted"
    );
    app.desk.edit(|editor| editor.run(Command::Escape));
    app.desk.undo();
    app.measure("the list for a screen reader", |desk, _| {
        black_box(desk.editor().map(|editor| editor.objects()));
    });
    app.measure("undo and redo", |desk, i| {
        if i % 2 == 0 {
            desk.undo();
        } else {
            desk.redo();
        }
    });
    app.measure("a step of the wheel through 1,000 pages", |desk, i| {
        desk.edit(|editor| editor.scroll_by(0.0, 4000.0 + spread(i)));
    });
    let memory = app
        .desk
        .editor()
        .expect("a document in the editor")
        .memory();
    println!("{:<58} {:>8} MB", "pictures kept after it", memory >> 20);
    app.desk.edit(|editor| editor.go_to(PageKey(0)));
    app.measure("a step of the zoom", |desk, i| {
        let factor = if i % 30 < 15 { 1.05 } else { 1.0 / 1.05 };
        desk.edit(|editor| editor.zoom_by(factor, Point::new(700.0, 400.0)));
    });
}
