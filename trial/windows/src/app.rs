//! A window with a text box: "B" is ours, "A" RichEdit, "E" the plain control.
use std::cell::RefCell;
use std::io::Write;

use pdfapp_page::{FontId, Fonts, Matrix, Point, Rect, Segment, TextLayout};
use typing_trial::{Motion, Typing, WordStop, cases};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::automation::Provider;
use crate::measure;

const SIZE: f64 = 12.0;
const WIDTH: f64 = 200.0;
const ZOOM: f64 = 2.0;
/// Asked by the driver: another keyboard. 0 United States-International, 1 Japanese.
pub const WM_KEYBOARD: u32 = WM_APP + 1;

/// Asked by the driver: a composition as an input method would make it. 1 starts it, 0 confirms it.
pub const WM_COMPOSE: u32 = WM_APP + 2;

fn compose(window: HWND, on: bool) {
    unsafe {
        let context = ImmGetContext(window);
        let text: Vec<u16> = "にほん".encode_utf16().collect();
        let done = if on {
            ImmSetCompositionStringW(context, SCS_SETSTR, Some(text.as_ptr().cast()), 6, None, 0)
        } else {
            ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0)
        };
        eprintln!("composition by hand {on}: {}", done.as_bool());
        let _ = ImmReleaseContext(window, context);
    }
}

pub struct State {
    pub typing: Typing,
    pub fonts: Fonts,
    pub window: HWND,
    turn: f64,
    log: std::fs::File,
    high: Option<u16>,
    clicks: (u32, u32, i32, i32),
    provider: Option<IRawElementProviderSimple>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn with<A>(f: impl FnOnce(&mut State) -> A) -> A {
    STATE.with_borrow_mut(|s| f(s.as_mut().expect("a window")))
}

impl State {
    pub fn lay(&self) -> TextLayout {
        cases::lay(&self.fonts, self.typing.text(), SIZE, WIDTH)
    }
    fn to_view(&self) -> Matrix {
        let a = self.turn.to_radians();
        let left = if self.turn == 0.0 { 20.0 } else { 250.0 };
        Matrix {
            a: ZOOM * a.cos(),
            b: ZOOM * a.sin(),
            c: -ZOOM * a.sin(),
            d: ZOOM * a.cos(),
            e: left,
            f: 20.0,
        }
    }
    pub fn in_box(&self, x: f64, y: f64) -> Point {
        let m = self.to_view();
        let (x, y, d) = (x - m.e, y - m.f, m.a * m.d - m.b * m.c);
        Point::new((m.d * x - m.c * y) / d, (m.a * y - m.b * x) / d)
    }
    /// The upright rectangle around a piece of the box, in the window.
    pub fn on_view(&self, r: Rect) -> Rect {
        let to = self.to_view();
        Rect::around(
            [
                (r.left, r.top),
                (r.right, r.top),
                (r.right, r.bottom),
                (r.left, r.bottom),
            ]
            .map(|(x, y)| to.apply(Point::new(x, y))),
        )
        .unwrap()
    }
    fn caret(&self) -> RECT {
        let k = self.lay().caret(self.typing.head());
        let r = self.on_view(Rect::new(k.x, k.top, k.x + 0.5, k.bottom));
        RECT {
            left: r.left as i32,
            top: r.top as i32,
            right: r.right.ceil() as i32,
            bottom: r.bottom.ceil() as i32,
        }
    }
}

fn change(f: impl FnOnce(&mut Typing, &TextLayout)) {
    let provider = with(|s| {
        let layout = s.lay();
        let before = s.typing.text().to_owned();
        f(&mut s.typing, &layout);
        let layout = s.lay();
        let t = &s.typing;
        let _ = writeln!(
            s.log,
            "{:?} sel {:?} marked {:?} missing {:?}",
            t.text(),
            t.selection(),
            t.marked(),
            layout.missing
        );
        unsafe {
            let _ = InvalidateRect(Some(s.window), None, true);
            let k = s.caret();
            let _ = SetCaretPos(k.left, k.top);
            let context = ImmGetContext(s.window);
            let form = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: POINT {
                    x: k.left,
                    y: k.bottom,
                },
                rcArea: k,
            };
            let _ = ImmSetCandidateWindow(context, &form);
            let form = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: POINT {
                    x: k.left,
                    y: k.top,
                },
                rcArea: k,
            };
            let _ = ImmSetCompositionWindow(context, &form);
            let _ = ImmReleaseContext(s.window, context);
        }
        s.provider.clone().map(|p| (p, before != t.text()))
    });
    // Out of the borrow: who listens asks for the text at once.
    if let Some((p, changed)) = provider {
        unsafe {
            if changed {
                let _ = UiaRaiseAutomationEvent(&p, UIA_Text_TextChangedEventId);
            }
            let _ = UiaRaiseAutomationEvent(&p, UIA_Text_TextSelectionChangedEventId);
        }
    }
}

