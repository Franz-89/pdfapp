//! Describes the elements to Narrator and to every program that uses UI Automation.
//!
//! The window is a tree of providers, one for each element, made when somebody asks: they know
//! only the id, and look the element up in the view every time. The fields of Windows describe
//! themselves; the provider here only gives them their name and their place in the tree.

// The names of Windows, in patterns.
#![expect(non_upper_case_globals)]

use std::rc::Weak;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, BSTR, IUnknown, IUnknownImpl, Interface, Result, implement};

use super::Shell;
use crate::ui::{Change, Content, Element, Id, Rect, Role, View};

type Window = Weak<Shell>;

/// The element is no longer in the window.
fn gone<T>() -> Result<T> {
    Err(windows::core::Error::from_hresult(windows::core::HRESULT(
        UIA_E_ELEMENTNOTAVAILABLE as i32,
    )))
}

/// "There is none", which is not an error.
fn nothing<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

const OPTIONS: ProviderOptions = ProviderOptions(
    // The thread of the window answers, and nobody else.
    ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
);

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
        let children = view.children(None);
        let child = match direction {
            NavigateDirection_FirstChild => children.first(),
            NavigateDirection_LastChild => children.last(),
            // The neighbours of a window are the business of Windows.
            _ => None,
        };
        match child {
            Some(id) => Ok(fragment(&self.shell, id)),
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
        match shell.view().focus() {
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

/// One element.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    ISelectionItemProvider,
    ISelectionProvider,
    IRangeValueProvider,
    IScrollItemProvider,
    IScrollProvider
)]
struct Fragment {
    shell: Window,
    id: Id,
}

fn fragment(shell: &Window, id: &Id) -> IRawElementProviderFragment {
    Fragment {
        shell: shell.clone(),
        id: id.clone(),
    }
    .into()
}

fn simple(shell: &Window, id: &Id) -> IRawElementProviderSimple {
    Fragment {
        shell: shell.clone(),
        id: id.clone(),
    }
    .into()
}

impl Fragment {
    /// Reads something of the element, while it is in the window.
    fn read<T>(&self, get: impl FnOnce(&View, &Element) -> T) -> Result<T> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let view = shell.view();
        match view.element(&self.id) {
            Some(element) => Ok(get(&view, element)),
            None => gone(),
        }
    }

    fn shell(&self) -> Result<std::rc::Rc<Shell>> {
        self.shell.upgrade().map_or_else(gone, Ok)
    }

    /// Something that a person could not do now either.
    fn if_enabled(&self) -> Result<()> {
        if self.read(|_, element| element.is_enabled())? {
            Ok(())
        } else {
            Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                UIA_E_ELEMENTNOTENABLED as i32,
            )))
        }
    }

    fn scroll_range(&self) -> Result<(f32, f32, f32)> {
        self.read(|view, _| {
            let item = view.item(&self.id).expect("just found");
            let range = item.scroll_range();
            (view.scrolled(&self.id), range, item.rect.height)
        })
    }
}

fn control_type(role: Role) -> UIA_CONTROLTYPE_ID {
    match role {
        Role::Text | Role::Heading => UIA_TextControlTypeId,
        Role::Button => UIA_ButtonControlTypeId,
        Role::Link => UIA_HyperlinkControlTypeId,
        Role::CheckBox => UIA_CheckBoxControlTypeId,
        Role::RadioButton => UIA_RadioButtonControlTypeId,
        Role::ProgressBar => UIA_ProgressBarControlTypeId,
        Role::List => UIA_ListControlTypeId,
        Role::ListItem => UIA_ListItemControlTypeId,
        Role::Edit => UIA_EditControlTypeId,
        Role::ComboBox => UIA_ComboBoxControlTypeId,
        Role::Group => UIA_GroupControlTypeId,
        Role::ScrollArea => UIA_PaneControlTypeId,
    }
}

