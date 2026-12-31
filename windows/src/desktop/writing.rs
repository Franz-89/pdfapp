//! The text being written on a page: letters, input methods, the caret, and who listens.
//!
//! The text is in [`pdfapp_desk::editor`] and is drawn by us. Windows only gives the letters: as
//! `WM_CHAR`, or as a composition of an input method, which is told where the caret is.

use std::ops::Range;

use pdfapp_desk::editor::{Editor, Mark};
use pdfapp_page::Quad;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_COMPLETE, GCS_COMPSTR,
    GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IACE_DEFAULT, IME_COMPOSITION_STRING,
    ISC_SHOWUICOMPOSITIONWINDOW, ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext,
    ImmNotifyIME, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
    NI_COMPOSITIONSTR,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateCaret, DefWindowProcW, DestroyCaret, GetCaretBlinkTime, SetCaretPos, WM_CHAR,
    WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION,
};

use super::keyboard::times;
use super::{Shell, TIMER_CARET, TIMER_FOLLOW, automation, system};
use crate::ui::board::from_page;
use crate::ui::{Event, Id, Rect, Typed, rect};

/// What Windows and who listens know of the text.
#[derive(Default)]
pub struct Told {
    /// The element of the text, while it is being written.
    of: Option<Id>,
    text: String,
    selection: Range<usize>,
    /// Where the caret is in the window, in pixels.
    caret: Option<RECT>,
    /// Whether the input methods are on. `None` before anything was said: Windows has them on.
    takes_input: Option<bool>,
    /// The caret of Windows is there, which nobody sees.
    has_caret: bool,
    /// The first half of a letter that takes two units.
    half: Option<u16>,
}

/// What is asked of the text at every change.
struct Now {
    /// Also before the letters of a line of the document have come: what is typed is kept, and an input
    /// method that is off would let its keys go by.
    takes_input: bool,
    of: Option<Id>,
    text: String,
    selection: Range<usize>,
    caret: Option<Rect>,
    must_finish: bool,
}

impl Shell {
    pub(super) fn is_writing(&self) -> bool {
        self.app.borrow().editor().is_some_and(Editor::is_writing)
    }

    /// `None` when Windows is to do what it always does.
    pub(super) fn letters(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        if message == WM_IME_SETCONTEXT {
            // The composition is in the text: Windows shows only the letters to choose from.
            let what = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
            // SAFETY: passes the message on.
            return Some(unsafe { DefWindowProcW(self.window(), message, wparam, what) });
        }
        // What an input method says while it is told to finish is known already.
        if self.is_finishing.get() {
            return DONE;
        }
        if !self.is_writing() || !self.view.borrow().has_keyboard_on_board() {
            return None;
        }
        match message {
            WM_CHAR => {
                if let Some(letters) = self.whole_letter(wparam.0 as u16) {
                    // While the window is busy Windows makes one message of many.
                    let letters = letters.repeat(times(lparam));
                    self.type_on_board(Typed::Letters(letters));
                }
            }
            WM_IME_STARTCOMPOSITION => {}
            WM_IME_COMPOSITION => {
                let parts = IME_COMPOSITION_STRING(lparam.0 as u32);
                if parts.contains(GCS_RESULTSTR) {
                    let (letters, _) = self.composition(GCS_RESULTSTR);
                    self.type_on_board(Typed::Letters(letters));
                }
                if parts.contains(GCS_COMPSTR) {
                    let (letters, caret) = self.composition(GCS_COMPSTR);
                    self.type_on_board(Typed::Composing(letters, caret));
                }
                if parts.0 == 0 {
                    self.type_on_board(Typed::GivenUp);
                }
            }
            WM_IME_ENDCOMPOSITION => self.type_on_board(Typed::GivenUp),
            _ => return None,
        }
        DONE
    }

    pub(super) fn type_on_board(&self, typed: Typed) {
        self.give(Event::Typed(typed));
        self.follow();
    }