fn composition(window: HWND, which: IME_COMPOSITION_STRING) -> String {
    unsafe {
        let context = ImmGetContext(window);
        let size = ImmGetCompositionStringW(context, which, None, 0).max(0) as usize;
        let mut units = vec![0u16; size / 2];
        ImmGetCompositionStringW(context, which, Some(units.as_mut_ptr().cast()), size as u32);
        let _ = ImmReleaseContext(window, context);
        String::from_utf16_lossy(&units)
    }
}

fn paste(window: HWND) {
    let text = unsafe {
        if OpenClipboard(Some(window)).is_err() {
            return;
        }
        let text = GetClipboardData(13).ok().map(|h| {
            use windows::Win32::System::Memory::*;
            let at = GlobalLock(HGLOBAL(h.0)) as *const u16;
            let text = windows::core::PCWSTR(at).to_string().unwrap_or_default();
            let _ = GlobalUnlock(HGLOBAL(h.0));
            text
        });
        let _ = CloseClipboard();
        text
    };
    if let Some(text) = text {
        change(|t, _| t.insert(&text, None))
    }
}

fn keyboard(which: usize) {
    unsafe {
        let name = if which == 0 {
            w!("00020409")
        } else {
            w!("00000411")
        };
        let layout = LoadKeyboardLayoutW(name, KLF_ACTIVATE);
        let focus = GetFocus();
        let context = ImmGetContext(focus);
        let is_ime = layout.as_ref().is_ok_and(|&l| ImmIsIME(l).as_bool());
        let opened = which == 1 && ImmSetOpenStatus(context, true).as_bool();
        if which == 1 {
            let _ = ImmSetConversionStatus(
                context,
                IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN,
                IME_SMODE_PHRASEPREDICT,
            );
        }
        let _ = ImmReleaseContext(focus, context);
        eprintln!("keyboard {which}: {layout:?} has an input method {is_ime}, opened {opened}");
    }
}

