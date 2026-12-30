//! Pictures of every screen, for people to look at. They also fail when a screen cannot be
//! reached.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, texts};
use pdfapp_windows::ui::palette::{Color, LIGHT};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColor};
use windows::Win32::UI::Accessibility::UIA_ListItemControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::edit_shots::walk_editor;
use crate::harness::{App, Desktop, screen_shot, wait};
use crate::input::move_to;
use crate::narrator::Narrator;
use crate::page_shots::walk_pages;
use crate::samples::*;
use crate::screen::{CONTRAST_THEMES, HighContrast, Screen, TextSize, Theme};

struct Documents {
    folder: Folder,
    all: Vec<PathBuf>,
}

fn documents() -> Documents {
    let folder = Folder::new();
    let all = vec![
        folder.add("Lease agreement.pdf", &lease(12)),
        folder.add("Annual report.pdf", &report(48)),
        folder.add("Workshop slides.pdf", &slides(24)),
        folder.locked("Payslips 2026.pdf", "secret"),
        folder.add("IMG_2041.png", &photo(600, 400)),
    ];
    Documents { folder, all }
}

fn open<'a>(desktop: &'a Desktop, lang: Lang, files: &[PathBuf]) -> App<'a> {
    let files = files.iter().map(|file| file.clone().into_os_string());
    let args = ["--lang".into(), lang.code().into()]
        .into_iter()
        .chain(files);
    let app = desktop.open(args.collect());
    if app.look("desk.files").is_some() {
        app.by_id("desk.files");
    }
    app
}

/// The pages are drawn and nothing is on its way.
fn pages_drawn(app: &App, count: usize) {
    let files = app.wait_files(count);
    wait("what is known of the files", || {
        files
            .iter()
            .all(|file| file.name().contains(','))
            .then_some(())
    });
    app.settled();
}

