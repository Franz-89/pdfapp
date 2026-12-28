//! "Text size" in the accessibility settings of Windows.

use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
    RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW};
use windows::core::{PCWSTR, w};

use super::WM_TEXT_SIZE;

const KEY: PCWSTR = w!("Software\\Microsoft\\Accessibility");

/// How much larger than usual the person wants the texts: from 1 to 2.25.
pub fn now() -> f32 {
    let mut percent: u32 = 100;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `percent` is as large as `size` says.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            w!("TextScaleFactor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut percent).cast()),
            Some(&mut size),
        )
    };
    let percent = if result == ERROR_SUCCESS {
        percent
    } else {
        100
    };
    percent.clamp(100, 225) as f32 / 100.0
}

/// Tells the window when it changes. There is no message for it, so a thread waits.
pub fn watch(window: HWND) {
    let window = window.0 as usize;
    std::thread::spawn(move || {
        let window = HWND(window as *mut _);
        let mut key = HKEY::default();
        // SAFETY: the key is closed at the end. The program ends without waiting for this
        // thread. A message to a window that is gone does nothing.
        unsafe {
            // Until it is used for the first time the key may be missing; then the size changes
            // at the next start.
            if RegOpenKeyExW(HKEY_CURRENT_USER, KEY, None, KEY_NOTIFY, &mut key) != ERROR_SUCCESS {
                return;
            }
            let what = REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME;
            while RegNotifyChangeKeyValue(key, false, what, None, false) == ERROR_SUCCESS
                && IsWindow(Some(window)).as_bool()
            {
                let _ = PostMessageW(Some(window), WM_TEXT_SIZE, WPARAM(0), LPARAM(0));
            }
            let _ = RegCloseKey(key);
        }
    });
}
