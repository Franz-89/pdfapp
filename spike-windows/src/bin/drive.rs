//! Spike driver: starts the window, photographs it, sends input, uses UI Automation and tries
//! to change the display scale. Everything it learns goes to stdout and `out/`.
#![allow(unsafe_op_in_unsafe_fn)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

struct App {
    process: Child,
    window: HWND,
    log: PathBuf,
}

impl App {
    fn start(name: &str, flags: &[&str]) -> Option<App> {
        let exe = std::env::current_exe().unwrap().with_file_name("app.exe");
        let log = PathBuf::from(format!("out/{name}.log"));
        let _ = std::fs::remove_file(&log);
        let process = Command::new(exe)
            .arg(&log)
            .args(flags)
            .spawn()
            .expect("spawn app");
        for _ in 0..200 {
            ms(50);
            if read(&log).contains("first_paint") {
                ms(1200);
                let window = unsafe { FindWindowW(w!("SpikeMain"), None) }.ok()?;
                return Some(App {
                    process,
                    window,
                    log,
                });
            }
        }
        println!("{name}: no first paint in 10 s; log: {}", read(&log));
        None
    }

    fn events(&self) -> String {
        read(&self.log)
    }

    fn item(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(Some(self.window), id) }.expect("control")
    }

    fn close(mut self) {
        unsafe {
            let _ = PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        ms(500);
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Copies a bitmap drawn by `draw` into a PNG file and reports how many distinct colors it has.
unsafe fn capture(name: &str, width: i32, height: i32, draw: impl FnOnce(HDC, HDC) -> bool) {
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(Some(screen));
    let bitmap = CreateCompatibleBitmap(screen, width, height);
    let old = SelectObject(dc, bitmap.into());
    let ok = draw(dc, screen);
    SelectObject(dc, old);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let lines = GetDIBits(
        dc,
        bitmap,
        0,
        height as u32,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(dc);
    ReleaseDC(None, screen);
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    let mut colors = std::collections::HashSet::new();
    for p in pixels.chunks_exact(4) {
        rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        colors.insert([p[0], p[1], p[2]]);
    }
    let file = std::fs::File::create(format!("out/{name}.png")).unwrap();
    let mut encoder = png::Encoder::new(file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
    println!(
        "shot {name}: {width}x{height} ok={ok} lines={lines} colors={}",
        colors.len()
    );
}

unsafe fn shot_screen(name: &str) {
    let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    capture(&format!("{name}-screen"), w, h, |dc, screen| {
        BitBlt(dc, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY | CAPTUREBLT).is_ok()
    });
}

unsafe fn shot_window(name: &str, window: HWND) {
    let mut r = RECT::default();
    let _ = GetWindowRect(window, &mut r);
    capture(
        &format!("{name}-printwindow"),
        r.right - r.left,
        r.bottom - r.top,
        |dc, _| {
            // 2 = PW_RENDERFULLCONTENT
            PrintWindow(window, dc, PRINT_WINDOW_FLAGS(2)).as_bool()
        },
    );
}

unsafe fn send(inputs: &[INPUT]) -> u32 {
    SendInput(inputs, size_of::<INPUT>() as i32)
}

unsafe fn mouse(x: i32, y: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    let w = GetSystemMetrics(SM_CXSCREEN) - 1;
    let h = GetSystemMetrics(SM_CYSCREEN) - 1;
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: (x * 65535 + w / 2) / w,
                dy: (y * 65535 + h / 2) / h,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE,
                ..Default::default()
            },
        },
    }
}

unsafe fn click(target: HWND) {
    let mut r = RECT::default();
    let _ = GetWindowRect(target, &mut r);
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let n = send(&[
        mouse(x, y, MOUSEEVENTF_MOVE),
        mouse(x, y, MOUSEEVENTF_LEFTDOWN),
        mouse(x, y, MOUSEEVENTF_LEFTUP),
    ]);
    let mut at = POINT::default();
    let cursor = GetCursorPos(&mut at);
    println!(
        "click at {x},{y}: sent={n} cursor={},{} ok={}",
        at.x,
        at.y,
        cursor.is_ok()
    );
    ms(400);
}

unsafe fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

unsafe fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        send(&[
            key(0, unit, KEYEVENTF_UNICODE),
            key(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
        ]);
    }
    ms(400);
}

