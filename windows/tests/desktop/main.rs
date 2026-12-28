//! Starts the real app and uses it as a person and as a screen reader would. Only on Windows,
//! with a desktop that nobody is using:
//!
//! `cargo test -p pdfapp-windows --test desktop -- --ignored`
//!
//! The tests change the theme and the scale of the screen, and put them back. They leave
//! pictures of the window in `target/tmp/windows-app`.
#![cfg(windows)]

mod ears;
mod found;
mod harness;
mod image;
mod input;
mod life;
mod outside;
mod samples;
mod screen;
mod shots;
mod tools;

use std::time::Instant;

use pdfapp_core::{Lang, texts};
use pdfapp_windows::ui::palette::{Color, DARK, LIGHT};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use ears::Heard;
use harness::{App, Desktop, wait};
use screen::{HighContrast, Screen, Theme};

fn text(lang: Lang, key: &str) -> &'static str {
    texts::get(lang, key)
}

#[test]
#[ignore = "needs a desktop"]
fn the_empty_window_in_every_language() {
    let desktop = Desktop::take();
    for name in ["light", "dark"] {
        let theme = Theme::named(name);
        for lang in Lang::ALL {
            let app = desktop.start(&["--lang", lang.code()]);
            let title = app.find(UIA_TextControlTypeId, text(*lang, "app.empty.any"));
            assert_eq!(title.heading_level(), HeadingLevel1.0);
            app.find(UIA_TextControlTypeId, text(*lang, "app.empty.detail"));
            app.find(
                UIA_ButtonControlTypeId,
                text(*lang, "app.action.choose-files"),
            );
            app.find(UIA_EditControlTypeId, text(*lang, "app.search"));
            app.find(UIA_ListControlTypeId, text(*lang, "app.tools"));
            app.shot(&format!("home-{name}-{}", lang.code()));
            app.close();
        }
        drop(theme);
    }
}

