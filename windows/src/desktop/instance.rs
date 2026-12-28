//! One window for each person: a program started again gives its files to the first and ends.
//!
//! What arrives can come from any program of the person, so it is only a list of paths, which
//! are then treated as if they had been dropped on the window.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, HWND, LPARAM, LRESULT,
    LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowExW, GetLastActivePopup, GetWindowThreadProcessId,
    IsIconic, SMTO_ABORTIFHUNG, SMTO_NORMAL, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow,
    ShowWindow, WM_COPYDATA,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result};

use super::CLASS;

/// Says that what comes with WM_COPYDATA is a list of paths.
const PATHS: usize = 0x7064_6661;
/// More than any person can choose: the rest is not a list of ours.
const MOST_BYTES: usize = 64 << 20;
/// The first program may still be opening its window.
const PATIENCE: Duration = Duration::from_secs(8);

/// How long the first one has to answer: more, and the person sees nothing happen.
const ANSWER: Duration = Duration::from_secs(2);

/// The answers to WM_COPYDATA. Who does not know the message says zero.
pub const TAKEN: isize = 1;
/// The window is closing: who has the files opens its own when it has gone.
pub const REFUSED: isize = 2;

/// While it lives, this is the first program: it owns the name.
pub struct First(HANDLE);

impl Drop for First {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, on the thread that owns it. Windows lets go of both also when
        // the program is killed.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

impl First {
    /// Waits a moment for the first program to end. Then this one is the first.
    fn takes_over(&self) -> bool {
        const MOMENT: u32 = 30;
        // SAFETY: a handle of ours.
        let ended = unsafe { WaitForSingleObject(self.0, MOMENT) };
        // Abandoned: it was killed.
        ended == WAIT_OBJECT_0 || ended == WAIT_ABANDONED
    }

    /// Becomes the first when the one there is now ends, so that whoever starts later finds this
    /// window. The name belongs to the thread that waited for it, which keeps it until the
    /// program ends.
    fn waits_for_its_turn(self) {
        // Windows refers to it by the same number on every thread.
        let handle = self.0.0 as usize;
        std::mem::forget(self);
        let wait = move || {
            // SAFETY: nobody closes the handle.
            unsafe { WaitForSingleObject(HANDLE(handle as *mut _), INFINITE) };
            loop {
                std::thread::park();
            }
        };
        // Without the thread a program started later opens a window too many.
        let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(wait);
    }
}

pub enum Claim {
    /// This program opens the window.
    First {
        mark: Option<First>,
        /// There is another window, which does not answer.
        is_second: bool,
    },
    /// Another one has taken the files.
    Given,
}

pub fn claim(files: &[PathBuf]) -> Claim {
    let first = |mark, is_second| Claim::First { mark, is_second };
    let Some((mark, is_there)) = mark() else {
        return first(None, false);
    };
    if !is_there {
        return first(Some(mark), false);
    }
    let data = pack(files);
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if mark.takes_over() {
            return first(Some(mark), false);
        }
        let Some(window) = first_window() else {
            continue;
        };
        match hand(window, &data) {
            Some(TAKEN) => return Claim::Given,
            Some(_) => {}
            // Two windows are better than none.
            None => break,
        }
    }
    mark.waits_for_its_turn();
    first(None, true)
}

/// A name that belongs to the first program while it runs, and whether it was there already. It
/// is only for this person in this session of Windows.
fn mark() -> Option<(First, bool)> {
    // SAFETY: Windows copies the name, and gives the text of the person to be freed.
    unsafe {
        let person = Person::of(GetCurrentProcess()).ok()?;
        let mut id = PWSTR::null();
        ConvertSidToStringSidW(person.id(), &mut id).ok()?;
        let name = format!("Local\\{}.window.{}", pdfapp_core::APP_NAME, id.display());
        LocalFree(Some(HLOCAL(id.0.cast())));
        let name = HSTRING::from(name);
        let mutex = CreateMutexW(None, true, &name).ok()?;
        let is_there = GetLastError() == ERROR_ALREADY_EXISTS;
        Some((First(mutex), is_there))
    }
}

/// The window of the first program, if it is of the same person.
fn first_window() -> Option<HWND> {
    let mut window = None;
    loop {
        // SAFETY: only reads.
        window = unsafe { FindWindowExW(None, window, CLASS, PCWSTR::null()) }.ok();
        let found = window?;
        if is_of_same_person(found) {
            return Some(found);
        }
    }
}

/// What the first program says, or nothing when it does not answer in time.
fn hand(window: HWND, data: &[u16]) -> Option<isize> {
    let list = COPYDATASTRUCT {
        dwData: PATHS,
        cbData: (data.len() * 2) as u32,
        lpData: data.as_ptr() as *mut _,
    };
    let mut answer = 0;
    // SAFETY: Windows copies the list for the other program during the call. This one was just
    // started by the person, so it can let the other come to the front.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let sent = SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&list) as isize),
            SMTO_NORMAL | SMTO_ABORTIFHUNG,
            ANSWER.as_millis() as u32,
            Some(&mut answer),
        );
        (sent != LRESULT(0)).then_some(answer as isize)
    }
}

