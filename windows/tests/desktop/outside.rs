//! Another program that drags files: a small window of this test, which is not the app.
//!
//! It is a real drag, with the mouse and the data that the file manager gives.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HRESULT, HSTRING, implement, w};

use crate::harness::wait;
use crate::input::{HeldButton, move_to};

/// The side of the window that is dragged from, in the corner of the screen.
const SIDE: i32 = 40;

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, effect: DROPEFFECT) -> HRESULT {
        let mut at = POINT::default();
        let _ = unsafe { GetCursorPos(&mut at) };
        SAID.lock().unwrap().replace((effect, at));
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// What the window under the pointer has answered last, and where.
static SAID: Mutex<Option<(DROPEFFECT, POINT)>> = Mutex::new(None);

/// What the window tells when the button goes down on it.
static PRESSED: Mutex<Option<Sender<()>>> = Mutex::new(None);

/// The button has gone down on it.
static IS_HELD: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_LBUTTONDOWN
        && let Some(tell) = &*PRESSED.lock().unwrap()
    {
        IS_HELD.store(true, Ordering::SeqCst);
        let _ = tell.send(());
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn data_of(files: &[PathBuf]) -> IDataObject {
    unsafe {
        let names: Vec<*const ITEMIDLIST> = files
            .iter()
            .map(|file| ILCreateFromPathW(&HSTRING::from(file.as_os_str())).cast_const())
            .collect();
        let items = SHCreateShellItemArrayFromIDLists(&names).unwrap();
        names.iter().for_each(|name| ILFree(Some(*name)));
        items.BindToHandler(None, &BHID_DataObject).unwrap()
    }
}

/// The thread of the other program: opens the window, waits for the button, and drags.
fn drag_away(files: Vec<PathBuf>, is_open: Sender<()>, pressed: Receiver<()>) -> DROPEFFECT {
    unsafe {
        OleInitialize(None).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            lpszClassName: w!("DraggedFrom"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("files"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            SIDE,
            SIDE,
            None,
            None,
            Some(class.hInstance),
            None,
        )
        .unwrap();
        is_open.send(()).unwrap();
        let mut message = MSG::default();
        while pressed.try_recv().is_err() {
            if PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let mut effect = DROPEFFECT_NONE;
        let source: IDropSource = Source.into();
        let _ = DoDragDrop(&data_of(&files), &source, DROPEFFECT_COPY, &mut effect);
        let _ = DestroyWindow(window);
        OleUninitialize();
        effect
    }
}

/// Drags some files to a point of the screen and leaves them there. `above` is called when the
/// window under them has answered. Returns whether it has taken them.
pub fn drop_files(files: &[PathBuf], at: (i32, i32), above: impl FnOnce()) -> bool {
    let (tell_pressed, pressed) = channel();
    PRESSED.lock().unwrap().replace(tell_pressed);
    SAID.lock().unwrap().take();
    IS_HELD.store(false, Ordering::SeqCst);
    let (tell_open, is_open) = channel();
    let files = files.to_vec();
    let thread = std::thread::spawn(move || drag_away(files, tell_open, pressed).0);
    is_open.recv().unwrap();
    move_to(SIDE / 2, SIDE / 2);
    let mut held = Some(HeldButton::press());
    let mut since = Instant::now();
    // A hand does not go there at once, and is never quite still.
    let mut step = 0;
    let effect = wait("the window under the files", || {
        // A new window may not be there yet for the mouse of a slow machine.
        if !IS_HELD.load(Ordering::SeqCst) {
            if since.elapsed() > Duration::from_secs(1) {
                held.take();
                move_to(SIDE / 2 + 1, SIDE / 2);
                held = Some(HeldButton::press());
                since = Instant::now();
            }
            return None;
        }
        step += 1;
        let near = step.min(12);
        let part = |from: i32, to: i32| from + (to - from) * near / 12 + step % 2;
        move_to(part(SIDE / 2, at.0), part(SIDE / 2, at.1));
        let (effect, said_at) = (*SAID.lock().unwrap())?;
        let is_there = (said_at.x - at.0).abs() < 4 && (said_at.y - at.1).abs() < 4;
        (near == 12 && step > 16 && is_there).then_some(effect)
    });
    above();
    drop(held);
    let done = thread.join().unwrap();
    assert_eq!(done, effect.0, "what was promised is what is done");
    done == DROPEFFECT_COPY.0
}