/// A walk through the screens with the name of how they look.
fn walk(desktop: &Desktop, lang: Lang, look: &str, prepare: impl Fn(&App)) {
    let text = |key| texts::get(lang, key);
    let shot = |app: &App, name: &str| app.shot(&format!("{name}-{look}-{}", lang.code()));
    let documents = documents();

    let app = open(desktop, lang, &documents.all);
    prepare(&app);
    pages_drawn(&app, 5);
    let files = app.files();
    app.click(&files[1]);
    shot(&app, "files");
    // What is used with the mouse has the keyboard, and gives it to the first option.
    app.click(&app.by_id("tool.merge"));
    app.wait_for_focus("option.new-password");
    shot(&app, "merge");
    app.use_it("notes.unlock");
    app.wait_for_focus("dialog.password");
    app.write("wrong");
    app.press(VK_RETURN);
    app.wait_name("dialog.problem", text("error.wrong-password"));
    shot(&app, "password");
    app.press(VK_ESCAPE);
    app.press(VK_F1);
    app.by_id("dialog.title");
    shot(&app, "shortcuts");
    app.close();

    let odd = [
        documents.folder.add("Contratto firmato.pdf", &signed()),
        documents.folder.add("Old lease.pdf", &damaged()),
        documents.folder.add("Scan broken.pdf", b"nothing"),
    ];
    let app = open(desktop, lang, &odd);
    prepare(&app);
    pages_drawn(&app, 3);
    app.use_it("tool.split");
    app.by_id("option.mode.every").select();
    app.by_id("option.every");
    shot(&app, "marks");
    app.use_it("start");
    app.by_id("result.detail");
    app.by_id("problem.0.title");
    pages_drawn(&app, 4);
    shot(&app, "result");
    app.close();

    let app = open(
        desktop,
        lang,
        &[documents.folder.add("Catalogue scans.pdf", &bulky())],
    );
    prepare(&app);
    pages_drawn(&app, 1);
    app.use_it("tool.compress");
    app.use_it("start");
    app.by_id("result.saving");
    pages_drawn(&app, 1);
    shot(&app, "compressed");
    app.close();

    let app = open(desktop, lang, &[]);
    prepare(&app);
    shot(&app, "home");
    app.use_it("tool.images-to-pdf");
    app.by_id("start");
    shot(&app, "images");
    app.close();

    let open_as_here = |files: &[PathBuf]| {
        let app = open(desktop, lang, files);
        prepare(&app);
        app
    };
    walk_pages(lang, &documents.folder, open_as_here, shot);
    walk_editor(lang, &documents.folder, open_as_here, shot);
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_in_every_language_and_theme() {
    let desktop = Desktop::take();
    for name in ["light", "dark"] {
        let theme = Theme::named(name);
        for lang in Lang::ALL {
            walk(&desktop, *lang, name, |_| {});
        }
        drop(theme);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_in_the_smallest_window() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    walk(&desktop, Lang::It, "small-light", |app| app.make_smallest());
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_with_larger_texts() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::dark();
    let _larger = TextSize::percent(175);
    walk(&desktop, Lang::It, "text175-dark", |_| {});
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_at_a_larger_scale() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let _theme = Theme::light();
    screen.set_scale(150);
    walk(&desktop, Lang::En, "scale150-light", |_| {});
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn every_screen_in_high_contrast() {
    let desktop = Desktop::take();
    let contrast = HighContrast::on();
    walk(&desktop, Lang::En, "contrast", |_| {});
    drop(contrast);
}

/// Two of the fullest screens, for the looks that have no walk of their own.
fn glance(desktop: &Desktop, lang: Lang, look: &str, prepare: impl Fn(&App)) {
    let documents = documents();
    let app = open(desktop, lang, &documents.all[..4]);
    prepare(&app);
    pages_drawn(&app, 4);
    app.use_it("tool.split");
    app.by_id("option.mode.every").select();
    app.by_id("option.every").set_value("0");
    app.by_id("option.every.problem");
    app.shot(&format!("problem-{look}-{}", lang.code()));
    app.close();
    let app = open(desktop, lang, &documents.all[..1]);
    prepare(&app);
    app.wait_files(1);
    app.use_it("tool.organize");
    app.by_id("desk.pages");
    app.press(VK_RIGHT);
    app.by_id("pages.do.rotate-left");
    app.shot(&format!("organize-{look}-{}", lang.code()));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn two_screens_with_the_largest_texts_and_the_other_scales() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    let _theme = Theme::light();
    for percent in [125, 225] {
        let larger = TextSize::percent(percent);
        glance(&desktop, Lang::It, &format!("text{percent}"), |_| {});
        drop(larger);
    }
    let larger = TextSize::percent(225);
    glance(&desktop, Lang::It, "text225-small", |app| {
        app.make_smallest()
    });
    drop(larger);
    for percent in [125, 175] {
        screen.set_scale(percent);
        glance(&desktop, Lang::En, &format!("scale{percent}"), |_| {});
    }
    screen.set_scale(100);
}

fn system_window() -> Color {
    let [red, green, blue, _] = unsafe { GetSysColor(COLOR_WINDOW) }.to_le_bytes();
    Color { red, green, blue }
}

/// The person goes from one contrast theme to another while the app is open.
#[test]
#[ignore = "needs a desktop"]
fn the_contrast_themes_of_windows_while_the_window_is_open() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let documents = documents();
    let app = open(&desktop, Lang::En, &documents.all[..1]);
    app.wait_files(1);
    app.use_it("tool.split");
    app.by_id("desk.pages");
    app.by_id("option.ranges").set_value("1-2, 3-5, 99");
    app.by_id("option.ranges.problem");
    app.focus(&app.by_id("option.mode.ranges"));
    let shows = |color: Color| {
        let is_it = || (app.client().near_corner(4, 4, false) == color).then_some(());
        wait(&format!("a desk of {color:?}"), is_it);
    };
    shows(LIGHT.desk);
    let contrast = HighContrast::on();
    for theme in CONTRAST_THEMES {
        // Windows is still putting its own theme in place for a while, and takes these colours
        // away: then once more.
        wait(&format!("the theme {}", theme.name), || {
            let color = theme.apply();
            let is_shown = || {
                let desk = app.client().near_corner(4, 4, false);
                (system_window() == color && desk == color).then_some(())
            };
            is_shown()?;
            app.shot(&format!("contrast-{}", theme.name));
            is_shown()
        });
    }
    drop(contrast);
    shows(LIGHT.desk);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_password_that_is_shown_and_one_that_is_skipped() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let folder = Folder::new();
    let files =
        ["Payslips 2025.pdf", "Payslips 2026.pdf"].map(|name| folder.locked(name, "secret"));
    let app = open(&desktop, Lang::It, &files);
    pages_drawn(&app, 2);
    app.use_it("tool.compress");
    app.use_it("start");
    app.wait_for_focus("dialog.password");
    app.write("a password");
    app.click(&app.by_id("dialog.show"));
    app.wait_name("dialog.show", texts::get(Lang::It, "app.password.hide"));
    app.shot("password-shown-two-light-it");
    app.use_it("dialog.skip");
    app.wait_gone("dialog.skip");
    app.by_id("dialog.password");
    app.press(VK_ESCAPE);
    app.wait_gone("dialog");
    app.by_id("start");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn menus_tips_and_what_is_about_the_app() {
    let desktop = Desktop::take();
    let documents = documents();
    for name in ["light", "dark"] {
        let theme = Theme::named(name);
        let app = open(&desktop, Lang::En, &documents.all[..3]);
        pages_drawn(&app, 3);
        let files = app.files();
        app.click_right(&files[1]);
        app.shot_popup("#32768", &format!("file-menu-{name}"));
        app.press(VK_ESCAPE);
        app.press(VK_F10);
        app.shot_popup("#32768", &format!("main-menu-{name}"));
        app.pick(&texts::format(Lang::En, "app.menu.about", &["pdfapp"]));
        app.by_id("about.version");
        app.shot(&format!("about-{name}"));
        app.press(VK_ESCAPE);
        app.wait_gone("dialog");
        app.press(VK_F1);
        app.by_id("shortcuts").scroll_to_percent(100.0);
        app.shot(&format!("shortcuts-end-{name}"));
        app.press(VK_ESCAPE);
        app.wait_gone("dialog");
        app.point_at(&app.by_id("desk.add"));
        app.shot_popup("tooltips_class32", &format!("tip-{name}"));
        app.close();
        drop(theme);
    }
}

const TIP: &str = "tooltips_class32";

fn place(window: HWND) -> RECT {
    let mut place = RECT::default();
    unsafe { GetWindowRect(window, &mut place) }.unwrap();
    place
}

fn meet(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Who does not use the mouse has the same words, beside what has the keyboard and over nothing that
/// can be used.
#[test]
#[ignore = "needs a desktop"]
fn the_words_beside_the_keyboard() {
    let desktop = Desktop::take();
    let documents = documents();
    for name in ["light", "dark"] {
        let theme = Theme::named(name);
        let app = open(&desktop, Lang::En, &documents.all[..1]);
        pages_drawn(&app, 1);
        let narrator = Narrator::of(&app, "spoken-tip");
        // The pointer lies on something with words of its own, and is not being used.
        app.point_at(&app.by_id("desk.add"));
        narrator.press_with(&[VK_CONTROL], VK_F);
        narrator.write("p");
        app.wait_gone("group.0");
        let rows = app.inside("tools.list", UIA_ListItemControlTypeId);
        let rows: Vec<RECT> = rows.iter().map(|row| row.place()).collect();
        assert!(rows.len() > 2);
        narrator.press(VK_DOWN);
        narrator.press(VK_DOWN);
        let focused = app.focused().unwrap();
        let on_it = |tip: HWND| (text_of(tip) == focused.help()).then_some(tip);
        let tip = wait("the words of the tool", || {
            app.window_of_class(TIP).and_then(on_it)
        });
        app.shot_popup(TIP, &format!("tip-keyboard-{name}"));
        screen_shot(&format!("tip-keyboard-on-screen-{name}"));
        let at = place(tip);
        for row in &rows {
            assert!(!meet(*row, at), "{row:?} is under {at:?}");
        }
        let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        assert!(at.left >= 0 && at.right <= screen, "{at:?}");
        let gone = || app.window_of_class(TIP).is_none().then_some(());
        let before_its_time = |what: &str| {
            let start = Instant::now();
            wait(&format!("the words to go with {what}"), gone);
            // By themselves they stay for five seconds.
            assert!(start.elapsed() < Duration::from_secs(2), "{what}");
        };
        // The mouse goes through it: the window hears of it, and it is used now.
        move_to((at.left + at.right) / 2, (at.top + at.bottom) / 2);
        before_its_time("the mouse");

        // Escape is only for the words, and then for the search.
        app.press(VK_UP);
        wait("the words again", || app.window_of_class(TIP));
        app.press(VK_ESCAPE);
        before_its_time("Escape");
        assert_eq!(app.by_id("search").value(), "p");
        app.press(VK_ESCAPE);
        app.by_id("group.0");

        // They do not stay behind when the window moves, or when a button of the mouse goes down.
        for moves in [true, false] {
            app.press_with(&[VK_CONTROL], VK_F);
            app.press(VK_DOWN);
            wait("the words again", || app.window_of_class(TIP));
            if moves {
                let now = place(app.window);
                let how = SWP_NOSIZE | SWP_NOZORDER;
                unsafe { SetWindowPos(app.window, None, now.left + 9, now.top + 9, 0, 0, how) }
                    .unwrap();
            } else {
                app.click(&app.by_id("desk.title"));
            }
            wait("the words to go", gone);
        }
        let said = narrator.lines();
        assert!(
            !said.iter().any(|line| line.ends_with("(tip)")),
            "{said:#?}"
        );
        drop(narrator);
        app.close();
        drop(theme);
    }
}

fn text_of(window: HWND) -> String {
    let mut letters = [0u16; 512];
    let place = LPARAM(letters.as_mut_ptr() as isize);
    let size = WPARAM(letters.len());
    let length = unsafe { SendMessageW(window, WM_GETTEXT, Some(size), Some(place)) }.0;
    String::from_utf16_lossy(&letters[..length as usize])
}

/// The window has just opened, on a machine that has too much to do: the first click is not lost.
#[test]
#[ignore = "needs a desktop"]
fn the_first_click_on_a_new_window() {
    let desktop = Desktop::take();
    let mut screen = Screen::large();
    screen.set_scale(150);
    let folder = Folder::new();
    let report = folder.add("Quarterly report.pdf", &report(14));
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let cores = std::thread::available_parallelism().map_or(4, |cores| cores.get());
        for _ in 0..cores * 2 {
            scope.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            for _ in 0..12 {
                let app = open(&desktop, Lang::En, std::slice::from_ref(&report));
                app.click_away("tool.organize");
                app.close();
            }
        }));
        is_over.store(true, Ordering::Relaxed);
        result.unwrap();
    });
    screen.set_scale(100);
}
