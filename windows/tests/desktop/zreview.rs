//! Trials of the review: they say what they see.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, ToolId, texts};
use pdfapp_testkit::{labels, rotations};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, WA_ACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
};

use crate::found::Found;
use crate::harness::{App, Desktop, wait};
use crate::input::{HeldButton, key, move_to, send};
use crate::outside::drop_files;
use crate::samples::{Folder, damaged, photo, report_of};
use crate::tools::{args, run, with_tool};

const GRID: &str = "desk.pages";
const MOVE: [VIRTUAL_KEY; 2] = [VK_MENU, VK_SHIFT];
const CTRL: [VIRTUAL_KEY; 1] = [VK_CONTROL];

fn pages(app: &App) -> Vec<Found> {
    app.inside(GRID, UIA_ListItemControlTypeId)
}
fn names(app: &App) -> Vec<String> {
    if app.look(GRID).is_none() {
        return Vec::new();
    }
    pages(app).iter().map(Found::name).collect()
}
fn chosen(app: &App) -> Vec<usize> {
    let all = pages(app);
    let all = all
        .iter()
        .enumerate()
        .filter(|(_, page)| page.is_selected());
    all.map(|(at, _)| at).collect()
}
fn organize<'a>(desktop: &'a Desktop, files: &[PathBuf]) -> App<'a> {
    let app = desktop.open(args(files));
    app.wait_files(files.len());
    app.click_away("tool.organize");
    wait("the pages", || app.look(GRID));
    app
}
fn come_back(app: &App) {
    let active = WPARAM(WA_ACTIVE as usize);
    unsafe { SendMessageW(app.window, WM_ACTIVATE, Some(active), Some(LPARAM(0))) };
}
fn middle(place: RECT) -> (i32, i32) {
    (
        (place.left + place.right) / 2,
        (place.top + place.bottom) / 2,
    )
}

/// Without waiting for ever: whether it became so.
fn becomes(mut is_so: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        if is_so() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
}

/// The file, the page in it, the label in the result, the rotation, its own number.
type P = (String, u32, String, u16, u32);

fn said(model: &[P]) -> Vec<String> {
    let is_mixed = model.iter().any(|p| p.0 != model[0].0);
    let one = |(at, p): (usize, &P)| {
        let mut words = vec![texts::format(
            Lang::En,
            "app.pages.label",
            &[&(at + 1).to_string()],
        )];
        if is_mixed {
            let own = (p.1 + 1).to_string();
            words.push(texts::format(Lang::En, "app.pages.origin", &[&own, &p.0]));
        } else if p.1 as usize != at {
            words.push(texts::format(
                Lang::En,
                "app.pages.was",
                &[&(p.1 + 1).to_string()],
            ));
        }
        if p.3 != 0 {
            words.push(texts::format(
                Lang::En,
                "app.pages.turned",
                &[&p.3.to_string()],
            ));
        }
        words.join(", ")
    };
    model.iter().enumerate().map(one).collect()
}

fn moved(all: &[P], which: &[usize], to: usize) -> Vec<P> {
    let part = |range: std::ops::Range<usize>| -> Vec<P> {
        range
            .filter(|at| !which.contains(at))
            .map(|at| all[at].clone())
            .collect()
    };
    let to = to.min(all.len());
    let mut new = part(0..to);
    new.extend(which.iter().map(|&at| all[at].clone()));
    new.extend(part(to..all.len()));
    new
}