unsafe fn environment() {
    let mut session = 0;
    let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    let name = |h: HANDLE| {
        let mut buf = [0u16; 128];
        let mut need = 0;
        let _ = GetUserObjectInformationW(
            h,
            UOI_NAME,
            Some(buf.as_mut_ptr().cast()),
            256,
            Some(&mut need),
        );
        String::from_utf16_lossy(&buf)
            .trim_end_matches('\0')
            .to_string()
    };
    let station = GetProcessWindowStation()
        .map(|s| name(HANDLE(s.0)))
        .unwrap_or_default();
    let desktop = GetThreadDesktop(GetCurrentThreadId())
        .map(|d| name(HANDLE(d.0)))
        .unwrap_or_default();
    println!("session={session} station={station} desktop={desktop}");
    println!(
        "screen={}x{} system_dpi={} monitors={}",
        GetSystemMetrics(SM_CXSCREEN),
        GetSystemMetrics(SM_CYSCREEN),
        GetDpiForSystem(),
        GetSystemMetrics(SM_CMONITORS)
    );
    if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else {
                break;
            };
            if let Ok(d) = adapter.GetDesc1() {
                let text = String::from_utf16_lossy(&d.Description);
                println!(
                    "adapter {i}: {} flags={:#x} vendor={:#x} vram={}",
                    text.trim_end_matches('\0'),
                    d.Flags,
                    d.VendorId,
                    d.DedicatedVideoMemory
                );
            }
        }
    }
    for (label, kind) in [
        ("hardware", D3D_DRIVER_TYPE_HARDWARE),
        ("warp", D3D_DRIVER_TYPE_WARP),
    ] {
        let mut device = None;
        let mut level = D3D_FEATURE_LEVEL::default();
        let r = D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            None,
        );
        let adapter = device
            .and_then(|d| d.cast::<IDXGIDevice>().ok())
            .and_then(|d| d.GetAdapter().ok())
            .and_then(|a| a.GetDesc().ok())
            .map(|d| {
                String::from_utf16_lossy(&d.Description)
                    .trim_end_matches('\0')
                    .to_string()
            });
        println!(
            "d3d11 {label}: ok={} level={:#x} adapter={adapter:?}",
            r.is_ok(),
            level.0
        );
    }
}

/// Which window is in front before ours starts: a first-logon screen would swallow the input.
unsafe fn foreground(label: &str) {
    let h = GetForegroundWindow();
    let mut class = [0u16; 128];
    let n = GetClassNameW(h, &mut class).max(0) as usize;
    let mut title = [0u16; 128];
    let m = GetWindowTextW(h, &mut title).max(0) as usize;
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    println!(
        "foreground {label}: pid={pid} class={} title={}",
        String::from_utf16_lossy(&class[..n]),
        String::from_utf16_lossy(&title[..m])
    );
}

unsafe fn input_test(app: &App) {
    let _ = SetForegroundWindow(app.window);
    ms(500);
    println!("foreground_is_app={}", GetForegroundWindow() == app.window);
    click(app.item(101));
    click(app.item(102));
    click(app.item(130));
    click(app.item(104));
    // Ctrl+A is not handled by every edit control: End, then type.
    send(&[
        key(VK_END.0, 0, KEYBD_EVENT_FLAGS(0)),
        key(VK_END.0, 0, KEYEVENTF_KEYUP),
    ]);
    type_text(" typed àè€");
    println!("events after SendInput:\n{}", app.events());
}

