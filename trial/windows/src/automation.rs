//! What Narrator reads of our box.
#![allow(non_upper_case_globals)]
use std::cell::Cell;

use typing_trial::typing::Unit;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{BOOL, BSTR, IUnknown, Interface, Ref, Result, implement};

use windows_core::IUnknownImpl;

use crate::app::with;

#[implement(IRawElementProviderSimple, ITextProvider2)]
pub struct Provider;

fn array(ranges: &[(usize, usize)]) -> Result<*mut SAFEARRAY> {
    unsafe {
        let all = SafeArrayCreateVector(VT_UNKNOWN, 0, ranges.len() as u32);
        for (i, &(a, b)) in ranges.iter().enumerate() {
            let range: ITextRangeProvider = Range::new(a, b).into();
            SafeArrayPutElement(all, &(i as i32), range.as_raw())?;
        }
        Ok(all)
    }
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        if id == UIA_TextPatternId || id == UIA_TextPattern2Id {
            Ok(self.to_interface())
        } else {
            Err(windows::core::Error::empty())
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId => UIA_DocumentControlTypeId.0.into(),
            UIA_NamePropertyId => BSTR::from("Text on the page").into(),
            UIA_IsKeyboardFocusablePropertyId
            | UIA_HasKeyboardFocusPropertyId
            | UIA_IsControlElementPropertyId
            | UIA_IsContentElementPropertyId => true.into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(with(|s| s.window)) }
    }
}

impl ITextProvider_Impl for Provider_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let s = with(|s| s.typing.selection());
        array(&[(s.start, s.end)])
    }
    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        array(&[(0, with(|s| s.typing.text().len()))])
    }
    fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn RangeFromPoint(&self, p: &UiaPoint) -> Result<ITextRangeProvider> {
        let at = with(|s| {
            let mut q = POINT {
                x: p.x as i32,
                y: p.y as i32,
            };
            let _ = unsafe { ScreenToClient(s.window, &mut q) };
            s.lay().position(s.in_box(q.x.into(), q.y.into())).index
        });
        Ok(Range::new(at, at).into())
    }
    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        Ok(Range::new(0, with(|s| s.typing.text().len())).into())
    }
    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

