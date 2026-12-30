//! The editor with the real worker, when the worker dies, the file changes, and the pages are heavy.
//! In a program of its own: it stops its own workers.
//!
//! `PDFAPP_STRESS=50` plays each as many times.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, ToolId};
use pdfapp_desk::editor::*;
use pdfapp_desk::{Desk, EngineService, Preferences};
use pdfapp_page::{PageKey, Point};
use pdfapp_testkit::{Page, PdfBuilder};

/// One at a time: they stop the workers of this program.
static ALONE: Mutex<()> = Mutex::new(());

fn times(usual: usize) -> usize {
    let times = std::env::var("PDFAPP_STRESS").ok();
    times.and_then(|times| times.parse().ok()).unwrap_or(usual)
}

fn worker() -> PathBuf {
    let program = std::env::current_exe().unwrap();
    let mut folders = program.ancestors();
    folders
        .find_map(|folder| Some(folder.join("pdfapp-worker")).filter(|path| path.is_file()))
        .expect("the worker is not built: run cargo test --workspace")
}

struct Window {
    desk: Desk,
    woken: mpsc::Receiver<()>,
}

impl Window {
    fn open(folder: &Path) -> Window {
        let (wake, woken) = mpsc::channel();
        let mut desk = Desk::new(
            Arc::new(EngineService::with_worker(worker(), Lang::En)),
            Preferences::load(folder.join("settings/settings.json")),
            Lang::En,
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        desk.add(vec![folder.join("a.pdf")], None);
        desk.choose(ToolId::Edit);
        let mut window = Window { desk, woken };
        window.wait("the document", |desk| desk.editor().is_some());
        let screen = Screen {
            width: 900.0,
            height: 700.0,
            pixels: 2.0,
            per_point: 1.0,
        };
        window.desk.edit(|editor| {
            editor.set_screen(screen);
            editor.zoom_to(1.0, Point::new(0.0, 0.0));
        });
        window
    }

    #[track_caller]
    fn wait(&mut self, what: &str, is_done: impl Fn(&Desk) -> bool) {
        let limit = Instant::now() + Duration::from_secs(40);
        while !is_done(&self.desk) {
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "it takes too long: {what}");
            let _ = self
                .woken
                .recv_timeout(left.min(Duration::from_millis(100)));
            self.desk.pump();
        }
    }

    /// Lets some time go by, taking in what comes.
    fn go_on(&mut self, time: Duration) {
        let limit = Instant::now() + time;
        while let Some(left) = limit.checked_duration_since(Instant::now()) {
            let _ = self.woken.recv_timeout(left);
            self.desk.pump();
        }
    }
}

/// The first page in sight is sharp all over, with what the annotations tint.
fn is_sharp(desk: &Desk) -> bool {
    let Some(editor) = desk.editor() else {
        return false;
    };
    is_page_sharp(&editor.frame(), 0)
}

fn is_page_sharp(frame: &Frame, place: usize) -> bool {
    let page = &frame.pages[place];
    // It would stay so, and waiting would only hide it.
    assert_ne!(
        page.sheet,
        SheetState::Failed,
        "a page that has nothing wrong"
    );
    let screen = frame.screen;
    let height = page.place.bottom.min(screen.height) - page.place.top.max(0.0);
    let is_whole = |scale: f64| (scale - screen.pixels).abs() < 0.05;
    let sharp = page.marks.iter().filter_map(|mark| match mark {
        Mark::Piece(piece) => Some(piece),
        _ => None,
    });
    let covered: f64 = sharp
        // One of a single colour is of a single pixel.
        .filter(|piece| {
            let (from, to) = (piece.from.size(), piece.to.size());
            is_whole(from.width / to.width) || from.width == 1.0
        })
        .map(|piece| piece.to.size().width * piece.to.size().height)
        .sum();
    covered >= page.place.size().width * height - 1.0
}

fn has_tint(desk: &Desk) -> bool {
    desk.editor().is_some_and(|editor| {
        let frame = editor.frame();
        let mut marks = frame.pages[0].marks.iter();
        marks.any(|mark| matches!(mark, Mark::Multiply(_)))
    })
}

