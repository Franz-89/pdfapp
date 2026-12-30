//! A window of the editor with the real worker process, without anything on the screen.
//!
//! The worker is another package: run the tests of the whole workspace to build it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, ToolId};
use pdfapp_desk::editor::*;
use pdfapp_desk::{Desk, EngineService, Preferences};
use pdfapp_page::Point;

pub fn worker() -> PathBuf {
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    let program = std::env::current_exe().unwrap();
    let mut folders = program.ancestors();
    folders
        .find_map(|folder| Some(folder.join(&name)).filter(|path| path.is_file()))
        .expect("the worker is not built: run cargo test --workspace")
}

pub struct Window {
    pub desk: Desk,
    woken: mpsc::Receiver<()>,
}

impl Window {
    /// With the file `a.pdf` of this folder, at 100%.
    pub fn open(folder: &Path) -> Window {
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
    pub fn wait(&mut self, what: &str, is_done: impl Fn(&Desk) -> bool) {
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
    pub fn go_on(&mut self, time: Duration) {
        let limit = Instant::now() + time;
        while let Some(left) = limit.checked_duration_since(Instant::now()) {
            let _ = self.woken.recv_timeout(left);
            self.desk.pump();
        }
    }
}

/// All that is seen of a page is sharp, from its place among those in the window.
pub fn is_page_sharp(frame: &Frame, place: usize) -> bool {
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