impl IRawElementProviderSimple_Impl for Fragment_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        let is_native = self.read(|_, element| element.is_native())?;
        Ok(if is_native {
            ProviderOptions(OPTIONS.0 | ProviderOptions_OverrideProvider.0)
        } else {
            OPTIONS
        })
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let (element, can_scroll, is_in_area) = self.read(|view, element| {
            let mut up = view.parent(&self.id);
            while let Some(id) = up {
                let area = view.element(id).map(Element::content);
                if matches!(area, Some(Content::Scroll)) {
                    break;
                }
                up = view.parent(id);
            }
            let can_scroll = matches!(element.content(), Content::Scroll);
            (element.clone(), can_scroll, up.is_some())
        })?;
        if element.is_native() && pattern != UIA_ScrollItemPatternId {
            return nothing();
        }
        let content = element.content();
        let is_chosen_from = element.is_selected().is_some();
        match pattern {
            UIA_InvokePatternId
                if matches!(
                    content,
                    Content::Button(_) | Content::Row { selected: None, .. }
                ) =>
            {
                self.to_interface::<IInvokeProvider>().cast()
            }
            UIA_TogglePatternId if matches!(content, Content::CheckBox { .. }) => {
                self.to_interface::<IToggleProvider>().cast()
            }
            UIA_SelectionItemPatternId if is_chosen_from => {
                self.to_interface::<ISelectionItemProvider>().cast()
            }
            UIA_SelectionPatternId if element.is_roving() => {
                self.to_interface::<ISelectionProvider>().cast()
            }
            // Progress that is not known has no value to tell.
            UIA_RangeValuePatternId if matches!(content, Content::Progress { done: Some(_) }) => {
                self.to_interface::<IRangeValueProvider>().cast()
            }
            UIA_ScrollItemPatternId if is_in_area => {
                self.to_interface::<IScrollItemProvider>().cast()
            }
            UIA_ScrollPatternId if can_scroll => self.to_interface::<IScrollProvider>().cast(),
            _ => nothing(),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let active = self.shell()?.is_active();
        self.read(|view, element| {
            let text = |text: &str| VARIANT::from(BSTR::from(text));
            // What every element has, the fields of Windows too.
            match property {
                UIA_NamePropertyId => return text(&element.spoken()),
                UIA_AutomationIdPropertyId => return text(self.id.as_str()),
                UIA_HelpTextPropertyId => {
                    return element.help().map_or_else(VARIANT::default, text);
                }
                // Windows does not know that a field has scrolled away.
                UIA_IsOffscreenPropertyId => {
                    let item = view.item(&self.id).expect("just found");
                    return VARIANT::from(item.visible().is_empty());
                }
                _ if element.is_native() => return VARIANT::default(),
                _ => {}
            }
            let place = || view.place_in_group(&self.id);
            match property {
                UIA_ControlTypePropertyId => VARIANT::from(control_type(element.role()).0),
                UIA_IsEnabledPropertyId => VARIANT::from(element.is_enabled()),
                UIA_IsKeyboardFocusablePropertyId => VARIANT::from(view.can_focus(&self.id)),
                UIA_HasKeyboardFocusPropertyId => {
                    VARIANT::from(active && view.focus() == Some(&self.id))
                }
                UIA_HeadingLevelPropertyId if element.role() == Role::Heading => {
                    VARIANT::from(HeadingLevel1.0)
                }
                UIA_PositionInSetPropertyId => {
                    place().map_or_else(VARIANT::default, |(at, _)| VARIANT::from(at as i32 + 1))
                }
                UIA_SizeOfSetPropertyId => {
                    place().map_or_else(VARIANT::default, |(_, of)| VARIANT::from(of as i32))
                }
                _ => VARIANT::default(),
            }
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        match self.shell()?.native_window(&self.id) {
            // SAFETY: a field of ours, which exists.
            Some(window) => unsafe { UiaHostProviderFromHwnd(window) },
            None => nothing(),
        }
    }
}

impl IRawElementProviderFragment_Impl for Fragment_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let next = self.read(|view, _| {
            let parent = view.parent(&self.id);
            let sibling = |by: isize| {
                let siblings = view.children(parent);
                let at = siblings.iter().position(|id| **id == self.id)?;
                let at = at.checked_add_signed(by)?;
                siblings.get(at).map(|id| (*id).clone())
            };
            match direction {
                NavigateDirection_Parent => parent.cloned(),
                NavigateDirection_NextSibling => sibling(1),
                NavigateDirection_PreviousSibling => sibling(-1),
                NavigateDirection_FirstChild => {
                    view.children(Some(&self.id)).first().copied().cloned()
                }
                NavigateDirection_LastChild => {
                    view.children(Some(&self.id)).last().copied().cloned()
                }
                _ => None,
            }
        })?;
        match next {
            Some(id) => Ok(fragment(&self.shell, &id)),
            None if direction == NavigateDirection_Parent => Root {
                shell: self.shell.clone(),
            }
            .into_fragment(),
            None => nothing(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let number =
            self.read(|view, element| (!element.is_native()).then(|| view.number(&self.id)))?;
        match number.flatten() {
            Some(number) => numbers(&[UiaAppendRuntimeId as i32, number]),
            // Windows has its own for its fields.
            None => Ok(std::ptr::null_mut()),
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let shell = self.shell()?;
        let visible = self.read(|view, _| view.item(&self.id).expect("just found").visible())?;
        Ok(on_screen(&shell, visible))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.if_enabled()?;
        self.shell()?.change(|view| {
            view.set_focus(&self.id);
        });
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root {
            shell: self.shell.clone(),
        }
        .into())
    }
}

impl Root {
    fn into_fragment(self) -> Result<IRawElementProviderFragment> {
        Ok(self.into())
    }
}

impl IInvokeProvider_Impl for Fragment_Impl {
    fn Invoke(&self) -> Result<()> {
        self.if_enabled()?;
        // Who calls must not wait for what the button does, which may open a window.
        self.shell()?.use_later(&self.id);
        Ok(())
    }
}

impl IToggleProvider_Impl for Fragment_Impl {
    fn Toggle(&self) -> Result<()> {
        self.if_enabled()?;
        self.shell()?.change(|view| view.use_element(&self.id));
        Ok(())
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.read(|_, element| toggle_state(element))
    }
}

fn toggle_state(element: &Element) -> ToggleState {
    match element.content() {
        Content::CheckBox { checked: true } => ToggleState_On,
        _ => ToggleState_Off,
    }
}

impl ISelectionItemProvider_Impl for Fragment_Impl {
    fn Select(&self) -> Result<()> {
        self.if_enabled()?;
        self.shell()?.change(|view| view.use_element(&self.id));
        Ok(())
    }

    fn AddToSelection(&self) -> Result<()> {
        // One at a time: adding is right only when nothing else is chosen.
        if self.IsSelected()?.as_bool() {
            return Ok(());
        }
        Err(windows::core::Error::from_hresult(windows::core::HRESULT(
            UIA_E_INVALIDOPERATION as i32,
        )))
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(windows::core::Error::from_hresult(windows::core::HRESULT(
            UIA_E_INVALIDOPERATION as i32,
        )))
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|_, element| (element.is_selected() == Some(true)).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        match self.read(|view, _| view.parent(&self.id).cloned())? {
            Some(id) => Ok(simple(&self.shell, &id)),
            None => nothing(),
        }
    }
}

impl ISelectionProvider_Impl for Fragment_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let chosen = self.read(|view, _| {
            let is_chosen = |id: &&Id| {
                view.element(id)
                    .is_some_and(|element| element.is_selected() == Some(true))
            };
            view.children(Some(&self.id))
                .into_iter()
                .find(is_chosen)
                .cloned()
        })?;
        let providers: Vec<IUnknown> = chosen
            .iter()
            .map(|id| simple(&self.shell, id).cast())
            .collect::<Result<_>>()?;
        unknowns(&providers)
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        self.read(|_, element| matches!(element.content(), Content::Choice).into())
    }
}

