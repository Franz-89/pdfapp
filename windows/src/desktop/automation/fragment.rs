//! An element as UI Automation sees it, and what can be done with it.

// The names of Windows, in patterns.
#![expect(non_upper_case_globals)]

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, BSTR, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};

use super::super::Shell;
use super::text::text;
use super::{OPTIONS, Root, Window, gone, nothing, numbers, on_screen, refused, unknowns};
use crate::ui::view::{Along, How, hundredths};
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

    /// Only a board scrolls sideways too.
    fn scroll_range_across(&self) -> Result<(f32, f32, f32)> {
        self.read(|view, element| match element.as_board() {
            Some(_) => view.board_scroll(Along::Across),
            None => (0.0, 0.0, 0.0),
        })
    }

    fn is_board(&self) -> Result<bool> {
        self.read(|_, element| element.as_board().is_some())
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

    /// How far it is scrolled, how far it can be, and how much is seen.
    fn scroll_range(&self) -> Result<(f32, f32, f32)> {
        self.read(|view, element| {
            if element.as_board().is_some() {
                return view.board_scroll(Along::Down);
            }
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
        Role::ScrollArea | Role::Board | Role::Dialog => UIA_PaneControlTypeId,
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
        let toggles = element.as_button().is_some_and(|button| button.toggles);
        let is_chosen_from = element.is_selected().is_some();
        match pattern {
            UIA_InvokePatternId
                if !(element.has_menu() || toggles)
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
            UIA_TogglePatternId if toggles || matches!(content, Content::CheckBox { .. }) => {
                self.to_interface::<IToggleProvider>().cast()
            }
            UIA_SelectionItemPatternId if is_chosen_from => {
                self.to_interface::<ISelectionItemProvider>().cast()
            }
            UIA_SelectionPatternId
                if element.is_roving()
                    || element.as_grid().is_some()
                    || matches!(content, Content::Leaf) =>
            {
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
            UIA_TextPatternId | UIA_TextPattern2Id if element.is_writing() => {
                text(&self.shell, &self.id)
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
                    let is_object = matches!(element.content(), Content::Object { .. });
                    let can =
                        is_object || view.can_focus(&self.id) || view.waits_with_focus(&self.id);
                    VARIANT::from(can)
                }
                UIA_HasKeyboardFocusPropertyId => {
                    VARIANT::from(active && view.told_focus() == Some(&self.id))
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
        Content::Button(button) if button.is_on == Some(true) => ToggleState_On,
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
            let children = view.children(Some(&self.id)).into_iter();
            let most = match element.content() {
                Content::Leaf => usize::MAX,
                _ => 1,
            };
            children.filter(is_chosen).take(most).cloned().collect()
        })?;
        let providers: Vec<IUnknown> = chosen
            .iter()
            .map(|id| simple(&self.shell, id).cast())
            .collect::<Result<_>>()?;
        unknowns(&providers)
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        let several = |element: &Element| {
            element.as_grid().is_some() || matches!(element.content(), Content::Leaf)
        };
        self.read(|_, element| several(element).into())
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

fn percent_of((now, range, _): (f32, f32, f32)) -> f64 {
    if range > 0.0 {
        f64::from(now / range) * 100.0
    } else {
        UIA_ScrollPatternNoScroll
    }
}

/// How much of the whole is seen.
fn seen_of((_, range, room): (f32, f32, f32)) -> f64 {
    if range > 0.0 {
        f64::from(room / (room + range)) * 100.0
    } else {
        100.0
    }
}

impl IScrollProvider_Impl for Fragment_Impl {
    fn Scroll(&self, across: ScrollAmount, vertical: ScrollAmount) -> Result<()> {
        if self.is_board()? {
            for (along, amount) in [(Along::Across, across), (Along::Down, vertical)] {
                let (is_page, is_back) = match amount {
                    ScrollAmount_LargeDecrement => (true, true),
                    ScrollAmount_SmallDecrement => (false, true),
                    ScrollAmount_LargeIncrement => (true, false),
                    ScrollAmount_SmallIncrement => (false, false),
                    _ => continue,
                };
                self.shell()?
                    .change(|view| view.step_board(along, is_page, is_back));
            }
            return Ok(());
        }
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

    fn SetScrollPercent(&self, across: f64, vertical: f64) -> Result<()> {
        if self.is_board()? {
            for (along, percent) in [(Along::Across, across), (Along::Down, vertical)] {
                if percent >= 0.0 {
                    self.shell()?.change(|view| {
                        let (now, range, _) = view.board_scroll(along);
                        let to = f64::from(range) * percent / 100.0;
                        view.scroll_board(along, to - f64::from(now));
                    });
                }
            }
            return Ok(());
        }
        // Minus one is "leave it".
        if vertical >= 0.0 {
            let (_, range, _) = self.scroll_range()?;
            let to = range * (vertical / 100.0) as f32;
            self.shell()?.change(|view| view.scroll_to(&self.id, to));
        }
        Ok(())
    }

    fn HorizontalScrollPercent(&self) -> Result<f64> {
        Ok(percent_of(self.scroll_range_across()?))
    }

    fn VerticalScrollPercent(&self) -> Result<f64> {
        Ok(percent_of(self.scroll_range()?))
    }

    fn HorizontalViewSize(&self) -> Result<f64> {
        Ok(seen_of(self.scroll_range_across()?))
    }

    fn VerticalViewSize(&self) -> Result<f64> {
        Ok(seen_of(self.scroll_range()?))
    }

    fn HorizontallyScrollable(&self) -> Result<BOOL> {
        let (_, range, _) = self.scroll_range_across()?;
        Ok((range > 0.0).into())
    }

    fn VerticallyScrollable(&self) -> Result<BOOL> {
        let (_, range, _) = self.scroll_range()?;
        Ok((range > 0.0).into())
    }
}
