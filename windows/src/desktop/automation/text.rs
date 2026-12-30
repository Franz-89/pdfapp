//! The text being written on a page, as Narrator reads it: letter by letter, by words and by lines,
//! with the caret and what is selected.

use std::cell::Cell;

use pdfapp_desk::editor::{Editor, fonts};
use pdfapp_page::{Part, Quad, Typing};
use windows::Win32::Foundation::{E_INVALIDARG, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_R8, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, BSTR, IUnknown, Interface, Ref, Result, implement};

use super::fragment::simple;
use super::{Window, gone, nothing, on_screen, refused, unknowns};
use crate::ui::board::{from_page, on_board};
use crate::ui::{Id, rect};

#[implement(ITextProvider2)]
struct Text {
    shell: Window,
    id: Id,
}

/// For the element of the text that is being written.
pub fn text(shell: &Window, id: &Id) -> Result<IUnknown> {
    let provider: ITextProvider2 = Text {
        shell: shell.clone(),
        id: id.clone(),
    }
    .into();
    provider.cast()
}

/// Asks something of the text, while it is being written.
fn read<T>(shell: &Window, ask: impl FnOnce(&Editor, &Typing) -> T) -> Result<T> {
    let Some(shell) = shell.upgrade() else {
        return gone();
    };
    let Ok(app) = shell.app.try_borrow() else {
        return refused(UIA_E_TIMEOUT);
    };
    match app
        .editor()
        .and_then(|editor| Some((editor, editor.typing()?)))
    {
        Some((editor, typing)) => Ok(ask(editor, typing)),
        None => gone(),
    }
}

impl Text {
    fn range(&self, start: usize, end: usize) -> ITextRangeProvider {
        Range {
            shell: self.shell.clone(),
            id: self.id.clone(),
            start: Cell::new(start),
            end: Cell::new(end),
        }
        .into()
    }

    fn only(&self, start: usize, end: usize) -> Result<*mut SAFEARRAY> {
        unknowns(&[self.range(start, end).cast()?])
    }
}

impl ITextProvider_Impl for Text_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let selection = read(&self.shell, |_, typing| typing.selection())?;
        self.only(selection.start, selection.end)
    }

    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        let length = read(&self.shell, |_, typing| typing.text().len())?;
        self.only(0, length)
    }

    fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        refused(E_INVALIDARG.0 as u32)
    }

    fn RangeFromPoint(&self, at: &UiaPoint) -> Result<ITextRangeProvider> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let mut at = POINT {
            x: at.x as i32,
            y: at.y as i32,
        };
        // SAFETY: a window of ours and a place for the result.
        unsafe { ScreenToClient(shell.window(), &mut at).ok()? };
        let place = shell.view().board_place().unwrap_or_default();
        let at = on_board(shell.logical(at), place);
        let index = read(&self.shell, |editor, _| editor.text_at(at))?.unwrap_or(0);
        Ok(self.range(index, index))
    }

    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        let length = read(&self.shell, |_, typing| typing.text().len())?;
        Ok(self.range(0, length))
    }

    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

impl ITextProvider2_Impl for Text_Impl {
    fn RangeFromAnnotation(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        refused(E_INVALIDARG.0 as u32)
    }

    fn GetCaretRange(&self, is_active: *mut BOOL) -> Result<ITextRangeProvider> {
        let active = self.shell.upgrade().is_some_and(|shell| {
            let view = shell.view();
            shell.is_active() && view.has_keyboard_on_board()
        });
        if !is_active.is_null() {
            // SAFETY: a place for the answer, given by who asks.
            unsafe { *is_active = active.into() };
        }
        let head = read(&self.shell, |_, typing| typing.head().index)?;
        Ok(self.range(head, head))
    }
}

/// A part of the text, in bytes. It stays where it is while the text changes, and is kept inside it.
#[implement(ITextRangeProvider)]
struct Range {
    shell: Window,
    id: Id,
    start: Cell<usize>,
    end: Cell<usize>,
}

/// The place `count` parts away, and how many there were.
fn walk(places: &[usize], from: usize, count: i32) -> (usize, i32) {
    if count == 0 {
        // Also from the middle of a part.
        return (from, 0);
    }
    let last = places.len() as i32 - 1;
    let now = if count > 0 {
        places.partition_point(|&place| place <= from) as i32 - 1
    } else {
        places.partition_point(|&place| place < from) as i32
    };
    let to = now.saturating_add(count).clamp(0, last);
    (places[to as usize], to - now)
}

