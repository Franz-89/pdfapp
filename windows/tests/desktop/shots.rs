//! Pictures of every screen, for people to look at. They also fail when a screen cannot be
//! reached.

use std::path::PathBuf;

use pdfapp_core::{Lang, texts};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::harness::{App, Desktop, wait};
use crate::page_shots::walk_pages;
use crate::samples::*;
use crate::screen::{HighContrast, Screen, TextSize, Theme};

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
