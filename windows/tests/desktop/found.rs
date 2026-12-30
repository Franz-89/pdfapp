//! What can be asked to an element, and done with it.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_GETTEXT};
use windows::core::{BSTR, Interface};

/// An element, as a screen reader has it.
pub struct Found(pub IUIAutomationElement);

impl Found {
    fn pattern<T: Interface>(&self, pattern: UIA_PATTERN_ID) -> T {
        unsafe { self.0.GetCurrentPatternAs(pattern) }
            .unwrap_or_else(|error| panic!("pattern {}: {error}", pattern.0))
    }

    /// The window of a field of Windows.
    pub fn window(&self) -> HWND {
        unsafe { self.0.CurrentNativeWindowHandle() }.unwrap()
    }

    pub fn expand(&self) {
        let pattern: IUIAutomationExpandCollapsePattern = self.pattern(UIA_ExpandCollapsePatternId);
        unsafe { pattern.Expand() }.unwrap();
    }

    pub fn collapse(&self) {
        let pattern: IUIAutomationExpandCollapsePattern = self.pattern(UIA_ExpandCollapsePatternId);
        unsafe { pattern.Collapse() }.unwrap();
    }

    pub fn scroll_to_percent(&self, percent: f64) {
        let pattern: IUIAutomationScrollPattern = self.pattern(UIA_ScrollPatternId);
        // The first is horizontal: leave it.
        unsafe { pattern.SetScrollPercent(-1.0, percent) }.unwrap();
    }

    pub fn name(&self) -> String {
        let name = unsafe { self.0.CurrentName() };
        name.map(|name| name.to_string()).unwrap_or_default()
    }

    pub fn id(&self) -> String {
        unsafe { self.0.CurrentAutomationId() }.unwrap().to_string()
    }

    pub fn help(&self) -> String {
        unsafe { self.0.CurrentHelpText() }.unwrap().to_string()
    }

    pub fn is_enabled(&self) -> bool {
        unsafe { self.0.CurrentIsEnabled() }.unwrap().as_bool()
    }

