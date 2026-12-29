//! Writes down what a screen reader says while the app is used, to be read as a person who cannot
//! see hears it.
//!
//! It is not Narrator, which nobody can listen to here: it says the same things from the same
//! events, in the same order. The words of Windows, which are not ours, are between brackets.

// The names of Windows, in patterns.
#![expect(non_upper_case_globals)]

use std::cell::Cell;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::{BSTR, ComObject, Interface, Ref, Result, implement};

use windows::Win32::System::Variant::VARIANT;

use crate::harness::{App, PICTURES, wait};
use crate::input::{key, send};

/// Nothing new for this long: all that a key does has been said.
const QUIET: Duration = Duration::from_millis(150);

#[derive(Default)]
struct Notes {
    lines: Vec<String>,
    last: Option<Instant>,
    /// The containers around what has the keyboard: they are said on the way in.
    around: Vec<String>,
    /// What had the keyboard when it was last said.
    focus: String,
    /// How many times the events of a progress have come, and for how many values.
    progress: Vec<i32>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Notes>>);

impl Shared {
    fn change<T>(&self, how: impl FnOnce(&mut Notes) -> T) -> T {
        how(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn hear(&self, line: String) {
        self.change(|notes| {
            notes.lines.push(line);
            notes.last = Some(Instant::now());
        });
    }
}

/// What is asked of an element, as text.
fn property(element: &IUIAutomationElement, which: UIA_PROPERTY_ID) -> Option<String> {
    let value = unsafe { element.GetCurrentPropertyValue(which) }.ok()?;
    let text = BSTR::try_from(&value).ok()?.to_string();
    (!text.is_empty()).then_some(text)
}

fn number(element: &IUIAutomationElement, which: UIA_PROPERTY_ID) -> i32 {
    let value = unsafe { element.GetCurrentPropertyValue(which) };
    value
        .ok()
        .and_then(|value| i32::try_from(&value).ok())
        .unwrap_or(0)
}

fn is(element: &IUIAutomationElement, which: UIA_PROPERTY_ID) -> Option<bool> {
    let value = unsafe { element.GetCurrentPropertyValueEx(which, true) };
    value.ok().and_then(|value| bool::try_from(&value).ok())
}

fn role(element: &IUIAutomationElement) -> String {
    if is(element, UIA_IsDialogPropertyId) == Some(true) {
        return "dialog".to_owned();
    }
    let role = unsafe { element.CurrentLocalizedControlType() };
    role.map(|role| role.to_string()).unwrap_or_default()
}

fn pattern<T: Interface>(element: &IUIAutomationElement, which: UIA_PATTERN_ID) -> Option<T> {
    unsafe { element.GetCurrentPatternAs(which) }.ok()
}

fn states(element: &IUIAutomationElement) -> Vec<String> {
    let mut states = Vec::new();
    let mut add = |state: &str| states.push(format!("[{state}]"));
    if let Some(toggle) = pattern::<IUIAutomationTogglePattern>(element, UIA_TogglePatternId) {
        let is_on = unsafe { toggle.CurrentToggleState() }.ok() == Some(ToggleState_On);
        add(if is_on { "checked" } else { "unchecked" });
    }
    if let Some(item) =
        pattern::<IUIAutomationSelectionItemPattern>(element, UIA_SelectionItemPatternId)
    {
        let is_on = unsafe { item.CurrentIsSelected() }.is_ok_and(|on| on.as_bool());
        add(if is_on { "selected" } else { "not selected" });
    }
    if let Some(menu) =
        pattern::<IUIAutomationExpandCollapsePattern>(element, UIA_ExpandCollapsePatternId)
    {
        match unsafe { menu.CurrentExpandCollapseState() } {
            Ok(ExpandCollapseState_Collapsed) => add("collapsed"),
            Ok(ExpandCollapseState_Expanded) => add("expanded"),
            _ => {}
        }
    }
    if unsafe { element.CurrentIsEnabled() }.is_ok_and(|on| !on.as_bool()) {
        add("unavailable");
    }
    if is(element, UIA_IsDataValidForFormPropertyId) == Some(false) {
        add("not valid");
    }
    states
}

fn value(element: &IUIAutomationElement) -> Option<String> {
    if unsafe { element.CurrentIsPassword() }.is_ok_and(|yes| yes.as_bool()) {
        return Some("[protected]".to_owned());
    }
    if let Some(range) = pattern::<IUIAutomationRangeValuePattern>(element, UIA_RangeValuePatternId)
    {
        return unsafe { range.CurrentValue() }.ok().map(|v| v.to_string());
    }
    let text: IUIAutomationValuePattern = pattern(element, UIA_ValuePatternId)?;
    let text = unsafe { text.CurrentValue() }.ok()?.to_string();
    Some(if text.is_empty() {
        "[empty]".to_owned()
    } else {
        format!("“{text}”")
    })
}

/// Name, role, states, value, place, heading, keys, help: in the order of Narrator.
fn describe(element: &IUIAutomationElement) -> String {
    let name = unsafe { element.CurrentName() }.unwrap_or_default();
    let mut said = vec![name.to_string(), format!("[{}]", role(element))];
    let level = number(element, UIA_HeadingLevelPropertyId);
    if level > HeadingLevel_None.0 {
        said.push(format!("[heading level {}]", level - HeadingLevel_None.0));
    }
    said.extend(states(element));
    said.extend(value(element));
    let (at, of) = (
        number(element, UIA_PositionInSetPropertyId),
        number(element, UIA_SizeOfSetPropertyId),
    );
    if at > 0 && of > 0 {
        said.push(format!("[{at} of {of}]"));
    }
    said.extend(property(element, UIA_AcceleratorKeyPropertyId));
    said.extend(property(element, UIA_HelpTextPropertyId).map(|help| format!("({help})")));
    let said: Vec<String> = said.into_iter().filter(|part| !part.is_empty()).collect();
    said.join(", ").replace('\n', " / ")
}

/// The containers with a name, from the outside.
fn around(walker: &IUIAutomationTreeWalker, element: &IUIAutomationElement) -> Vec<String> {
    let mut all = Vec::new();
    let mut up = unsafe { walker.GetParentElement(element) }.ok();
    while let Some(container) = up {
        let role = role(&container);
        let name = unsafe { container.CurrentName() }.unwrap_or_default();
        let landmark = number(&container, UIA_LandmarkTypePropertyId);
        let is_window = role == "window";
        if !name.is_empty() {
            let role = if landmark > 0 {
                "landmark".to_owned()
            } else {
                role
            };
            all.push(format!("{name}, [{role}]"));
        }
        if is_window {
            break;
        }
        up = unsafe { walker.GetParentElement(&container) }.ok();
    }
    all.reverse();
    all
}

#[implement(
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationEventHandler,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationNotificationEventHandler
)]
struct Listener {
    walker: IUIAutomationTreeWalker,
    process: i32,
    notes: Shared,
}

