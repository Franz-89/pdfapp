//! How far the job is, on the button of the task bar.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList};

#[derive(Default)]
pub struct Taskbar {
    /// Made with the first job: most windows are closed without one.
    bar: Option<ITaskbarList3>,
    /// In hundredths.
    shown: Option<u64>,
}

impl Taskbar {
    pub fn show(&mut self, window: HWND, progress: Option<f64>) {
        let wanted = progress.map(|done| (done.clamp(0.0, 1.0) * 100.0) as u64);
        if wanted == self.shown {
            return;
        }
        self.shown = wanted;
        // SAFETY: calls to an object of Windows, on the thread that made it. There may be no
        // task bar: nothing else changes.
        unsafe {
            if self.bar.is_none() {
                self.bar = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    .and_then(|bar: ITaskbarList3| bar.HrInit().map(|()| bar))
                    .ok();
            }
            let Some(bar) = &self.bar else { return };
            let _ = match wanted {
                Some(done) => bar
                    .SetProgressState(window, TBPF_NORMAL)
                    .and_then(|()| bar.SetProgressValue(window, done, 100)),
                None => bar.SetProgressState(window, TBPF_NOPROGRESS),
            };
        }
    }

    pub fn release(&mut self) {
        self.bar = None;
    }
}