fn end_of(range: &Ref<ITextRangeProvider>, which: TextPatternRangeEndpoint) -> Result<usize> {
    // Always one of ours: UI Automation gives back what it was given.
    let range = range.ok()?.cast_object_ref::<Range>()?;
    Ok(range.place(which))
}

impl Range {
    fn place(&self, which: TextPatternRangeEndpoint) -> usize {
        if which == TextPatternRangeEndpoint_Start {
            self.start.get()
        } else {
            self.end.get()
        }
    }

    /// One end never goes beyond the other: it takes it with it.
    fn put(&self, which: TextPatternRangeEndpoint, at: usize) {
        if which == TextPatternRangeEndpoint_Start {
            self.start.set(at);
            self.end.set(self.end.get().max(at));
        } else {
            self.end.set(at);
            self.start.set(self.start.get().min(at));
        }
    }

    /// What it covers of the text as it is now.
    fn inside(&self, text: &str) -> std::ops::Range<usize> {
        let near = |mut at: usize| {
            at = at.min(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        near(self.start.get())..near(self.end.get())
    }

    /// Where the parts of a kind start, and the end of the last one: at least one place.
    fn places(&self, unit: TextUnit) -> Result<Vec<usize>> {
        let part = match unit {
            TextUnit_Character => Part::Character,
            TextUnit_Format | TextUnit_Page | TextUnit_Document => Part::All,
            TextUnit_Word => Part::Word,
            TextUnit_Line => Part::Line,
            TextUnit_Paragraph => Part::Paragraph,
            _ => return refused(E_INVALIDARG.0 as u32),
        };
        let mut places = read(&self.shell, |_, typing| typing.boundaries(part, fonts()))?;
        if places.is_empty() {
            places.push(0);
        }
        Ok(places)
    }

    fn expand(&self, unit: TextUnit) -> Result<()> {
        let places = self.places(unit)?;
        if places.len() > 1 {
            let next = places.partition_point(|&place| place <= self.start.get());
            let next = next.clamp(1, places.len() - 1);
            self.start.set(places[next - 1]);
            self.end.set(places[next]);
        }
        Ok(())
    }
}

impl ITextRangeProvider_Impl for Range_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        Ok(Range {
            shell: self.shell.clone(),
            id: self.id.clone(),
            start: self.start.clone(),
            end: self.end.clone(),
        }
        .into())
    }

    fn Compare(&self, other: Ref<ITextRangeProvider>) -> Result<BOOL> {
        let start = end_of(&other, TextPatternRangeEndpoint_Start)?;
        let end = end_of(&other, TextPatternRangeEndpoint_End)?;
        Ok(((start, end) == (self.start.get(), self.end.get())).into())
    }

    fn CompareEndpoints(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        with: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        Ok(self.place(which) as i32 - end_of(&other, with)? as i32)
    }

    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> Result<()> {
        self.expand(unit)
    }

    fn FindAttribute(
        &self,
        _: UIA_TEXTATTRIBUTE_ID,
        _: &VARIANT,
        _: BOOL,
    ) -> Result<ITextRangeProvider> {
        nothing()
    }

    fn FindText(
        &self,
        wanted: &BSTR,
        is_backward: BOOL,
        ignores_case: BOOL,
    ) -> Result<ITextRangeProvider> {
        let mut wanted = wanted.to_string();
        let found = read(&self.shell, |_, typing| {
            let part = self.inside(typing.text());
            let mut text = typing.text()[part.clone()].to_owned();
            if ignores_case.as_bool() {
                // Only the letters that stay as long: the places must be those of the text.
                text.make_ascii_lowercase();
                wanted.make_ascii_lowercase();
            }
            let at = if is_backward.as_bool() {
                text.rfind(&wanted)
            } else {
                text.find(&wanted)
            };
            at.map(|at| part.start + at)
        })?;
        match found.filter(|_| !wanted.is_empty()) {
            Some(at) => Ok(Range {
                shell: self.shell.clone(),
                id: self.id.clone(),
                start: Cell::new(at),
                end: Cell::new(at + wanted.len()),
            }
            .into()),
            None => nothing(),
        }
    }

