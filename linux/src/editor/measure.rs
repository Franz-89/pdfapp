//! How fast the editor is. With `PDFAPP_MEASURE_EDITOR=1` in the environment the first document given to the
//! window is opened in it, something is added, dragged and scrolled, and the zoom is changed. It prints what it
//! has measured, and quits.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use pdfapp_core::ToolId;
use pdfapp_desk::editor::{Change, Command, Editor, Pointer, Tool};
use pdfapp_page::{Motion, PageKey, Point};

use super::EditorView;

const VARIABLE: &str = "PDFAPP_MEASURE_EDITOR";
/// How many frames something is dragged for, and scrolled for.
const FRAMES: usize = 240;
const LETTERS: usize = 60;
/// How many frames a line is drawn by hand for.
const STROKE: usize = 200;
/// How many things are on the page while one of them is dragged.
const THINGS: usize = 20;
/// Longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

/// When each frame was painted.
type Painted = Rc<RefCell<Vec<Instant>>>;

pub fn start_if_asked(view: &Rc<EditorView>) {
    if std::env::var_os(VARIABLE).is_none_or(|value| value != "1") {
        return;
    }
    let view = view.clone();
    glib::spawn_future_local(async move {
        // The window is there and the document has been read.
        glib::timeout_future(Duration::from_secs(4)).await;
        measure(&view).await;
        if let Some(window) = view.session_window() {
            window.destroy();
        }
    });
}

