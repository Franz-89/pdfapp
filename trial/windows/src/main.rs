#[cfg(windows)]
mod app;
#[cfg(windows)]
mod automation;
#[cfg(windows)]
mod drive;
#[cfg(windows)]
mod measure;

#[cfg(windows)]
fn main() {
    use windows::Win32::UI::HiDpi::*;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let get = |i: usize| arguments.get(i).map_or("", String::as_str);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    match get(0) {
        "measure" => measure::run(),
        "app" => app::run(get(1), get(2).parse().unwrap_or(0.0), get(3)),
        _ => drive::run(get(1), get(2), get(3)),
    }
}

#[cfg(not(windows))]
fn main() {}