    /// Writes in a field, as a program that dictates does.
    pub fn set_value(&self, text: &str) {
        let pattern: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId);
        unsafe { pattern.SetValue(&BSTR::from(text)) }.unwrap();
    }

    /// Everything that another program can read of a field.
    pub fn all_that_can_be_read(&self) -> String {
        let value = unsafe {
            let pattern: windows::core::Result<IUIAutomationValuePattern> =
                self.0.GetCurrentPatternAs(UIA_ValuePatternId);
            pattern.and_then(|pattern| pattern.CurrentValue())
        };
        let text = unsafe {
            let pattern: windows::core::Result<IUIAutomationTextPattern> =
                self.0.GetCurrentPatternAs(UIA_TextPatternId);
            pattern
                .and_then(|pattern| pattern.DocumentRange())
                .and_then(|range| range.GetText(-1))
        };
        let mut letters = [0; 256];
        let window = unsafe { self.0.CurrentNativeWindowHandle() }.unwrap_or_default();
        let length = unsafe {
            let place = LPARAM(letters.as_mut_ptr() as isize);
            SendMessageW(window, WM_GETTEXT, Some(WPARAM(letters.len())), Some(place)).0
        };
        let sent = String::from_utf16_lossy(&letters[..length as usize]);
        let of = |text: windows::core::Result<BSTR>| text.map(|text| text.to_string());
        format!(
            "{} {} {sent}",
            of(value).unwrap_or_default(),
            of(text).unwrap_or_default()
        )
    }

    /// Something in a list, by its name, without going through all of it.
    pub fn find_inside(&self, name: &str) -> Found {
        let pattern: IUIAutomationItemContainerPattern = self.pattern(UIA_ItemContainerPatternId);
        let name = VARIANT::from(BSTR::from(name));
        Found(unsafe { pattern.FindItemByProperty(None, UIA_NamePropertyId, &name) }.unwrap())
    }

    /// How many things of a list are selected.
    pub fn selected_count(&self) -> i32 {
        let pattern: IUIAutomationSelectionPattern = self.pattern(UIA_SelectionPatternId);
        unsafe { pattern.GetCurrentSelection().and_then(|all| all.Length()) }.unwrap()
    }

    pub fn is_dialog(&self) -> bool {
        let value = unsafe { self.0.GetCurrentPropertyValue(UIA_IsDialogPropertyId) };
        bool::try_from(&value.unwrap()).unwrap()
    }

    pub fn add_to_selection(&self) {
        let pattern: IUIAutomationSelectionItemPattern = self.pattern(UIA_SelectionItemPatternId);
        unsafe { pattern.AddToSelection() }.unwrap();
    }

    pub fn place(&self) -> RECT {
        unsafe { self.0.CurrentBoundingRectangle() }.unwrap()
    }

    pub fn height(&self) -> i32 {
        let place = self.place();
        place.bottom - place.top
    }

    pub fn heading_level(&self) -> i32 {
        let value = unsafe { self.0.GetCurrentPropertyValue(UIA_HeadingLevelPropertyId) };
        i32::try_from(&value.unwrap()).unwrap()
    }

    /// Uses it as a screen reader does. What stays on or off is turned.
    pub fn invoke(&self) {
        let toggles = unsafe {
            self.0
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        };
        if let Ok(toggle) = toggles {
            unsafe { toggle.Toggle() }.unwrap();
            return;
        }
        // A button with a menu can only open it.
        let menu: windows::core::Result<IUIAutomationExpandCollapsePattern> =
            unsafe { self.0.GetCurrentPatternAs(UIA_ExpandCollapsePatternId) };
        if menu.is_ok() {
            return self.expand();
        }
        let pattern: IUIAutomationInvokePattern = self.pattern(UIA_InvokePatternId);
        unsafe { pattern.Invoke() }.unwrap();
    }

    pub fn toggle(&self) {
        let pattern: IUIAutomationTogglePattern = self.pattern(UIA_TogglePatternId);
        unsafe { pattern.Toggle() }.unwrap();
    }

    pub fn toggle_state(&self) -> ToggleState {
        let pattern: IUIAutomationTogglePattern = self.pattern(UIA_TogglePatternId);
        unsafe { pattern.CurrentToggleState() }.unwrap()
    }

    pub fn select(&self) {
        let pattern: IUIAutomationSelectionItemPattern = self.pattern(UIA_SelectionItemPatternId);
        unsafe { pattern.Select() }.unwrap();
    }

    pub fn is_selected(&self) -> bool {
        let pattern: IUIAutomationSelectionItemPattern = self.pattern(UIA_SelectionItemPatternId);
        unsafe { pattern.CurrentIsSelected() }.unwrap().as_bool()
    }

    pub fn range_value(&self) -> f64 {
        let pattern: IUIAutomationRangeValuePattern = self.pattern(UIA_RangeValuePatternId);
        unsafe { pattern.CurrentValue() }.unwrap()
    }

    pub fn set_range_value(&self, value: f64) {
        let pattern: IUIAutomationRangeValuePattern = self.pattern(UIA_RangeValuePatternId);
        unsafe { pattern.SetValue(value) }.unwrap();
    }

    /// Its place among the others, from 1, and how many they are.
    pub fn place_in_set(&self) -> (i32, i32) {
        let number = |property| {
            let value = unsafe { self.0.GetCurrentPropertyValue(property) }.unwrap();
            i32::try_from(&value).unwrap()
        };
        (
            number(UIA_PositionInSetPropertyId),
            number(UIA_SizeOfSetPropertyId),
        )
    }

    pub fn scroll_into_view(&self) {
        let pattern: IUIAutomationScrollItemPattern = self.pattern(UIA_ScrollItemPatternId);
        unsafe { pattern.ScrollIntoView() }.unwrap();
    }

    pub fn value(&self) -> String {
        let pattern: IUIAutomationValuePattern = self.pattern(UIA_ValuePatternId);
        unsafe { pattern.CurrentValue() }.unwrap().to_string()
    }

    pub fn is_password(&self) -> bool {
        unsafe { self.0.CurrentIsPassword() }.unwrap().as_bool()
    }

    pub fn is_offscreen(&self) -> bool {
        unsafe { self.0.CurrentIsOffscreen() }.unwrap().as_bool()
    }
}
