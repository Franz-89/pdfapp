// No console window behind the app.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    pdfapp_windows::start()
}

#[cfg(not(windows))]
fn main() {}
