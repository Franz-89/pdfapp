//! How the other threads talk to the window: they leave something and wake it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::WM_WAKE;
use crate::ui::Event;

#[derive(Default)]
pub struct Inbox {
    /// Null while there is no window.
    window: AtomicPtr<c_void>,
    was_woken: AtomicBool,
    events: Mutex<Vec<Event>>,
    /// A dialog of Windows is open, or about to be.
    is_asking: AtomicBool,
}

impl Inbox {
    pub fn new() -> Arc<Inbox> {
        Arc::default()
    }

    /// From any thread: the window will call [`App::pump`](crate::ui::App::pump) on its own.
    pub fn wake(&self) {
        let window = self.window.load(Ordering::SeqCst);
        if window.is_null() {
            self.was_woken.store(true, Ordering::SeqCst);
            // The window may have come in the meantime.
            if self.window.load(Ordering::SeqCst).is_null() {
                return;
            }
        }
        let window = HWND(self.window.load(Ordering::SeqCst));
        // SAFETY: a message with nothing in it. The window may be gone: then nobody gets it.
        let _ = unsafe { PostMessageW(Some(window), WM_WAKE, WPARAM(0), LPARAM(0)) };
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
        if self.was_woken.swap(false, Ordering::SeqCst) || !self.events().is_empty() {
            self.wake();
        }
    }

    pub fn close(&self) {
        self.window.store(std::ptr::null_mut(), Ordering::SeqCst);
    }

    /// Only one dialog of Windows at a time: false when there is already one.
    pub fn begin_asking(&self) -> bool {
        !self.is_asking.swap(true, Ordering::SeqCst)
    }

    pub fn end_asking(&self) {
        self.is_asking.store(false, Ordering::SeqCst);
    }

    fn events(&self) -> std::sync::MutexGuard<'_, Vec<Event>> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
