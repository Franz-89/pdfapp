//! Spike window: native controls, a Direct2D child area, dark mode and DPI handling.
#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::io::Write;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const WM_SPIKE_DPI: u32 = WM_APP + 2;
const DARK_BG: COLORREF = COLORREF(0x00202020);
const DARK_TEXT: COLORREF = COLORREF(0x00F0F0F0);

#[derive(Default)]
struct State {
    log: String,
    dark: bool,
    ordinals: bool,
    exit_after_paint: bool,
    painted: bool,
    dpi: u32,
    canvas: HWND,
    target: Option<ID2D1HwndRenderTarget>,
    brush: HBRUSH,
    font: HFONT,
    // control, x, y, w, h in 96 DPI units
    controls: Vec<(HWND, i32, i32, i32, i32)>,
}

thread_local!(static STATE: RefCell<State> = RefCell::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn log(line: &str) {
    let path = with(|s| s.log.clone());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn since_start_ms() -> f64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = Default::default();
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        let now = GetSystemTimePreciseAsFileTime();
        let v = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        (v(now) - v(c)) as f64 / 10_000.0
    }
}

fn text_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn child(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: u32,
    id: usize,
    rect: (i32, i32, i32, i32),
) -> Result<HWND> {
    let h = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        text,
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
        0,
        0,
        10,
        10,
        Some(parent),
        Some(HMENU(id as *mut _)),
        None,
        None,
    )?;
    with(|s| s.controls.push((h, rect.0, rect.1, rect.2, rect.3)));
    Ok(h)
}

unsafe fn create_controls(w: HWND) -> Result<()> {
    let tab = WS_TABSTOP.0;
    child(
        w,
        w!("BUTTON"),
        w!("Open file"),
        tab,
        101,
        (20, 20, 140, 32),
    )?;
    child(
        w,
        w!("BUTTON"),
        w!("Checkbox option"),
        tab | BS_AUTOCHECKBOX as u32,
        102,
        (20, 64, 200, 24),
    )?;
    child(
        w,
        w!("BUTTON"),
        w!("Radio option"),
        BS_AUTORADIOBUTTON as u32,
        110,
        (230, 64, 180, 24),
    )?;
    for (id, x) in [(103usize, 20), (113, 230)] {
        let c = child(
            w,
            w!("COMBOBOX"),
            w!(""),
            tab | CBS_DROPDOWNLIST as u32,
            id,
            (x, 104, 200, 200),
        )?;
        for item in [w!("Fit page"), w!("Fit width"), w!("100%"), w!("200%")] {
            SendMessageW(c, CB_ADDSTRING, None, Some(LPARAM(item.0 as isize)));
        }
        SendMessageW(c, CB_SETCURSEL, Some(WPARAM(0)), None);
    }
    for (id, x) in [(104usize, 20), (114, 230)] {
        child(
            w,
            w!("EDIT"),
            w!("edit"),
            tab | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            id,
            (x, 146, 200, 26),
        )?;
    }
    let lv = child(
        w,
        w!("SysListView32"),
        w!(""),
        LVS_REPORT | WS_BORDER.0,
        120,
        (20, 186, 410, 100),
    )?;
    for (i, name) in [w!("Name"), w!("Pages")].into_iter().enumerate() {
        let col = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH,
            cx: 190,
            pszText: PWSTR(name.0 as *mut _),
            ..Default::default()
        };
        SendMessageW(
            lv,
            LVM_INSERTCOLUMNW,
            Some(WPARAM(i)),
            Some(LPARAM(&col as *const _ as isize)),
        );
    }
    let item = LVITEMW {
        mask: LVIF_TEXT,
        pszText: PWSTR(w!("document.pdf").0 as *mut _),
        ..Default::default()
    };
    SendMessageW(
        lv,
        LVM_INSERTITEMW,
        None,
        Some(LPARAM(&item as *const _ as isize)),
    );
    let lb = child(
        w,
        w!("LISTBOX"),
        w!(""),
        WS_VSCROLL.0 | WS_BORDER.0,
        121,
        (20, 298, 200, 90),
    )?;
    for i in 0..20 {
        let s = HSTRING::from(format!("Listbox row {i}"));
        SendMessageW(lb, LB_ADDSTRING, None, Some(LPARAM(s.as_ptr() as isize)));
    }
    child(
        w,
        w!("BUTTON"),
        w!("Group box"),
        BS_GROUPBOX as u32,
        122,
        (230, 298, 200, 90),
    )?;
    child(
        w,
        w!("STATIC"),
        w!("Static label"),
        0,
        126,
        (245, 325, 160, 20),
    )?;
    let pb = child(
        w,
        w!("msctls_progress32"),
        w!(""),
        0,
        123,
        (20, 400, 410, 16),
    )?;
    SendMessageW(pb, PBM_SETPOS, Some(WPARAM(60)), None);
    child(
        w,
        w!("msctls_trackbar32"),
        w!(""),
        0,
        124,
        (20, 426, 410, 32),
    )?;
    let tc = child(w, w!("SysTabControl32"), w!(""), 0, 125, (20, 470, 410, 50))?;
    for (i, name) in [w!("Pages"), w!("Outline")].into_iter().enumerate() {
        let it = TCITEMW {
            mask: TCIF_TEXT,
            pszText: PWSTR(name.0 as *mut _),
            ..Default::default()
        };
        SendMessageW(
            tc,
            TCM_INSERTITEMW,
            Some(WPARAM(i)),
            Some(LPARAM(&it as *const _ as isize)),
        );
    }
    child(
        w,
        w!("msctls_statusbar32"),
        w!("Status bar"),
        0,
        127,
        (0, 0, 0, 0),
    )?;
    let canvas = child(
        w,
        w!("SpikeCanvas"),
        w!("canvas"),
        0,
        130,
        (450, 20, 420, 500),
    )?;
    with(|s| s.canvas = canvas);
    Ok(())
}