fn paint(window: HWND) {
    unsafe {
        let mut p = PAINTSTRUCT::default();
        let dc = BeginPaint(window, &mut p);
        with(|s| {
            // Sixteenths of a pixel: the plain drawing of Windows knows only whole numbers.
            SetGraphicsMode(dc, GM_ADVANCED);
            let _ = SetWorldTransform(
                dc,
                &XFORM {
                    eM11: 1.0 / 16.0,
                    eM22: 1.0 / 16.0,
                    ..Default::default()
                },
            );
            let (to, layout, t) = (s.to_view(), s.lay(), &s.typing);
            let at = |p: Point| {
                let p = to.apply(p);
                POINT {
                    x: (p.x * 16.0) as i32,
                    y: (p.y * 16.0) as i32,
                }
            };
            let fill = |r: Rect, color: u32| {
                let brush = CreateSolidBrush(COLORREF(color));
                let old = SelectObject(dc, brush.into());
                let pen = SelectObject(dc, GetStockObject(NULL_PEN));
                let _ = Polygon(
                    dc,
                    &[
                        at(Point::new(r.left, r.top)),
                        at(Point::new(r.right, r.top)),
                        at(Point::new(r.right, r.bottom)),
                        at(Point::new(r.left, r.bottom)),
                    ],
                );
                SelectObject(dc, old);
                SelectObject(dc, pen);
                let _ = DeleteObject(brush.into());
            };
            for r in t.rects(t.selection(), &layout) {
                fill(r, 0xffd0b0)
            }
            for g in layout.lines.iter().flat_map(|l| &l.glyphs) {
                let _ = BeginPath(dc);
                for piece in &s.fonts.outline(FontId::default(), g.glyph).segments {
                    let q = |p: Point| at(g.at + p * SIZE);
                    match *piece {
                        Segment::Move(a) => {
                            let a = q(a);
                            let _ = MoveToEx(dc, a.x, a.y, None);
                        }
                        Segment::Line(a) => {
                            let a = q(a);
                            let _ = LineTo(dc, a.x, a.y);
                        }
                        Segment::Curve(a, b, c) => {
                            let _ = PolyBezierTo(dc, &[q(a), q(b), q(c)]);
                        }
                        Segment::Close => {
                            let _ = CloseFigure(dc);
                        }
                    }
                }
                let _ = EndPath(dc);
                SetPolyFillMode(dc, WINDING);
                SelectObject(dc, GetStockObject(BLACK_BRUSH));
                let _ = FillPath(dc);
            }
            if let Some(m) = t.marked() {
                for r in t.rects(m, &layout) {
                    fill(Rect::new(r.left, r.bottom - 1.0, r.right, r.bottom), 0)
                }
            }
            let k = layout.caret(t.head());
            fill(Rect::new(k.x, k.top, k.x + 0.5, k.bottom), 0);
        });
        let _ = EndPaint(window, &p);
    }
}

