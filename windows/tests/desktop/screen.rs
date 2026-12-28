//! Changes the settings of Windows for a test, and puts them back at the end.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use pdfapp_windows::ui::palette::Color;

use crate::harness::wait;

/// The light or the dark theme of the apps.
pub struct Theme {
    old: Option<u32>,
}

const THEME_KEY: windows::core::PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const THEME_VALUE: windows::core::PCWSTR = w!("AppsUseLightTheme");

impl Theme {
    pub fn light() -> Theme {
        Theme::set(1)
    }

    pub fn dark() -> Theme {
        Theme::set(0)
    }

    pub fn named(name: &str) -> Theme {
        Theme::set(u32::from(name == "light"))
    }

    fn set(light: u32) -> Theme {
        let old = read_theme();
        write_theme(Some(light));
        tell_theme();
        Theme { old }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        write_theme(self.old);
        tell_theme();
    }
}

fn read_theme() -> Option<u32> {
    let mut light = 0u32;
    let mut size = 4;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            THEME_KEY,
            THEME_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(light)
}

fn write_theme(light: Option<u32>) {
    unsafe {
        match light {
            Some(light) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                THEME_KEY,
                THEME_VALUE,
                REG_DWORD.0,
                Some((&raw const light).cast()),
                4,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, THEME_KEY, THEME_VALUE),
        }
        .ok()
        .unwrap();
    }
}

/// What the settings of Windows send after a change.
fn tell_theme() {
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").0 as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

/// No animations: what moves has no picture that is the same twice.
pub struct Still {
    old: BOOL,
}

impl Still {
    pub fn new() -> Still {
        let mut old = BOOL(1);
        let nothing = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut old).cast()),
                nothing,
            )
            .unwrap();
        }
        set_animations(BOOL(0));
        Still { old }
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        set_animations(self.old);
    }
}

fn set_animations(on: BOOL) {
    // This setting is in the place of the pointer.
    let value = on.0 as usize as *mut std::ffi::c_void;
    let _ = unsafe {
        SystemParametersInfoW(SPI_SETCLIENTAREAANIMATION, 0, Some(value), SPIF_SENDCHANGE)
    };
}

/// A high contrast theme.
pub struct HighContrast {
    old: HIGHCONTRASTW,
}

impl HighContrast {
    pub fn on() -> HighContrast {
        let size = size_of::<HIGHCONTRASTW>() as u32;
        let mut old = HIGHCONTRASTW {
            cbSize: size,
            ..Default::default()
        };
        let mut name = HSTRING::from("High Contrast Black").to_vec();
        name.push(0);
        let new = HIGHCONTRASTW {
            cbSize: size,
            dwFlags: HCF_HIGHCONTRASTON | HCF_AVAILABLE,
            lpszDefaultScheme: PWSTR(name.as_mut_ptr()),
        };
        let nothing = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                size,
                Some((&raw mut old).cast()),
                nothing,
            )
            .unwrap();
            SystemParametersInfoW(
                SPI_SETHIGHCONTRAST,
                size,
                Some((&raw const new).cast_mut().cast()),
                SPIF_SENDCHANGE,
            )
            .unwrap();
        }
        HighContrast { old }
    }
}

impl Drop for HighContrast {
    fn drop(&mut self) {
        // Windows puts the theme of before back a little later, with its light or dark, and
        // would change the one of the next test. It is seen from a value that is not its own.
        const NEITHER: u32 = 2;
        let old = read_theme();
        write_theme(Some(NEITHER));
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETHIGHCONTRAST,
                self.old.cbSize,
                Some((&raw mut self.old).cast()),
                SPIF_SENDCHANGE,
            )
        };
        let start = Instant::now();
        while read_theme() == Some(NEITHER) && start.elapsed() < Duration::from_secs(10) {
            sleep(Duration::from_millis(15));
        }
        write_theme(old);
    }
}

/// The colours of a contrast theme that comes with Windows, as its file says them.
pub struct ContrastTheme {
    pub name: &'static str,
    file: &'static str,
}

/// With the names that the settings of Windows 11 show for them.
pub const CONTRAST_THEMES: [ContrastTheme; 4] = [
    ContrastTheme {
        name: "dusk",
        file: "hc1",
    },
    ContrastTheme {
        name: "desert",
        file: "hcwhite",
    },
    ContrastTheme {
        name: "night-sky",
        file: "hc2",
    },
    ContrastTheme {
        name: "aquatic",
        file: "hcblack",
    },
];

impl ContrastTheme {
    const NAMES: [(&str, SYS_COLOR_INDEX); 8] = [
        ("Window", COLOR_WINDOW),
        ("WindowText", COLOR_WINDOWTEXT),
        ("ButtonFace", COLOR_BTNFACE),
        ("ButtonText", COLOR_BTNTEXT),
        ("Hilight", COLOR_HIGHLIGHT),
        ("HilightText", COLOR_HIGHLIGHTTEXT),
        ("GrayText", COLOR_GRAYTEXT),
        ("HotTrackingColor", COLOR_HOTLIGHT),
    ];