#[test]
#[ignore = "needs a desktop"]
fn a_random_mix_is_saved_as_it_is_seen() {
    let desktop = Desktop::take();
    for seed in [3u64, 11, 29] {
        let folder = Folder::new();
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let app = organize(&desktop, &[folder.named("a.pdf", 7)]);
        app.fill_screen();
        let first: Vec<P> = (0..7)
            .map(|p| ("a.pdf".into(), p, format!("a{}", p + 1), 0, p))
            .collect();
        let mut next = 7;
        let mut model = first.clone();
        let (mut past, mut future): (Vec<Vec<P>>, Vec<Vec<P>>) = (Vec::new(), Vec::new());
        let mut trail = String::new();
        for step in 0..22 {
            let sel = if model.is_empty() {
                Vec::new()
            } else {
                chosen(&app)
            };
            let mut new = model.clone();
            let mut edited = true;
            let what = r.below(13);
            trail.push_str(&format!(" {what}"));
            match what {
                0..=2 if !model.is_empty() => {
                    edited = false;
                    let on = pages(&app).remove(r.below(model.len()));
                    on.scroll_into_view();
                    app.click(&on);
                    if r.below(2) == 0 {
                        app.press_with_shift(VK_RIGHT);
                    }
                }
                3 => {
                    app.press_with(&CTRL, VK_R);
                    sel.iter()
                        .for_each(|&at| new[at].3 = (new[at].3 + 90) % 360);
                }
                4 if !sel.is_empty() => {
                    app.press_with(&CTRL, VK_D);
                    let copies: Vec<P> = sel
                        .iter()
                        .map(|&at| {
                            next += 1;
                            P::from((
                                model[at].0.clone(),
                                model[at].1,
                                model[at].2.clone(),
                                model[at].3,
                                next,
                            ))
                        })
                        .collect();
                    let to = sel.last().unwrap() + 1;
                    new.splice(to..to, copies);
                }
                5 => {
                    app.press(VK_DELETE);
                    let mut at = 0;
                    new.retain(|_| {
                        at += 1;
                        !sel.contains(&(at - 1))
                    });
                }
                6 if !sel.is_empty() => {
                    let later = r.below(2) == 0;
                    app.press_with(&MOVE, if later { VK_RIGHT } else { VK_LEFT });
                    let to = if later {
                        (sel.last().unwrap() + 2).min(model.len())
                    } else {
                        sel[0].saturating_sub(1)
                    };
                    new = moved(&model, &sel, to);
                }
                7 | 8 if !model.is_empty() => {
                    let all = pages(&app);
                    let seen: Vec<usize> = (0..all.len())
                        .filter(|&at| !all[at].is_offscreen() && all[at].height() > 150)
                        .collect();
                    let (from, to) = (seen[r.below(seen.len())], seen[r.below(seen.len())]);
                    let after = r.below(2) == 0;
                    let moving = if sel.contains(&from) {
                        sel.clone()
                    } else {
                        vec![from]
                    };
                    app.drag(&all[from], &all[to], if after { 0.9 } else { 0.1 }, || {});
                    new = moved(&model, &moving, to + usize::from(after));
                }
                9 | 10 if model.len() < 24 => {
                    let kind = r.below(4);
                    let name = format!(
                        "{}{step}.{}",
                        ["b", "l", "d", "p"][kind],
                        ["pdf", "pdf", "pdf", "png"][kind]
                    );
                    let (file, count) = match kind {
                        0 => (folder.named(&name, 2), 2),
                        1 => (folder.locked(&name, "secret"), 2),
                        2 => (folder.add(&name, &damaged()), 2),
                        _ => (folder.add(&name, &photo(60, 40)), 1),
                    };
                    app.start_again(&[&file]);
                    if kind == 1 {
                        app.wait_for_focus("dialog.password");
                        app.write("secret");
                        app.press(VK_RETURN);
                    }
                    for p in 0..count {
                        next += 1;
                        let label = match kind {
                            0 => format!("b{step}{}", p + 1),
                            1 | 2 => (p + 1).to_string(),
                            _ => String::new(),
                        };
                        new.push((name.clone(), p, label, 0, next));
                    }
                }
                11 => {
                    edited = false;
                    app.press_with(&CTRL, VK_Z);
                    if let Some(old) = past.pop() {
                        future.push(std::mem::replace(&mut model, old));
                    }
                }
                12 if r.below(2) == 0 => {
                    edited = false;
                    app.press_with(&CTRL, VK_Y);
                    if let Some(old) = future.pop() {
                        past.push(std::mem::replace(&mut model, old));
                    }
                }
                _ => edited = false,
            }
            if edited && new != model {
                past.push(std::mem::replace(&mut model, new));
                future.clear();
            }
            let expected = said(&model);
            if !becomes(|| names(&app) == expected) {
                app.shot(&format!("zz-random-{seed}"));
                panic!(
                    "Z1 seed {seed} step {step}{trail}: {:?} and not {expected:?}",
                    names(&app)
                );
            }
        }
        if model.is_empty() || !app.by_id("start").is_enabled() {
            println!("Z1 seed {seed}{trail}: nothing to save");
        } else {
            let made = run(&app, &folder);
            // What a damaged or a locked file has is drawn, and its label is its text.
            let found: Vec<(String, i32)> = labels(&made[0], None)
                .into_iter()
                .zip(rotations(&made[0], None))
                .collect();
            let is_same = found.len() == model.len()
                && found.iter().zip(&model).all(|(a, p)| {
                    a.1 == i32::from(p.3) && (a.0 == p.2 || !p.0.starts_with(['a', 'b']))
                });
            println!(
                "Z1 seed {seed}{trail}: {} pages saved, same {is_same}",
                found.len()
            );
            if !is_same {
                println!("Z1 {found:?}\nZ1 {model:?}");
            }
            assert!(is_same);
        }
        app.close();
    }
}