/// With a highlight on every page, and as many lines as asked.
fn document(pages: usize, lines: usize) -> Vec<u8> {
    let note = "/Annots [<< /Type /Annot /Subtype /Highlight /Rect [100 700 300 760] \
                /QuadPoints [100 760 300 760 100 700 300 700] /C [1 1 0] >>]";
    let mut content = String::new();
    for i in 0..lines {
        let (x, y) = ((i * 37) % 590, (i * 91) % 830);
        content += &format!("{x} {y} m {} {} l S\n", (x * 7) % 590, (y * 5) % 830);
    }
    let add = |pdf: PdfBuilder, page: usize| {
        pdf.page(Page::new(format!("p{page}")).entry(note).draw(&content))
    };
    (0..pages).fold(PdfBuilder::new(), add).build()
}

fn kill_workers() {
    let me = std::process::id().to_string();
    let args = ["-9", "-P", &me, "pdfapp-worker"];
    let _ = Program::new("pkill").args(args).status();
}

#[test]
fn the_annotations_come_also_when_the_worker_dies() {
    let _alone = ALONE.lock().unwrap_or_else(|gone| gone.into_inner());
    for round in 0..times(3) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.pdf"), document(3, 200)).unwrap();
        let mut window = Window::open(folder.path());
        // At a different moment of the opening each time.
        window.go_on(Duration::from_millis(round as u64 * 3 % 40));
        kill_workers();
        window.go_on(Duration::from_millis(5));
        kill_workers();
        window.wait(&format!("the page of round {round}"), is_sharp);
        window.wait(&format!("the highlight of round {round}"), has_tint);
    }
}

#[test]
fn a_file_written_again_while_scrolling_can_always_be_accepted() {
    let _alone = ALONE.lock().unwrap_or_else(|gone| gone.into_inner());
    for round in 0..times(3) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        std::fs::write(&path, document(9, 300)).unwrap();
        let mut window = Window::open(folder.path());
        window.desk.edit(|editor| editor.go_to(PageKey(7)));
        for step in 0..12 {
            window.desk.edit(|editor| editor.scroll_by(0.0, -300.0));
            window.go_on(Duration::from_millis(round as u64 % 5));
            if step == 5 {
                std::fs::write(&path, document(12, 300)).unwrap();
                window.desk.look_again();
            }
        }
        window.desk.edit(|editor| {
            editor.choose_tool(Tool::Rectangle);
            editor.run(Command::Insert)
        });
        window.go_on(Duration::from_millis(round as u64 * 7 % 50));
        window.desk.accept_new_document();
        window.wait(&format!("round {round}"), |desk| {
            let editor = desk.editor();
            desk.can_run() && editor.is_some_and(|editor| editor.page_count() == 12)
        });
        window.wait(&format!("the page of round {round}"), is_sharp);
        // Nothing that comes later takes it back.
        window.go_on(Duration::from_millis(60));
        assert!(window.desk.can_run(), "round {round}");
    }
}

/// After a flick through many heavy pages the one where it stops comes at once, and not after all
/// those passed.
#[test]
fn a_fast_scroll_ends_on_a_sharp_page() {
    let _alone = ALONE.lock().unwrap_or_else(|gone| gone.into_inner());
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.pdf"), document(300, 2500)).unwrap();
    let mut window = Window::open(folder.path());
    window.wait("the first page", is_sharp);
    // What one page costs.
    let start = Instant::now();
    window.desk.edit(|editor| editor.go_to(PageKey(150)));
    window.wait("one page", |desk| is_sharp(desk) && has_tint(desk));
    let one = start.elapsed();
    window.desk.edit(|editor| editor.go_to(PageKey(0)));
    for round in 0..times(2) as u32 {
        for page in 1..100 {
            window.desk.edit(|editor| editor.go_to(PageKey(page * 2)));
            window.go_on(Duration::from_millis(8));
        }
        let start = Instant::now();
        window
            .desk
            .edit(|editor| editor.go_to(PageKey(299 - round)));
        window.wait("the last page", |desk| is_sharp(desk) && has_tint(desk));
        let last = start.elapsed();
        println!("one page {one:?}, after a flick {last:?}");
        let most = one * 4 + Duration::from_millis(700);
        assert!(last < most, "{last:?}, and one page alone {one:?}");
        window.desk.edit(|editor| editor.go_to(PageKey(0)));
        window.wait("the first page", is_sharp);
    }
}

