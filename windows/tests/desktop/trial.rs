//! Trials of a review. They print what happens instead of asserting.
#![allow(clippy::all)]
use std::time::{Duration, Instant};

use pdfapp_core::ToolId;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BSTR, w};

use crate::harness::{App, Desktop, Found, key, send, wait};
use crate::screen::{Screen, Theme};

fn say(line: String) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file("said"))
        .unwrap();
    let _ = writeln!(file, "{line}");
}
fn log_file(name: &str) -> String {
    format!("{}/windows-app/{name}.log.txt", env!("CARGO_TARGET_TMPDIR"))
}
fn logged(desktop: &Desktop, name: &str, rows: Option<&str>) -> (App<'static>, String) {
    let file = log_file(name);
    let _ = std::fs::remove_file(&file);
    let mut env = vec![("PDFAPP_TRIAL_LOG", file.as_str())];
    if let Some(rows) = rows {
        env.push(("PDFAPP_TRIAL_ROWS", rows));
    }
    let app = desktop.start_with(&["--lang", "en", "--gallery"], &env);
    app.fill_screen();
    // The tests keep the desktop as long as the app.
    let app: App<'static> = unsafe { std::mem::transmute(app) };
    (app, file)
}
fn show_log(name: &str, file: &str) {
    for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
        say(format!("{name}: {line}"));
    }
}
fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn name(of: &Found) -> String {
    unsafe { of.0.CurrentName() }
        .unwrap_or_default()
        .to_string()
}
fn native(of: &Found) -> HWND {
    let place = of.place();
    let at = POINT {
        x: (place.left + place.right) / 2,
        y: (place.top + place.bottom) / 2,
    };
    unsafe { WindowFromPoint(at) }
}

#[test]
#[ignore = "needs a desktop"]
fn trial_threads_and_storm() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let (app, file) = logged(&desktop, "storm", None);
    app.tree();
    say(format!("tree: {:#?}", app.tree()));
    let window = app.handle().0 as usize;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let errors = std::thread::scope(|scope| {
        let walkers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let automation: IUIAutomation =
                        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
                    let (mut seen, mut failed) = (0, 0);
                    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                        let Ok(root) = automation.ElementFromHandle(HWND(window as *mut _)) else {
                            failed += 1;
                            continue;
                        };
                        let all = automation.CreateTrueCondition().unwrap();
                        match root.FindAll(TreeScope_Descendants, &all) {
                            Ok(found) => {
                                for i in 0..found.Length().unwrap_or(0) {
                                    if let Ok(e) = found.GetElement(i) {
                                        seen += 1;
                                        failed +=
                                            usize::from(e.CurrentBoundingRectangle().is_err());
                                        failed += usize::from(e.CurrentName().is_err());
                                    }
                                }
                            }
                            Err(_) => failed += 1,
                        }
                    }
                    (seen, failed)
                })
            })
            .collect();
        let start = Instant::now();
        let mut toggles = 0;
        while start.elapsed() < Duration::from_secs(8) {
            app.by_id("live.check").toggle();
            toggles += 1;
            let _ = unsafe {
                SetWindowPos(
                    app.handle(),
                    None,
                    0,
                    0,
                    1100 + toggles % 7 * 20,
                    900,
                    SWP_NOZORDER,
                )
            };
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let all: Vec<_> = walkers.into_iter().map(|w| w.join().unwrap()).collect();
        (toggles, all)
    });
    say(format!(
        "storm: toggles and (seen, failed) of each: {errors:?}"
    ));
    // What stays in the hands of a screen reader after the end.
    let button = app.by_id("live.button");
    let check = app.by_id("live.check");
    if check.toggle_state() == ToggleState_Off {
        check.toggle();
    }
    let more = app.by_id("live.more");
    check.toggle();
    say(format!("element that went: {:?}", unsafe {
        more.0.CurrentName()
    }));
    app.close();
    say(format!("after the end: {:?}", unsafe {
        button.0.CurrentName()
    }));
    show_log("storm", &file);
}