unsafe fn automation_test(app: &App) -> Result<()> {
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let root = automation.ElementFromHandle(app.window)?;
    let all = root.FindAll(TreeScope_Descendants, &automation.CreateTrueCondition()?)?;
    println!("uia descendants={}", all.Length()?);
    for i in 0..all.Length()? {
        let e = all.GetElement(i)?;
        println!(
            "uia type={} class={:?} id={:?} name={:?}",
            e.CurrentControlType()?.0,
            e.CurrentClassName()?,
            e.CurrentAutomationId()?,
            e.CurrentName()?
        );
    }
    let before = app.events().len();
    let by_handle = |id| automation.ElementFromHandle(app.item(id));
    let r = by_handle(101)?
        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        .and_then(|p| p.Invoke());
    println!("uia invoke button: {:?}", r.map_err(|e| e.message()));
    let r = by_handle(102)?
        .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        .and_then(|p| p.Toggle());
    println!("uia toggle checkbox: {:?}", r.map_err(|e| e.message()));
    let r = by_handle(114)?
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .and_then(|p| p.SetValue(&BSTR::from("set by uia")));
    println!("uia set edit: {:?}", r.map_err(|e| e.message()));
    let r = by_handle(103)?
        .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        .and_then(|p| p.Expand());
    println!("uia expand combo: {:?}", r.map_err(|e| e.message()));
    ms(800);
    println!("events after UIA:\n{}", &app.events()[before..]);
    Ok(())
}

/// The undocumented DisplayConfig request that the Settings app uses for the scale.
#[repr(C)]
struct ScaleGet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    current: i32,
    max: i32,
}

#[repr(C)]
struct ScaleSet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    relative: i32,
}

const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

unsafe fn source() -> Option<(LUID, u32)> {
    let (mut paths_n, mut modes_n) = (0, 0);
    GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_n, &mut modes_n)
        .ok()
        .ok()?;
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); paths_n as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); modes_n as usize];
    QueryDisplayConfig(
        QDC_ONLY_ACTIVE_PATHS,
        &mut paths_n,
        paths.as_mut_ptr(),
        &mut modes_n,
        modes.as_mut_ptr(),
        None,
    )
    .ok()
    .ok()?;
    paths
        .first()
        .map(|p| (p.sourceInfo.adapterId, p.sourceInfo.id))
}

unsafe fn header(
    kind: i32,
    size: usize,
    (adapter, id): (LUID, u32),
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
        size: size as u32,
        adapterId: adapter,
        id,
    }
}

unsafe fn scale_info(src: (LUID, u32)) -> Option<ScaleGet> {
    let mut get = ScaleGet {
        header: header(-3, size_of::<ScaleGet>(), src),
        min: 0,
        current: 0,
        max: 0,
    };
    let r = DisplayConfigGetDeviceInfo(&mut get.header);
    println!(
        "scale get: result={r} min={} current={} max={}",
        get.min, get.current, get.max
    );
    (r == 0).then_some(get)
}

unsafe fn set_scale(percent: u32) {
    let Some(src) = source() else {
        return println!("scale: no display path");
    };
    let Some(info) = scale_info(src) else { return };
    let recommended = -info.min;
    let wanted = SCALES.iter().position(|&s| s == percent).unwrap() as i32 - recommended;
    if wanted < info.min || wanted > info.max {
        return println!("scale {percent}%: not offered at this resolution");
    }
    let set = ScaleSet {
        header: header(-4, size_of::<ScaleSet>(), src),
        relative: wanted,
    };
    let r = DisplayConfigSetDeviceInfo(&set.header);
    println!("scale set {percent}%: result={r}");
    ms(3000);
    scale_info(src);
}

unsafe fn modes() {
    let mut seen = Vec::new();
    for i in 0.. {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !EnumDisplaySettingsW(None, ENUM_DISPLAY_SETTINGS_MODE(i), &mut mode).as_bool() {
            break;
        }
        let size = (mode.dmPelsWidth, mode.dmPelsHeight);
        if !seen.contains(&size) {
            seen.push(size);
        }
    }
    println!("display modes: {seen:?}");
}

unsafe fn set_resolution(width: u32, height: u32) {
    let mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width,
        dmPelsHeight: height,
        ..Default::default()
    };
    let r = ChangeDisplaySettingsW(Some(&mode), CDS_TYPE(0));
    ms(3000);
    println!(
        "resolution {width}x{height}: result={} now={}x{}",
        r.0,
        GetSystemMetrics(SM_CXSCREEN),
        GetSystemMetrics(SM_CYSCREEN)
    );
}