    /// The keyboard goes elsewhere: what an input method was composing stays.
    pub(super) fn stop_composing(&self) {
        if self.is_writing() {
            self.give(Event::Typed(Typed::Kept));
            // Not now: the keyboard is on its way elsewhere, and nothing may move it.
            self.set_timer(TIMER_FOLLOW, Some(10));
        }
    }

    /// Letters come one unit of UTF-16 at a time, and an emoji takes two.
    fn whole_letter(&self, unit: u16) -> Option<String> {
        let mut told = self.told_text.borrow_mut();
        if (0xD800..0xDC00).contains(&unit) {
            told.half = Some(unit);
            return None;
        }
        let units: Vec<u16> = told.half.take().into_iter().chain([unit]).collect();
        let letters = String::from_utf16(&units).ok()?;
        // The others are keys, which have already done what they do.
        (!letters.chars().any(char::is_control)).then_some(letters)
    }

    /// The letters, and where the caret is among them.
    fn composition(&self, which: IME_COMPOSITION_STRING) -> (String, usize) {
        self.with_input(|input| {
            // SAFETY: asks how long it is, and then gives as much room.
            unsafe {
                let size = ImmGetCompositionStringW(input, which, None, 0).max(0) as usize;
                let mut units = vec![0_u16; size / 2];
                let room = units.as_mut_ptr().cast();
                ImmGetCompositionStringW(input, which, Some(room), size as u32);
                let caret = ImmGetCompositionStringW(input, GCS_CURSORPOS, None, 0);
                let caret = (caret.max(0) as usize & 0xFFFF).min(units.len());
                (String::from_utf16_lossy(&units), caret)
            }
        })
        .unwrap_or_default()
    }

    fn with_input<T>(&self, work: impl FnOnce(HIMC) -> T) -> Option<T> {
        // SAFETY: what is taken is given back.
        unsafe {
            let input = ImmGetContext(self.window());
            if input.is_invalid() {
                return None;
            }
            let done = work(input);
            let _ = ImmReleaseContext(self.window(), input);
            Some(done)
        }
    }

    /// After everything that can have changed the text: tells Windows and who listens. Nothing is
    /// borrowed while they are told, because they ask back at once.
    pub(super) fn tend_the_text(&self) {
        if self.is_finishing.get() {
            return;
        }
        let now = self.text_now();
        if now.must_finish {
            self.is_finishing.set(true);
            self.with_input(|input| {
                // SAFETY: a call to the input method of our window. It answers before it returns.
                let _ = unsafe { ImmNotifyIME(input, NI_COMPOSITIONSTR, CPS_COMPLETE, 0) };
            });
            self.app.borrow_mut().input_has_finished();
            self.is_finishing.set(false);
        }
        let takes = Some(now.takes_input);
        let had = std::mem::replace(&mut self.told_text.borrow_mut().takes_input, takes);
        if had != takes {
            self.take_input_methods(now.takes_input);
        }
        self.follow_caret(&now);
        let Now {
            of,
            text,
            selection,
            ..
        } = now;
        let (has_other_text, has_other_selection) = {
            let mut told = self.told_text.borrow_mut();
            let is_same = told.of == of;
            let other = (
                is_same && told.text != text,
                is_same && told.selection != selection,
            );
            (told.of, told.text, told.selection) = (of.clone(), text, selection);
            other
        };
        if let Some(id) = of {
            automation::tell_text(&self.this, &id, has_other_text, has_other_selection);
        }
    }

