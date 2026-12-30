//! How the other threads talk to the window: they leave something and wake it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::Result;

use super::WM_WAKE;
use crate::ui::Event;

#[derive(Default)]
pub struct Inbox {
    /// Null while there is no window.
    window: AtomicPtr<c_void>,
    /// The window has a message to come and look: one is enough, however much there is.
    is_called: AtomicBool,
    events: Mutex<Vec<Event>>,
    asking: Mutex<Asking>,
}

/// What one asks the person with a dialog of Windows, which belongs to this window.
pub type Question = Box<dyn FnOnce(HWND) -> Result<Event> + Send>;

/// Only one dialog of Windows at a time.
#[derive(Default)]
enum Asking {
    #[default]
    Nothing,
    /// It is open, or about to be.
    Open(u64),
    /// It has gone, but Windows still puts its things away, for seconds on a slow computer. What is
    /// asked for meanwhile comes next.
    Going(Option<Question>),
}

#[cfg(debug_assertions)]
impl Asking {
    fn name(&self) -> &'static str {
        match self {
            Asking::Nothing => "none",
            Asking::Open(_) => "one open",
            Asking::Going(None) => "one going",
            Asking::Going(Some(_)) => "one going and one to come",
        }
    }
}

impl Inbox {
    pub fn new() -> Arc<Inbox> {
        Arc::default()
    }

    /// From any thread: the window will call [`App::pump`](crate::ui::App::pump) on its own.
    pub fn wake(&self) {
        if !self.is_called.swap(true, Ordering::SeqCst) {
            self.call();
        }
    }

    fn call(&self) {
        let window = HWND(self.window.load(Ordering::SeqCst));
        // Before there is a window `open` calls it.
        if !window.is_invalid() {
            // SAFETY: a message with nothing in it. The window may be gone: then nobody gets it.
            let _ = unsafe { PostMessageW(Some(window), WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// The window has come to look: what happens from now on calls it again.
    pub fn has_come(&self) {
        self.is_called.store(false, Ordering::SeqCst);
    }

    pub fn send(&self, event: Event) {
        self.events().push(event);
        self.wake();
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut self.events())
    }

    /// The window is there. What came before is told now.
    pub fn open(&self, window: HWND) {
        self.window.store(window.0, Ordering::SeqCst);
        if self.is_called.load(Ordering::SeqCst) {
            self.call();
        }
    }

    pub fn close(&self) {
        self.window.store(std::ptr::null_mut(), Ordering::SeqCst);
    }

    /// The question can be asked now, or never: under a dialog the window cannot be used.
    pub fn begin_asking(&self, question: Question) -> Option<(u64, Question)> {
        let mut asking = self.asking();
        #[cfg(debug_assertions)]
        super::trace::note(&format!(
            "a dialog is asked for, and there is {}",
            asking.name()
        ));
        match &mut *asking {
            Asking::Nothing => {
                let id = fresh();
                *asking = Asking::Open(id);
                Some((id, question))
            }
            Asking::Open(_) => None,
            Asking::Going(next) => {
                *next = Some(question);
                None
            }
        }
    }

    pub fn is_asking(&self) -> bool {
        !matches!(*self.asking(), Asking::Nothing)
    }

    /// The window can be used again.
    pub fn dialog_has_gone(&self) {
        let mut asking = self.asking();
        if matches!(*asking, Asking::Open(_)) {
            *asking = if mode() == "at once" {
                Asking::Nothing
            } else {
                Asking::Going(None)
            };
        }
    }

    /// It is over, unless there is another.
    pub fn next_question(&self, id: u64) -> Option<(u64, Question)> {
        let mut asking = self.asking();
        if mode() == "at once" {
            if matches!(*asking, Asking::Open(open) if open == id) {
                *asking = Asking::Nothing;
            }
            return None;
        }
        #[cfg(debug_assertions)]
        super::trace::note(&format!("a dialog is over, and it was {}", asking.name()));
        let next = match std::mem::take(&mut *asking) {
            Asking::Going(next) => next,
            _ => None,
        };
        let next = next?;
        let id = fresh();
        *asking = Asking::Open(id);
        Some((id, next))
    }

    fn asking(&self) -> std::sync::MutexGuard<'_, Asking> {
        self.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn events(&self) -> std::sync::MutexGuard<'_, Vec<Event>> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn fresh() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::SeqCst)
}

pub fn mode() -> String {
    std::env::var("PDFAPP_TRIAL").unwrap_or_default()
}
