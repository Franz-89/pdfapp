//! An element as UI Automation sees it, and what can be done with it.

// The names of Windows, in patterns.
#![expect(non_upper_case_globals)]

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, BSTR, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};

use super::super::Shell;
use super::{OPTIONS, Root, Window, gone, nothing, numbers, on_screen, refused, unknowns};
use crate::ui::view::{How, hundredths};
use crate::ui::{Content, Element, Event, Id, Item, Landmark, Role, Slider, View};

/// One element, known by its id: also something in a grid that cannot be seen.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IExpandCollapseProvider,
    IToggleProvider,
    ISelectionItemProvider,
    ISelectionProvider,
    IItemContainerProvider,
    IRangeValueProvider,
    IScrollItemProvider,
    IScrollProvider
)]
struct Fragment {
    shell: Window,
    id: Id,
}

pub fn fragment(shell: &Window, id: &Id) -> IRawElementProviderFragment {
    Fragment {
        shell: shell.clone(),
        id: id.clone(),
    }
    .into()
}

pub fn simple(shell: &Window, id: &Id) -> IRawElementProviderSimple {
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
        if let Some(element) = view.element(&self.id) {
            return Ok(get(&view, element));
        }
        match shell.hidden_element(&view, &self.id) {
            Some(element) => Ok(get(&view, &element)),
            None => gone(),
        }
    }

    /// In the grid that this is.
    fn cell(&self, at: usize) -> Option<Element> {
        let shell = self.shell.upgrade()?;
        let view = shell.view();
        let key = view.element(&self.id)?.as_grid()?.keys.at(at)?;
        let id = Id::of_cell(&self.id, key);
        match view.element(&id) {
            Some(element) => Some(element.clone()),
            None => shell.hidden_element(&view, &id),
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
            refused(UIA_E_ELEMENTNOTENABLED)
        }
    }

    fn scroll_range(&self) -> Result<(f32, f32, f32)> {
        self.read(|view, _| {
            view.item(&self.id).map_or((0.0, 0.0, 0.0), |item| {
                (
                    view.scrolled(&self.id),
                    item.scroll_range(),
                    item.rect.height,
                )
            })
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
        Role::Slider => UIA_SliderControlTypeId,
        Role::List => UIA_ListControlTypeId,
        Role::ListItem => UIA_ListItemControlTypeId,
        Role::Edit => UIA_EditControlTypeId,
        Role::ComboBox => UIA_ComboBoxControlTypeId,
        Role::Group => UIA_GroupControlTypeId,
        Role::ScrollArea | Role::Dialog => UIA_PaneControlTypeId,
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
            while let Some(id) = &up {
                if view.element(id).is_some_and(Element::scrolls) {
                    break;
                }
                up = view.parent(id);
            }
            let can_scroll = element.scrolls();
            (element.clone(), can_scroll, up.is_some())
        })?;
        if element.is_native() && pattern != UIA_ScrollItemPatternId {
            return nothing();
        }
        let content = element.content();
        let is_chosen_from = element.is_selected().is_some();
        match pattern {
            UIA_InvokePatternId
                if !element.has_menu()
                    && matches!(
                        content,
                        Content::Button(_) | Content::Row { selected: None, .. } | Content::Cell(_)
                    ) =>
            {
                self.to_interface::<IInvokeProvider>().cast()
            }
            UIA_ExpandCollapsePatternId if element.has_menu() => {
                self.to_interface::<IExpandCollapseProvider>().cast()
            }
            UIA_TogglePatternId if matches!(content, Content::CheckBox { .. }) => {
                self.to_interface::<IToggleProvider>().cast()
            }
            UIA_SelectionItemPatternId if is_chosen_from => {
                self.to_interface::<ISelectionItemProvider>().cast()
            }
            UIA_SelectionPatternId if element.is_roving() || element.as_grid().is_some() => {
                self.to_interface::<ISelectionProvider>().cast()
            }
            UIA_ItemContainerPatternId if element.as_grid().is_some() => {
                self.to_interface::<IItemContainerProvider>().cast()
            }
            // Progress that is not known has no value to tell.
            UIA_RangeValuePatternId
                if matches!(
                    content,
                    Content::Progress { done: Some(_) } | Content::Slider(_)
                ) =>
            {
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
                // What only scrolls has the name of what is in it: it would be heard twice.
                UIA_NamePropertyId
                    if element.role() == Role::ScrollArea && !view.can_focus(&self.id) =>
                {
                    return VARIANT::default();
                }
                UIA_NamePropertyId => return text(&element.spoken()),
                UIA_AutomationIdPropertyId => return text(self.id.as_str()),
                UIA_HelpTextPropertyId => {
                    return element.help().map_or_else(VARIANT::default, text);
                }
                UIA_IsDataValidForFormPropertyId if element.is_wrong() => {
                    return VARIANT::from(false);
                }
                // Windows does not know that a field has scrolled away.
                UIA_IsOffscreenPropertyId => {
                    let is_hidden = |item: &Item| item.visible().is_empty();
                    return VARIANT::from(view.item(&self.id).is_none_or(is_hidden));
                }
                _ if element.is_native() => return VARIANT::default(),
                _ => {}
            }
            let place = || view.place_in_group(&self.id);
            match property {
                UIA_ControlTypePropertyId => VARIANT::from(control_type(element.role()).0),
                UIA_IsEnabledPropertyId => VARIANT::from(element.is_enabled()),
                UIA_IsKeyboardFocusablePropertyId => {
                    let can = view.can_focus(&self.id) || view.waits_with_focus(&self.id);
                    VARIANT::from(can)
                }
                UIA_HasKeyboardFocusPropertyId => {
                    VARIANT::from(active && view.focus() == Some(&self.id))
                }
                UIA_IsDialogPropertyId => VARIANT::from(element.role() == Role::Dialog),
                UIA_HeadingLevelPropertyId => {
                    element.level().map_or_else(VARIANT::default, |level| {
                        VARIANT::from(HeadingLevel_None.0 + i32::from(level))
                    })
                }
                UIA_LandmarkTypePropertyId => match element.landmark() {
                    Some(Landmark::Main) => VARIANT::from(UIA_MainLandmarkTypeId.0),
                    Some(Landmark::Navigation) => VARIANT::from(UIA_NavigationLandmarkTypeId.0),
                    None => VARIANT::default(),
                },
                UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => {
                    VARIANT::from(!element.is_silent())
                }
                UIA_AcceleratorKeyPropertyId => element.keys().map_or_else(VARIANT::default, text),
                UIA_LiveSettingPropertyId if element.is_told() => VARIANT::from(Polite.0),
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
        let next = self.read(|view, _| match direction {
            NavigateDirection_Parent => view.parent(&self.id),
            NavigateDirection_NextSibling => view.sibling(&self.id, true),
            NavigateDirection_PreviousSibling => view.sibling(&self.id, false),
            NavigateDirection_FirstChild => view.first_child(Some(&self.id), false),
            NavigateDirection_LastChild => view.first_child(Some(&self.id), true),
            _ => None,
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
            Some(mut number) => {
                number.insert(0, UiaAppendRuntimeId as i32);
                numbers(&number)
            }
            // Windows has its own for its fields.
            None => Ok(std::ptr::null_mut()),
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let shell = self.shell()?;
        let visible = self.read(|view, _| view.item(&self.id).map(Item::visible))?;
        Ok(on_screen(&shell, visible.unwrap_or_default()))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.if_enabled()?;
        self.shell()?.change(|view| {
            // Who asks knows where the keyboard goes.
            view.rested();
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

impl IInvokeProvider_Impl for Fragment_Impl {
    fn Invoke(&self) -> Result<()> {
        self.if_enabled()?;
        // Who calls must not wait for what the button does, which may open a window.
        self.shell()?.use_later(&self.id);
        Ok(())
    }
}

/// A button that opens a menu.
impl IExpandCollapseProvider_Impl for Fragment_Impl {
    fn Expand(&self) -> Result<()> {
        self.if_enabled()?;
        self.shell()?.use_later(&self.id);
        Ok(())
    }

    fn Collapse(&self) -> Result<()> {
        self.shell()?.close_menu();
        Ok(())
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        Ok(menu_state(self.shell()?.is_menu_open(&self.id)))
    }
}

pub fn menu_state(is_open: bool) -> ExpandCollapseState {
    if is_open {
        ExpandCollapseState_Expanded
    } else {
        ExpandCollapseState_Collapsed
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

pub fn toggle_state(element: &Element) -> ToggleState {
    match element.content() {
        Content::CheckBox { checked: true } => ToggleState_On,
        _ => ToggleState_Off,
    }
}

impl Fragment {
    /// Selects something in a grid. False when it is not in one.
    fn choose(&self, how: How) -> Result<bool> {
        let is_cell = self.read(|view, _| view.place_in_grid(&self.id).is_some())?;
        if is_cell {
            self.shell()?.change(|view| view.choose_cell(&self.id, how));
        }
        Ok(is_cell)
    }
}

impl ISelectionItemProvider_Impl for Fragment_Impl {
    fn Select(&self) -> Result<()> {
        self.if_enabled()?;
        if !self.choose(How::Only)? {
            self.shell()?.change(|view| view.use_element(&self.id));
        }
        Ok(())
    }

    fn AddToSelection(&self) -> Result<()> {
        // In a list one at a time: adding is right only when it is already the one.
        if self.choose(How::Add)? || self.IsSelected()?.as_bool() {
            return Ok(());
        }
        refused(UIA_E_INVALIDOPERATION)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        if self.choose(How::Remove)? {
            return Ok(());
        }
        refused(UIA_E_INVALIDOPERATION)
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|_, element| (element.is_selected() == Some(true)).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        match self.read(|view, _| view.parent(&self.id))? {
            Some(id) => Ok(simple(&self.shell, &id)),
            None => nothing(),
        }
    }
}

impl ISelectionProvider_Impl for Fragment_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let chosen: Vec<Id> = self.read(|view, element| {
            if element.as_grid().is_some() {
                return view.chosen_ids(&self.id);
            }
            let is_chosen = |id: &&Id| {
                let element = view.element(id);
                element.and_then(Element::is_selected) == Some(true)
            };
            let children = view.children(Some(&self.id));
            children
                .into_iter()
                .find(is_chosen)
                .cloned()
                .into_iter()
                .collect()
        })?;
        let providers: Vec<IUnknown> = chosen
            .iter()
            .map(|id| simple(&self.shell, id).cast())
            .collect::<Result<_>>()?;
        unknowns(&providers)
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        self.read(|_, element| element.as_grid().is_some().into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        self.read(|_, element| matches!(element.content(), Content::Choice).into())
    }
}

fn text_in(value: &VARIANT) -> Result<String> {
    // SAFETY: the text is read only when the value says that it is one.
    unsafe {
        let value = &value.Anonymous.Anonymous;
        if value.vt != VT_BSTR {
            return refused(E_INVALIDARG.0 as u32);
        }
        Ok(value.Anonymous.bstrVal.to_string())
    }
}

impl IItemContainerProvider_Impl for Fragment_Impl {
    /// Finds something in a grid without going through all of it from the outside.
    fn FindItemByProperty(
        &self,
        after: Ref<IRawElementProviderSimple>,
        property: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> Result<IRawElementProviderSimple> {
        let start = match after.as_ref() {
            None => 0,
            Some(after) => {
                // SAFETY: a provider of ours, given back by UI Automation.
                let id = unsafe { after.GetPropertyValue(UIA_AutomationIdPropertyId)? };
                let id = Id::from(text_in(&id)?);
                let Some((_, at)) = self.read(|view, _| view.place_in_grid(&id))? else {
                    return refused(E_INVALIDARG.0 as u32);
                };
                at + 1
            }
        };
        let count = self.read(|_, element| element.as_grid().map_or(0, |grid| grid.keys.len()))?;
        let is_it: Box<dyn Fn(&Element) -> bool> = match property {
            // Any: the next one.
            UIA_PROPERTY_ID(0) => Box::new(|_| true),
            UIA_NamePropertyId => {
                let name = text_in(value)?;
                Box::new(move |element| element.name() == name)
            }
            UIA_AutomationIdPropertyId => {
                let id = text_in(value)?;
                Box::new(move |element| element.id().as_str() == id)
            }
            UIA_SelectionItemIsSelectedPropertyId => {
                let wanted = bool::try_from(value)?;
                Box::new(move |element| element.is_selected() == Some(wanted))
            }
            _ => return refused(E_INVALIDARG.0 as u32),
        };
        let found = (start..count)
            .filter_map(|at| self.cell(at))
            .find(|element| is_it(element));
        match found {
            Some(element) => Ok(simple(&self.shell, element.id())),
            None => nothing(),
        }
    }
}

impl Fragment {
    fn slider(&self) -> Result<Option<Slider>> {
        self.read(|_, element| element.as_slider().copied())
    }
}

impl IRangeValueProvider_Impl for Fragment_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        self.if_enabled()?;
        let Some(slider) = self.slider()? else {
            return refused(UIA_E_INVALIDOPERATION);
        };
        if !(0.0..=100.0).contains(&value) {
            return refused(E_INVALIDARG.0 as u32);
        }
        let value = slider.at(value as f32 / 100.0);
        let id = self.id.clone();
        self.shell()?
            .change(|view| view.tell(Event::Slid(id, value)));
        Ok(())
    }

    fn Value(&self) -> Result<f64> {
        self.read(|_, element| value_of(element))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(self.slider()?.is_none().into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(self.SmallChange()? * 5.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        let step = |slider: Slider| f64::from(slider.step() / (slider.most - slider.least));
        Ok(self.slider()?.map_or(0.0, |slider| step(slider) * 100.0))
    }
}

/// How far a progress or a slider is, of a hundred: the numbers of the app mean nothing to who
/// hears them.
pub fn value_of(element: &Element) -> f64 {
    match element.content() {
        Content::Progress { done: Some(done) } => f64::from(hundredths(*done)),
        Content::Slider(slider) => (f64::from(slider.share()) * 100.0).round(),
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