fn main() -> Result<()> {
    std::fs::create_dir_all("out").unwrap();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        environment();
        foreground("at start");

        for run in 0..6 {
            let exe = std::env::current_exe().unwrap().with_file_name("app.exe");
            let log = format!("out/launch{run}.log");
            let status = Command::new(exe)
                .arg(&log)
                .arg("--exit-after-paint")
                .status();
            let text = read(Path::new(&log));
            let line = text
                .lines()
                .find(|l| l.starts_with("first_paint"))
                .unwrap_or("none");
            println!("launch {run}: {line} exit={:?}", status.map(|s| s.code()));
        }

        if let Some(app) = App::start("light", &[]) {
            println!("light events:\n{}", app.events());
            let _ = SetForegroundWindow(app.window);
            ms(500);
            shot_screen("light");
            shot_window("light", app.window);
            input_test(&app);
            shot_screen("after-input");
            if let Err(e) = automation_test(&app) {
                println!("uia error: {e}");
            }
            shot_screen("after-uia");
            app.close();
        }

        for (name, flag) in [("dark", "--dark"), ("dark-ordinals", "--ordinals")] {
            let Some(app) = App::start(name, &[flag]) else {
                continue;
            };
            println!("{name} events:\n{}", app.events());
            let _ = SetForegroundWindow(app.window);
            ms(500);
            shot_screen(name);
            shot_window(name, app.window);
            let _ = PostMessageW(Some(app.item(113)), CB_SHOWDROPDOWN, WPARAM(1), LPARAM(0));
            ms(800);
            shot_screen(&format!("{name}-combo"));
            let _ = PostMessageW(Some(app.item(113)), CB_SHOWDROPDOWN, WPARAM(0), LPARAM(0));
            ms(300);
            let mut item = RECT::default();
            let _ = GetMenuItemRect(Some(app.window), GetMenu(app.window), 0, &mut item);
            let (x, y) = ((item.left + item.right) / 2, (item.top + item.bottom) / 2);
            send(&[
                mouse(x, y, MOUSEEVENTF_MOVE),
                mouse(x, y, MOUSEEVENTF_LEFTDOWN),
                mouse(x, y, MOUSEEVENTF_LEFTUP),
            ]);
            ms(800);
            shot_screen(&format!("{name}-menu"));
            send(&[
                key(VK_ESCAPE.0, 0, KEYBD_EVENT_FLAGS(0)),
                key(VK_ESCAPE.0, 0, KEYEVENTF_KEYUP),
            ]);
            send(&[
                key(VK_ESCAPE.0, 0, KEYBD_EVENT_FLAGS(0)),
                key(VK_ESCAPE.0, 0, KEYEVENTF_KEYUP),
            ]);
            app.close();
        }

        // Simulated WM_DPICHANGED, at the original scale.
        if let Some(app) = App::start("simulated", &[]) {
            let _ = PostMessageW(Some(app.window), WM_APP + 2, WPARAM(144), LPARAM(0));
            ms(1200);
            println!(
                "simulated: GetDpiForWindow={} events:\n{}",
                GetDpiForWindow(app.window),
                app.events()
            );
            shot_screen("simulated150");
            app.close();
        }

        // Real scale change, with the window already open.
        modes();
        let original = (
            GetSystemMetrics(SM_CXSCREEN) as u32,
            GetSystemMetrics(SM_CYSCREEN) as u32,
        );
        set_resolution(1920, 1080);
        if let Some(app) = App::start("scale", &[]) {
            for percent in [150, 200] {
                set_scale(percent);
                println!(
                    "window dpi={} events:\n{}",
                    GetDpiForWindow(app.window),
                    app.events()
                );
                shot_screen(&format!("scale{percent}"));
                shot_window(&format!("scale{percent}"), app.window);
            }
            app.close();
        }
        // A process started after the change.
        if let Some(app) = App::start("scale-fresh", &[]) {
            println!(
                "fresh window dpi={} events:\n{}",
                GetDpiForWindow(app.window),
                app.events()
            );
            shot_screen("scale-fresh");
            app.close();
        }
        set_scale(100);
        set_resolution(original.0, original.1);
    }
    Ok(())
}