#[test]
#[ignore = "needs a desktop"]
fn trial_combo() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let (app, _) = logged(&desktop, "combo", None);
    let combo = app.by_id("live.combo");
    let status = app.by_id("trial.submits");
    let state = |what: &str| {
        pause(300);
        say(format!(
            "combo {what}: shows {:?}, app has {:?}",
            combo.value(),
            name(&status)
        ));
    };
    state("start");
    app.wheel(&combo, -1);
    state("wheel over it, keyboard elsewhere");
    app.focus(&combo);
    app.wait_for_focus("live.combo");
    app.wheel(&combo, -1);
    state("wheel over it, with the keyboard");
    app.wheel(&app.by_id("live.page.2"), -2);
    state("wheel over the pages, keyboard on the combo");
    say(format!(
        "pages moved: {}",
        app.by_id("live.page.0").is_offscreen()
    ));
    app.press(VK_HOME);
    state("Home");
    app.press(VK_F4);
    pause(500);
    app.press(VK_DOWN);
    app.press(VK_DOWN);
    state("open, two down");
    app.press(VK_ESCAPE);
    state("Escape");
    app.by_id("live.button").invoke();
    state("after another event");
    app.press(VK_F4);
    pause(500);
    app.press(VK_DOWN);
    app.by_id("live.button").invoke();
    state("open, one down, another event");
    say(format!("still open: {}", unsafe {
        SendMessageW(native(&combo), CB_GETDROPPEDSTATE, None, None).0
    }));
    app.wheel(&app.by_id("live.page.12"), -2);
    state("open, wheel over the pages");
    app.press(VK_TAB);
    state("Tab from open");
    let focused = unsafe { app.root().FindFirst(TreeScope_Subtree, &desktop_focus()) };
    say(format!(
        "keyboard after Tab: {:?}",
        focused.and_then(|f| unsafe { f.CurrentAutomationId() })
    ));
    // As a screen reader chooses.
    let value: windows::core::Result<IUIAutomationValuePattern> =
        unsafe { combo.0.GetCurrentPatternAs(UIA_ValuePatternId) };
    let split = pdfapp_core::texts::tool_name(pdfapp_core::Lang::En, ToolId::Merge);
    say(format!(
        "SetValue on the combo: {:?}",
        value.and_then(|v| unsafe { v.SetValue(&BSTR::from(split)) })
    ));
    state("SetValue");
    app.by_id("live.button").invoke();
    state("SetValue and another event");
    // As Narrator opens and chooses.
    let combo_box = app.by_id("live.combo");
    let expand: IUIAutomationExpandCollapsePattern = combo_box.pattern(UIA_ExpandCollapsePatternId);
    say(format!("expand {:?}", unsafe { expand.Expand() }));
    pause(500);
    let split = pdfapp_core::texts::tool_name(pdfapp_core::Lang::En, ToolId::Split);
    let item = app.find(UIA_ListItemControlTypeId, split);
    let pattern: IUIAutomationSelectionItemPattern = item.pattern(UIA_SelectionItemPatternId);
    say(format!("select {:?}", unsafe { pattern.Select() }));
    state("chosen in the open list by UIA");
    let _ = unsafe { expand.Collapse() };
    state("closed by UIA");
    app.by_id("live.button").invoke();
    state("closed by UIA and another event");
    app.close();
}
fn desktop_focus() -> IUIAutomationCondition {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        automation
            .CreatePropertyCondition(
                UIA_HasKeyboardFocusPropertyId,
                &windows::Win32::System::Variant::VARIANT::from(true),
            )
            .unwrap()
    }
}

fn chord(modifier: VIRTUAL_KEY, which: VIRTUAL_KEY) {
    send(&[
        key(modifier, 0, false),
        key(which, 0, false),
        key(which, 0, true),
        key(modifier, 0, true),
    ]);
}