unsafe fn layout(w: HWND) {
    let (dpi, controls, old) = with(|s| (s.dpi, s.controls.clone(), s.font));
    let px = |v: i32| v * dpi as i32 / 96;
    let font = CreateFontW(
        -px(12),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        0,
        w!("Segoe UI"),
    );
    with(|s| s.font = font);
    for (h, x, y, cx, cy) in controls {
        SendMessageW(
            h,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
        if cx == 0 {
            SendMessageW(h, WM_SIZE, None, None);
        } else {
            let _ = MoveWindow(h, px(x), px(y), px(cx), px(cy), true);
        }
    }
    if !old.is_invalid() {
        let _ = DeleteObject(old.into());
    }
    let _ = InvalidateRect(Some(w), None, true);
}

unsafe fn ordinal(n: u16) -> Option<unsafe extern "system" fn() -> isize> {
    let m = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
    GetProcAddress(m, PCSTR(n as usize as *const u8))
}

unsafe fn apply_dark(w: HWND) {
    let (controls, ordinals) = with(|s| (s.controls.clone(), s.ordinals));
    let on = BOOL(1);
    let r = DwmSetWindowAttribute(
        w,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &on as *const _ as *const _,
        4,
    );
    log(&format!("dwm_dark ok={}", r.is_ok()));
    let mut windows: Vec<HWND> = controls.iter().map(|c| c.0).collect();
    let list = GetDlgItem(Some(w), 120).unwrap_or_default();
    windows.push(HWND(
        SendMessageW(list, LVM_GETHEADER, None, None).0 as *mut _,
    ));
    if ordinals {
        if let Some(f) = ordinal(133) {
            let allow: unsafe extern "system" fn(HWND, BOOL) -> BOOL = std::mem::transmute(f);
            let _ = allow(w, BOOL(1));
        }
    }
    for h in windows {
        if ordinals {
            if let Some(f) = ordinal(133) {
                let allow: unsafe extern "system" fn(HWND, BOOL) -> BOOL = std::mem::transmute(f);
                let _ = allow(h, BOOL(1));
            }
        }
        let id = GetDlgCtrlID(h);
        let theme = match id {
            103 | 104 => w!("DarkMode_CFD"),
            120 => w!("DarkMode_Explorer"),
            _ if h == HWND(SendMessageW(list, LVM_GETHEADER, None, None).0 as *mut _) => {
                w!("DarkMode_ItemsView")
            }
            _ => w!("DarkMode_Explorer"),
        };
        let r = SetWindowTheme(h, theme, PCWSTR::null());
        if r.is_err() {
            log(&format!("theme_failed id={id}"));
        }
        if id == 120 {
            SendMessageW(h, LVM_SETBKCOLOR, None, Some(LPARAM(DARK_BG.0 as isize)));
            SendMessageW(
                h,
                LVM_SETTEXTBKCOLOR,
                None,
                Some(LPARAM(DARK_BG.0 as isize)),
            );
            SendMessageW(
                h,
                LVM_SETTEXTCOLOR,
                None,
                Some(LPARAM(DARK_TEXT.0 as isize)),
            );
        }
        SendMessageW(h, WM_THEMECHANGED, None, None);
    }
    if ordinals {
        if let Some(f) = ordinal(136) {
            f();
        }
        let _ = DrawMenuBar(w);
    }
}

unsafe fn paint_canvas(h: HWND) -> Result<()> {
    let mut ps = PAINTSTRUCT::default();
    BeginPaint(h, &mut ps);
    let (dpi, dark, existing) = with(|s| (s.dpi, s.dark, s.target.clone()));
    let mut rc = RECT::default();
    GetClientRect(h, &mut rc)?;
    let size = D2D_SIZE_U {
        width: rc.right as u32,
        height: rc.bottom as u32,
    };
    let target = match existing {
        Some(t) => {
            t.Resize(&size)?;
            t
        }
        None => {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = |kind| D2D1_RENDER_TARGET_PROPERTIES {
                r#type: kind,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_UNKNOWN,
                    alphaMode: D2D1_ALPHA_MODE_UNKNOWN,
                },
                ..Default::default()
            };
            let hw = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: h,
                pixelSize: size,
                ..Default::default()
            };
            let forced =
                factory.CreateHwndRenderTarget(&props(D2D1_RENDER_TARGET_TYPE_HARDWARE), &hw);
            log(&format!("d2d_hardware_target ok={}", forced.is_ok()));
            let t = match forced {
                Ok(t) => t,
                Err(_) => {
                    factory.CreateHwndRenderTarget(&props(D2D1_RENDER_TARGET_TYPE_DEFAULT), &hw)?
                }
            };
            with(|s| s.target = Some(t.clone()));
            t
        }
    };
    target.SetDpi(dpi as f32, dpi as f32);
    let color = |v: f32| D2D1_COLOR_F {
        r: v,
        g: v,
        b: v,
        a: 1.0,
    };
    target.BeginDraw();
    target.Clear(Some(&color(if dark { 0.17 } else { 0.95 })));
    let brush = target.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 0.2,
            g: 0.45,
            b: 0.9,
            a: 1.0,
        },
        None,
    )?;
    target.FillRectangle(
        &D2D_RECT_F {
            left: 30.0,
            top: 90.0,
            right: 390.0,
            bottom: 470.0,
        },
        &brush,
    );
    let text = target.CreateSolidColorBrush(&color(if dark { 0.95 } else { 0.05 }), None)?;
    let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let fmt = dw.CreateTextFormat(
        w!("Segoe UI"),
        None,
        DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        20.0,
        w!("en-us"),
    )?;
    let s: Vec<u16> = format!("Direct2D + DirectWrite  DPI {dpi}")
        .encode_utf16()
        .collect();
    target.DrawText(
        &s,
        &fmt,
        &D2D_RECT_F {
            left: 20.0,
            top: 20.0,
            right: 400.0,
            bottom: 80.0,
        },
        &text,
        D2D1_DRAW_TEXT_OPTIONS_NONE,
        DWRITE_MEASURING_MODE_NATURAL,
    );
    target.EndDraw(None, None)?;
    let _ = EndPaint(h, &ps);
    if !with(|s| std::mem::replace(&mut s.painted, true)) {
        let drawn = since_start_ms();
        let _ = DwmFlush();
        log(&format!(
            "first_paint ms={drawn:.1} after_dwmflush={:.1}",
            since_start_ms()
        ));
        if with(|s| s.exit_after_paint) {
            PostMessageW(Some(GetParent(h)?), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        }
    }
    Ok(())
}

