//! A large image takes seconds to be read, away from the window: the person sees and hears that something
//! is coming.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pdfapp_desk::editor::Editor;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{HTCLIENT, PostMessageW, WM_MOUSEMOVE, WM_SETCURSOR};

use super::clipboard::png_of;
use super::{Shell, TIMER_READING};
use crate::ui::{Event, Pasted};

/// What is there before that needs no sign, in milliseconds.
const SOON: u32 = 700;

/// The images that are being turned into files.
#[derive(Clone, Default)]
pub struct Reading(Arc<AtomicUsize>);

impl Reading {
    fn is_going_on(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

impl Shell {
    /// An image as the clipboard has it: it comes back as [`Event::Pasted`].
    pub(super) fn read_image(&self, bytes: Vec<u8>) {
        let (inbox, reading) = (self.inbox.clone(), self.reading.clone());
        reading.0.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            // Without a byte it is not an image, and the person is told.
            let image = png_of(&bytes).unwrap_or_default();
            reading.0.fetch_sub(1, Ordering::SeqCst);
            inbox.send(Event::Pasted(Pasted::Image(image)));
        });
        self.keep_telling_of_images();
    }

    fn is_reading(&self) -> bool {
        self.reading.is_going_on() || self.app.borrow().editor().is_some_and(Editor::is_loading)
    }

    /// The pointer of Windows for work that goes on while one does something else.
    pub(super) fn shows_reading(&self) -> bool {
        self.told_reading.get() == Some(true)
    }

    /// After everything that can have begun or ended it.
    pub(super) fn keep_telling_of_images(&self) {
        match (self.is_reading(), self.told_reading.get()) {
            (true, None) => {
                self.told_reading.set(Some(false));
                self.set_timer(TIMER_READING, Some(SOON));
            }
            (false, Some(was_shown)) => {
                self.told_reading.set(None);
                self.set_timer(TIMER_READING, None);
                if was_shown {
                    self.look_at_pointer();
                }
            }
            _ => {}
        }
    }

    pub(super) fn reading_takes_long(&self) {
        self.set_timer(TIMER_READING, None);
        if self.is_reading() {
            self.told_reading.set(Some(true));
            self.look_at_pointer();
            self.tell(Event::StillReading);
        }
    }

    /// Its shape is asked for only when it moves.
    fn look_at_pointer(&self) {
        let window = self.window();
        let what = HTCLIENT as isize | (WM_MOUSEMOVE as isize) << 16;
        // SAFETY: a message to a window of ours.
        let _ = unsafe {
            PostMessageW(
                Some(window),
                WM_SETCURSOR,
                WPARAM(window.0 as usize),
                LPARAM(what),
            )
        };
    }
}
