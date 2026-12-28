//! Ctrl+C. The first one stops the job and lets it remove its temporary folder; a second one does
//! not wait for long. At a password question it stops everything.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use pdfapp_core::JobHandle;

pub const CANCELLED: u8 = 130;

/// Enough to remove the temporary folder, also on a slow disk.
const LAST_WAIT: Duration = Duration::from_secs(5);
/// For the command to end by itself, after the question that the Ctrl+C has ended.
const QUESTION_WAIT: Duration = Duration::from_secs(1);

enum Now<J> {
    Idle,
    Asking,
    Working(J),
    Stopping,
}

/// What a Ctrl+C does.
enum Then<J> {
    Cancel(J),
    ExitAfter(Duration),
}

fn interrupted<J>(now: &mut Now<J>) -> Then<J> {
    match std::mem::replace(now, Now::Stopping) {
        Now::Working(job) => Then::Cancel(job),
        // A second one. The command ends as soon as it has cleaned up: this is only for when
        // that never happens.
        Now::Stopping => Then::ExitAfter(LAST_WAIT),
        Now::Asking => Then::ExitAfter(QUESTION_WAIT),
        Now::Idle => Then::ExitAfter(Duration::ZERO),
    }
}

static NOW: Mutex<Now<Arc<JobHandle>>> = Mutex::new(Now::Idle);

fn now() -> MutexGuard<'static, Now<Arc<JobHandle>>> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn listen() {
    // Without the handler Ctrl+C still ends the program, only less cleanly.
    let _ = ctrlc::set_handler(|| {
        let then = interrupted(&mut now());
        match then {
            Then::Cancel(job) => job.cancel(),
            Then::ExitAfter(wait) => {
                thread::sleep(wait);
                std::process::exit(CANCELLED.into());
            }
        }
    });
}

/// From here to [`done`], a Ctrl+C cancels this job.
pub fn working(job: Arc<JobHandle>) {
    *now() = Now::Working(job);
}

pub fn done() {
    let mut now = now();
    // After a Ctrl+C the state stays: the next one is a second one.
    if !matches!(*now, Now::Stopping) {
        *now = Now::Idle;
    }
}

pub struct Asking;

pub fn asking() -> Asking {
    *now() = Now::Asking;
    Asking
}

impl Drop for Asking {
    fn drop(&mut self) {
        done();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_ctrl_c_leaves_time_to_clean_up() {
        let mut now = Now::Working(1);
        assert!(matches!(interrupted(&mut now), Then::Cancel(1)));
        assert!(matches!(interrupted(&mut now), Then::ExitAfter(LAST_WAIT)));
        let mut now = Now::<u8>::Asking;
        assert!(matches!(
            interrupted(&mut now),
            Then::ExitAfter(QUESTION_WAIT)
        ));
        let mut now = Now::<u8>::Idle;
        assert!(matches!(
            interrupted(&mut now),
            Then::ExitAfter(Duration::ZERO)
        ));
    }
}
