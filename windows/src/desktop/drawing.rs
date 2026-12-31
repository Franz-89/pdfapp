//! Drawing the window, and what changes how it looks.

use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRectRgn, DeleteObject, EndPaint, GetRegionData, GetUpdateRgn, PAINTSTRUCT,
    RGN_ERROR, RGNDATA,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::painter::{Scene, Times};
use super::{Brushes, Shell, TIMER_PAINT_AGAIN, system, text_size};
use crate::ui::parts::joined;
use crate::ui::{Rect, Room, rect};

impl Shell {
    pub(super) fn paint(&self) {
        // Before the drawing begins, which forgets them.
        let parts = self.parts_to_draw();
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
                    caret: self.wide_caret(),
                    is_caret_seen: self.is_caret_seen.get()
                        && self.is_active()
                        && view.has_keyboard_on_board(),
                };
                self.painter
                    .borrow_mut()
                    .paint(self.window(), pixels, &scene, &parts)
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
        #[cfg(debug_assertions)]
        self.drawings.set(self.drawings.get() + 1);
        self.measure_drawing(times);
        self.measure_board(times);
        self.measure_first_page();
        if !self.painted.replace(true)
            && let Some(launch) = self.launch.take()
        {
            launch.report();
            // SAFETY: a message to a window of ours.
            let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// What must be drawn, in the units of the window: what we have asked for, and what Windows needs
    /// again. Empty when it is all of it.
    fn parts_to_draw(&self) -> Vec<Rect> {
        const MOST: usize = 8;
        // Also what is out of the screen now, which Windows leaves out.
        let mut ours = self.parts_wanted.take();
        if self.wants_all.replace(false) {
            ours.clear();
            self.read_update_region();
            return ours;
        }
        // Windows tells most of them once more, and cut in other ways.
        ours.extend(self.read_update_region());
        let count = ours.len();
        let mut few = joined(ours, MOST);
        #[cfg(debug_assertions)]
        {
            let area: f32 = few.iter().map(|part| part.width * part.height).sum();
            let whole = self.pixels().map_or(1.0, |all| {
                all.width * all.height / self.scale() / self.scale()
            });
            super::trace::note(&format!(
                "draws {} parts of {count}, {:.1}% of it",
                few.len(),
                100.0 * area / whole
            ));
            if std::env::var_os("PDFAPP_R69_FAULT").is_some()
                && let Some(last) = few.last_mut()
                && last.width * last.height < 0.5 * whole
            {
                // The last twelve units of one of them are not drawn.
                last.width = (last.width - 12.0).max(1.0);
            }
        }
        few
    }

    fn read_update_region(&self) -> Vec<Rect> {
        let mut list: Vec<RECT> = Vec::new();
        // SAFETY: calls about a region made here, with room for what is read. The data are aligned as
        // the numbers of 32 bits that they are.
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            if GetUpdateRgn(self.window(), region, false) != RGN_ERROR {
                let size = GetRegionData(region, 0, None);
                let mut data = vec![0_u32; (size as usize).div_ceil(4)];
                let start = data.as_mut_ptr().cast::<RGNDATA>();
                if size > 0 && GetRegionData(region, size, Some(start)) != 0 {
                    let count = (*start).rdh.nCount as usize;
                    let first = (&raw const (*start).Buffer).cast::<RECT>();
                    list.extend(std::slice::from_raw_parts(first, count));
                }
            }
            let _ = DeleteObject(region.into());
        }
        let scale = self.scale();
        let units = |v: i32| v as f32 / scale;
        let part = |place: &RECT| {
            rect(
                units(place.left),
                units(place.top),
                units(place.right - place.left),
                units(place.bottom - place.top),
            )
        };
        list.iter().map(part).collect()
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
        // Not only when it blinks: it may not.
        self.read_caret_width();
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
