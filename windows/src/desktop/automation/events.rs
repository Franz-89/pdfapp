//! Tells the programs that listen what has happened.

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::fragment::{menu_state, simple, toggle_state, value_of};
use super::{Root, Window};
use crate::ui::{Change, Id};

/// Tells who listens what changed. Nobody must be borrowing the view: they ask back at once.
pub fn announce(shell: &Window, changes: &[Change]) {
    // SAFETY: calls to UI Automation with providers of ours. An event that is not delivered is
    // not a reason to stop.
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let raise = |id: &Id, event| UiaRaiseAutomationEvent(&simple(shell, id), event);
        let changed = |id: &Id, property, old: VARIANT, new: VARIANT| {
            UiaRaiseAutomationPropertyChangedEvent(&simple(shell, id), property, &old, &new)
        };
        let element = |id: &Id| {
            let shell = shell.upgrade()?;
            let view = shell.view();
            let element = view.element(id).cloned();
            element.or_else(|| shell.hidden_element(&view, id))
        };
        for change in changes {
            let _ = match change {
                Change::Structure => UiaRaiseStructureChangedEvent(
                    &Root::provider(shell.clone()),
                    StructureChangeType_ChildrenInvalidated,
                    std::ptr::null_mut(),
                    0,
                ),
                Change::Focus(Some(id)) => {
                    let Some(element) = element(id) else { continue };
                    let active = shell.upgrade().is_some_and(|shell| shell.is_active());
                    // The fields of Windows tell it themselves.
                    if !active || element.is_native() {
                        continue;
                    }
                    raise(id, UIA_AutomationFocusChangedEventId)
                }
                // The texts to be told wait a moment: see `tell`.
                Change::Focus(None) | Change::Scrolled(_) | Change::Told(_) => continue,
                Change::Name(id) => {
                    let Some(element) = element(id) else { continue };
                    let name = VARIANT::from(BSTR::from(element.spoken()));
                    changed(id, UIA_NamePropertyId, VARIANT::default(), name)
                }
                Change::Enabled(id) => {
                    let Some(element) = element(id) else { continue };
                    let (old, new) = (!element.is_enabled(), element.is_enabled());
                    changed(id, UIA_IsEnabledPropertyId, old.into(), new.into())
                }
                Change::Checked(id) => {
                    let Some(element) = element(id) else { continue };
                    let new = toggle_state(&element).0;
                    let property = UIA_ToggleToggleStatePropertyId;
                    changed(id, property, (1 - new).into(), new.into())
                }
                Change::Selected(id) => {
                    let Some(element) = element(id) else { continue };
                    if element.is_selected() == Some(true) {
                        raise(id, UIA_SelectionItem_ElementSelectedEventId)
                    } else {
                        continue;
                    }
                }
                Change::Joined(id, true) => {
                    raise(id, UIA_SelectionItem_ElementAddedToSelectionEventId)
                }
                Change::Joined(id, false) => {
                    raise(id, UIA_SelectionItem_ElementRemovedFromSelectionEventId)
                }
                Change::Selection(id) => raise(id, UIA_Selection_InvalidatedEventId),
                Change::Value(id) => {
                    let Some(element) = element(id) else { continue };
                    let new = value_of(&element).into();
                    let property = UIA_RangeValueValuePropertyId;
                    changed(id, property, VARIANT::default(), new)
                }
            };
        }
    }
}

/// Says the texts that have come or changed while the person was elsewhere.
pub fn tell(shell: &Window, texts: &[Id]) {
    for id in texts {
        // SAFETY: a call to UI Automation with a provider of ours.
        let _ =
            unsafe { UiaRaiseAutomationEvent(&simple(shell, id), UIA_LiveRegionChangedEventId) };
    }
}

/// The text being written, or its caret, is another. Nobody must be borrowing anything.
pub fn tell_text(shell: &Window, id: &Id, is_other_text: bool, is_other_selection: bool) {
    // SAFETY: calls to UI Automation with a provider of ours.
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        for (has_happened, event) in [
            (is_other_text, UIA_Text_TextChangedEventId),
            (is_other_selection, UIA_Text_TextSelectionChangedEventId),
        ] {
            if has_happened {
                let _ = UiaRaiseAutomationEvent(&simple(shell, id), event);
            }
        }
    }
}

/// The menu of a button has opened or closed.
pub fn tell_menu(shell: &Window, button: &Id, is_open: bool) {
    let (old, new) = (menu_state(!is_open).0, menu_state(is_open).0);
    // SAFETY: a call to UI Automation with a provider of ours, and values.
    let _ = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(
            &simple(shell, button),
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            &old.into(),
            &new.into(),
        )
    };
}

/// Says something that is not the name of an element, such as where a file has gone: at once, or
/// after what is being said.
pub fn say(shell: &Window, words: &str, is_important: bool) {
    let when = if is_important {
        NotificationProcessing_ImportantMostRecent
    } else {
        NotificationProcessing_CurrentThenMostRecent
    };
    // SAFETY: a call to UI Automation with a provider of ours. Who does not listen does not
    // matter.
    let _ = unsafe {
        UiaRaiseNotificationEvent(
            &Root::provider(shell.clone()),
            NotificationKind_ActionCompleted,
            when,
            &BSTR::from(words),
            &BSTR::from("pdfapp.said"),
        )
    };
}
