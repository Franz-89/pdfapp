//! Describes the elements to Narrator and to every program that uses UI Automation.
//!
//! The window is a tree of providers, one for each element, made when somebody asks: they know
//! only the id, and look the element up in the view every time. The fields of Windows describe
//! themselves; the provider here only gives them their name and their place in the tree.

// The names of Windows, in patterns.
#![expect(non_upper_case_globals)]

mod events;
mod fragment;
mod text;

use std::rc::Weak;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;
use windows::core::{IUnknown, IUnknownImpl, Interface, Result, implement};

use super::Shell;
use crate::ui::Rect;
pub use events::{announce, say, tell, tell_menu, tell_text};
use fragment::{fragment, simple};

type Window = Weak<Shell>;

fn refused<T>(code: u32) -> Result<T> {
    let code = windows::core::HRESULT(code as i32);
    Err(windows::core::Error::from_hresult(code))
}

/// The element is no longer in the window.
fn gone<T>() -> Result<T> {
    refused(UIA_E_ELEMENTNOTAVAILABLE)
}

/// "There is none", which is not an error.
fn nothing<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

const OPTIONS: ProviderOptions = ProviderOptions(
    // The thread of the window answers, and nobody else.
    ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
);

/// A window that has nothing to tell: what it shows has been said already.
#[implement(IRawElementProviderSimple)]
struct Unsaid(HWND);

pub fn unsaid(window: HWND) -> IRawElementProviderSimple {
    Unsaid(window).into()
}

impl IRawElementProviderSimple_Impl for Unsaid_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(OPTIONS)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        nothing()
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match property {
            UIA_ControlTypePropertyId => VARIANT::from(UIA_PaneControlTypeId.0),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(false),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: a window of ours, which asks for this.
        unsafe { UiaHostProviderFromHwnd(self.0) }
    }
}

/// The window itself: Windows already knows its name and its buttons.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IRawElementProviderHwndOverride
)]
pub struct Root {
    shell: Window,
}

impl Root {
    pub fn provider(shell: Window) -> IRawElementProviderSimple {
        Root { shell }.into()
    }

    fn into_fragment(self) -> Result<IRawElementProviderFragment> {
        Ok(self.into())
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(OPTIONS)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        nothing()
    }

    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        // SAFETY: the window exists as long as its shell.
        unsafe { UiaHostProviderFromHwnd(shell.window()) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let view = shell.view();
        let child = match direction {
            NavigateDirection_FirstChild => view.first_child(None, false),
            NavigateDirection_LastChild => view.first_child(None, true),
            // The neighbours of a window are the business of Windows.
            _ => None,
        };
        match child {
            Some(id) => Ok(fragment(&self.shell, &id)),
            None => nothing(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: a window of ours and a place for the result.
        unsafe { ScreenToClient(shell.window(), &mut at).ok()? };
        let at = shell.logical(at);
        match shell.view().element_at(at) {
            Some(id) => Ok(fragment(&self.shell, id)),
            None => Ok(self.to_interface()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        match shell.view().told_focus() {
            Some(id) => Ok(fragment(&self.shell, id)),
            None => nothing(),
        }
    }
}

impl IRawElementProviderHwndOverride_Impl for Root_Impl {
    fn GetOverrideProviderForHwnd(&self, window: HWND) -> Result<IRawElementProviderSimple> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        match shell.native_id(window) {
            Some(id) => Ok(simple(&self.shell, &id)),
            None => nothing(),
        }
    }
}

fn on_screen(shell: &Shell, place: Rect) -> UiaRect {
    if place.is_empty() {
        return UiaRect::default();
    }
    let mut corner = POINT::default();
    // SAFETY: a window of ours and a place for the result.
    let _ = unsafe { ClientToScreen(shell.window(), &mut corner) };
    // Whole pixels, as they are drawn. A little less than a whole one, for a rounding, would be cut to the
    // one before by who reads it.
    let pixels = |value: f32| f64::from((value * shell.scale()).round());
    let (left, top) = (pixels(place.x), pixels(place.y));
    UiaRect {
        left: f64::from(corner.x) + left,
        top: f64::from(corner.y) + top,
        width: pixels(place.right()) - left,
        height: pixels(place.bottom()) - top,
    }
}

/// The caller, UI Automation, frees the array.
fn numbers(values: &[i32]) -> Result<*mut SAFEARRAY> {
    // SAFETY: the array has room for the values, of the type it was made for.
    unsafe {
        let array = SafeArrayCreateVector(VT_I4, 0, values.len() as u32);
        for (index, value) in values.iter().enumerate() {
            SafeArrayPutElement(array, &(index as i32), std::ptr::from_ref(value).cast())?;
        }
        Ok(array)
    }
}

fn unknowns(values: &[IUnknown]) -> Result<*mut SAFEARRAY> {
    // SAFETY: as above; for an object, what is given is its own pointer.
    unsafe {
        let array = SafeArrayCreateVector(VT_UNKNOWN, 0, values.len() as u32);
        for (index, value) in values.iter().enumerate() {
            SafeArrayPutElement(array, &(index as i32), value.as_raw())?;
        }
        Ok(array)
    }
}
