//! How smooth many pages are. With `PDFAPP_MEASURE_PAGES=1` in the environment the first document
//! shown page by page scrolls by itself over a thousand pages. Then it selects all of them and
//! moves a thousand. It prints how long the frames took, and quits.

use std::cell::{Cell as Value, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};

use super::PagesView;

pub const VARIABLE: &str = "PDFAPP_MEASURE_PAGES";

/// How long it takes to go over the pages. It is about two screens a second.
const SECONDS: f64 = 30.0;
const PAGES: f64 = 1000.0;

/// What was measured of each frame, in milliseconds.
#[derive(Default)]
struct Frames {
    /// From one to the next, as the clock of the frames says.
    apart: Vec<f64>,
    /// The same by the clock of the computer, which does not round it to the screen's.
    really: Vec<f64>,
    /// Finding the places and filling them with other pages.
    placing: Vec<f64>,
    /// Drawing, which here may be without a graphics card.
    drawing: Vec<f64>,
}

fn told(name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
    if times.is_empty() {
        return;
    }
    println!(
        "{name}: {} frames, middle {:.1} ms, 99% {:.1} ms, longest {:.1} ms, over 33 ms: {}",
        times.len(),
        at(0.5),
        at(0.99),
        at(1.0),
        times.iter().filter(|&&time| time > 33.4).count()
    );
}

impl PagesView {
    /// Starts when the pages are there and the first pictures have had their time.
    pub(super) fn measure_if_asked(self: &Rc<Self>) {
        if std::env::var_os(VARIABLE).is_none_or(|value| value != "1") {
            return;
        }
        let view = self.clone();
        glib::timeout_add_local_once(Duration::from_secs(3), move || {
            if let Some(clock) = view.grid.frame_clock() {
                view.measure(&clock);
            }
        });
    }

    fn measure(self: Rc<Self>, clock: &gdk::FrameClock) {
        let frames = Rc::new(RefCell::new(Frames::default()));
        let since = Rc::new(Value::new(Instant::now()));
        let milliseconds = |since: &Value<Instant>| {
            let now = Instant::now();
            now.duration_since(since.replace(now)).as_secs_f64() * 1e3
        };
        let start = since.clone();
        clock.connect_update(move |_| start.set(Instant::now()));
        let (all, from) = (frames.clone(), since.clone());
        // Those of GTK come first: here its work is done.
        clock.connect_layout(move |_| all.borrow_mut().placing.push(milliseconds(&from)));
        let (all, from) = (frames.clone(), since);
        let last = Value::new(None);
        clock.connect_paint(move |_| {
            let mut all = all.borrow_mut();
            all.drawing.push(milliseconds(&from));
            let now = Instant::now();
            if let Some(last) = last.replace(Some(now)) {
                let apart: Duration = now - last;
                all.really.push(apart.as_secs_f64() * 1e3);
            }
        });

        let place = self.scrolled.vadjustment();
        let share = PAGES / f64::from(self.places.n_items().max(1));
        let end = (place.upper() - place.page_size()) * share.min(1.0);
        let (first, before) = (Value::new(None), Value::new(None));
        let view = self.clone();
        self.grid.add_tick_callback(move |_, clock| {
            let now = clock.frame_time();
            let start = first.get().unwrap_or(now);
            first.set(Some(start));
            if let Some(before) = before.replace(Some(now)) {
                let apart = (now - before) as f64 / 1e3;
                frames.borrow_mut().apart.push(apart);
            }
            let share = (now - start) as f64 / 1e6 / SECONDS;
            place.set_value(end * share.min(1.0));
            if share < 1.0 {
                return glib::ControlFlow::Continue;
            }
            let frames = frames.take();
            told("from a frame to the next", frames.apart);
            told("the same, really", frames.really);
            told("placing", frames.placing);
            told("drawing", frames.drawing);
            glib::spawn_future_local(view.clone().measure_changes());
            glib::ControlFlow::Break
        });
    }

    async fn measure_changes(self: Rc<Self>) {
        let moved = 1000.min(self.places.n_items());
        let some = gtk::Bitset::new_range(0, moved);
        let all = gtk::Bitset::new_range(0, self.places.n_items());
        self.time("selecting all the pages", Self::select_all).await;
        let select = move |view: &Self| {
            view.selection.set_selection(&some, &all);
        };
        self.time("selecting a thousand", select).await;
        self.time("moving them to the end", |view| view.shift(1_000_000))
            .await;
        self.time("undoing it", |view| view.session.run(|desk| desk.undo()))
            .await;
        std::process::exit(0);
    }

    async fn time(&self, name: &str, change: impl Fn(&Self)) {
        glib::timeout_future(Duration::from_millis(500)).await;
        let start = Instant::now();
        change(self);
        let done = start.elapsed();
        next_frame(&self.grid).await;
        let seen = start.elapsed();
        println!(
            "{name}: {:.0} ms, on screen after {:.0} ms",
            done.as_secs_f64() * 1e3,
            seen.as_secs_f64() * 1e3
        );
    }
}

/// When the next frame has been drawn.
async fn next_frame(grid: &gtk::GridView) {
    let (Some(clock), drawn) = (grid.frame_clock(), Rc::new(Value::new(false))) else {
        return;
    };
    let this = drawn.clone();
    let painted = clock.connect_after_paint(move |_| this.set(true));
    grid.queue_draw();
    while !drawn.get() {
        glib::timeout_future(Duration::from_millis(1)).await;
    }
    clock.disconnect(painted);
}