impl IUIAutomationFocusChangedEventHandler_Impl for Listener_Impl {
    fn HandleFocusChangedEvent(&self, sender: Ref<IUIAutomationElement>) -> Result<()> {
        let element = sender.ok()?;
        if unsafe { element.CurrentProcessId() }? != self.process {
            return Ok(());
        }
        let (around, said) = (around(&self.walker, element), describe(element));
        // It has gone while it was being asked.
        if said == "[]" {
            return Ok(());
        }
        self.notes.change(|notes| {
            if notes.focus == said && notes.around == around {
                return;
            }
            let known = notes.around.iter().zip(&around);
            let known = known.take_while(|(a, b)| a == b).count();
            let entered = around[known..].iter().map(|name| format!("{name}. "));
            let line: String = entered.chain([said.clone()]).collect();
            notes.lines.push(line);
            notes.last = Some(Instant::now());
            (notes.around, notes.focus) = (around, said);
        });
        Ok(())
    }
}

impl IUIAutomationEventHandler_Impl for Listener_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: Ref<IUIAutomationElement>,
        event: UIA_EVENT_ID,
    ) -> Result<()> {
        let element = sender.ok()?;
        let name = unsafe { element.CurrentName() }?;
        match event {
            UIA_ToolTipOpenedEventId if unsafe { element.CurrentProcessId() }? == self.process => {
                self.notes.hear(format!("{name}  (tip)"));
            }
            UIA_LiveRegionChangedEventId => self.notes.hear(format!("{name}  (live)")),
            // Of the others a person hears only what they are on.
            UIA_SelectionItem_ElementAddedToSelectionEventId
            | UIA_SelectionItem_ElementRemovedFromSelectionEventId
                if unsafe { element.CurrentHasKeyboardFocus() }?.as_bool() =>
            {
                let is_added = event == UIA_SelectionItem_ElementAddedToSelectionEventId;
                let what = if is_added { "selected" } else { "not selected" };
                self.notes.hear(format!("{name}, [{what}]  (selection)"));
            }
            _ => {}
        }
        Ok(())
    }
}