unsafe extern "system" fn ours(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0.into()) } < 0;
    let (x, y) = (f64::from(l.0 as i16), f64::from((l.0 >> 16) as i16));
    match message {
        WM_PAINT => {
            paint(window);
            return LRESULT(0);
        }
        WM_COMPOSE => {
            compose(window, w.0 == 1);
            return LRESULT(0);
        }
        WM_KEYBOARD => {
            keyboard(w.0);
            return LRESULT(0);
        }
        WM_SETFOCUS => unsafe {
            // Not seen, but the magnifier and some input methods look for it.
            let _ = CreateCaret(window, None, 1, 28);
        },
        WM_KILLFOCUS => unsafe {
            let _ = DestroyCaret();
        },
        WM_CHAR => {
            let unit = w.0 as u16;
            let whole = with(|s| match unit {
                0xd800..0xdc00 => {
                    s.high = Some(unit);
                    None
                }
                _ => Some(String::from_utf16_lossy(
                    &s.high.take().into_iter().chain([unit]).collect::<Vec<_>>(),
                )),
            });
            if let Some(text) = whole {
                match unit {
                    13 => change(|t, _| t.insert("\n", None)),
                    0..32 | 127 => {}
                    _ => change(|t, _| t.insert(&text, None)),
                }
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
            let key = VIRTUAL_KEY(w.0 as u16);
            let motion = match (key, ctrl) {
                (VK_LEFT | VK_BACK, false) => Motion::Left,
                (VK_RIGHT | VK_DELETE, false) => Motion::Right,
                (VK_LEFT | VK_BACK, true) => Motion::WordLeft,
                (VK_RIGHT | VK_DELETE, true) => Motion::WordRight,
                (VK_UP, _) => Motion::Up,
                (VK_DOWN, _) => Motion::Down,
                (VK_HOME, false) => Motion::LineStart,
                (VK_END, false) => Motion::LineEnd,
                (VK_HOME, true) => Motion::TextStart,
                (VK_END, true) => Motion::TextEnd,
                (VK_A, true) => {
                    change(|t, _| t.select_all());
                    return LRESULT(0);
                }
                (VK_Z, true) => {
                    change(|t, _| {
                        t.undo();
                    });
                    return LRESULT(0);
                }
                (VK_V, true) => {
                    paste(window);
                    return LRESULT(0);
                }
                _ => return unsafe { DefWindowProcW(window, message, w, l) },
            };
            change(|t, layout| {
                if matches!(key, VK_BACK | VK_DELETE) {
                    t.delete(motion, layout)
                } else {
                    t.go(motion, shift, layout)
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            unsafe {
                let _ = SetFocus(Some(window));
                SetCapture(window);
            }
            let (clicks, at) = with(|s| {
                let now = unsafe { GetMessageTime() } as u32;
                let (n, before, bx, by) = s.clicks;
                let near = now.wrapping_sub(before) < unsafe { GetDoubleClickTime() }
                    && (x as i32 - bx).abs() < 4
                    && (y as i32 - by).abs() < 4;
                s.clicks = (if near { n % 3 + 1 } else { 1 }, now, x as i32, y as i32);
                (s.clicks.0, s.in_box(x, y))
            });
            change(|t, l| t.press(at, clicks, down(VK_SHIFT), l));
            return LRESULT(0);
        }
        WM_MOUSEMOVE
            if unsafe { GetCapture() } == window && with(|s| (x as i32 - s.clicks.2).abs() > 4) =>
        {
            let at = with(|s| s.in_box(x, y));
            change(|t, l| t.press(at, 1, true, l));
            return LRESULT(0);
        }
        WM_LBUTTONUP => unsafe {
            let _ = ReleaseCapture();
        },
        // The composition is drawn here, the window of the candidates by the system.
        WM_IME_SETCONTEXT => {
            return unsafe {
                DefWindowProcW(
                    window,
                    message,
                    w,
                    LPARAM(l.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize)),
                )
            };
        }
        WM_IME_STARTCOMPOSITION => {
            change(|_, _| ());
            return LRESULT(0);
        }
        WM_IME_COMPOSITION => {
            let parts = IME_COMPOSITION_STRING(l.0 as u32);
            if parts.contains(GCS_RESULTSTR) {
                let text = composition(window, GCS_RESULTSTR);
                change(|t, _| t.insert(&text, None));
            }
            if parts.contains(GCS_COMPSTR) {
                let text = composition(window, GCS_COMPSTR);
                let cursor = unsafe {
                    let context = ImmGetContext(window);
                    let at =
                        ImmGetCompositionStringW(context, GCS_CURSORPOS, None, 0) as u16 as usize;
                    let _ = ImmReleaseContext(window, context);
                    at
                };
                let at = Typing::new(&text, WordStop::End).from_utf16(cursor);
                change(|t, _| t.set_marked(&text, at..at, None));
            }
            return LRESULT(0);
        }
        WM_IME_ENDCOMPOSITION => {
            if with(|s| s.typing.marked().is_some()) {
                change(|t, _| t.set_marked("", 0..0, None))
            }
            return LRESULT(0);
        }
        WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => {
            let provider = with(|s| s.provider.get_or_insert_with(|| Provider.into()).clone());
            return unsafe { UiaReturnRawElementProvider(window, w, l, &provider) };
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

thread_local! {
    static CONTROL: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
}

unsafe extern "system" fn holder(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_COMPOSE => {
                compose(CONTROL.get(), w.0 == 1);
                return LRESULT(0);
            }
            WM_KEYBOARD => {
                keyboard(w.0);
                return LRESULT(0);
            }
            WM_SETFOCUS => {
                let _ = SetFocus(Some(CONTROL.get()));
                return LRESULT(0);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

pub fn run(way: &str, turn: f64, log: &str) {
    measure::add_font();
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(if way == "B" { ours } else { holder }),
            lpszClassName: w!("trial"),
            hCursor: LoadCursorW(None, IDC_IBEAM).unwrap(),
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("trial"),
            &HSTRING::from("trial"),
            WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            520,
            520,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        if way == "B" {
            let log = std::fs::File::create(log).unwrap();
            STATE.set(Some(State {
                typing: Typing::new("", WordStop::NextStart),
                fonts: Fonts::new(),
                window,
                turn,
                log,
                high: None,
                clicks: (0, 0, 0, 0),
                provider: None,
            }));
        } else {
            CONTROL.set(measure::control(
                Some(window),
                way == "A",
                "",
                SIZE * ZOOM,
                WIDTH * ZOOM,
                300,
                true,
            ));
        }
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(Some(if way == "B" { window } else { CONTROL.get() }));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = EM_SETTEXTMODE;
    }
}