impl ITextProvider2_Impl for Provider_Impl {
    fn RangeFromAnnotation(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn GetCaretRange(&self, active: *mut BOOL) -> Result<ITextRangeProvider> {
        if !active.is_null() {
            unsafe { *active = true.into() }
        }
        let at = with(|s| s.typing.head().index);
        Ok(Range::new(at, at).into())
    }
}

#[implement(ITextRangeProvider)]
pub struct Range {
    a: Cell<usize>,
    b: Cell<usize>,
}

impl Range {
    fn new(a: usize, b: usize) -> Range {
        Range {
            a: Cell::new(a),
            b: Cell::new(b),
        }
    }
    fn end(&self, which: TextPatternRangeEndpoint) -> usize {
        if which == TextPatternRangeEndpoint_Start {
            self.a.get()
        } else {
            self.b.get()
        }
    }
    fn put(&self, which: TextPatternRangeEndpoint, at: usize) {
        if which == TextPatternRangeEndpoint_Start {
            self.a.set(at);
            self.b.set(self.b.get().max(at))
        } else {
            self.b.set(at);
            self.a.set(self.a.get().min(at))
        }
    }
}

fn boundaries(unit: TextUnit) -> Vec<usize> {
    let unit = match unit {
        TextUnit_Character => Unit::Character,
        TextUnit_Word => Unit::Word,
        TextUnit_Line => Unit::Line,
        TextUnit_Paragraph => Unit::Paragraph,
        _ => Unit::All,
    };
    with(|s| s.typing.boundaries(unit, &s.lay()))
}

/// The place `count` parts away, and how many there were.
fn walk(all: &[usize], from: usize, count: i32) -> (usize, i32) {
    let i = if count > 0 {
        all.partition_point(|&b| b <= from) as i32 - 1
    } else {
        all.partition_point(|&b| b < from) as i32
    };
    let to = (i + count).clamp(0, all.len() as i32 - 1);
    (all[to as usize], to - i)
}

fn theirs(range: &Ref<ITextRangeProvider>, which: TextPatternRangeEndpoint) -> Result<usize> {
    let range = range.ok()?;
    let range = range.cast_object_ref::<Range>()?;
    Ok(range.end(which))
}

impl ITextRangeProvider_Impl for Range_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        Ok(Range::new(self.a.get(), self.b.get()).into())
    }
    fn Compare(&self, other: Ref<ITextRangeProvider>) -> Result<BOOL> {
        Ok(
            (theirs(&other, TextPatternRangeEndpoint_Start)? == self.a.get()
                && theirs(&other, TextPatternRangeEndpoint_End)? == self.b.get())
            .into(),
        )
    }
    fn CompareEndpoints(
        &self,
        mine: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        which: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        Ok(self.end(mine) as i32 - theirs(&other, which)? as i32)
    }
    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> Result<()> {
        let all = boundaries(unit);
        if all.len() > 1 {
            let i = all
                .partition_point(|&b| b <= self.a.get())
                .clamp(1, all.len() - 1);
            self.a.set(all[i - 1]);
            self.b.set(all[i]);
        }
        Ok(())
    }
    fn FindAttribute(
        &self,
        _: UIA_TEXTATTRIBUTE_ID,
        _: &VARIANT,
        _: BOOL,
    ) -> Result<ITextRangeProvider> {
        Err(windows::core::Error::empty())
    }
    fn FindText(&self, _: &BSTR, _: BOOL, _: BOOL) -> Result<ITextRangeProvider> {
        Err(windows::core::Error::empty())
    }
    fn GetAttributeValue(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        if id == UIA_IsReadOnlyAttributeId {
            return Ok(false.into());
        }
        Ok(unsafe { UiaGetReservedNotSupportedValue()? }.into())
    }
    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let numbers: Vec<f64> = with(|s| {
            let layout = s.lay();
            let mut corner = POINT::default();
            let _ = unsafe { ClientToScreen(s.window, &mut corner) };
            s.typing
                .rects(self.a.get()..self.b.get(), &layout)
                .into_iter()
                .flat_map(|r| {
                    let r = s.on_view(r);
                    [
                        r.left + f64::from(corner.x),
                        r.top + f64::from(corner.y),
                        r.right - r.left,
                        r.bottom - r.top,
                    ]
                })
                .collect()
        });
        unsafe {
            let all = SafeArrayCreateVector(VT_R8, 0, numbers.len() as u32);
            for (i, n) in numbers.iter().enumerate() {
                SafeArrayPutElement(all, &(i as i32), (n as *const f64).cast())?
            }
            let mut r = RECT::default();
            let _ = GetClientRect(with(|s| s.window), &mut r);
            Ok(all)
        }
    }
    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        Ok(Provider.into())
    }
    fn GetText(&self, most: i32) -> Result<BSTR> {
        Ok(with(|s| {
            let units: Vec<u16> = s.typing.text()[self.a.get()..self.b.get()]
                .encode_utf16()
                .take(if most < 0 { usize::MAX } else { most as usize })
                .collect();
            BSTR::from_wide(&units)
        }))
    }
    fn Move(&self, unit: TextUnit, count: i32) -> Result<i32> {
        let empty = self.a.get() == self.b.get();
        let all = boundaries(unit);
        if !empty {
            self.ExpandToEnclosingUnit(unit)?
        }
        let (mut to, mut done) = walk(&all, self.a.get(), count);
        // The end of the text is not the start of a part.
        if !empty && count > 0 && to == *all.last().unwrap() && all.len() > 1 {
            to = all[all.len() - 2];
            done -= 1
        }
        self.a.set(to);
        self.b.set(to);
        if !empty {
            self.ExpandToEnclosingUnit(unit)?
        }
        Ok(done)
    }
    fn MoveEndpointByUnit(
        &self,
        which: TextPatternRangeEndpoint,
        unit: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let (to, done) = walk(&boundaries(unit), self.end(which), count);
        self.put(which, to);
        Ok(done)
    }
    fn MoveEndpointByRange(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        from: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.put(which, theirs(&other, from)?);
        Ok(())
    }
    fn Select(&self) -> Result<()> {
        with(|s| s.typing.select(self.a.get()..self.b.get()));
        Ok(())
    }
    fn AddToSelection(&self) -> Result<()> {
        Err(windows::core::Error::empty())
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(windows::core::Error::empty())
    }
    fn ScrollIntoView(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        Ok(unsafe { SafeArrayCreateVector(VT_UNKNOWN, 0, 0) })
    }
}