async fn measure(view: &Rc<EditorView>) {
    let Some(clock) = view
        .session_window()
        .and_then(|window| window.frame_clock())
    else {
        return;
    };
    let painted: Painted = Rc::default();
    let all = painted.clone();
    clock.connect_after_paint(move |_| all.borrow_mut().push(Instant::now()));

    let start = Instant::now();
    view.session.run(|desk| desk.choose(ToolId::Edit));
    let seen = until(&painted, start, || view.canvas.is_drawn()).await;
    let sharp = until(&painted, start, || view.canvas.is_sharp()).await;
    println!("page seen after {seen:.0} ms, sharp after {sharp:.0} ms");
    glib::timeout_future(Duration::from_secs(1)).await;

    let at = |x: f64, y: f64| {
        let to_window = view
            .session
            .read(|desk| Some(desk.editor()?.view().to_window(PageKey(0))));
        to_window.map_or(Point::default(), |to| to.apply(Point::new(x, y)))
    };
    for thing in 0..THINGS {
        let (x, y) = (
            (thing % 5) as f64 * 100.0 + 40.0,
            (thing / 5) as f64 * 70.0 + 40.0,
        );
        view.edit(|editor| editor.choose_tool(Tool::Ellipse));
        drag(view, at(x, y), [at(x + 80.0, y + 50.0)]);
    }
    // One of them, from its line on the left, in small steps.
    let from = at(40.0, 65.0);
    painted.borrow_mut().clear();
    view.edit(|editor| editor.press(pointer(from)));
    for step in 0..FRAMES {
        let turn = step as f64 / 40.0;
        let to = Point::new(
            from.x + turn.sin() * 150.0 + step as f64 * 0.3,
            from.y + turn * 20.0,
        );
        let before = view.canvas.shown();
        view.edit(|editor| editor.moved(pointer(to)));
        // A guide can hold it where it is: then there is nothing to paint, and nothing to wait for.
        if view.canvas.shown() != before {
            next(&painted).await;
        }
    }
    tell("dragging", &painted);
    view.edit(Editor::give_up);

    for zoom in [2.0, 1.0, 4.0] {
        glib::timeout_future(Duration::from_secs(1)).await;
        let start = Instant::now();
        view.edit(|editor| editor.zoom_to(zoom, Point::new(300.0, 200.0)));
        next(&painted).await;
        let answer = start.elapsed().as_secs_f64() * 1e3;
        let sharp = until(&painted, start, || view.canvas.is_sharp()).await;
        println!(
            "zoom to {:.0}%: seen after {answer:.0} ms, sharp after {sharp:.0} ms",
            zoom * 100.0
        );
    }
    view.edit(|editor| editor.zoom_to(1.0, Point::default()));
    glib::timeout_future(Duration::from_secs(1)).await;
    painted.borrow_mut().clear();
    for _ in 0..FRAMES {
        view.edit(|editor| editor.scroll_by(0.0, 24.0));
        next(&painted).await;
    }
    tell("scrolling", &painted);

    view.edit(|editor| editor.go_to(PageKey(0)));
    for (points, opacity) in [(6_000, 1.0), (6_000, 0.5), (20_000, 1.0), (20_000, 0.5)] {
        glib::timeout_future(Duration::from_secs(1)).await;
        view.edit(|editor| editor.choose_tool(Tool::Ink));
        view.edit(|editor| editor.change(Change::Opacity(opacity)));
        // As somebody who covers a page without lifting the pen.
        let place = |step: usize| {
            let turn = step as f64 / 12.0;
            let (line, along) = (step / 1_000, (step % 1_000) as f64 / 1_000.0);
            let (x, y) = (60.0 + along * 450.0, 90.0 + line as f64 * 22.0);
            pointer(at(x + turn.sin() * 8.0, y + turn.cos() * 9.0))
        };
        let from = place(0);
        view.edit(|editor| editor.press(from));
        let drawn: Vec<Pointer> = (1..points).map(place).collect();
        view.edit(|editor| editor.moved_through(&drawn));
        glib::timeout_future(Duration::from_secs(1)).await;
        painted.borrow_mut().clear();
        let mut times = Vec::new();
        for step in points..points + STROKE {
            let to = place(step);
            let start = work();
            view.edit(|editor| editor.moved(to));
            next(&painted).await;
            times.push(work() - start);
        }
        times.sort_by(f64::total_cmp);
        let what = format!(
            "drawing by hand after {points} points at {:.0}%, of work {:.1} ms, longest {:.1} ms",
            opacity * 100.0,
            times[STROKE / 2],
            times[STROKE - 1]
        );
        tell(&what, &painted);
        let to = place(points + STROKE);
        view.edit(|editor| editor.release(to));
        view.run(Command::Undo);
    }

    for letters in [1_000, 100_000] {
        view.edit(|editor| editor.zoom_to(1.0, Point::default()));
        view.edit(|editor| editor.go_to(PageKey(0)));
        view.edit(|editor| editor.choose_tool(Tool::Text));
        drag(view, at(60.0, 60.0), [at(500.0, 100.0)]);
        let words = "Some words of a contract, one after the other. ".repeat(letters / 47);
        view.edit(|editor| editor.type_text(&words));
        // In sight, with all the rest after it.
        view.edit(|editor| editor.go(Motion::TextStart, false));
        view.edit(|editor| editor.go(Motion::Down, false));
        glib::timeout_future(Duration::from_secs(3)).await;
        let length = view
            .session
            .read(|desk| Some(desk.editor()?.typing()?.text().len()));
        let mut times = Vec::new();
        let worked = work();
        for _ in 0..LETTERS {
            // As somebody who writes quickly.
            glib::timeout_future(Duration::from_millis(60)).await;
            let start = Instant::now();
            view.write(|editor| editor.type_text("a"));
            next(&painted).await;
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        let worked = (work() - worked) / LETTERS as f64;
        times.sort_by(f64::total_cmp);
        println!(
            "a letter after {}: seen after {:.1} ms, longest {:.1} ms, of work {worked:.1} ms",
            length.unwrap_or_default(),
            times[LETTERS / 2],
            times[LETTERS - 1]
        );
        view.edit(|editor| editor.choose_tool(Tool::Select));
        view.run(Command::Undo);
    }
}

/// How long this thread has worked since it began, in milliseconds.
fn work() -> f64 {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let nanoseconds = told.split(' ').next().and_then(|first| first.parse().ok());
    nanoseconds.unwrap_or(f64::NAN) / 1e6
}

fn pointer(at: Point) -> Pointer {
    Pointer::new(at.x, at.y)
}

fn drag(view: &EditorView, from: Point, to: impl IntoIterator<Item = Point>) {
    view.edit(|editor| editor.press(pointer(from)));
    let mut last = from;
    for at in to {
        view.edit(|editor| editor.moved(pointer(at)));
        last = at;
    }
    view.edit(|editor| editor.release(pointer(last)));
}

/// Milliseconds from the start to the first frame painted after something has become true.
async fn until(painted: &Painted, start: Instant, is_so: impl Fn() -> bool) -> f64 {
    while !is_so() && start.elapsed() < PATIENCE {
        glib::timeout_future(Duration::from_millis(1)).await;
    }
    next(painted).await;
    match start.elapsed() < PATIENCE {
        true => start.elapsed().as_secs_f64() * 1e3,
        false => f64::NAN,
    }
}

/// The next frame, or a moment when nothing is left to paint.
async fn next(painted: &Painted) {
    let (before, start) = (painted.borrow().len(), Instant::now());
    while painted.borrow().len() == before && start.elapsed() < Duration::from_millis(300) {
        glib::timeout_future(Duration::from_millis(1)).await;
    }
}

fn tell(what: &str, painted: &Painted) {
    let painted = painted.borrow();
    let mut apart: Vec<f64> = painted
        .windows(2)
        .map(|two| (two[1] - two[0]).as_secs_f64() * 1e3)
        .collect();
    apart.sort_by(f64::total_cmp);
    if apart.is_empty() {
        return println!("{what}: no frame was painted");
    }
    let at = |share: f64| apart[((apart.len() - 1) as f64 * share) as usize];
    println!(
        "{what}: {} frames, middle {:.1} ms, 99% {:.1} ms, longest {:.1} ms, over 33 ms: {}",
        painted.len(),
        at(0.5),
        at(0.99),
        at(1.0),
        apart.iter().filter(|&&time| time > 33.4).count()
    );
}
