//! What a screen reader hears.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender};

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Ref, Result, implement};

use crate::harness::wait;

#[derive(Debug, PartialEq)]
pub enum Heard {
    Focus(String),
    Structure,
    Toggled(i32),
    /// Said by the app: it is not the name of anything.
    Said(String),
}

#[implement(
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationStructureChangedEventHandler,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationNotificationEventHandler
)]
pub struct Handler {
    pub tell: Sender<Heard>,
}

impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
    fn HandleFocusChangedEvent(&self, sender: Ref<IUIAutomationElement>) -> Result<()> {
        let id = unsafe { sender.ok()?.CurrentAutomationId() }?;
        let _ = self.tell.send(Heard::Focus(id.to_string()));
        Ok(())
    }
}

impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: StructureChangeType,
        _: *const SAFEARRAY,
    ) -> Result<()> {
        let _ = self.tell.send(Heard::Structure);
        Ok(())
    }
}

impl IUIAutomationPropertyChangedEventHandler_Impl for Handler_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> Result<()> {
        let _ = self.tell.send(Heard::Toggled(i32::try_from(value)?));
        Ok(())
    }
}

impl IUIAutomationNotificationEventHandler_Impl for Handler_Impl {
    fn HandleNotificationEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: NotificationKind,
        _: NotificationProcessing,
        words: &BSTR,
        _: &BSTR,
    ) -> Result<()> {
        let _ = self.tell.send(Heard::Said(words.to_string()));
        Ok(())
    }
}

pub struct Ears {
    pub automation: IUIAutomation,
    pub heard: Receiver<Heard>,
    /// What came while waiting for something else.
    pub before: RefCell<Vec<Heard>>,
}

impl Ears {
    pub fn wait_for(&self, expected: &Heard) {
        let mut before = self.before.borrow_mut();
        wait(&format!("{expected:?}"), || {
            before.extend(self.heard.try_iter());
            before.contains(expected).then_some(())
        });
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        let _ = unsafe { self.automation.RemoveAllEventHandlers() };
    }
}
