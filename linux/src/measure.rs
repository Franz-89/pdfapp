//! How soon a document is seen, and how much memory the app takes. With
//! `PDFAPP_MEASURE_FIRST_PAGE=folder` in the environment the app adds the documents of that folder by
//! itself, prints what it has measured, and quits. The folder is made by `papers measure`: it has
//! `first.pdf`, which is timed, and many others in `many`.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use pdfapp_desk::{FileId, FileState};

use crate::window::Window;

/// How many times the document is timed.
const TIMES: usize = 5;
/// Longer than anything here takes. Whatever is wrong must not keep the computer busy for ever.
const PATIENCE: Duration = Duration::from_secs(90);

/// The folder, when the environment asks for the measure.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("PDFAPP_MEASURE_FIRST_PAGE").map(PathBuf::from)
}

pub fn start(window: Rc<Window>, folder: PathBuf) {
    glib::spawn_future_local(async move {
        // The window is there, and what is made ready in the background is ready.
        glib::timeout_future(Duration::from_secs(3)).await;
        tell_memory("no files");
        for time in 1..=TIMES {
            first_page(&window, folder.join("first.pdf"), time).await;
            if time == 1 {
                glib::timeout_future(Duration::from_secs(2)).await;
                tell_memory("1 file of 100 pages");
            }
            let all = window.session.read(|desk| desk.shown().to_vec());
            window
                .session
                .run(|desk| desk.remove(&all.into_iter().collect()));
            glib::timeout_future(Duration::from_secs(1)).await;
        }
        many_files(&window, folder.join("many")).await;
        window.root.close();
    });
}

/// From when the file is given to the window until its first page has been painted.
async fn first_page(window: &Rc<Window>, file: PathBuf, time: usize) {
    let (known, drawn, painted) = (Rc::default(), Rc::default(), Rc::default());
    let start = Instant::now();
    let once = move |when: &Rc<Cell<Option<Duration>>>| {
        if when.get().is_none() {
            when.set(Some(start.elapsed()));
        }
    };
    let Some(clock) = window.root.frame_clock() else {
        return;
    };
    let (view, when) = (Rc::downgrade(window), Rc::clone(&painted));
    let painting = clock.connect_after_paint(move |_| {
        // What has just been painted had the picture.
        if view.upgrade().is_some_and(|view| view.desk.pictures() > 0) {
            once(&when);
        }
    });
    window.session.add(vec![file], None);
    while painted.get().is_none() && start.elapsed() < PATIENCE {
        glib::timeout_future(Duration::from_millis(1)).await;
        if is_known(window, 1) {
            once(&known);
        }
        if window.desk.pictures() > 0 {
            once(&drawn);
        }
    }
    clock.disconnect(painting);
    let told = |when: &Cell<Option<Duration>>| {
        when.get().map_or("never".to_owned(), |time| {
            format!("{:.0} ms", time.as_secs_f64() * 1e3)
        })
    };
    println!(
        "first page, time {time}: {} (read after {}, drawn after {})",
        told(&painted),
        told(&known),
        told(&drawn)
    );
}

async fn many_files(window: &Rc<Window>, folder: PathBuf) {
    let start = Instant::now();
    let count = std::fs::read_dir(&folder).map_or(0, Iterator::count);
    window.session.add(vec![folder], None);
    while !is_known(window, count) && start.elapsed() < PATIENCE {
        glib::timeout_future(Duration::from_millis(5)).await;
    }
    let known = start.elapsed();
    let is_ready = |id: &&FileId| {
        let file = window.session.read(|desk| desk.file(**id));
        file.is_some_and(|file| file.state == FileState::Ready)
    };
    let shown = window.session.read(|desk| desk.shown().to_vec());
    println!(
        "{} files of {count} read after {:.0} ms",
        shown.iter().filter(is_ready).count(),
        known.as_secs_f64() * 1e3
    );
    // The pictures of those in sight.
    glib::timeout_future(Duration::from_secs(5)).await;
    tell_memory(&format!("{count} files"));
}

fn is_known(window: &Window, count: usize) -> bool {
    window.session.read(|desk| {
        let state = |id: &FileId| desk.file(*id).map(|file| file.state);
        let shown = desk.shown();
        shown.len() == count
            && shown
                .iter()
                .all(|id| state(id) != Some(FileState::Checking))
    })
}

/// What the app and its workers have in memory now, as the system counts it: all of it, and what
/// is of nobody else, without the libraries that other programs use too.
fn tell_memory(what: &str) {
    let own = std::process::id();
    let app = memory_of(own);
    let workers: Vec<(u64, u64)> = children_of(own).into_iter().map(memory_of).collect();
    let sum = |part: fn(&(u64, u64)) -> u64| workers.iter().map(part).sum::<u64>() / 1024;
    println!(
        "memory with {what}: app {} MB ({} its own), {} workers {} MB ({} their own)",
        app.0 / 1024,
        app.1 / 1024,
        workers.len(),
        sum(|one| one.0),
        sum(|one| one.1),
    );
}

/// In kB.
fn memory_of(process: u32) -> (u64, u64) {
    let text = std::fs::read_to_string(format!("/proc/{process}/smaps_rollup"));
    let text = text.unwrap_or_default();
    let field = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    (
        field("Rss:"),
        field("Private_Clean:") + field("Private_Dirty:"),
    )
}

fn children_of(parent: u32) -> Vec<u32> {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let numbers = processes.filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok());
    let is_child = |process: &u32| {
        let stat = std::fs::read_to_string(format!("/proc/{process}/stat")).unwrap_or_default();
        // The name, in brackets, may hold anything. Then come the state and the parent.
        let after_name = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        after_name.split_whitespace().nth(1) == Some(&parent.to_string())
    };
    numbers.filter(is_child).collect()
}