impl IRangeValueProvider_Impl for Fragment_Impl {
    fn SetValue(&self, _: f64) -> Result<()> {
        Err(windows::core::Error::from_hresult(windows::core::HRESULT(
            UIA_E_INVALIDOPERATION as i32,
        )))
    }

    fn Value(&self) -> Result<f64> {
        self.read(|_, element| percent(element))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(0.0)
    }
}

fn percent(element: &Element) -> f64 {
    match element.content() {
        Content::Progress { done: Some(done) } => (f64::from(*done) * 100.0).round(),
        _ => 0.0,
    }
}

impl IScrollItemProvider_Impl for Fragment_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.shell()?.change(|view| view.show_element(&self.id));
        Ok(())
    }
}

impl IScrollProvider_Impl for Fragment_Impl {
    fn Scroll(&self, _: ScrollAmount, vertical: ScrollAmount) -> Result<()> {
        let (_, _, page) = self.scroll_range()?;
        let by = match vertical {
            ScrollAmount_LargeDecrement => -page * 0.9,
            ScrollAmount_SmallDecrement => -48.0,
            ScrollAmount_LargeIncrement => page * 0.9,
            ScrollAmount_SmallIncrement => 48.0,
            _ => return Ok(()),
        };
        self.shell()?.change(|view| view.scroll_by(&self.id, by));
        Ok(())
    }

    fn SetScrollPercent(&self, _: f64, vertical: f64) -> Result<()> {
        // Minus one is "leave it".
        if vertical >= 0.0 {
            let (_, range, _) = self.scroll_range()?;
            let to = range * (vertical / 100.0) as f32;
            self.shell()?.change(|view| view.scroll_to(&self.id, to));
        }
        Ok(())
    }

    fn HorizontalScrollPercent(&self) -> Result<f64> {
        Ok(UIA_ScrollPatternNoScroll)
    }

    fn VerticalScrollPercent(&self) -> Result<f64> {
        let (down, range, _) = self.scroll_range()?;
        Ok(if range > 0.0 {
            f64::from(down / range) * 100.0
        } else {
            UIA_ScrollPatternNoScroll
        })
    }

    fn HorizontalViewSize(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn VerticalViewSize(&self) -> Result<f64> {
        let (_, range, page) = self.scroll_range()?;
        Ok(f64::from(page / (page + range).max(1.0)) * 100.0)
    }

    fn HorizontallyScrollable(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn VerticallyScrollable(&self) -> Result<BOOL> {
        let (_, range, _) = self.scroll_range()?;
        Ok((range > 0.0).into())
    }
}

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
        let element = |id: &Id| shell.upgrade()?.view().element(id).cloned();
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
                Change::Focus(None) | Change::Scrolled(_) => continue,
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
                Change::Progress(id) => {
                    let Some(element) = element(id) else { continue };
                    let new = percent(&element).into();
                    let property = UIA_RangeValueValuePropertyId;
                    changed(id, property, VARIANT::default(), new)
                }
            };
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
    let scale = f64::from(shell.scale());
    UiaRect {
        left: f64::from(corner.x) + f64::from(place.x) * scale,
        top: f64::from(corner.y) + f64::from(place.y) * scale,
        width: f64::from(place.width) * scale,
        height: f64::from(place.height) * scale,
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
