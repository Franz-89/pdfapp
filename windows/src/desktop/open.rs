//! Opens files with their programs, and shows them in their folders. Both may start a program
//! or wait for a disk, so they have a thread of their own.

use std::collections::BTreeMap;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Foundation::ERROR_NO_ASSOCIATION;
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFindLastID, ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HRESULT, HSTRING, PCWSTR, Result, w};

use super::inbox::Inbox;
use crate::ui::Event;

/// More windows at once than anybody wants. The person is told.
const MOST_FOLDERS: usize = 15;
/// More than these are not selected one by one.
const MOST_SELECTED: usize = 500;

pub fn open(files: Vec<PathBuf>, inbox: Arc<Inbox>) {
    aside(move || {
        // All of them, also after one that cannot be opened.
        let failed = files.iter().filter(|file| open_one(file).is_err());
        if failed.count() > 0 {
            inbox.send(Event::CouldNotOpen);
        }
    });
}

pub fn show_in_folder(files: Vec<PathBuf>, inbox: Arc<Inbox>) {
    aside(move || {
        let mut folders: BTreeMap<&Path, Vec<&Path>> = BTreeMap::new();
        for file in &files {
            if let Some(folder) = file.parent() {
                folders.entry(folder).or_default().push(file);
            }
        }
        let count = folders.len();
        let shown = folders.into_iter().take(MOST_FOLDERS);
        let failed = shown.filter(|(folder, files)| show_one(folder, files).is_err());
        if failed.count() > 0 {
            inbox.send(Event::CouldNotShow);
        } else if count > MOST_FOLDERS {
            inbox.send(Event::ShownOnly(MOST_FOLDERS));
        }
    });
}

fn aside(work: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: COM is closed on the same thread, after the work.
        unsafe {
            let how = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
            let is_ready = CoInitializeEx(None, how).is_ok();
            work();
            if is_ready {
                CoUninitialize();
            }
        }
    });
}

fn open_one(file: &Path) -> Result<()> {
    let name = short(file);
    let start = |how: PCWSTR| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // Without a window of its own that says why not: the app does.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: how,
            lpFile: PCWSTR(name.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the structure says its size, and the name lives longer than the call.
        unsafe { ShellExecuteExW(&mut info) }
    };
    start(PCWSTR::null()).or_else(|error| {
        if error.code() == HRESULT::from(ERROR_NO_ASSOCIATION) {
            // Windows asks with which program.
            return start(w!("openas"));
        }
        Err(error)
    })
}

/// The shell does not take the longest paths, but often the disk has a short name for them.
fn short(file: &Path) -> HSTRING {
    const LONGEST: usize = 259;
    let long: Vec<u16> = file.as_os_str().encode_wide().collect();
    if long.len() <= LONGEST {
        return HSTRING::from_wide(&long);
    }
    let start = if long.starts_with(&[b'\\'.into(), b'\\'.into()]) {
        Vec::new()
    } else {
        r"\\?\".encode_utf16().collect()
    };
    let whole = HSTRING::from_wide(&[start, long.clone()].concat());
    let mut name = vec![0; 1024];
    // SAFETY: a place for the result, which says its size.
    let length = unsafe { GetShortPathNameW(&whole, Some(&mut name)) } as usize;
    let name = std::ffi::OsString::from_wide(name.get(..length).unwrap_or_default());
    let name = name.to_string_lossy().replace(r"\\?\", "");
    if name.is_empty() {
        HSTRING::from_wide(&long)
    } else {
        HSTRING::from(name)
    }
}

/// The name that the shell gives to a file.
struct ShellName(*mut ITEMIDLIST);

impl ShellName {
    fn of(path: &Path) -> Result<ShellName> {
        // SAFETY: Windows reads the path during the call.
        let name = unsafe { ILCreateFromPathW(&short(path)) };
        if name.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(ShellName(name))
    }
}

impl Drop for ShellName {
    fn drop(&mut self) {
        // SAFETY: made by Windows, and nobody else has it.
        unsafe { ILFree(Some(self.0)) };
    }
}

fn show_one(folder: &Path, files: &[&Path]) -> Result<()> {
    let folder = ShellName::of(folder)?;
    let files = files.iter().take(MOST_SELECTED);
    // What is no longer there is left out; the folder is worth seeing anyway.
    let files: Vec<ShellName> = files.filter_map(|file| ShellName::of(file).ok()).collect();
    // SAFETY: the names live longer than the call.
    unsafe {
        let last: Vec<*const ITEMIDLIST> = files
            .iter()
            .map(|file| ILFindLastID(file.0).cast_const())
            .collect();
        SHOpenFolderAndSelectItems(folder.0, Some(&last), 0)
    }
}
