//! The editor with the real worker, when the worker dies, the file changes, and the pages are heavy.
//! In a program of its own: it stops its own workers.
//!
//! `PDFAPP_STRESS=50` plays each as many times.

#![cfg(unix)]

mod window;

use std::process::Command as Program;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pdfapp_desk::Desk;
use pdfapp_desk::editor::*;
use pdfapp_page::PageKey;
use pdfapp_testkit::{Page, PdfBuilder};
use window::{Window, is_page_sharp};

/// One at a time: they stop the workers of this program.
static ALONE: Mutex<()> = Mutex::new(());

fn times(usual: usize) -> usize {
    let times = std::env::var("PDFAPP_STRESS").ok();
    times.and_then(|times| times.parse().ok()).unwrap_or(usual)
}

/// The first page in sight is sharp all over, with what the annotations tint.
fn is_sharp(desk: &Desk) -> bool {
    let Some(editor) = desk.editor() else {
        return false;
    };
    is_page_sharp(&editor.frame(), 0)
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
