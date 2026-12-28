//! How soon a document is seen, and how much memory the app takes. With
//! `PDFAPP_MEASURE_FIRST_PAGE=folder` in the environment the app adds the documents of that folder by
//! itself, writes what it has measured in the file in `PDFAPP_MEASURE_FIRST_PAGE_FILE`, or on the
//! standard error, and ends. The folder has `first.pdf`, which is timed, and many others in `many`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::{Shell, TIMER_MEASURE};
use crate::ui::{Event, Held, Item, Shortcut, ShortcutKey};

/// How many times the document is timed.
const TIMES: usize = 5;
/// Longer than one takes. Whatever is wrong must not keep the computer busy for ever.
const PATIENCE: Duration = Duration::from_secs(20);

pub struct FirstPage {
    folder: PathBuf,
    file: Option<PathBuf>,
    stage: Stage,
    lines: String,
}

#[derive(Clone, Copy)]
enum Stage {
    /// The window has just opened, and gets ready.
    Opening,
    /// The document has been given, for the time with this number, from 1.
    Given(usize, Instant),
    /// It has been seen.
    Seen(usize),
    /// It has been taken away.
    Removed(usize),
    /// All the others have been given.
    Many,
    Done,
}

impl FirstPage {
    pub fn if_asked() -> Option<FirstPage> {
        let folder = std::env::var_os("PDFAPP_MEASURE_FIRST_PAGE")?;
        Some(FirstPage {
            folder: folder.into(),
            file: std::env::var_os("PDFAPP_MEASURE_FIRST_PAGE_FILE").map(PathBuf::from),
            stage: Stage::Opening,
            lines: String::new(),
        })
    }
}

impl Shell {
    /// Once the window is open.
    pub(super) fn start_measuring_the_first_page(&self) {
        if self.first_page.borrow().is_some() {
            self.set_timer(TIMER_MEASURE, Some(3000));
        }
    }

    /// After every drawing: the page may be on the screen now.
    pub(super) fn measure_first_page(&self) {
        let Some(Stage::Given(time, start)) = self.first_page_stage() else {
            return;
        };
        let elapsed = start.elapsed();
        let is_seen = self.pictures() > 0;
        if !is_seen && elapsed < PATIENCE {
            return;
        }
        let line = if is_seen {
            let milliseconds = elapsed.as_secs_f64() * 1e3;
            format!("first page, time {time}: {milliseconds:.0} ms")
        } else {
            format!("first page, time {time}: never")
        };
        self.write_first_page(&line, Stage::Seen(time));
        self.set_timer(TIMER_MEASURE, Some(2000));
    }

    /// The next thing to do, when the last one has had its time.
    pub(super) fn go_on_measuring(&self) {
        self.set_timer(TIMER_MEASURE, None);
        let folder = match &*self.first_page.borrow() {
            Some(measure) => measure.folder.clone(),
            None => return,
        };
        let give = |time| {
            self.set_first_page(Stage::Given(time, Instant::now()));
            self.tell(Event::Handed(vec![folder.join("first.pdf")]));
        };
        match self.first_page_stage() {
            Some(Stage::Opening) => {
                self.write_first_page(&memory("no files"), Stage::Opening);
                give(1);
            }
            Some(Stage::Seen(time)) => {
                if time == 1 {
                    self.write_first_page(&memory("1 file of 100 pages"), Stage::Seen(time));
                }
                for (key, ctrl) in [
                    (ShortcutKey::Letter('A'), true),
                    (ShortcutKey::Delete, false),
                ] {
                    let held = Held {
                        ctrl,
                        ..Held::default()
                    };
                    self.tell(Event::Pressing(Shortcut {
                        key,
                        held,
                        in_field: false,
                    }));
                }
                self.set_first_page(Stage::Removed(time));
                self.set_timer(TIMER_MEASURE, Some(1000));
            }
            Some(Stage::Removed(time)) if time < TIMES => give(time + 1),
            Some(Stage::Removed(_)) => {
                self.set_first_page(Stage::Many);
                self.tell(Event::Handed(vec![folder.join("many")]));
                self.set_timer(TIMER_MEASURE, Some(20_000));
            }
            Some(Stage::Many) => {
                let what = format!("{} files", self.files_in_the_grid());
                self.write_first_page(&memory(&what), Stage::Done);
                if let Some(measure) = &*self.first_page.borrow() {
                    let _ = match &measure.file {
                        Some(file) => std::fs::write(file, &measure.lines),
                        None => std::io::stderr().write_all(measure.lines.as_bytes()),
                    };
                }
                let window = Some(self.window());
                // SAFETY: a message to a window of ours.
                let _ = unsafe { PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            Some(Stage::Given(..) | Stage::Done) | None => {}
        }
    }

    fn first_page_stage(&self) -> Option<Stage> {
        self.first_page.borrow().as_ref().map(|one| one.stage)
    }

    fn set_first_page(&self, stage: Stage) {
        if let Some(measure) = &mut *self.first_page.borrow_mut() {
            measure.stage = stage;
        }
    }

    fn write_first_page(&self, line: &str, next: Stage) {
        if let Some(measure) = &mut *self.first_page.borrow_mut() {
            let _ = writeln!(measure.lines, "{line}");
            measure.stage = next;
        }
    }

    /// How many documents show their first page.
    fn pictures(&self) -> usize {
        let has_picture = |item: &&Item| {
            let sheet = item.element().and_then(|element| element.as_sheet());
            sheet.is_some_and(|sheet| sheet.picture.is_some())
        };
        self.view().items().iter().filter(has_picture).count()
    }

    fn files_in_the_grid(&self) -> usize {
        let view = self.view();
        let counts = view
            .items()
            .iter()
            .filter_map(|item| Some(item.plan?.count));
        counts.max().unwrap_or(0)
    }
}

/// What the app and its workers have in memory now: all of it, and what is of nobody else.
fn memory(what: &str) -> String {
    let own = std::process::id();
    let (app, app_own) = memory_of(own);
    let workers: Vec<(usize, usize)> = children_of(own).into_iter().map(memory_of).collect();
    let all: usize = workers.iter().map(|one| one.0).sum();
    let theirs: usize = workers.iter().map(|one| one.1).sum();
    let mb = |bytes: usize| bytes >> 20;
    format!(
        "memory with {what}: app {} MB ({} its own), {} workers {} MB ({} their own)",
        mb(app),
        mb(app_own),
        workers.len(),
        mb(all),
        mb(theirs)
    )
}

/// In bytes.
fn memory_of(process: u32) -> (usize, usize) {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the handle is closed, and the larger structure begins with the other one.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return (0, 0);
        };
        let place = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
        let _ = GetProcessMemoryInfo(handle, place, size);
        let _ = CloseHandle(handle);
    }
    (counters.WorkingSetSize, counters.PrivateUsage)
}

fn children_of(parent: u32) -> Vec<u32> {
    let mut children = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot is closed, and the entry says its size.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return children;
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            if entry.th32ParentProcessID == parent {
                children.push(entry.th32ProcessID);
            }
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    children
}