fn memory(app: &App, when: &str) {
    let script = format!(
        "$p=Get-Process -Id {}; '{{0}} MB private, {{1}} MB working, {{2}} handles' -f [int]($p.PrivateMemorySize64/1MB),[int]($p.WorkingSet64/1MB),$p.HandleCount; Get-Process pdfapp-worker -ErrorAction SilentlyContinue | % {{ 'worker {{0}} MB' -f [int]($_.PrivateMemorySize64/1MB) }}",
        app.process()
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    println!(
        "Z2 {when}: {}",
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace("\r\n", "; ")
    );
}

#[test]
#[ignore = "needs a desktop"]
fn five_thousand_pages() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("large.pdf", &report_of(5000));
    let start = Instant::now();
    let app = organize(&desktop, &[file]);
    println!("Z2 opened in {:?}", start.elapsed());
    memory(&app, "at the start");
    let time = |what: &str, act: &dyn Fn()| {
        let start = Instant::now();
        act();
        println!("Z2 {what}: {:?}", start.elapsed());
    };
    time("all of them found", &|| assert_eq!(pages(&app).len(), 5000));
    time("all with their names", &|| {
        assert_eq!(names(&app).len(), 5000)
    });
    time("the end", &|| {
        app.press(VK_END);
        app.wait_for_focus("desk.pages/4999");
    });
    time("all selected", &|| {
        app.press_with(&CTRL, VK_A);
        app.wait_name("pages.count", "5,000 of 5,000 pages selected");
    });
    time("the selection asked", &|| {
        println!("Z2 {} selected", app.by_id(GRID).selected_count())
    });
    time("all turned", &|| {
        app.press_with(&CTRL, VK_R);
        assert!(becomes(|| app
            .focused()
            .is_some_and(|page| page.name().contains("90"))));
    });
    for turn in 1..=3 {
        let grid = app.by_id(GRID);
        let start = Instant::now();
        for step in (0..=150).chain((0..150).rev()) {
            grid.scroll_to_percent(f64::from(step) / 1.5);
            app.draw_now();
            std::thread::sleep(Duration::from_millis(25));
        }
        println!("Z2 down and up in {:?}", start.elapsed());
        memory(&app, &format!("after {turn} times down and up"));
    }
    app.lose_device();
    app.settled();
    app.shot("zz-after-device");
    memory(&app, "after another device");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_file_that_another_program_keeps_for_itself() {
    use std::os::windows::fs::OpenOptionsExt;
    let desktop = Desktop::take();
    let folder = Folder::new();
    let file = folder.add("kept.pdf", &report_of(300));
    let app = organize(&desktop, std::slice::from_ref(&file));
    app.settled();
    let bad = |app: &App| {
        let all = names(app);
        all.iter()
            .filter(|name| name.contains("no preview"))
            .count()
    };
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file);
    println!("Z3 locked: {:?}", lock.as_ref().map(|_| ()));
    app.press(VK_END);
    app.wait_for_focus("desk.pages/299");
    std::thread::sleep(Duration::from_secs(3));
    println!("Z3 while locked, without preview: {}", bad(&app));
    app.shot("zz-locked");
    drop(lock);
    come_back(&app);
    std::thread::sleep(Duration::from_secs(3));
    app.press(VK_HOME);
    app.press(VK_END);
    std::thread::sleep(Duration::from_secs(3));
    println!("Z3 released, without preview: {}", bad(&app));
    app.shot("zz-released");
    // Gone, and nobody has come back to the window.
    std::fs::remove_file(&file).unwrap();
    app.press(VK_DELETE);
    std::thread::sleep(Duration::from_millis(500));
    println!(
        "Z3 gone, {} pages, start {}",
        names(&app).len(),
        app.by_id("start").is_enabled()
    );
    app.use_it("start");
    std::thread::sleep(Duration::from_secs(4));
    println!(
        "Z3 started: {:?}",
        app.look("page.title").map(|title| title.name())
    );
    app.shot("zz-gone-and-started");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_drag_that_does_not_end_well() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 12)]);
    wait("the pages", || (pages(&app).len() == 12).then_some(()));
    let before = names(&app);
    app.drag(&pages(&app)[0], &pages(&app)[2], 0.9, || {
        unsafe { SendMessageW(app.window, WM_CAPTURECHANGED, None, None) };
    });
    app.settled();
    println!("Z4 capture lost: moved {}", names(&app) != before);
    // Escape before moving at all.
    let from = middle(pages(&app)[1].place());
    app.point_at(&pages(&app)[1]);
    {
        let _held = HeldButton::press();
        app.settled();
        app.press(VK_ESCAPE);
        move_to(from.0 + 250, from.1 + 10);
        move_to(from.0 + 260, from.1 + 10);
    }
    app.settled();
    println!(
        "Z4 Escape at the start: moved {}, still here {}",
        names(&app) != before,
        app.look(GRID).is_some()
    );
    // Left on the panel, and out of the window.
    app.drag(&pages(&app)[0], &app.by_id("start"), 0.5, || {});
    app.settled();
    println!(
        "Z4 left on the button of the panel: {:?}",
        &names(&app)[..6]
    );
    app.press_with(&CTRL, VK_Z);
    assert!(becomes(|| names(&app) == before));
    // Another program takes the front in the middle.
    app.drag(&pages(&app)[0], &pages(&app)[2], 0.9, || {
        send(&[key(VK_LWIN, 0, false), key(VK_LWIN, 0, true)]);
        std::thread::sleep(Duration::from_millis(1500));
    });
    app.come_to_front();
    app.settled();
    println!(
        "Z4 the Start menu in the middle: moved {}",
        names(&app) != before
    );
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn files_left_among_pages_that_scroll() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 12)]);
    wait("the pages", || (pages(&app).len() == 12).then_some(()));
    let place = pages(&app)[3].place();
    let other = [
        folder.add("p.png", &photo(60, 40)),
        folder.named("b.pdf", 2),
        folder.torn("t.pdf"),
    ];
    drop_files(
        &other,
        (place.right - 6, (place.top + place.bottom) / 2),
        || {},
    );
    println!("Z5 {}", becomes(|| pages(&app).len() == 18));
    println!("Z5 {:?}", names(&app));
    let made = run(&app, &folder);
    println!(
        "Z5 {:?} {:?}",
        labels(&made[0], None),
        rotations(&made[0], None)
    );
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_click_beside_the_pages() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = with_tool(&desktop, &[folder.named("a.pdf", 6)], ToolId::Split);
    let ranges = app.by_id("option.ranges");
    ranges.set_value("1-2, 3-5");
    assert!(becomes(|| pages(&app)
        .iter()
        .filter(|page| page.is_selected())
        .count()
        == 5));
    let last = pages(&app)[5].place();
    app.come_to_front();
    move_to(last.right + 60, last.bottom - 20);
    drop(HeldButton::press());
    std::thread::sleep(Duration::from_millis(700));
    println!("Z6 after a click beside: {:?}", ranges.value());
    app.press_with(&CTRL, VK_Z);
    std::thread::sleep(Duration::from_millis(700));
    println!(
        "Z6 after Ctrl+Z: the pages are there {}, {:?}",
        app.look(GRID).is_some(),
        app.look("desk.title").map(|title| title.name())
    );
    app.shot("zz-beside");
    app.close();
}

/// The last: it opens another program.
#[test]
#[ignore = "needs a desktop"]
fn zz_enter_on_a_page() {
    let desktop = Desktop::take();
    let folder = Folder::new();
    let app = organize(&desktop, &[folder.named("a.pdf", 4)]);
    app.wait_for_focus("desk.pages/0");
    let front = || unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    for at in [0, 2, 3, 1] {
        app.focus(&pages(&app)[at]);
        std::thread::sleep(Duration::from_millis(900));
        app.press(VK_RETURN);
        std::thread::sleep(Duration::from_secs(if at == 1 { 9 } else { 2 }));
        println!(
            "Z7 Enter on page {}: still in front {}, toast {:?}",
            at + 1,
            front() == app.window,
            app.look("desk.toast").map(|toast| toast.name())
        );
    }
    let list = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Process | ? MainWindowTitle | % { $_.ProcessName + ': ' + $_.MainWindowTitle }",
        ])
        .output()
        .unwrap();
    println!(
        "Z7 windows: {}",
        String::from_utf8_lossy(&list.stdout).replace("\r\n", " | ")
    );
    let _ = Path::new("");
}