    fn text_now(&self) -> Now {
        let app = self.app.borrow();
        let editor = app.editor();
        let must_finish = editor.is_some_and(Editor::must_finish_input_method);
        let takes_input = editor.is_some_and(Editor::is_writing);
        let Some((editor, typing)) = editor.and_then(|editor| Some((editor, editor.typing()?)))
        else {
            return Now {
                takes_input,
                of: None,
                text: String::new(),
                selection: 0..0,
                caret: None,
                must_finish,
            };
        };
        let view = self.view.borrow();
        let head = typing.head().index;
        let quad = editor.text_quads(head..head).into_iter().next();
        let caret = quad.zip(view.board_place()).map(|(Quad(corners), board)| {
            let place = pdfapp_page::Rect::around(corners).unwrap_or_default();
            let place = from_page(place);
            rect(
                place.x + board.x,
                place.y + board.y,
                place.width.max(1.0),
                place.height,
            )
        });
        let current = view.told_focus().filter(|_| view.has_keyboard_on_board());
        let writing = view.items().iter().filter_map(|item| item.element());
        let mut writing = writing.filter(|element| element.is_writing());
        let of = writing.next().map(|element| element.id()).or(current);
        Now {
            takes_input,
            of: of.or(view.board()).cloned(),
            text: typing.text().to_owned(),
            selection: typing.selection(),
            caret,
            must_finish,
        }
    }

    /// Only while a text is written: elsewhere the keys are shortcuts, which an input method would
    /// keep for itself.
    fn take_input_methods(&self, takes: bool) {
        let how = if takes { IACE_DEFAULT } else { 0 };
        #[cfg(debug_assertions)]
        super::trace::note(&format!("the input methods are on: {takes}"));
        // SAFETY: about the input of our window.
        let _ = unsafe { ImmAssociateContextEx(self.window(), HIMC::default(), how) };
    }