#[test]
#[ignore = "needs a desktop"]
fn trial_fields() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let (app, _) = logged(&desktop, "fields", None);
    let edit = app.by_id("live.edit");
    let status = app.by_id("trial.submits");
    app.focus(&edit);
    app.wait_for_focus("live.edit");
    app.write("abcdef");
    wait("abcdef", || (edit.value() == "abcdef").then_some(()));
    app.press(VK_LEFT);
    app.press(VK_LEFT);
    app.by_id("live.check").toggle();
    pause(200);
    app.write("X");
    pause(300);
    say(format!(
        "caret after a rebuild, expected abcdXef: {:?}",
        edit.value()
    ));
    app.press_with_shift(VK_HOME);
    app.by_id("live.check").toggle();
    pause(200);
    app.write("Y");
    pause(300);
    say(format!(
        "selection after a rebuild, expected Yef: {:?}",
        edit.value()
    ));
    chord(VK_CONTROL, VIRTUAL_KEY(b'Z' as u16));
    pause(300);
    say(format!("undo: {:?}", edit.value()));
    // Narrator and dictation.
    let value: IUIAutomationValuePattern = edit.pattern(UIA_ValuePatternId);
    let set = unsafe { value.SetValue(&BSTR::from("dictated")) };
    pause(200);
    app.by_id("live.check").toggle();
    pause(200);
    say(format!(
        "SetValue {set:?}, then a rebuild: {:?}",
        edit.value()
    ));
    // Enter held down.
    app.come_to_front();
    for _ in 0..5 {
        send(&[key(VK_RETURN, 0, false)]);
    }
    send(&[key(VK_RETURN, 0, true)]);
    pause(300);
    say(format!("Enter held for five: {:?}", name(&status)));
    // The app changes what is typed.
    let upper = app.by_id("trial.upper");
    app.focus(&upper);
    app.wait_for_focus("trial.upper");
    app.write("abc");
    pause(300);
    say(format!(
        "typed abc where the app makes capitals: {:?}",
        upper.value()
    ));
    // A pasted emoji, unit by unit.
    app.focus(&edit);
    app.wait_for_focus("live.edit");
    chord(VK_CONTROL, VIRTUAL_KEY(b'A' as u16));
    app.write("a\u{1f600}b");
    pause(300);
    say(format!("emoji typed: {:?}", edit.value()));

    let secret = app.by_id("live.password");
    app.focus(&secret);
    app.wait_for_focus("live.password");
    app.write("abc");
    pause(200);
    app.by_id("live.check").toggle();
    pause(200);
    let window = native(&secret);
    let mut text = [0u16; 32];
    let length = unsafe { SendMessageW(window, WM_GETTEXTLENGTH, None, None) }.0;
    let got = unsafe {
        SendMessageW(
            window,
            WM_GETTEXT,
            Some(WPARAM(32)),
            Some(LPARAM(text.as_mut_ptr() as isize)),
        )
    }
    .0;
    say(format!(
        "password from outside: length {length}, WM_GETTEXT {got} {:?}",
        String::from_utf16_lossy(&text[..got.max(0) as usize])
    ));
    let value: windows::core::Result<IUIAutomationValuePattern> =
        unsafe { secret.0.GetCurrentPatternAs(UIA_ValuePatternId) };
    say(format!(
        "password by UIA: {:?}",
        value.and_then(|v| unsafe { v.CurrentValue() })
    ));
    let legacy: windows::core::Result<IUIAutomationLegacyIAccessiblePattern> =
        unsafe { secret.0.GetCurrentPatternAs(UIA_LegacyIAccessiblePatternId) };
    say(format!(
        "password by the old way: {:?}",
        legacy.and_then(|v| unsafe { v.CurrentValue() })
    ));

    // A password that becomes a field with the same id.
    let check = app.by_id("live.check");
    if check.toggle_state() == ToggleState_On {
        check.toggle();
    }
    let swap = app.by_id("trial.swap");
    say(format!(
        "swap, as password: IsPassword {}",
        swap.is_password()
    ));
    check.toggle();
    pause(300);
    let swap = app.by_id("trial.swap");
    let mut text = [0u16; 32];
    let got = unsafe { GetWindowTextW(native(&swap), &mut text) };
    say(format!(
        "swap, as edit: IsPassword {}, class text {got}, value {:?}",
        swap.is_password(),
        unsafe {
            swap.0
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        }
        .and_then(|v| unsafe { v.CurrentValue() })
    ));
    app.shot("trial-swap");

    for id in [
        "detail.0",
        "trial.long",
        "trial.rtl",
        "trial.emoji",
        "trial.button",
    ] {
        let row = app.by_id(id);
        unsafe {
            say(format!(
                "{id}: name {:?} help {:?} status {:?} full {:?}",
                row.0.CurrentName(),
                row.0.CurrentHelpText(),
                row.0.CurrentItemStatus(),
                row.0
                    .GetCurrentPropertyValue(UIA_FullDescriptionPropertyId)
                    .map(|v| v.Anonymous.Anonymous.Anonymous.bstrVal.to_string())
            ));
        }
    }
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn trial_hint_comes_back() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let app = desktop.start(&["--lang", "en"]);
    let field = app.by_id("search");
    app.focus(&field);
    app.wait_for_focus("search");
    app.shot("trial-hint-1-empty");
    app.write("a");
    wait("a", || (field.value() == "a").then_some(()));
    pause(300);
    app.shot("trial-hint-2-typed");
    app.press(VK_BACK);
    wait("empty", || field.value().is_empty().then_some(()));
    pause(500);
    app.shot("trial-hint-3-empty-again");
    let _ = unsafe { InvalidateRect(Some(native(&field)), None, true) };
    app.close();
}