unsafe extern "system" fn canvas_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            if let Err(e) = paint_canvas(h) {
                log(&format!("paint_error {e}"));
                let _ = ValidateRect(Some(h), None);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            log(&format!(
                "canvas_click x={} y={}",
                lp.0 & 0xFFFF,
                (lp.0 >> 16) & 0xFFFF
            ));
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe fn set_dpi(w: HWND, dpi: u32, suggested: RECT) {
    with(|s| s.dpi = dpi);
    let _ = SetWindowPos(
        w,
        None,
        suggested.left,
        suggested.top,
        suggested.right - suggested.left,
        suggested.bottom - suggested.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    layout(w);
}

unsafe extern "system" fn main_proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let dark = with(|s| s.dark);
    match msg {
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            let h = HWND(lp.0 as *mut _);
            match id {
                101 if code == BN_CLICKED => log("button_clicked"),
                102 if code == BN_CLICKED => log(&format!(
                    "checkbox checked={}",
                    SendMessageW(h, BM_GETCHECK, None, None).0
                )),
                103 | 113 if code == CBN_SELCHANGE => log(&format!(
                    "combo_sel={}",
                    SendMessageW(h, CB_GETCURSEL, None, None).0
                )),
                104 | 114 if code == EN_CHANGE => log(&format!("edit_text={}", text_of(h))),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            log(&format!("wm_dpichanged real dpi={dpi}"));
            set_dpi(w, dpi, *(lp.0 as *const RECT));
            LRESULT(0)
        }
        WM_SPIKE_DPI => {
            let dpi = wp.0 as u32;
            let old = with(|s| s.dpi);
            let mut r = RECT::default();
            let _ = GetWindowRect(w, &mut r);
            r.right = r.left + (r.right - r.left) * dpi as i32 / old as i32;
            r.bottom = r.top + (r.bottom - r.top) * dpi as i32 / old as i32;
            log(&format!("simulated dpi={dpi}"));
            set_dpi(w, dpi, r);
            LRESULT(0)
        }
        WM_DROPFILES => {
            let drop = HDROP(wp.0 as *mut _);
            let n = DragQueryFileW(drop, u32::MAX, None);
            log(&format!("drop files={n}"));
            DragFinish(drop);
            LRESULT(0)
        }
        WM_ERASEBKGND if dark => {
            let mut r = RECT::default();
            let _ = GetClientRect(w, &mut r);
            FillRect(HDC(wp.0 as *mut _), &r, with(|s| s.brush));
            LRESULT(1)
        }
        WM_CTLCOLORBTN | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if dark => {
            let dc = HDC(wp.0 as *mut _);
            SetTextColor(dc, DARK_TEXT);
            SetBkColor(dc, DARK_BG);
            LRESULT(with(|s| s.brush).0 as isize)
        }
        WM_DESTROY => {
            // Released here: left to the thread-local destructor, the process ended with
            // 0xC000000D.
            drop(with(|s| s.target.take()));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(w, msg, wp, lp),
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    with(|s| {
        s.log = args.get(1).cloned().unwrap_or_else(|| "events.log".into());
        s.ordinals = has("--ordinals");
        s.dark = has("--dark") || s.ordinals;
        s.exit_after_paint = has("--exit-after-paint");
    });
    let (dark, ordinals) = with(|s| (s.dark, s.ordinals));
    unsafe {
        if ordinals {
            // SetPreferredAppMode(ForceDark), before any window exists.
            if let Some(f) = ordinal(135) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                set(2);
                log("ordinal135 found");
            }
        }
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES
                | ICC_LISTVIEW_CLASSES
                | ICC_BAR_CLASSES
                | ICC_PROGRESS_CLASS
                | ICC_TAB_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        for (name, proc_, brush) in [
            (
                w!("SpikeMain"),
                main_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
                HBRUSH((COLOR_BTNFACE.0 + 1) as usize as *mut _),
            ),
            (w!("SpikeCanvas"), canvas_proc, HBRUSH::default()),
        ] {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: instance,
                lpszClassName: name,
                hCursor: cursor,
                hbrBackground: brush,
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        let brush = CreateSolidBrush(DARK_BG);
        with(|s| s.brush = brush);
        let menu = CreateMenu()?;
        let file = CreatePopupMenu()?;
        AppendMenuW(file, MF_STRING, 201, w!("Open...\tCtrl+O"))?;
        AppendMenuW(file, MF_STRING, 202, w!("Exit"))?;
        AppendMenuW(menu, MF_POPUP, file.0 as usize, w!("&File"))?;
        AppendMenuW(menu, MF_STRING, 203, w!("&Help"))?;
        let w = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("SpikeMain"),
            w!("pdfapp spike"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            20,
            20,
            900,
            620,
            None,
            Some(menu),
            Some(instance),
            None,
        )?;
        let dpi = GetDpiForWindow(w);
        with(|s| s.dpi = dpi);
        SetWindowPos(
            w,
            None,
            20,
            20,
            900 * dpi as i32 / 96,
            620 * dpi as i32 / 96,
            SWP_NOZORDER,
        )?;
        create_controls(w)?;
        layout(w);
        if dark {
            apply_dark(w);
        }
        DragAcceptFiles(w, true);
        log(&format!("ready dpi={dpi} dark={dark} ordinals={ordinals}"));
        let _ = ShowWindow(w, SW_SHOWNORMAL);
        let _ = UpdateWindow(w);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(w, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}
