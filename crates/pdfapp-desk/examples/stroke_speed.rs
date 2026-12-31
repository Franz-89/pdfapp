//! What a line drawn by hand costs, however long it is:
//! `cargo run --release -p pdfapp-desk --example stroke_speed`. See docs/bench.md.
//!
//! Each movement is all that an app does, without painting: the point, the frame, and what changed
//! since the one before.

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pdfapp_core::{
    Bitmap, DocInfo, InputFile, JobEvent, JobSpec, Lang, PageSize, PdfError, ToolId,
};
use pdfapp_desk::editor::{Change, Command, Damage, Editor, Pointer, Screen, Signing, Tool};
use pdfapp_desk::{Background, Desk, Preferences, RunningJob, Service};
use pdfapp_page::{PageKey, Point};

/// One page, never drawn.
struct Blank;

impl Service for Blank {
    fn inspect(&self, _: &InputFile) -> Result<DocInfo, PdfError> {
        let page = PageSize {
            width: 595.0,
            height: 842.0,
        };
        Ok(DocInfo {
            pages: vec![page],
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

    fn submit(
        &self,
        _: JobSpec,
        _: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Box<dyn RunningJob>, PdfError> {
        Err(PdfError::internal("not used"))
    }

    fn release(&self, _: &std::path::Path) {}
}

/// A hand that scribbles all over the page, in units of the window: some units at each point, never
/// perfectly smooth.
fn hand(i: usize) -> Point {
    let t = i as f64 / 40.0;
    let shake = |k: f64| (i as f64 * k).sin() * 0.4;
    Point::new(
        300.0 + 230.0 * (t * 0.37).sin() + 40.0 * (t * 2.1).cos() + shake(1.7),
        420.0 + 330.0 * (t * 0.23).cos() + 40.0 * (t * 1.9).sin() + shake(2.3),
    )
}

fn pointer(i: usize) -> Pointer {
    let at = hand(i);
    Pointer::new(at.x, at.y)
}

const LAST: usize = 100;

fn main() {
    let most = std::env::args().nth(1).and_then(|most| most.parse().ok());
    let most: usize = most.unwrap_or(usize::MAX);
    for opacity in [1.0, 0.5] {
        println!(
            "opacity {opacity}: points, a movement (median, longest), the release, then the pointer over it, a new frame"
        );
        for count in [100, 1_000, 6_000, 50_000] {
            if count <= most {
                measure(count, opacity);
            }
        }
    }
    println!("a signature: points, a movement (median), all of it made again");
    for count in [100, 6_000, 15_000] {
        measure_signature(count);
    }
}

/// On the sheet where a person signs: a movement and what to paint, and the same all made again.
fn measure_signature(count: usize) {
    let mut signing = Signing::default();
    let start = hand(0);
    signing.press(start.x, start.y);
    let mut times = Vec::new();
    for i in 1..count {
        let at = hand(i);
        let start = Instant::now();
        signing.moved(at.x, at.y);
        black_box(signing.looks());
        times.push(start.elapsed());
    }
    let mut last = times.split_off(times.len() - LAST.min(times.len()));
    last.sort();
    let start = Instant::now();
    black_box(signing.look());
    let whole = start.elapsed();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    println!(
        "{count:>7} {:>8.3} ms {:>8.3} ms",
        ms(last[last.len() / 2]),
        ms(whole)
    );
}

fn measure(count: usize, opacity: f32) {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let background = Background::by_hand();
    let settings = Preferences::load(folder.path().join("settings.json"));
    let mut desk = Desk::with_background(
        Arc::new(Blank),
        settings,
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
            width: 600.0,
            height: 860.0,
            pixels: 2.0,
            per_point: 1.0,
        });
        editor.zoom_to(1.0, Point::new(0.0, 0.0));
        editor.go_to(PageKey(0));
        editor.choose_tool(Tool::Ink);
        editor.change(Change::Opacity(opacity));
        editor.press(pointer(0));
    });
    let edit = |desk: &mut Desk, work: &mut dyn FnMut(&mut Editor)| {
        desk.edit(|editor| work(editor));
    };
    let start = Instant::now();
    for i in 1..count - LAST.min(count - 1) {
        edit(&mut desk, &mut |editor| editor.moved(pointer(i)));
    }
    let before = start.elapsed();
    let mut frame = desk.editor().expect("open").frame();
    let mut times = Vec::new();
    let mut largest: f64 = 0.0;
    for i in count - LAST.min(count - 1)..count {
        let start = Instant::now();
        edit(&mut desk, &mut |editor| editor.moved(pointer(i)));
        let now = desk.editor().expect("open").frame();
        let changes = black_box(now.changes_from(&frame));
        times.push(start.elapsed());
        if let Damage::Parts(parts) = changes {
            let area = |part: &pdfapp_page::Rect| part.size().width * part.size().height;
            largest = largest.max(parts.iter().map(area).sum());
        }
        frame = now;
    }
    times.sort();
    let start = Instant::now();
    edit(&mut desk, &mut |editor| editor.release(pointer(count)));
    let now = desk.editor().expect("open").frame();
    black_box(now.changes_from(&frame));
    let release = start.elapsed();
    edit(&mut desk, &mut |editor| {
        editor.run(Command::Escape);
    });
    let runs = 50;
    let start = Instant::now();
    for i in 0..runs {
        let at = Point::new(300.0 + i as f64, 400.0);
        black_box(desk.editor().map(|editor| editor.cursor(at)));
    }
    let hover = start.elapsed() / runs;
    let start = Instant::now();
    for _ in 0..runs {
        black_box(desk.editor().map(Editor::frame));
    }
    let again = start.elapsed() / runs;
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    let objects = desk.editor().map_or(0, |editor| editor.objects().len());
    println!(
        "{count:>7} {:>8.3} {:>8.3} ms {:>8.2} ms {:>8.3} ms {:>8.3} ms; {objects} objects, at most {largest:.0} square units painted, {:.1} s for all before",
        ms(times[times.len() / 2]),
        ms(times[times.len() - 1]),
        ms(release),
        ms(hover),
        ms(again),
        before.as_secs_f64(),
    );
}