    /// The caret of Windows follows ours, unseen: the magnifier and some input methods look for it. And
    /// the letters to choose from open under it.
    fn follow_caret(&self, now: &Now) {
        let is_ours = self.is_active() && self.view.borrow().has_keyboard_on_board();
        let scale = self.scale();
        let pixels = |place: Rect| RECT {
            left: (place.x * scale) as i32,
            top: (place.y * scale) as i32,
            right: (place.right() * scale).ceil() as i32,
            bottom: (place.bottom() * scale).ceil() as i32,
        };
        let caret = now.caret.filter(|_| is_ours).map(pixels);
        let (had_caret, before) = {
            let mut told = self.told_text.borrow_mut();
            let had_caret = std::mem::replace(&mut told.has_caret, caret.is_some());
            (had_caret, std::mem::replace(&mut told.caret, caret))
        };
        let Some(caret) = caret else {
            if had_caret {
                // SAFETY: only for the caret of this thread.
                let _ = unsafe { DestroyCaret() };
                self.set_timer(TIMER_CARET, None);
            }
            return;
        };
        self.read_caret_width();
        if before != Some(caret) {
            // One that the person has made wide goes beyond what has changed in the text.
            for caret in before.into_iter().chain([caret]) {
                let scale = self.scale();
                let units = |pixels: i32| pixels as f32 / scale;
                let place = rect(
                    units(caret.left),
                    units(caret.top),
                    units(caret.right - caret.left),
                    units(caret.bottom - caret.top),
                );
                self.invalidate(self.around_caret(place));
            }
            let height = caret.bottom - caret.top;
            let is_other = before.is_none_or(|before| before.bottom - before.top != height);
            // SAFETY: about the caret of our window, and its input method.
            unsafe {
                if !had_caret || is_other {
                    let width = self.caret_width.get() as i32;
                    let _ = CreateCaret(self.window(), None, width, height);
                }
                let _ = SetCaretPos(caret.left, caret.top);
            }
            self.with_input(|input| {
                let candidates = CANDIDATEFORM {
                    dwIndex: 0,
                    dwStyle: CFS_EXCLUDE,
                    ptCurrentPos: POINT {
                        x: caret.left,
                        y: caret.bottom,
                    },
                    rcArea: caret,
                };
                let composition = COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: POINT {
                        x: caret.left,
                        y: caret.top,
                    },
                    rcArea: caret,
                };
                // SAFETY: Windows copies the structures.
                unsafe {
                    let _ = ImmSetCandidateWindow(input, &candidates);
                    let _ = ImmSetCompositionWindow(input, &composition);
                }
            });
        }
        // Seen at once after every change, and then as often as everywhere else.
        if before != Some(caret) || !had_caret || now.text != self.told_text.borrow().text {
            self.is_caret_seen.set(true);
            // SAFETY: only reads.
            let pause = unsafe { GetCaretBlinkTime() };
            // The person can have chosen that it does not blink.
            let blinks = pause != 0 && pause != u32::MAX;
            self.set_timer(TIMER_CARET, blinks.then_some(pause));
        }
    }

    /// How wide the caret is, in the units of the window: at least as the lines of the window are.
    pub(super) fn wide_caret(&self) -> f32 {
        (self.caret_width.get() as f32 / self.scale()).max(1.0)
    }

    /// All that a caret which is there can cover: it grows towards the end of the line, and that can be any way
    /// on a page that is turned.
    fn around_caret(&self, place: Rect) -> Rect {
        place.inset(-self.wide_caret() - 1.0)
    }

    /// The person can change it while a text is being written, and Windows does not always tell it.
    pub(super) fn read_caret_width(&self) {
        let width = system::caret_width();
        if self.caret_width.replace(width) != width {
            #[cfg(debug_assertions)]
            super::trace::note(&format!("the caret is {width} wide"));
            // Once: the one of before may have been wider than this.
            self.redraw();
        }
    }

    pub(super) fn blink(&self) {
        self.read_caret_width();
        self.is_caret_seen.set(!self.is_caret_seen.get());
        let place = {
            let view = self.view.borrow();
            let marks = view.seen().into_iter().flat_map(|seen| &seen.frame.pages);
            let mut marks = marks.flat_map(|page| &page.marks);
            let caret = marks.find_map(|mark| match mark {
                Mark::Caret { from, to } => pdfapp_page::Rect::around([*from, *to]),
                _ => None,
            });
            caret.zip(view.board_place()).map(|(caret, board)| {
                let caret = from_page(caret);
                let place = rect(
                    caret.x + board.x,
                    caret.y + board.y,
                    caret.width,
                    caret.height,
                );
                self.around_caret(place)
            })
        };
        if let Some(place) = place {
            self.invalidate(place);
        }
    }

    /// Asks Windows to draw again a part of the window.
    pub(super) fn invalidate(&self, part: Rect) {
        self.parts_wanted.borrow_mut().push(part);
        let place = part.outward(self.scale());
        let pixels = |v: f32| (v * self.scale()).round() as i32;
        let place = RECT {
            left: pixels(place.x),
            top: pixels(place.y),
            right: pixels(place.right()),
            bottom: pixels(place.bottom()),
        };
        // SAFETY: a window of ours, and a rectangle that Windows copies.
        let _ = unsafe { InvalidateRect(Some(self.window()), Some(&place), false) };
    }
}

#[cfg(debug_assertions)]
impl Shell {
    /// Whether the input method is there and has opened.
    pub(super) fn use_japanese(&self) -> bool {
        use windows::Win32::UI::Input::Ime::{
            IME_CMODE_FULLSHAPE, IME_CMODE_NATIVE, IME_CMODE_ROMAN, IME_SMODE_PHRASEPREDICT,
            ImmIsIME, ImmSetConversionStatus, ImmSetOpenStatus,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::{KLF_ACTIVATE, LoadKeyboardLayoutW};
        // SAFETY: about the keyboard of this thread and the input of our window.
        let layout = unsafe { LoadKeyboardLayoutW(windows::core::w!("00000411"), KLF_ACTIVATE) };
        // SAFETY: as above.
        let is_there = layout.is_ok_and(|layout| unsafe { ImmIsIME(layout) }.as_bool());
        let has_opened = self.with_input(|input| {
            // SAFETY: as above.
            unsafe {
                let has_opened = ImmSetOpenStatus(input, true).as_bool();
                let how = IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN;
                let _ = ImmSetConversionStatus(input, how, IME_SMODE_PHRASEPREDICT);
                has_opened
            }
        });
        is_there && has_opened == Some(true)
    }
}