impl IUIAutomationPropertyChangedEventHandler_Impl for Listener_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        sender: Ref<IUIAutomationElement>,
        which: UIA_PROPERTY_ID,
        now: &VARIANT,
    ) -> Result<()> {
        let element = sender.ok()?;
        if which == UIA_RangeValueValuePropertyId
            && unsafe { element.CurrentControlType() }? == UIA_ProgressBarControlTypeId
        {
            let now = f64::try_from(now)?.round() as i32;
            self.notes.change(|notes| notes.progress.push(now));
            return Ok(());
        }
        // Of the others a person hears only what they are on.
        if !unsafe { element.CurrentHasKeyboardFocus() }?.as_bool() {
            return Ok(());
        }
        self.notes.hear(match which {
            UIA_NamePropertyId => format!("{}  (new name)", BSTR::try_from(now)?),
            UIA_ToggleToggleStatePropertyId
            | UIA_ExpandCollapseExpandCollapseStatePropertyId
            | UIA_IsEnabledPropertyId => format!("{}  (new state)", states(element).join(", ")),
            _ => format!("{}  (new value)", value(element).unwrap_or_default()),
        });
        Ok(())
    }
}

impl IUIAutomationNotificationEventHandler_Impl for Listener_Impl {
    fn HandleNotificationEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: NotificationKind,
        how: NotificationProcessing,
        words: &BSTR,
        _: &BSTR,
    ) -> Result<()> {
        let is_at_once = matches!(
            how,
            NotificationProcessing_ImportantAll | NotificationProcessing_ImportantMostRecent
        );
        let how = if is_at_once { "said at once" } else { "said" };
        self.notes.hear(format!("{words}  ({how})"));
        Ok(())
    }
}

/// Uses the app with real keys, and listens.
pub struct Narrator<'a> {
    pub app: &'a App<'a>,
    automation: IUIAutomation,
    notes: Shared,
    file: String,
    /// Since the last key.
    is_quiet: Cell<bool>,
}