    fn GetAttributeValue(&self, what: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        let known = read(&self.shell, |_, typing| {
            let text = typing.text_box();
            match what {
                UIA_IsReadOnlyAttributeId => Some(VARIANT::from(false)),
                UIA_IsItalicAttributeId => Some(VARIANT::from(text.italic)),
                UIA_FontSizeAttributeId => Some(VARIANT::from(text.size)),
                // Those of Windows go from 100 to 900.
                UIA_FontWeightAttributeId => {
                    Some(VARIANT::from(if text.bold { 700_i32 } else { 400 }))
                }
                _ => None,
            }
        })?;
        match known {
            Some(value) => Ok(value),
            // SAFETY: a value of UI Automation that says that it is not known here.
            None => Ok(unsafe { UiaGetReservedNotSupportedValue()? }.into()),
        }
    }

    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let quads = read(&self.shell, |editor, typing| {
            editor.text_quads(self.inside(typing.text()))
        })?;
        let board = shell.view().board_place().unwrap_or_default();
        let mut numbers: Vec<f64> = Vec::new();
        for Quad(corners) in quads {
            let place = from_page(pdfapp_page::Rect::around(corners).unwrap_or_default());
            let place = rect(
                place.x + board.x,
                place.y + board.y,
                place.width,
                place.height,
            );
            let seen = place.intersect(&board);
            if !seen.is_empty() {
                let UiaRect {
                    left,
                    top,
                    width,
                    height,
                } = on_screen(&shell, seen);
                numbers.extend([left, top, width, height]);
            }
        }
        // SAFETY: the array has room for the numbers, of the type it was made for.
        unsafe {
            let all = SafeArrayCreateVector(VT_R8, 0, numbers.len() as u32);
            for (index, number) in numbers.iter().enumerate() {
                SafeArrayPutElement(all, &(index as i32), std::ptr::from_ref(number).cast())?;
            }
            Ok(all)
        }
    }

    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        Ok(simple(&self.shell, &self.id))
    }

    fn GetText(&self, most: i32) -> Result<BSTR> {
        read(&self.shell, |_, typing| {
            let part = &typing.text()[self.inside(typing.text())];
            let most = usize::try_from(most).unwrap_or(usize::MAX);
            let units: Vec<u16> = part.encode_utf16().take(most).collect();
            BSTR::from_wide(&units)
        })
    }

    fn Move(&self, unit: TextUnit, count: i32) -> Result<i32> {
        if count == 0 {
            // Nothing changes, not even to cover a whole part.
            self.places(unit)?;
            return Ok(0);
        }
        let is_empty = self.start.get() == self.end.get();
        if !is_empty {
            self.expand(unit)?;
        }
        let places = self.places(unit)?;
        let (mut to, mut done) = walk(&places, self.start.get(), count);
        // The end of the text is not the start of a part.
        if !is_empty && count > 0 && places.len() > 1 && Some(&to) == places.last() {
            to = places[places.len() - 2];
            done -= 1;
        }
        self.start.set(to);
        self.end.set(to);
        if !is_empty {
            self.expand(unit)?;
        }
        Ok(done)
    }

    fn MoveEndpointByUnit(
        &self,
        which: TextPatternRangeEndpoint,
        unit: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let (to, done) = walk(&self.places(unit)?, self.place(which), count);
        self.put(which, to);
        Ok(done)
    }

    fn MoveEndpointByRange(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        with: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.put(which, end_of(&other, with)?);
        Ok(())
    }

    fn Select(&self) -> Result<()> {
        let Some(shell) = self.shell.upgrade() else {
            return gone();
        };
        let part = read(&self.shell, |_, typing| self.inside(typing.text()))?;
        shell.select_text(part);
        Ok(())
    }

    fn AddToSelection(&self) -> Result<()> {
        refused(UIA_E_INVALIDOPERATION)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        refused(UIA_E_INVALIDOPERATION)
    }

    fn ScrollIntoView(&self, _: BOOL) -> Result<()> {
        // The caret is always in sight, and what is being written is around it.
        Ok(())
    }

    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        // SAFETY: an empty array.
        Ok(unsafe { SafeArrayCreateVector(VT_UNKNOWN, 0, 0) })
    }
}

#[cfg(test)]
mod tests {
    use super::walk;

    #[test]
    fn walking_by_parts_stops_at_the_ends() {
        let words = [0, 6, 12];
        assert_eq!(walk(&words, 0, 1), (6, 1));
        assert_eq!(walk(&words, 3, 1), (6, 1));
        assert_eq!(walk(&words, 3, -1), (0, -1));
        assert_eq!(walk(&words, 6, 5), (12, 1));
        assert_eq!(walk(&words, 12, i32::MAX), (12, 0));
        assert_eq!(walk(&words, 12, i32::MIN), (0, -2));
        assert_eq!(walk(&[0], 0, 1), (0, 0));
        // Nowhere, also from the middle of a part.
        for from in 0..=12 {
            assert_eq!(walk(&words, from, 0), (from, 0));
        }
    }
}