fn children(window: HWND) -> usize {
    unsafe extern "system" fn one(_: HWND, count: LPARAM) -> windows::core::BOOL {
        unsafe { *(count.0 as *mut usize) += 1 };
        true.into()
    }
    let mut count = 0usize;
    let _ = unsafe { EnumChildWindows(Some(window), Some(one), LPARAM(&raw mut count as isize)) };
    count
}

#[test]
#[ignore = "needs a desktop"]
fn trial_focused_field_goes_while_others_act() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let (app, file) = logged(&desktop, "gone", None);
    let _ears = app.listen("live.check");
    let check = app.by_id("live.check");
    say(format!(
        "gone: windows at the start {}",
        children(app.handle())
    ));
    let window = app.handle().0 as usize;
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for id in ["live.check", "trial.gone", "live.check"] {
            let stop = &stop;
            scope.spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let automation: IUIAutomation =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
                let id_value = windows::Win32::System::Variant::VARIANT::from(BSTR::from(id));
                let wanted = automation
                    .CreatePropertyCondition(UIA_AutomationIdPropertyId, &id_value)
                    .unwrap();
                while !stop.load(SeqCst) {
                    let Ok(root) = automation.ElementFromHandle(HWND(window as *mut _)) else {
                        break;
                    };
                    let Ok(found) = root.FindFirst(TreeScope_Descendants, &wanted) else {
                        continue;
                    };
                    if id == "live.check" {
                        let pattern: windows::core::Result<IUIAutomationTogglePattern> =
                            found.GetCurrentPatternAs(UIA_TogglePatternId);
                        let _ = pattern.and_then(|pattern| pattern.Toggle());
                    } else {
                        let _ = found.SetFocus();
                    }
                }
            });
        }
        let mut most = 0;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            most = most.max(children(app.handle()));
            pause(5);
        }
        stop.store(true, SeqCst);
        say(format!("gone: most windows {most}"));
    });
    pause(500);
    if check.toggle_state() == ToggleState_On {
        check.toggle();
    }
    pause(300);
    say(format!(
        "gone: windows at the end {}",
        children(app.handle())
    ));
    app.shot("trial-gone");
    app.close();
    show_log("gone", &file);
}

fn resources(process: u32) -> (u32, u32, u64) {
    use windows::Win32::System::ProcessStatus::*;
    unsafe {
        let handle =
            OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, process).unwrap();
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let _ = GetProcessMemoryInfo(handle, &mut memory, size_of_val(&memory) as u32);
        let all = (
            GetGuiResources(handle, GR_GDIOBJECTS),
            GetGuiResources(handle, GR_USEROBJECTS),
            memory.PagefileUsage as u64 / 1024,
        );
        let _ = CloseHandle(handle);
        all
    }
}

#[test]
#[ignore = "needs a desktop"]
fn trial_leaks() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let (app, file) = logged(&desktop, "leaks", None);
    let check = app.by_id("live.check");
    let show = |what: &str| {
        say(format!(
            "{what}: GDI, USER, KB {:?}",
            resources(app.process())
        ))
    };
    show("start");
    for _ in 0..2 {
        for _ in 0..300 {
            check.toggle();
        }
        show("300 rebuilds with a field that changes");
    }
    for _ in 0..2 {
        for step in 0..150 {
            let _ = unsafe {
                SetWindowPos(
                    app.handle(),
                    None,
                    0,
                    0,
                    900 + step * 4,
                    700 + step,
                    SWP_NOZORDER,
                )
            };
        }
        app.settled();
        show("150 sizes");
    }
    for _ in 0..2 {
        for _ in 0..10 {
            drop(Theme::dark());
            drop(Theme::light());
        }
        app.settled();
        show("20 themes");
    }
    for _ in 0..2 {
        for percent in [150, 100, 175, 100] {
            screen.set_scale(percent);
            wait("scale", || (app.dpi() == 96 * percent / 100).then_some(()));
            app.settled();
        }
        show("4 scales");
    }
    app.close();
    show_log("leaks", &file);
}