impl<'a> Narrator<'a> {
    pub fn of(app: &'a App<'a>, file: &str) -> Narrator<'a> {
        let (automation, root) = app.automation();
        let notes = Shared::default();
        unsafe {
            let walker = automation.ControlViewWalker().unwrap();
            let listener = ComObject::new(Listener {
                walker,
                process: app.process() as i32,
                notes: notes.clone(),
            });
            let focus: IUIAutomationFocusChangedEventHandler = listener.to_interface();
            let event: IUIAutomationEventHandler = listener.to_interface();
            let property: IUIAutomationPropertyChangedEventHandler = listener.to_interface();
            let said: IUIAutomationNotificationEventHandler = listener.to_interface();
            automation
                .AddFocusChangedEventHandler(None, &focus)
                .unwrap();
            let all = TreeScope_Subtree;
            for which in [
                UIA_LiveRegionChangedEventId,
                UIA_SelectionItem_ElementAddedToSelectionEventId,
                UIA_SelectionItem_ElementRemovedFromSelectionEventId,
            ] {
                automation
                    .AddAutomationEventHandler(which, &root, all, None, &event)
                    .unwrap();
            }
            // The tips are windows of their own.
            let desktop = automation.GetRootElement().unwrap();
            automation
                .AddAutomationEventHandler(UIA_ToolTipOpenedEventId, &desktop, all, None, &event)
                .unwrap();
            let properties = [
                UIA_NamePropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_ExpandCollapseExpandCollapseStatePropertyId,
                UIA_RangeValueValuePropertyId,
            ];
            automation
                .AddPropertyChangedEventHandlerNativeArray(&root, all, None, &property, &properties)
                .unwrap();
            let newer: IUIAutomation5 = automation.cast().unwrap();
            newer
                .AddNotificationEventHandler(&root, all, None, &said)
                .unwrap();
        }
        let narrator = Narrator {
            app,
            automation,
            notes,
            file: file.to_owned(),
            is_quiet: Cell::new(false),
        };
        if let Some(focused) = app.focused() {
            narrator.notes.hear(describe(&focused.0));
        }
        narrator
    }

    /// Until nothing more is said. Returns whether our windows have been in front all the time.
    fn listen(&self) -> bool {
        if self.is_quiet.replace(true) {
            return true;
        }
        let start = Instant::now();
        let mut was_ours = true;
        loop {
            was_ours &= self.app.has_front();
            let last = self.notes.change(|notes| notes.last).unwrap_or(start);
            // Progress never stops talking.
            if last.max(start).elapsed() >= QUIET || start.elapsed() > QUIET * 20 {
                return was_ours;
            }
            sleep(QUIET / 10);
        }
    }

    fn title(&self, line: String) {
        self.listen();
        self.notes.change(|notes| notes.lines.push(line));
    }

    pub fn chapter(&self, name: &str) {
        self.title(format!("\n== {name}\n"));
    }

    pub fn press(&self, which: VIRTUAL_KEY) {
        self.press_with(&[], which);
    }

    pub fn press_with(&self, held: &[VIRTUAL_KEY], which: VIRTUAL_KEY) {
        self.title(format!("{{{}}}", names(held, which)));
        // A window of the machine can take the front, and the key with it: then nothing is heard.
        for _ in 0..3 {
            let before = self.notes.change(|notes| notes.last);
            self.app.press_with(held, which);
            self.is_quiet.set(false);
            let was_ours = self.listen();
            if was_ours || self.notes.change(|notes| notes.last) != before {
                return;
            }
            self.app.come_to_front();
        }
    }

    /// Presses a key until something is there, as a person does when nothing seems to happen: a
    /// window of the machine may have taken the key, or it came before the button could be known.
    pub fn press_until(&self, held: &[VIRTUAL_KEY], which: VIRTUAL_KEY, id: &str) {
        self.press_until_there(held, which, id, || self.app.look(id));
    }

    pub fn press_until_there<T>(
        &self,
        held: &[VIRTUAL_KEY],
        which: VIRTUAL_KEY,
        what: &str,
        mut look: impl FnMut() -> Option<T>,
    ) -> T {
        const PATIENCE: Duration = Duration::from_secs(4);
        for _ in 0..5 {
            self.press_with(held, which);
            let start = Instant::now();
            while start.elapsed() < PATIENCE {
                if let Some(found) = look() {
                    self.is_quiet.set(false);
                    self.listen();
                    return found;
                }
                sleep(QUIET / 10);
            }
        }
        // It says what is on the screen, and fails.
        wait(what, look)
    }

    /// The last key: after it there is nothing to listen to.
    pub fn press_at_last(&self, held: &[VIRTUAL_KEY], which: VIRTUAL_KEY) {
        self.title(format!("{{{}}}", names(held, which)));
        self.app.press_with(held, which);
    }

    /// In a menu of Windows, which has the keyboard while our window stays in front.
    pub fn press_menu(&self, which: VIRTUAL_KEY) {
        self.title(format!("{{{}}}", name(which)));
        send(&[key(which, 0, false), key(which, 0, true)]);
        self.is_quiet.set(false);
        self.listen();
    }

    pub fn write(&self, text: &str) {
        self.title(format!("{{writes {text:?}}}"));
        self.app.write(text);
        self.is_quiet.set(false);
        self.listen();
    }

    /// Goes on with Tab, or back, until something has the keyboard. Every stop must be another
    /// one, and seen.
    pub fn tab_to(&self, id: &str, is_back: bool) {
        let mut stops = Vec::new();
        for _ in 0..30 {
            let before = self.focus();
            if before.as_deref() == Some(id) {
                return;
            }
            let held: &[VIRTUAL_KEY] = if is_back { &[VK_SHIFT] } else { &[] };
            self.press_with(held, VK_TAB);
            let now = wait(&format!("the next stop after {before:?}"), || {
                self.focus().filter(|now| Some(now) != before.as_ref())
            });
            self.is_in_sight();
            assert!(!stops.contains(&now), "{now} again, before {id}: {stops:?}");
            stops.push(now);
        }
        panic!("Tab never comes to {id}: {stops:?}");
    }

    pub fn focus(&self) -> Option<String> {
        let focused = self.app.focused()?;
        let id = unsafe { focused.0.CurrentAutomationId() }.ok()?.to_string();
        (!id.is_empty()).then_some(id)
    }

    pub fn wait_for_focus(&self, id: &str) {
        self.app.wait_for_focus(id);
        self.is_in_sight();
        self.is_quiet.set(false);
        self.listen();
    }

    /// Whoever can see must find the keyboard too.
    fn is_in_sight(&self) {
        wait("the keyboard in sight", || {
            let focused = self.app.focused()?;
            let place = unsafe { focused.0.CurrentBoundingRectangle() }.ok()?;
            let is_seen = !focused.is_offscreen() && place.right > place.left;
            (is_seen && self.app.shows_focus(&focused)).then_some(())
        });
    }

    /// The whole screen, as when it is read from the first line to the last.
    pub fn read_all(&self, name: &str) {
        self.listen();
        let mut lines = vec![format!("\n-- all of the screen: {name}")];
        let walker = unsafe { self.automation.ControlViewWalker() }.unwrap();
        let (_, root) = self.app.automation();
        read(&walker, &root, 1, &mut lines);
        lines.push("--\n".to_owned());
        self.notes.change(|notes| notes.lines.extend(lines));
    }

    /// The values of the progress that were told since the last call.
    pub fn progress(&self) -> Vec<i32> {
        let told = self
            .notes
            .change(|notes| std::mem::take(&mut notes.progress));
        self.title(format!(
            "(the progress told {} times: {told:?})",
            told.len()
        ));
        told
    }

    /// All that was said, since the beginning.
    pub fn lines(&self) -> Vec<String> {
        self.notes.change(|notes| notes.lines.clone())
    }

    /// Something was said, since the beginning.
    pub fn wait_said(&self, words: &str) {
        self.wait_line(words, "");
    }

    /// The same, after the rest.
    pub fn wait_mentioned(&self, words: &str) {
        self.wait_line(words, "(said)");
    }

    fn wait_line(&self, words: &str, end: &str) {
        wait(&format!("{words:?} said {end}"), || {
            let is_it = |line: &String| line.contains(words) && line.ends_with(end);
            self.notes
                .change(|notes| notes.lines.iter().any(is_it))
                .then_some(())
        });
    }
}