/// Twelve heavy pages. Drawing the third may never end: its pattern repeats a million times a million
/// times.
fn with_endless_page(is_endless: bool) -> Vec<u8> {
    let mut content = String::new();
    for i in 0..1500 {
        let (x, y) = ((i * 37) % 590, (i * 91) % 830);
        content += &format!("{x} {y} m {} {} l S\n", (x * 7) % 590, (y * 5) % 830);
    }
    let mut pdf = PdfBuilder::new();
    let step = if is_endless { "0.001" } else { "1200" };
    let pattern = pdf.stream(
        &format!(
            "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1200 1200] \
             /XStep {step} /YStep {step} /Resources << >>"
        ),
        b"q 1100 1100 100 100 re f Q",
    );
    for number in 0..12 {
        let page = Page::new(format!("p{number}")).draw(&content);
        pdf = pdf.page(if number == 2 {
            page.entry(&format!(
                "/Resources << /Pattern << /P1 {pattern} 0 R >> >>"
            ))
            .draw("q /Pattern cs /P1 scn 0 0 595 842 re f Q")
        } else {
            page
        });
    }
    pdf.build()
}

/// A page that never ends holds one place for a few seconds, and then only when nothing else is
/// wanted: the others are drawn as quickly as if it were like them.
#[test]
fn a_page_that_never_ends_does_not_slow_the_others() {
    let _alone = ALONE.lock().unwrap_or_else(|gone| gone.into_inner());
    let visit = |is_endless: bool| {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.pdf"), with_endless_page(is_endless)).unwrap();
        let mut window = Window::open(folder.path());
        // Two or three pages in the window.
        window
            .desk
            .edit(|editor| editor.zoom_to(0.4, Point::default()));
        let mut times = Vec::new();
        for round in 0..2 {
            for page in [1, 2, 0, 5, 1, 8, 2, 10, 3, 1] {
                // Large enough or small enough to be drawn again every time.
                let zoom = 0.4 + f64::from(round * 20 + times.len() as u32) * 0.002;
                let start = Instant::now();
                window.desk.edit(|editor| {
                    editor.zoom_to(zoom, Point::default());
                    editor.go_to(PageKey(page));
                });
                window.wait(&format!("around page {page}"), |desk| {
                    let frame = desk.editor().unwrap().frame();
                    let mut places = 0..frame.pages.len();
                    places.all(|place| {
                        let is_it = is_endless && frame.pages[place].page == PageKey(2);
                        is_it || is_page_sharp(&frame, place)
                    })
                });
                times.push(start.elapsed());
            }
            // Long enough for it to be known, and to be tried again.
            window.go_on(Duration::from_millis(5500));
        }
        let frame = window.desk.editor().unwrap().frame();
        let state = |page| {
            let mut pages = frame.pages.iter();
            pages.find(|one| one.page == PageKey(page)).unwrap().sheet
        };
        if is_endless {
            assert_eq!(state(2), SheetState::Waiting, "a sheet to write on");
        }
        let total: Duration = times.iter().sum();
        (total, times.into_iter().max().unwrap())
    };
    let (usual, usual_most) = visit(false);
    let (total, most) = visit(true);
    println!("in all {usual:?}, beside it {total:?}; the slowest {usual_most:?}, {most:?}");
    assert!(
        total < usual * 2 + Duration::from_secs(1),
        "{total:?}, {usual:?}"
    );
    assert!(
        most < usual_most * 3 + Duration::from_secs(1),
        "{most:?}, {usual_most:?}"
    );
}
