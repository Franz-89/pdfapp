//! Files dragged from other programs.

use std::cell::RefCell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::rc::Weak;

use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, HDROP, IDropTargetHelper};
use windows::core::{Ref, Result, implement};

use super::Shell;
use crate::ui::{DropKind, Event, Point};

#[implement(IDropTarget)]
pub struct Target {
    shell: Weak<Shell>,
    /// Draws what is dragged as the other windows do. Not there: only that is missing.
    picture: Option<IDropTargetHelper>,
    held: RefCell<Option<Held>>,
}

/// What is over the window.
struct Held {
    paths: Vec<PathBuf>,
    kind: DropKind,
    position: Option<usize>,
}

impl Target {
    pub fn new(shell: Weak<Shell>) -> Target {
        Target {
            shell,
            // SAFETY: makes an object of Windows, on a thread where COM is open.
            picture: unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }
                .ok(),
            held: RefCell::default(),
        }
    }

    /// Where the files would go now. Gives what Windows writes near the pointer.
    fn over(&self, at: &POINTL, allowed: DROPEFFECT) -> DROPEFFECT {
        let (Some(shell), Some(held)) = (self.shell.upgrade(), &mut *self.held.borrow_mut()) else {
            return DROPEFFECT_NONE;
        };
        shell.dragged_to(&held.paths, in_window(&shell, at));
        if held.kind == DropKind::Between {
            held.position = shell.drop_over(Some(in_window(&shell, at)));
        }
        // The files stay where they are, so a link is as good as a copy.
        [DROPEFFECT_COPY, DROPEFFECT_LINK]
            .into_iter()
            .find(|effect| allowed.0 & effect.0 != 0)
            .unwrap_or(DROPEFFECT_NONE)
    }

    fn leave(&self) -> Option<Held> {
        let held = self.held.take()?;
        if let Some(shell) = self.shell.upgrade() {
            shell.drop_over(None);
            shell.dragged_over(false);
        }
        Some(held)
    }

    fn window(&self) -> HWND {
        self.shell
            .upgrade()
            .map_or_else(HWND::default, |shell| shell.window())
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = data.as_ref().map(files_of).unwrap_or_default();
        let kind = self.shell.upgrade().and_then(|shell| {
            let kind = shell.could_drop(&paths)?;
            shell.dragged_over(true);
            Some(kind)
        });
        self.held.replace(kind.map(|kind| Held {
            paths,
            kind,
            position: None,
        }));
        // SAFETY: Windows gives a place for the effect, which says what is allowed.
        unsafe {
            *effect = self.over(at, *effect);
            if let Some(picture) = &self.picture {
                let at = POINT { x: at.x, y: at.y };
                let _ = picture.DragEnter(self.window(), data.as_ref(), &at, *effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *effect = self.over(at, *effect);
            if let Some(picture) = &self.picture {
                let _ = picture.DragOver(&POINT { x: at.x, y: at.y }, *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.leave();
        if let Some(picture) = &self.picture {
            // SAFETY: a call to an object of Windows.
            let _ = unsafe { picture.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *effect = self.over(at, *effect);
            if let Some(picture) = &self.picture {
                let at = POINT { x: at.x, y: at.y };
                let _ = picture.Drop(data.as_ref(), &at, *effect);
            }
        }
        if let (Some(held), Some(shell)) = (self.leave(), self.shell.upgrade()) {
            let at = in_window(&shell, at);
            let is_on_board = shell.view().is_over_board(at);
            shell.tell(if is_on_board {
                Event::DroppedAt(held.paths, at)
            } else {
                Event::Dropped(held.paths, held.position)
            });
        }
        Ok(())
    }
}

/// A point of the screen.
fn in_window(shell: &Shell, at: &POINTL) -> Point {
    let mut at = POINT { x: at.x, y: at.y };
    // SAFETY: a window of ours and a place for the result.
    let _ = unsafe { ScreenToClient(shell.window(), &mut at) };
    shell.logical(at)
}

/// The paths of what is dragged: of any length, and as they are, whatever is in the names.
fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    const COUNT: u32 = u32::MAX;
    // SAFETY: asks for the kind that is read, and gives it back.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let list = HDROP(medium.u.hGlobal.0);
        let paths = (0..DragQueryFileW(list, COUNT, None))
            .map(|index| {
                let length = DragQueryFileW(list, index, None) as usize;
                let mut path = vec![0; length + 1];
                let length = DragQueryFileW(list, index, Some(&mut path)) as usize;
                PathBuf::from(OsString::from_wide(&path[..length]))
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        paths
    }
}