impl Drop for Narrator<'_> {
    /// Also when something went wrong: it says how far it came.
    fn drop(&mut self) {
        let lines = self.notes.change(|notes| notes.lines.join("\n"));
        let path = format!("{PICTURES}/{}.txt", self.file);
        let _ = std::fs::write(path, lines);
        let _ = unsafe { self.automation.RemoveAllEventHandlers() };
    }
}

fn read(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
    depth: usize,
    lines: &mut Vec<String>,
) {
    let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
    let mut count = 0;
    while let Some(element) = child {
        count += 1;
        if unsafe { element.CurrentControlType() }.ok() != Some(UIA_TitleBarControlTypeId) {
            // Many pages say the same.
            if count > 12 {
                lines.push(format!("{}…", "  ".repeat(depth)));
                return;
            }
            lines.push(format!("{}{}", "  ".repeat(depth), describe(&element)));
            read(walker, &element, depth + 1, lines);
        }
        child = unsafe { walker.GetNextSiblingElement(&element) }.ok();
    }
}

fn names(held: &[VIRTUAL_KEY], which: VIRTUAL_KEY) -> String {
    let names: Vec<String> = held.iter().chain([&which]).map(|key| name(*key)).collect();
    names.join("+")
}

fn name(key: VIRTUAL_KEY) -> String {
    let name = match key {
        VK_TAB => "Tab",
        VK_RETURN => "Enter",
        VK_SPACE => "Space",
        VK_ESCAPE => "Esc",
        VK_DELETE => "Del",
        VK_UP => "Up",
        VK_DOWN => "Down",
        VK_LEFT => "Left",
        VK_RIGHT => "Right",
        VK_HOME => "Home",
        VK_END => "End",
        VK_CONTROL => "Ctrl",
        VK_SHIFT => "Shift",
        VK_MENU => "Alt",
        VIRTUAL_KEY(code) if (VK_F1.0..=VK_F12.0).contains(&code) => {
            return format!("F{}", code - VK_F1.0 + 1);
        }
        VIRTUAL_KEY(code) => return char::from(code as u8).to_string(),
    };
    name.to_owned()
}