/// The person of a program, as Windows knows them.
struct Person(Vec<u64>);

impl Person {
    fn of(process: HANDLE) -> Result<Person> {
        // SAFETY: the buffer is as large as Windows says, and aligned for what is in it. The
        // token is closed.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let mut size = 0;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
            let mut data = vec![0u64; (size as usize).div_ceil(8)];
            let place = Some(data.as_mut_ptr().cast());
            let read = GetTokenInformation(token, TokenUser, place, size, &mut size);
            let _ = CloseHandle(token);
            read.map(|()| Person(data))
        }
    }

    fn id(&self) -> PSID {
        // SAFETY: this is what Windows has written.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

fn is_of_same_person(window: HWND) -> bool {
    let known = || -> Result<bool> {
        // SAFETY: handles that are closed here.
        unsafe {
            let mut id = 0;
            GetWindowThreadProcessId(window, Some(&mut id));
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id)?;
            let other = Person::of(process);
            let _ = CloseHandle(process);
            let (me, other) = (Person::of(GetCurrentProcess())?, other?);
            Ok(EqualSid(me.id(), other.id()).is_ok())
        }
    };
    known().unwrap_or(false)
}

/// Each path followed by a zero, which no path can have inside.
fn pack(files: &[PathBuf]) -> Vec<u16> {
    let mut data = Vec::new();
    for file in files {
        // The folder where this program was started is not that of the other.
        let whole = std::path::absolute(file);
        let whole = whole.as_deref().unwrap_or(file);
        data.extend(OsStr::encode_wide(whole.as_os_str()));
        data.push(0);
    }
    data
}

/// The paths in a WM_COPYDATA, or `None` when it is not a list of ours.
///
/// # Safety
/// `list` must be what comes with the message, during the message.
pub unsafe fn read(list: &COPYDATASTRUCT) -> Option<Vec<PathBuf>> {
    let bytes = list.cbData as usize;
    if list.dwData != PATHS || bytes > MOST_BYTES || !bytes.is_multiple_of(2) {
        return None;
    }
    if bytes == 0 {
        return Some(Vec::new());
    }
    // SAFETY: Windows has copied as many bytes as it says. They may not be aligned.
    let data: Vec<u16> = unsafe {
        let bytes = std::slice::from_raw_parts(list.lpData.cast::<u8>(), bytes);
        let pairs = bytes.as_chunks::<2>().0.iter();
        pairs.map(|pair| u16::from_le_bytes(*pair)).collect()
    };
    let paths = data
        .split(|unit| *unit == 0)
        .filter(|path| !path.is_empty());
    let paths = paths.map(|path| PathBuf::from(OsString::from_wide(path)));
    // What is not a whole path would be looked for in the folder of this program.
    Some(paths.filter(|path| path.is_absolute()).collect())
}

/// Puts the window in front of the others.
pub fn come_to_front(window: HWND) {
    // SAFETY: a window of ours.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        // With a dialog of Windows open the window cannot be used: the dialog comes to the front.
        let front = if IsWindowEnabled(window).as_bool() {
            window
        } else {
            GetLastActivePopup(window)
        };
        let _ = SetForegroundWindow(front);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_arrive_as_they_are() {
        let long = format!("C:\\{}\\a.pdf", "x".repeat(400));
        // Half of a pair: Windows allows it in a name, and it is not a text.
        let odd = OsString::from_wide(&[67, 58, 92, 0xD800, 46, 112]);
        let files = vec![PathBuf::from(long), PathBuf::from(odd), "C:\\b.pdf".into()];
        let data = pack(&files);
        let list = COPYDATASTRUCT {
            dwData: PATHS,
            cbData: (data.len() * 2) as u32,
            lpData: data.as_ptr() as *mut _,
        };
        assert_eq!(unsafe { read(&list) }, Some(files));
    }

    #[test]
    fn what_is_not_a_list_is_refused() {
        let data = "relative.pdf\0".encode_utf16().collect::<Vec<u16>>();
        let mut list = COPYDATASTRUCT {
            dwData: PATHS,
            cbData: (data.len() * 2) as u32,
            lpData: data.as_ptr() as *mut _,
        };
        assert_eq!(unsafe { read(&list) }, Some(vec![]));
        list.cbData = 3;
        assert_eq!(unsafe { read(&list) }, None);
        list = COPYDATASTRUCT {
            dwData: 7,
            cbData: 2,
            ..list
        };
        assert_eq!(unsafe { read(&list) }, None);
    }
}
