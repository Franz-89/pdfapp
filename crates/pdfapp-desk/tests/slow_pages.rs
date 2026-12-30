//! Pages that take long, or for ever, beside the others: with the real worker process.

mod window;

use std::time::{Duration, Instant};

use pdfapp_desk::editor::*;
use pdfapp_page::{PageKey, Point};
use pdfapp_testkit::{Page, PdfBuilder};
use window::{Window, is_page_sharp};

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

/// A page that never ends holds one place at most, and gives it after a few seconds when another one
/// waits: the others are drawn as quickly as if it were like them.
#[test]
fn a_page_that_never_ends_does_not_slow_the_others() {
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
