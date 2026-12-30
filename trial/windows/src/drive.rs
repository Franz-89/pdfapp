//! Uses the window as a person would, with real keys and mouse, and reads it as Narrator does.
use std::process::{Command, Stdio};
use std::time::Duration;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, w};

use crate::app::{WM_COMPOSE, WM_KEYBOARD};

fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
}
fn key(which: VIRTUAL_KEY, unit: u16, up: bool) {
    let mut flags = if unit == 0 {
        KEYBD_EVENT_FLAGS(0)
    } else {
        KEYEVENTF_UNICODE
    };
    if up {
        flags |= KEYEVENTF_KEYUP
    }
    let scan = if unit == 0 {
        unsafe { MapVirtualKeyW(which.0.into(), MAPVK_VK_TO_VSC) as u16 }
    } else {
        unit
    };
    let extended = matches!(
        which,
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_DELETE
    );
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: which,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}
fn press(keys: &[VIRTUAL_KEY]) {
    for &k in keys {
        key(k, 0, false)
    }
    for &k in keys.iter().rev() {
        key(k, 0, true)
    }
    wait(120);
}
fn write(text: &str) {
    for u in text.encode_utf16() {
        key(VIRTUAL_KEY(0), u, false);
        key(VIRTUAL_KEY(0), u, true)
    }
    wait(300)
}
fn click(x: i32, y: i32, times: u32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    wait(100);
    for _ in 0..times {
        for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: f,
                        ..Default::default()
                    },
                },
            };
            unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        }
        wait(60);
    }
    wait(200);
}

pub fn picture(name: &str) {
    unsafe {
        let (width, height) = (760, 620);
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let _ = BitBlt(memory, 0, 0, width, height, Some(screen), 0, 0, SRCCOPY);
        SelectObject(memory, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: width,
                biHeight: height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bytes = vec![0u8; (width * height * 4) as usize];
        GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let mut file = b"BM".to_vec();
        for n in [
            54 + bytes.len() as u32,
            0,
            54,
            40,
            width as u32,
            height as u32,
            1 | 32 << 16,
            0,
            0,
            0,
            0,
            0,
            0,
        ] {
            file.extend(n.to_le_bytes())
        }
        file.extend(bytes);
        std::fs::write(format!("out/{name}.bmp"), file).unwrap();
        let _ = DeleteObject(bitmap.into());
    }
}

struct Reader {
    pattern: IUIAutomationTextPattern,
    element: IUIAutomationElement,
}

fn numbers(range: &IUIAutomationTextRange) -> Vec<f64> {
    unsafe {
        let Ok(all) = range.GetBoundingRectangles() else {
            return Vec::new();
        };
        let count = SafeArrayGetUBound(all, 1).map_or(0, |u| u + 1);
        (0..count)
            .map(|i| {
                let mut n = 0.0f64;
                let _ = SafeArrayGetElement(all, &i, (&raw mut n).cast());
                n.round()
            })
            .collect()
    }
}

impl Reader {
    fn new(window: HWND) -> Option<Reader> {
        unsafe {
            let client: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let element = client.ElementFromHandle(window).ok()?;
            let pattern = element
                .GetCurrentPattern(UIA_TextPatternId)
                .ok()?
                .cast()
                .ok()?;
            Some(Reader { pattern, element })
        }
    }
    fn state(&self) -> String {
        unsafe {
            let text = self
                .pattern
                .DocumentRange()
                .and_then(|r| r.GetText(-1))
                .unwrap_or_default();
            let chosen = self.pattern.GetSelection().and_then(|s| s.GetElement(0));
            let (before, chosen) = chosen.map_or((String::from("?"), String::from("?")), |r| {
                let before = self.pattern.DocumentRange().unwrap();
                let _ = before.MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    &r,
                    TextPatternRangeEndpoint_Start,
                );
                (
                    before
                        .GetText(-1)
                        .unwrap_or_default()
                        .to_string()
                        .encode_utf16()
                        .count()
                        .to_string(),
                    r.GetText(-1).unwrap_or_default().to_string(),
                )
            });
            format!(
                "{:?} caret/selection at {before} {chosen:?}",
                text.to_string()
            )
        }
    }
    fn tree(&self) {
        unsafe {
            println!(
                "  UIA type {:?} name {:?} class {:?}",
                self.element.CurrentLocalizedControlType(),
                self.element.CurrentName(),
                self.element.CurrentClassName()
            );
            let two: Result<IUIAutomationTextPattern2, _> = self
                .element
                .GetCurrentPattern(UIA_TextPattern2Id)
                .and_then(|p| p.cast());
            let mut active = Default::default();
            println!(
                "  TextPattern2 caret: {}",
                two.and_then(|t| t.GetCaretRange(&mut active)).is_ok()
            );
            for (name, unit) in [
                ("line", TextUnit_Line),
                ("word", TextUnit_Word),
                ("character", TextUnit_Character),
            ] {
                let Ok(range) = self.pattern.DocumentRange() else {
                    return;
                };
                let _ = range.MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    &range,
                    TextPatternRangeEndpoint_Start,
                );
                let _ = range.ExpandToEnclosingUnit(unit);
                for _ in 0..3 {
                    println!(
                        "  {name} {:?} {:?}",
                        range.GetText(-1).unwrap_or_default().to_string(),
                        numbers(&range)
                    );
                    if range.Move(unit, 1).unwrap_or(0) == 0 {
                        break;
                    }
                }
            }
        }
    }
}