#[test]
#[ignore = "needs a desktop"]
fn trial_fields_that_scroll() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let (app, _) = logged(&desktop, "scroll", None);
    let _ = unsafe { SetWindowPos(app.handle(), None, 0, 0, 1300, 700, SWP_NOZORDER) };
    app.settled();
    let area = app.by_id("states");
    let field = app.by_id("field.text");
    let scroll: IUIAutomationScrollPattern = area.pattern(UIA_ScrollPatternId);
    let item: IUIAutomationScrollItemPattern = field.pattern_or_none();
    let _ = unsafe { item.ScrollIntoView() };
    app.settled();
    let (outer, inner) = (area.place(), field.place());
    say(format!("area {outer:?} field {inner:?}"));
    let handle = native(&field);
    let mut window = RECT::default();
    let _ = unsafe { GetWindowRect(handle, &mut window) };
    say(format!("its window {window:?}"));
    let before = unsafe { scroll.CurrentVerticalScrollPercent() };
    app.wheel(&field, 1);
    pause(300);
    let _ = unsafe { GetWindowRect(handle, &mut window) };
    say(format!(
        "wheel over the field: {before:?} -> {:?}; field {:?}, its window {window:?}",
        unsafe { scroll.CurrentVerticalScrollPercent() },
        field.place()
    ));
    app.shot("trial-scrolled-1");
    app.focus(&field);
    app.wait_for_focus("field.text");
    // Until the field is half under the edge, then until it is away.
    for (n, percent) in [(2, 60.0), (3, 70.0), (4, 80.0), (5, 0.0)] {
        let _ = unsafe { scroll.SetScrollPercent(-1.0, percent) };
        app.settled();
        let _ = unsafe { GetWindowRect(handle, &mut window) };
        say(format!(
            "{percent}%: field {:?} offscreen {} window {window:?}",
            field.place(),
            field.is_offscreen()
        ));
        app.shot(&format!("trial-scrolled-{n}"));
    }
    app.write("Z");
    pause(300);
    say(format!(
        "typed while it is away: offscreen {} value {:?}",
        field.is_offscreen(),
        field.value()
    ));
    app.close();
}
impl Found {
    fn pattern_or_none(&self) -> IUIAutomationScrollItemPattern {
        match unsafe { self.0.GetCurrentPatternAs(UIA_ScrollItemPatternId) } {
            Ok(pattern) => pattern,
            Err(error) => {
                say(format!("a field has no ScrollItem: {error}"));
                let _ = unsafe { self.0.SetFocus() };
                let other = self.0.clone();
                let automation: IUIAutomation =
                    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                        .unwrap();
                let walker = unsafe { automation.ControlViewWalker() }.unwrap();
                let next = unsafe { walker.GetParentElement(&other) }.unwrap();
                let all = unsafe { automation.CreateTrueCondition() }.unwrap();
                let found = unsafe { next.FindAll(TreeScope_Children, &all) }.unwrap();
                for i in 0..unsafe { found.Length() }.unwrap() {
                    let e = unsafe { found.GetElement(i) }.unwrap();
                    if unsafe { e.CurrentAutomationId() }.unwrap_or_default() == "progress.none" {
                        return unsafe { e.GetCurrentPatternAs(UIA_ScrollItemPatternId) }.unwrap();
                    }
                }
                panic!("nothing to scroll with")
            }
        }
    }
}

#[test]
#[ignore = "needs a desktop"]
fn trial_many_rows() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    for rows in ["300", "1000", "5000"] {
        let (app, file) = logged(&desktop, &format!("rows{rows}"), Some(rows));
        let start = Instant::now();
        let check = app.by_id("live.check");
        for _ in 0..10 {
            check.toggle();
            app.client();
        }
        say(format!(
            "{rows} rows: ten events and drawings in {:?}",
            start.elapsed()
        ));
        say(format!("{rows} rows: {:?}", resources(app.process())));
        app.focus(&app.by_id("live.page.0"));
        let start = Instant::now();
        for _ in 0..10 {
            app.press(VK_DOWN);
        }
        app.wait_for_focus("live.page.10");
        say(format!("{rows} rows: ten arrows in {:?}", start.elapsed()));
        app.close();
        show_log(rows, &file);
    }
    let _ = w!("");
}

#[test]
#[ignore = "needs a desktop"]
fn trial_scales_and_names() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    for percent in [125, 175] {
        screen.set_scale(percent);
        let (app, _) = logged(&desktop, "scales", None);
        app.shot(&format!("trial-gallery-{percent}"));
        app.close();
        let app = desktop.start(&["--lang", "it"]);
        let _ = unsafe { SetWindowPos(app.handle(), None, 0, 0, 10, 10, SWP_NOZORDER) };
        app.shot(&format!("trial-home-it-least-{percent}"));
        app.close();
    }
    screen.set_scale(100);
}