    fn colors(&self) -> Vec<COLORREF> {
        let folder = std::env::var("SystemRoot").unwrap();
        let path = format!(
            "{folder}\\Resources\\Ease of Access Themes\\{}.theme",
            self.file
        );
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        // Some of these files have two bytes for each letter.
        let bytes: Vec<u8> = bytes.into_iter().filter(|byte| *byte != 0).collect();
        let written = String::from_utf8_lossy(&bytes);
        let of = |name: &str| {
            let mut lines = written.lines().filter_map(|line| line.split_once('='));
            let (_, value) = lines
                .find(|(key, _)| key.trim() == name)
                .unwrap_or_else(|| panic!("no {name} in {path}"));
            let parts = value
                .split_whitespace()
                .map(|part| part.parse::<u32>().unwrap());
            // The red is in the lowest byte.
            COLORREF(parts.enumerate().map(|(at, part)| part << (8 * at)).sum())
        };
        ContrastTheme::NAMES
            .iter()
            .map(|(name, _)| of(name))
            .collect()
    }

    /// What is behind the texts.
    pub fn window(&self) -> Color {
        let [red, green, blue, _] = self.colors()[0].0.to_le_bytes();
        Color { red, green, blue }
    }

    /// Changes the colours of Windows, which must be in high contrast already, unless they are
    /// these: it tells every window, as when a theme is chosen in the settings. They go with the
    /// high contrast. Returns the one of the windows.
    pub fn apply(&self) -> Color {
        let colors = self.colors();
        let indexes = ContrastTheme::NAMES.map(|(_, index)| index);
        let is_there = |(index, color): (&SYS_COLOR_INDEX, &COLORREF)| {
            let now = unsafe { GetSysColor(*index) };
            now == color.0
        };
        if !indexes.iter().zip(&colors).all(is_there) {
            let indexes = indexes.map(|index| index.0);
            let count = indexes.len() as i32;
            unsafe { SetSysColors(count, indexes.as_ptr(), colors.as_ptr()) }.unwrap();
        }
        self.window()
    }
}

/// "Text size" of the settings.
pub struct TextSize {
    old: Option<u32>,
}

const TEXT_KEY: PCWSTR = w!("Software\\Microsoft\\Accessibility");
const TEXT_VALUE: PCWSTR = w!("TextScaleFactor");

impl TextSize {
    pub fn percent(percent: u32) -> TextSize {
        let (mut old, mut size) = (0u32, size_of::<u32>() as u32);
        let known = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                TEXT_KEY,
                TEXT_VALUE,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut old).cast()),
                Some(&mut size),
            )
        };
        write_text_size(Some(percent));
        TextSize {
            old: known.is_ok().then_some(old),
        }
    }
}

impl Drop for TextSize {
    fn drop(&mut self) {
        write_text_size(self.old);
    }
}

fn write_text_size(percent: Option<u32>) {
    unsafe {
        match percent {
            // Makes the key too.
            Some(percent) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                TEXT_KEY,
                TEXT_VALUE,
                REG_DWORD.0,
                Some((&raw const percent).cast()),
                size_of::<u32>() as u32,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, TEXT_KEY, TEXT_VALUE),
        }
        .ok()
        .unwrap();
    }
}

/// A screen of 1920 by 1080, large enough for the greater scales.
pub struct Screen {
    old: DEVMODEW,
    scale: u32,
}

const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

impl Screen {
    pub fn large() -> Screen {
        let mut old = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut old) }.unwrap();
        old.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
        let new = DEVMODEW {
            dmPelsWidth: 1920,
            dmPelsHeight: 1080,
            ..old
        };
        change_size(&new);
        Screen { old, scale: 100 }
    }

    pub fn set_scale(&mut self, percent: u32) {
        change_scale(percent);
        self.scale = percent;
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.scale != 100 {
            change_scale(100);
        }
        unsafe { ChangeDisplaySettingsW(Some(&self.old), CDS_TYPE(0)) };
    }
}

fn change_size(mode: &DEVMODEW) {
    let result = unsafe { ChangeDisplaySettingsW(Some(mode), CDS_TYPE(0)) };
    assert_eq!(result, DISP_CHANGE_SUCCESSFUL, "the size of the screen");
    let wanted = mode.dmPelsWidth as i32;
    wait("the new size of the screen", || {
        (unsafe { GetSystemMetrics(SM_CXSCREEN) } == wanted).then_some(())
    });
}

/// What the settings of Windows use for the scale. It is not documented; the numbers are
/// steps from the scale that Windows recommends.
#[repr(C)]
struct ScaleRange {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    least: i32,
    current: i32,
    most: i32,
}

#[repr(C)]
struct NewScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    steps: i32,
}

fn change_scale(percent: u32) {
    const READ: i32 = -3;
    const WRITE: i32 = -4;
    let (adapter, source) = first_screen();
    let header = |kind, size: usize| DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
        size: size as u32,
        adapterId: adapter,
        id: source,
    };
    let mut range = ScaleRange {
        header: header(READ, size_of::<ScaleRange>()),
        least: 0,
        current: 0,
        most: 0,
    };
    let result = unsafe { DisplayConfigGetDeviceInfo(&mut range.header) };
    assert_eq!(result, 0, "reading the scale");
    let index = SCALES.iter().position(|scale| *scale == percent).unwrap();
    // The least is 100%, and is given as steps below the recommended one.
    let steps = index as i32 + range.least;
    assert!(
        steps <= range.most,
        "this screen does not have a scale of {percent}%"
    );
    let new = NewScale {
        header: header(WRITE, size_of::<NewScale>()),
        steps,
    };
    let result = unsafe { DisplayConfigSetDeviceInfo(&new.header) };
    assert_eq!(result, 0, "changing the scale");
}

fn first_screen() -> (LUID, u32) {
    let (mut paths, mut modes) = (0, 0);
    unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes)
            .ok()
            .unwrap();
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            None,
        )
        .ok()
        .unwrap();
        (path[0].sourceInfo.adapterId, path[0].sourceInfo.id)
    }
}
