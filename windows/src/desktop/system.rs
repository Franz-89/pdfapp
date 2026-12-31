//! What Windows says about itself: colours, high contrast, the wheel, how long ago we started.

use std::io::Write;
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HINSTANCE, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWA_COLOR_DEFAULT, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SPI_GETCARETWIDTH,
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SPI_GETMESSAGEDURATION,
    SPI_GETWHEELSCROLLLINES, SYSTEM_METRICS_INDEX, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PCSTR, PCWSTR, w};

use crate::ui::palette::{self, Color, Palette, SystemColors};

/// The colours that the person chose in the settings of Windows.
pub fn palette() -> Palette {
    if is_high_contrast() {
        return Palette::high_contrast(SystemColors {
            window: system_color(COLOR_WINDOW),
            window_text: system_color(COLOR_WINDOWTEXT),
            button: system_color(COLOR_BTNFACE),
            button_text: system_color(COLOR_BTNTEXT),
            highlight: system_color(COLOR_HIGHLIGHT),
            highlight_text: system_color(COLOR_HIGHLIGHTTEXT),
            disabled_text: system_color(COLOR_GRAYTEXT),
            link: system_color(COLOR_HOTLIGHT),
        });
    }
    if is_dark() {
        palette::DARK
    } else {
        palette::LIGHT
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> Color {
    // SAFETY: only reads a number.
    let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    Color { red, green, blue }
}

fn is_dark() -> bool {
    let mut light: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `light` is as large as `size` says.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    result == ERROR_SUCCESS && light == 0
}

fn is_high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let size = settings.cbSize;
    // SAFETY: the structure has the size that it says.
    let known = unsafe { ask(SPI_GETHIGHCONTRAST, size, (&raw mut settings).cast()) };
    known && settings.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Lines for each step of the wheel, or `None` for a page.
pub fn wheel_lines() -> Option<u32> {
    let mut lines: u32 = 3;
    // SAFETY: the setting is a number of 32 bits.
    unsafe { ask(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast()) };
    (lines != u32::MAX).then_some(lines)
}

/// How long the person wants what passes to stay on the screen.
pub fn message_time() -> Duration {
    let mut seconds: u32 = 5;
    // SAFETY: the setting is a number of 32 bits.
    unsafe { ask(SPI_GETMESSAGEDURATION, 0, (&raw mut seconds).cast()) };
    Duration::from_secs(u64::from(seconds.max(5)))
}

/// How wide the person wants the caret of the texts, in pixels.
pub fn caret_width() -> u32 {
    let mut width: u32 = 1;
    // SAFETY: the setting is a number of 32 bits.
    unsafe { ask(SPI_GETCARETWIDTH, 0, (&raw mut width).cast()) };
    width.clamp(1, 20)
}

/// False when the person asked Windows for no animations.
pub fn has_animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: the setting is a BOOL.
    unsafe { ask(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast()) };
    on.as_bool()
}

/// # Safety
/// `value` must point to what the setting is made of.
unsafe fn ask(
    what: SYSTEM_PARAMETERS_INFO_ACTION,
    size: u32,
    value: *mut std::ffi::c_void,
) -> bool {
    let no_update = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: promised by the caller.
    unsafe { SystemParametersInfoW(what, size, Some(value), no_update) }.is_ok()
}

/// Gives the title bar the colours of the window under it.
pub fn paint_title_bar(window: HWND, palette: &Palette) {
    let color = if palette.is_high_contrast {
        DWMWA_COLOR_DEFAULT
    } else {
        color_ref(palette.desk)
    };
    let is_dark = u32::from(palette.is_dark && !palette.is_high_contrast);
    set_attribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, is_dark);
    // Windows 10 does not have this one, and keeps its own colour.
    set_attribute(window, DWMWA_CAPTION_COLOR, color);
}

/// A hidden window is there for everyone but the screen: it can be drawn before it is seen.
pub fn set_hidden(window: HWND, hidden: bool) {
    set_attribute(window, DWMWA_CLOAK, u32::from(hidden));
}

fn set_attribute(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: u32) {
    // SAFETY: every attribute used here has 32 bits.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            attribute,
            (&raw const value).cast(),
            size_of::<u32>() as u32,
        )
    };
}

/// The icon of the program, as large as Windows wants it there. It is the first resource: see
/// build.rs.
pub fn program_icon(program: HINSTANCE, width: SYSTEM_METRICS_INDEX) -> HICON {
    const FIRST: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
    // SAFETY: a small number stands for a name.
    unsafe {
        let side = GetSystemMetrics(width);
        LoadImageW(
            Some(program),
            FIRST,
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR,
        )
        .map(|icon| HICON(icon.0))
        .unwrap_or_default()
    }
}

/// As GDI writes it.
pub fn color_ref(color: Color) -> u32 {
    u32::from_le_bytes([color.red, color.green, color.blue, 0])
}

/// Lets the menus of the text fields, such as Cut and Paste, be dark when Windows is.
///
/// There is no documented way. These two functions of uxtheme have had the same numbers since
/// Windows 10 1903; if one day they are missing, the menus are light and nothing else changes.
pub fn follow_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    if let Some(address) = theme_function(SET_PREFERRED_APP_MODE) {
        // SAFETY: the function takes and returns a number.
        unsafe {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(address);
            set(ALLOW_DARK);
        }
    }
    refresh_menus();
}

/// Makes the menus read the theme again.
pub fn refresh_menus() {
    const FLUSH_MENU_THEMES: usize = 136;
    if let Some(address) = theme_function(FLUSH_MENU_THEMES) {
        // SAFETY: the function takes nothing.
        unsafe {
            let flush: extern "system" fn() = std::mem::transmute(address);
            flush();
        }
    }
}

fn theme_function(number: usize) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: a library of Windows, from its own folder; a number stands for a name when it is
    // less than 65536.
    unsafe {
        let library = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(library, PCSTR(number as *const u8))
    }
}

/// The measure of the time to start, asked with `PDFAPP_MEASURE_LAUNCH=1`.
///
/// A program with windows has no console, so `PDFAPP_MEASURE_LAUNCH_FILE` says where to write;
/// without it the result goes to the standard error, which a shell can redirect.
pub struct LaunchTime {
    file: Option<std::ffi::OsString>,
}

impl LaunchTime {
    pub fn if_asked() -> Option<LaunchTime> {
        let asked = std::env::var_os("PDFAPP_MEASURE_LAUNCH").is_some_and(|value| value == "1");
        asked.then(|| LaunchTime {
            file: std::env::var_os("PDFAPP_MEASURE_LAUNCH_FILE"),
        })
    }

    pub fn report(self) {
        let line = format!("launch-ms {:.0}\n", since_start());
        let _ = match self.file {
            Some(file) => std::fs::write(file, line),
            None => std::io::stderr().write_all(line.as_bytes()),
        };
    }
}

/// Milliseconds from when Windows created the process, so loading the libraries counts too.
fn since_start() -> f64 {
    let ticks = |time: FILETIME| {
        (u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)) as f64
    };
    let mut created = FILETIME::default();
    let [mut ended, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: four places for four times.
    let now = unsafe {
        let _ = GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut ended,
            &mut kernel,
            &mut user,
        );
        GetSystemTimePreciseAsFileTime()
    };
    // The unit is 100 nanoseconds.
    (ticks(now) - ticks(created)) / 10_000.0
}