pub fn run(way: &str, turn: &str, more: &str) {
    let turn = if turn.is_empty() { "0" } else { turn };
    let log = format!("out/{way}-{turn}.log");
    std::fs::create_dir_all("out").unwrap();
    let mut app = Command::new(std::env::current_exe().unwrap())
        .args(["app", way, turn, &log])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    wait(1500);
    let window = unsafe { FindWindowW(w!("trial"), w!("trial")) }.expect("the window");
    let target = if way == "B" {
        window
    } else {
        unsafe { GetWindow(window, GW_CHILD) }.unwrap()
    };
    println!(
        "== {way} {turn} in front: {}",
        unsafe { GetForegroundWindow() } == window
    );
    // The menu of a new machine can be open.
    press(&[VK_ESCAPE]);
    click(200, 200, 1);
    if unsafe { GetForegroundWindow() } != window {
        picture(&format!("windows-{way}-{turn}-behind"));
        let _ = app.kill();
        eprintln!("not in front: no key would arrive, nothing is measured");
        std::process::exit(2);
    }
    let reader = Reader::new(target);
    let say = |what: &str| {
        let own = std::fs::read_to_string(&log)
            .ok()
            .and_then(|s| s.lines().last().map(str::to_owned))
            .unwrap_or_default();
        println!(
            "  {what}: {} | {own}",
            reader
                .as_ref()
                .map_or("no text pattern".into(), Reader::state)
        );
    };
    let clear = || {
        press(&[VK_CONTROL, VK_A]);
        press(&[VK_DELETE])
    };
    let keyboard = |n: usize| {
        unsafe { SendMessageW(window, WM_KEYBOARD, Some(WPARAM(n)), None) };
        wait(800)
    };
    if turn == "0" {
        keyboard(0);
        write("ciao ");
        say("typed");
        press(&[VK_OEM_3]);
        press(&[VK_A]);
        press(&[VK_SHIFT, VK_OEM_3]);
        press(&[VK_N]);
        press(&[VK_OEM_7]);
        press(&[VK_E]);
        say("dead keys ` a, ~ n, ' e");
        press(&[VK_CONTROL, VK_Z]);
        say("ctrl z");
        clear();
        write("x שלום 😀");
        say("hebrew and emoji");
        picture(&format!("windows-{way}-missing"));
        clear();
        if more.contains("ime") {
            for on in [1, 0] {
                unsafe { SendMessageW(window, WM_COMPOSE, Some(WPARAM(on)), None) };
                wait(400);
                say(if on == 1 {
                    "composition by hand"
                } else {
                    "composition confirmed"
                });
            }
            clear();
            keyboard(1);
            for k in [VK_N, VK_I, VK_H, VK_O, VK_N] {
                press(&[k])
            }
            wait(500);
            say("japanese kana");
            picture(&format!("windows-{way}-kana"));
            press(&[VK_SPACE]);
            press(&[VK_SPACE]);
            wait(1200);
            say("japanese candidates");
            picture(&format!("windows-{way}-candidates"));
            press(&[VK_RETURN]);
            wait(400);
            say("japanese confirmed");
            keyboard(0);
            clear();
        }
        if more.contains("emoji") {
            press(&[VK_LWIN, VK_OEM_PERIOD]);
            wait(9000);
            picture(&format!(
                "windows-{way}-emoji-panel{}",
                if more.contains("again") { "-again" } else { "" }
            ));
            press(&[VK_RETURN]);
            wait(1000);
            say("emoji panel");
            press(&[VK_ESCAPE]);
            wait(500);
            unsafe {
                let _ = SetForegroundWindow(window);
            }
            click(200, 200, 1);
            clear();
        }
    }
    if more.contains("only") {
        let _ = app.kill();
        let _ = app.wait();
        return;
    }
    write("uno due tre quattro cinque sei sette otto nove dieci");
    say("typed");
    press(&[VK_CONTROL, VK_LEFT]);
    press(&[VK_CONTROL, VK_LEFT]);
    say("two words left");
    press(&[VK_CONTROL, VK_SHIFT, VK_RIGHT]);
    say("select a word right");
    press(&[VK_UP]);
    say("up");
    press(&[VK_END]);
    say("end");
    press(&[VK_HOME]);
    say("home");
    let a = turn.parse::<f64>().unwrap().to_radians();
    let left = if turn == "0" { 20.0 } else { 250.0 };
    let (bx, by) = (58.0, 12.0);
    let (x, y) = (
        (left + bx * a.cos() - by * a.sin()) as i32,
        (20.0 + bx * a.sin() + by * a.cos()) as i32,
    );
    wait(700);
    click(x, y, 1);
    say("click");
    wait(700);
    click(x, y, 2);
    say("double click on 'due'");
    wait(100);
    picture(&format!("windows-{way}-{turn}"));
    if let Some(r) = &reader {
        r.tree()
    }
    let _ = app.kill();
    let _ = app.wait();
    let _: Option<IUnknownAlias> = None;
}
type IUnknownAlias = windows::core::IUnknown;
