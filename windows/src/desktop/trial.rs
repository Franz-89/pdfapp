//! Trial of a review: who calls, and how long things take.
use std::collections::HashMap;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::time::Instant;
use windows::Win32::System::Threading::GetCurrentThreadId;

static THREAD: AtomicU32 = AtomicU32::new(0);
static RIGHT: AtomicUsize = AtomicUsize::new(0);
static WRONG: AtomicUsize = AtomicUsize::new(0);
static TIMES: Mutex<Option<HashMap<&'static str, Vec<f64>>>> = Mutex::new(None);

pub fn log(line: &str) {
    if let Some(path) = std::env::var_os("PDFAPP_TRIAL_LOG")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}
pub fn start() {
    // SAFETY: only reads.
    THREAD.store(unsafe { GetCurrentThreadId() }, SeqCst);
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC {info}"))));
}
pub fn called() {
    // SAFETY: only reads.
    if unsafe { GetCurrentThreadId() } == THREAD.load(SeqCst) {
        RIGHT.fetch_add(1, SeqCst);
    } else {
        WRONG.fetch_add(1, SeqCst);
    }
}
pub fn time(what: &'static str, from: Instant) {
    let took = from.elapsed().as_secs_f64() * 1000.0;
    if let Ok(mut times) = TIMES.lock() {
        times
            .get_or_insert_default()
            .entry(what)
            .or_default()
            .push(took);
    }
}
pub fn end() {
    log(&format!(
        "calls of UIA: on the thread of the window {}, elsewhere {}",
        RIGHT.load(SeqCst),
        WRONG.load(SeqCst)
    ));
    if let Ok(times) = TIMES.lock() {
        for (what, all) in times.iter().flatten() {
            let mut all = all.clone();
            all.sort_by(f64::total_cmp);
            log(&format!(
                "{what}: {} times, median {:.2} ms, worst {:.2} ms",
                all.len(),
                all[all.len() / 2],
                all[all.len() - 1]
            ));
        }
    }
}