#[test]
#[ignore = "needs a desktop"]
fn a_screen_reader_finds_everything_once_and_in_order() {
    let desktop = Desktop::take();
    let app = desktop.start(&["--lang", "en"]);
    app.find(UIA_EditControlTypeId, text(Lang::En, "app.search"));
    let tree = app.tree();
    let of_ours: Vec<&str> = tree
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.starts_with('-'))
        .collect();
    let first = [
        "desk",
        "desk.menu",
        "desk.title",
        "desk.detail",
        "desk.choose",
    ];
    assert_eq!(of_ours[..5], first, "{tree:#?}");
    let then = [
        "panel",
        "search",
        "tools",
        "tools.list",
        "group.0",
        "tool.merge",
    ];
    assert_eq!(of_ours[5..11], then, "{tree:#?}");
    let once: std::collections::HashSet<&&str> = of_ours.iter().collect();
    assert_eq!(once.len(), of_ours.len(), "{tree:#?}");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn tab_goes_from_the_desk_to_the_search_and_back() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let app = desktop.start(&["--lang", "en"]);
    for expected in ["desk.menu", "desk.choose", "search", "tool.merge"] {
        app.press(VK_TAB);
        app.wait_for_focus(expected);
        app.shot(&format!("focus-{expected}"));
    }
    app.press(VK_TAB);
    app.wait_for_focus("desk.menu");
    app.press_with_shift(VK_TAB);
    app.wait_for_focus("tool.merge");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_search_field_takes_accents() {
    const TYPED: &str = "Perché così? àèìòù ÀÈ ñ ç €";
    let desktop = Desktop::take();
    let _theme = Theme::dark();
    let app = desktop.start(&["--lang", "it"]);
    let field = app.find(UIA_EditControlTypeId, text(Lang::It, "app.search"));
    app.focus(&field);
    app.wait_for_focus("search");
    app.write(TYPED);
    wait("the typed text", || (field.value() == TYPED).then_some(()));
    app.shot("typed");
    app.press(VK_APPS);
    app.shot_popup("#32768", "field-menu");
    app.press(VK_ESCAPE);
    app.press(VK_BACK);
    let shorter = TYPED.trim_end_matches('€');
    wait("one letter less", || {
        (field.value() == shorter).then_some(())
    });
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_colours_follow_the_theme_while_the_window_is_open() {
    let desktop = Desktop::take();
    let theme = Theme::light();
    let app = desktop.start(&["--lang", "en"]);
    let shows = |desk: Color, panel: Color| {
        let image = app.client();
        // Far from everything: the corners of the desk and of the panel.
        (image.near_corner(4, 4, false) == desk && image.near_corner(4, 4, true) == panel)
            .then_some(())
    };
    wait("the light window", || shows(LIGHT.desk, LIGHT.panel));
    drop(theme);
    let theme = Theme::dark();
    wait("the dark window", || shows(DARK.desk, DARK.panel));
    app.shot("changed-to-dark");
    drop(theme);
    let _theme = Theme::light();
    wait("the light window again", || shows(LIGHT.desk, LIGHT.panel));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_window_follows_the_scale_of_the_screen() {
    let desktop = Desktop::take();
    let _theme = Theme::light();
    let mut screen = Screen::large();
    let app = desktop.start(&["--lang", "en"]);
    let button = app.find(
        UIA_ButtonControlTypeId,
        text(Lang::En, "app.action.choose-files"),
    );
    let field = app.find(UIA_EditControlTypeId, text(Lang::En, "app.search"));
    assert_eq!(app.dpi(), 96);
    assert_eq!(button.height(), 32);
    for percent in [150, 175] {
        screen.set_scale(percent);
        let (dpi, height) = (96 * percent / 100, 32 * percent as i32 / 100);
        wait("the new scale", || (app.dpi() == dpi).then_some(()));
        wait("a larger button", || {
            (button.height() == height).then_some(())
        });
        assert_eq!(field.height(), height);
        app.shot(&format!("home-light-en-{percent}"));
    }
    app.close();

    // Also when it starts there.
    let gallery = desktop.start(&["--lang", "en", "--gallery"]);
    gallery.fill_screen();
    gallery.find(UIA_ComboBoxControlTypeId, text(Lang::En, "app.tools"));
    gallery.shot("gallery-light-175");
    gallery.close();
    screen.set_scale(100);
}

#[test]
#[ignore = "needs a desktop"]
fn every_element_in_every_state() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    for name in ["light", "dark"] {
        let theme = Theme::named(name);
        let app = gallery(&desktop);
        app.shot(&format!("gallery-{name}"));
        app.close();
        drop(theme);
    }
    let app = gallery(&desktop);
    let before = app.client();
    let contrast = HighContrast::on();
    wait("other colours", || (app.client() != before).then_some(()));
    app.settled();
    app.shot("gallery-contrast");
    app.close();
    let app = desktop.start(&["--lang", "en"]);
    app.shot("home-contrast");
    app.close();
    drop(contrast);
}

fn gallery(desktop: &Desktop) -> App<'_> {
    let app = desktop.start(&["--lang", "en", "--gallery"]);
    app.fill_screen();
    app
}

