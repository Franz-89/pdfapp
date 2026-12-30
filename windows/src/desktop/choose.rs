//! The dialogs of Windows that choose files and folders.
//!
//! Each has a thread of its own: looking into folders, which may be on a network, never stops
//! the window. While it is open Windows keeps the window from being used, but not from drawing.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pdfapp_core::Accepts;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR, Result};

use super::inbox::{Inbox, Question};
use super::system::color_ref;
use crate::ui::{Color, Event};

/// A window, for a thread that only gives it back to Windows.
struct Owner(HWND);

// SAFETY: a number, which Windows takes from any thread.
unsafe impl Send for Owner {}

pub fn files(owner: HWND, kinds: Accepts, inbox: Arc<Inbox>) {
    ask(owner, inbox, move |owner| {
        let dialog = Dialog::new(FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST)?;
        dialog.offer(kinds)?;
        dialog.show(owner).map(Event::FilesChosen)
    });
}

pub fn folder(owner: HWND, start: Option<PathBuf>, button: String, inbox: Arc<Inbox>) {
    ask(owner, inbox, move |owner| {
        let dialog = Dialog::new(FOS_PICKFOLDERS)?;
        // SAFETY: calls to the dialog on its thread; Windows copies the text.
        unsafe {
            dialog.0.SetOkButtonLabel(&HSTRING::from(button))?;
            if let Some(start) = start.filter(|start| is_there(start)) {
                let start = HSTRING::from(start.as_os_str());
                // A folder that is gone: Windows opens the last one used.
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&start, None) {
                    dialog.0.SetFolder(&item)?;
                }
            }
        }
        let folder = dialog.show(owner)?.into_iter().next();
        folder
            .map(Event::FolderChosen)
            .ok_or_else(windows::core::Error::empty)
    });
}

/// Any colour. Those that the person puts beside the usual ones stay until the program ends.
pub fn color(owner: HWND, start: Option<Color>, inbox: Arc<Inbox>) {
    static OWN: Mutex<[COLORREF; 16]> = Mutex::new([COLORREF(0x00FF_FFFF); 16]);
    ask(owner, inbox, move |owner| {
        let mut own = *OWN.lock().unwrap_or_else(PoisonError::into_inner);
        let start = start.map_or(COLORREF(0), |color| COLORREF(color_ref(color)));
        let mut dialog = CHOOSECOLORW {
            lStructSize: size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: start,
            lpCustColors: own.as_mut_ptr(),
            Flags: CC_ANYCOLOR | CC_FULLOPEN | CC_RGBINIT,
            ..Default::default()
        };
        // SAFETY: the structure says its size, and has room for the sixteen colours.
        let is_chosen = unsafe { ChooseColorW(&mut dialog) }.as_bool();
        let chosen = dialog.rgbResult;
        *OWN.lock().unwrap_or_else(PoisonError::into_inner) = own;
        if !is_chosen {
            return Err(windows::core::Error::empty());
        }
        let [red, green, blue, _] = chosen.0.to_le_bytes();
        Ok(Event::ColorChosen(Color { red, green, blue }))
    });
}

/// Whether a folder answers at once. One on a network that is gone would keep the dialog from
/// opening for a long time, and it is only where to start from.
fn is_there(folder: &Path) -> bool {
    const MOMENT: Duration = Duration::from_millis(700);
    let (tell, answer) = channel();
    let folder = folder.to_owned();
    std::thread::spawn(move || {
        let _ = tell.send(folder.is_dir());
    });
    answer.recv_timeout(MOMENT).unwrap_or(false)
}

fn ask(
    owner: HWND,
    inbox: Arc<Inbox>,
    question: impl FnOnce(HWND) -> Result<Event> + Send + 'static,
) {
    if let Some(question) = inbox.begin_asking(Box::new(question)) {
        show(Owner(owner), inbox, question);
    }
}

/// On a thread of its own, also when it comes after another: Windows can leave the second dialog of
/// a thread unseen, with the window that waits for it.
fn show(owner: Owner, inbox: Arc<Inbox>, question: Question) {
    std::thread::spawn(move || {
        let owner = owner;
        // SAFETY: COM is closed on the same thread, after the dialog has gone.
        unsafe {
            let is_ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            // When the person gives up there is an error, which is not one. The answer does not
            // wait for the rest, which can take seconds on a slow computer.
            if let Ok(event) = question(owner.0) {
                inbox.send(event);
            }
            if is_ready {
                CoUninitialize();
            }
        }
        if let Some(next) = inbox.next_question() {
            show(owner, inbox, next);
        }
    });
}

struct Dialog(IFileOpenDialog);

impl Dialog {
    fn new(how: FILEOPENDIALOGOPTIONS) -> Result<Dialog> {
        // SAFETY: makes an object of Windows, on a thread where COM is open.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | how | FOS_FORCEFILESYSTEM)?;
            Ok(Dialog(dialog))
        }
    }

    fn offer(&self, kinds: Accepts) -> Result<()> {
        let extensions = kinds.extensions();
        let name = extensions.join(", ").to_uppercase();
        let patterns: Vec<String> = extensions.iter().map(|one| format!("*.{one}")).collect();
        let (name, patterns) = (HSTRING::from(name), HSTRING::from(patterns.join(";")));
        let filter = COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(patterns.as_ptr()),
        };
        // SAFETY: Windows copies the texts.
        unsafe { self.0.SetFileTypes(&[filter]) }
    }

    fn show(&self, owner: HWND) -> Result<Vec<PathBuf>> {
        // SAFETY: calls to the dialog on its thread; the texts are given back to Windows.
        unsafe {
            self.0.Show(Some(owner))?;
            let chosen = self.0.GetResults()?;
            let mut paths = Vec::new();
            for index in 0..chosen.GetCount()? {
                let name = chosen.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH);
                // Something that is not on a disk.
                let Ok(name) = name else { continue };
                paths.push(PathBuf::from(OsString::from_wide(name.as_wide())));
                CoTaskMemFree(Some(name.as_ptr().cast()));
            }
            Ok(paths)
        }
    }
}
