//! Drawing the window, and what changes how it looks.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::painter::{Scene, Times};
use super::{Brushes, Shell, TIMER_PAINT_AGAIN, system, text_size};
use crate::ui::Room;

impl Shell {
    pub(super) fn paint(&self) {
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: BeginPaint has its EndPaint.
        unsafe { BeginPaint(self.window(), &mut paint) };
        let drawn = match self.pixels() {
            Some(pixels) => {
                let view = self.view.borrow();
                let scene = Scene {
                    view: &view,
                    palette: &self.palette.get(),
                    scale: self.scale(),
                    is_active: self.is_active(),
                    phase: phase(),
                };
                self.painter
                    .borrow_mut()
                    .paint(self.window(), pixels, &scene)
            }
            None => Ok(Times::default()),
        };
        // SAFETY: as above.
        let _ = unsafe { EndPaint(self.window(), &paint) };
        let Ok(times) = drawn else {
            // The graphics card may be starting again: not at once, or it would never end.
            self.set_timer(TIMER_PAINT_AGAIN, Some(500));
            return;
        };
        self.measure_drawing(times);
        self.measure_first_page();
        if !self.painted.replace(true)
            && let Some(launch) = self.launch.take()
        {
            launch.report();
            // SAFETY: a message to a window of ours.
            let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// The size of the texts, when it has changed in the settings.
    pub(super) fn follow_text_size(&self) {
        let text_scale = text_size::now();
        let room = self.room.get();
        if room.text_scale == text_scale {
            return;
        }
        let changed = self.painter.borrow_mut().set_text_scale(text_scale);
        if changed.is_ok() {
            self.room.set(Room { text_scale, ..room });
            self.rebuild();
        }
    }

    pub(super) fn follow_theme(&self) {
        system::refresh_menus();
        let palette = system::palette();
        if self.palette.replace(palette) == palette {
            return;
        }
        self.brushes.replace(Brushes::new(&palette)).delete();
        system::paint_title_bar(self.window(), &palette);
        self.arrange_natives();
        self.natives.borrow().redraw();
        if let Some(tips) = &*self.tips.borrow() {
            tips.dress(&palette);
        }
        self.redraw();
    }
}

/// Where the bar of unknown progress is now.
fn phase() -> f32 {
    const ROUND: u64 = 1600;
    // SAFETY: only reads the clock.
    let now = unsafe { GetTickCount64() };
    if system::has_animations() {
        (now % ROUND) as f32 / ROUND as f32
    } else {
        0.5
    }
}