#[test]
#[ignore = "needs a desktop"]
fn a_screen_reader_can_use_every_element() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::dark();
    let app = gallery(&desktop);

    let progress = app.by_id("live.progress");
    assert_eq!(progress.range_value(), 20.0);
    app.by_id("live.button").invoke();
    wait("the bar moves", || {
        (progress.range_value() == 30.0).then_some(())
    });

    let events = app.listen("live.check");
    let check = app.by_id("live.check");
    assert_eq!(check.toggle_state(), ToggleState_Off);
    check.toggle();
    assert_eq!(check.toggle_state(), ToggleState_On);
    app.by_id("live.more");
    events.wait_for(&Heard::Toggled(ToggleState_On.0));
    events.wait_for(&Heard::Structure);

    let second = app.by_id("live.turn.1");
    assert!(!second.is_selected());
    second.select();
    assert!(second.is_selected());
    assert!(!app.by_id("live.turn.0").is_selected());
    app.focus(&second);
    app.wait_for_focus("live.turn.1");
    events.wait_for(&Heard::Focus("live.turn.1".into()));
    app.press(VK_UP);
    app.wait_for_focus("live.turn.0");
    assert!(app.by_id("live.turn.0").is_selected());

    let last = app.by_id("live.page.39");
    assert!(last.is_offscreen());
    last.scroll_into_view();
    assert!(!last.is_offscreen());
    assert!(app.by_id("live.page.0").is_offscreen());

    let combo = app.by_id("live.combo");
    assert_eq!(combo.height(), 32);
    app.focus(&combo);
    app.wait_for_focus("live.combo");
    app.press(VK_F4);
    app.shot_popup("ComboLBox", "combo-open");
    app.press(VK_ESCAPE);
    app.press(VK_DOWN);
    let split = texts::tool_name(Lang::En, pdfapp_core::ToolId::Split);
    wait("the next tool", || (combo.value() == split).then_some(()));

    let secret = app.by_id("live.password");
    app.focus(&secret);
    app.wait_for_focus("live.password");
    app.write("abc");
    assert!(secret.is_password());
    app.press(VK_TAB);
    app.wait_for_focus("live.page.0");
    app.shot("gallery-used");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_mouse_and_the_wheel() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);
    let check = app.by_id("live.check");
    app.click(&check);
    wait("the check", || {
        (check.toggle_state() == ToggleState_On).then_some(())
    });
    let first = app.by_id("live.page.0");
    app.wheel(&first, -3);
    wait("the pages move", || first.is_offscreen().then_some(()));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_grid_of_thousands() {
    const COUNT: usize = 5000;
    let desktop = Desktop::take();
    let app = desktop.start(&["--lang", "en", "--gallery-grid"]);
    let grid = app.by_id("grid");
    // The ways a screen reader has: one by one, all together, by name.
    let start = Instant::now();
    let all = app.inside("grid", UIA_ListItemControlTypeId);
    println!("{COUNT} things in {} ms", start.elapsed().as_millis());
    assert_eq!(all.len(), COUNT);
    let start = Instant::now();
    let found = grid.find_inside("Page 4321");
    println!("one by its name in {} ms", start.elapsed().as_millis());
    assert_eq!(found.id(), "grid/4320");
    assert!(found.is_offscreen());
    found.scroll_into_view();
    assert!(!found.is_offscreen());
    found.select();
    assert!(found.is_selected());

    app.focus(&found);
    app.wait_for_focus("grid/4320");
    app.press(VK_HOME);
    app.wait_for_focus("grid/0");
    // As fast as the wheel can turn: every drawing is done before the answer comes.
    let mut slowest = 0;
    for _ in 0..40 {
        app.wheel(&grid, -5);
        let start = Instant::now();
        assert!(app.answers());
        app.draw_now();
        slowest = slowest.max(start.elapsed().as_millis());
    }
    println!("the slowest of 40 drawings: {slowest} ms, without a graphics card");
    assert!(app.by_id("grid/0").is_offscreen());
    app.lose_device();
    app.shot("grid-of-thousands");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_graphics_card_that_restarts_is_not_noticed() {
    let desktop = Desktop::take();
    let app = desktop.start(&["--lang", "en", "--gallery"]);
    let before = app.settled();
    app.lose_device();
    let after = app.settled();
    if after != before {
        before.save("device-before");
        after.save("device-after");
        panic!("the window is not the same: see device-before and device-after");
    }
    app.by_id("live.check").toggle();
    wait("a new drawing", || (app.client() != before).then_some(()));
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_time_to_start_is_written() {
    let desktop = Desktop::take();
    let milliseconds = desktop.measure_launch();
    assert!(milliseconds > 0.0, "{milliseconds}");
    println!("debug build: {milliseconds} ms");
}
