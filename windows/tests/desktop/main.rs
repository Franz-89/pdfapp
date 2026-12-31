//! Starts the real app and uses it as a person and as a screen reader would. Only on Windows,
//! with a desktop that nobody is using:
//!
//! `cargo test -p pdfapp-windows --test desktop -- --ignored`
//!
//! The tests change the theme and the scale of the screen, and put them back. They leave
//! pictures of the window in `target/tmp/windows-app`.
#![cfg(windows)]

mod again;
// Its tool is a program for x64, too slow where that is only imitated: the app is the same.
#[cfg(target_arch = "x86_64")]
mod audit;
mod ears;
mod edit_shots;
mod editing;
mod found;
mod harness;
mod image;
mod input;
mod life;
mod narrator;
mod outside;
mod page_shots;
mod pages;
mod parts;
mod pieces;
mod samples;
mod screen;
mod shots;
mod tools;
mod way;
mod writing;

use std::time::Instant;

use pdfapp_core::{Lang, ToolId, texts};
use pdfapp_windows::ui::palette::{Color, DARK, LIGHT};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{RDW_INVALIDATE, RDW_NOERASE, RDW_UPDATENOW, RedrawWindow};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SendMessageW, WM_GETTEXTLENGTH, WindowFromPoint,
};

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
        "tool.edit",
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
    // Before any key: or who listens would hear only the name of the window.
    app.wait_for_focus("desk.choose");
    for expected in ["search", "tool.edit", "desk.menu", "desk.choose"] {
        app.press(VK_TAB);
        app.wait_for_focus(expected);
        app.shot(&format!("focus-{expected}"));
    }
    app.press_with_shift(VK_TAB);
    app.wait_for_focus("desk.menu");
    app.press_with_shift(VK_TAB);
    app.wait_for_focus("tool.edit");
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
        app.by_id("states").scroll_to_percent(100.0);
        app.shot(&format!("gallery-end-{name}"));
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
    let split = texts::tool_name(Lang::En, ToolId::Split);
    wait("the next tool", || (combo.value() == split).then_some(()));

    let secret = app.by_id("live.password");
    app.focus(&secret);
    app.wait_for_focus("live.password");
    app.write("abc");
    assert!(secret.is_password());
    app.press(VK_TAB);
    app.wait_for_focus("live.inside");
    app.press(VK_TAB);
    app.wait_for_focus("live.page.0");
    app.shot("gallery-used");
    app.close();
}

/// Waits until the app has heard something, and says how many things it had heard.
fn heard(app: &App, what: &str) -> usize {
    let last = app.by_id("live.heard");
    wait(what, || {
        let name = last.name();
        let (count, event) = name.split_once(' ')?;
        (event == what).then(|| count.parse().unwrap())
    })
}

/// The last thing that the app has heard.
fn last_heard(app: &App) -> String {
    app.by_id("live.heard").name()
}

#[test]
#[ignore = "needs a desktop"]
fn the_wheel_does_not_change_a_closed_list() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);
    let merge = texts::tool_name(Lang::En, ToolId::Merge);
    let combo = app.by_id("live.combo");
    let first = app.by_id("live.page.0");
    for has_keyboard in [false, true] {
        if has_keyboard {
            app.focus(&combo);
            app.wait_for_focus("live.combo");
        }
        app.wheel(&combo, -1);
        // What comes after shows that the wheel has been heard.
        app.wheel(&app.by_id("live.page.3"), -3);
        wait("the pages move", || first.is_offscreen().then_some(()));
        assert_eq!(combo.value(), merge, "with the keyboard: {has_keyboard}");
        assert!(!last_heard(&app).contains("Picked"));
        first.scroll_into_view();
    }
    // It moves what is around instead.
    app.resize(1300, 700);
    let combo = app.by_id("combo");
    combo.scroll_into_view();
    let top = combo.place().top;
    app.wheel(&combo, 1);
    wait("the area around moves", || {
        (combo.place().top > top).then_some(())
    });
    assert_eq!(combo.value(), merge);
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_screen_reader_chooses_from_a_list() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);
    let name = |tool| texts::tool_name(Lang::En, tool);
    let combo = app.by_id("live.combo");
    let progress = app.by_id("live.progress");
    let another_event = || {
        let before = progress.range_value();
        app.by_id("live.button").invoke();
        wait("another event", || {
            (progress.range_value() > before).then_some(())
        });
    };
    combo.expand();
    app.find(UIA_ListItemControlTypeId, name(ToolId::Protect))
        .select();
    heard(&app, "Picked(#live.combo, 3)");
    combo.collapse();
    another_event();
    assert_eq!(combo.value(), name(ToolId::Protect));

    combo.set_value(name(ToolId::Split));
    heard(&app, "Picked(#live.combo, 1)");
    another_event();
    assert_eq!(combo.value(), name(ToolId::Split));

    // Looking at the lines of an open list is not choosing.
    app.focus(&combo);
    app.wait_for_focus("live.combo");
    app.press(VK_F4);
    let line = app.find(UIA_ListItemControlTypeId, name(ToolId::Protect));
    app.hover(&line);
    wait("the line under the pointer", || {
        line.is_selected().then_some(())
    });
    assert!(!last_heard(&app).contains("Picked"), "{}", last_heard(&app));
    app.press(VK_ESCAPE);
    wait("the choice of before", || {
        (combo.value() == name(ToolId::Split)).then_some(())
    });
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn the_app_hears_what_is_typed_and_can_change_it() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);

    let edit = app.by_id("live.edit");
    app.focus(&edit);
    app.wait_for_focus("live.edit");
    app.write("a");
    let before = heard(&app, "Edited(#live.edit, \"a\")");
    app.hold(VK_RETURN);
    heard(&app, "Submitted(#live.edit)");
    app.write("b");
    let after = heard(&app, "Edited(#live.edit, \"ab\")");
    assert_eq!(after, before + 2, "Enter held down counts once");

    let capitals = app.by_id("live.capitals");
    app.focus(&capitals);
    app.wait_for_focus("live.capitals");
    app.write("abc");
    wait("capitals", || (capitals.value() == "ABC").then_some(()));
    app.press(VK_LEFT);
    app.write("x");
    wait("one in the middle", || {
        (capitals.value() == "ABXC").then_some(())
    });

    // A password that is shown and hidden again.
    app.focus(&app.by_id("live.secret"));
    app.wait_for_focus("live.secret");
    app.write("abc");
    heard(&app, "PasswordEdited(#live.secret, ***)");
    assert!(app.by_id("live.secret").is_password());
    app.by_id("live.check").toggle();
    let shown = app.by_id("live.secret");
    assert!(!shown.is_password());
    // The app had put there what was in the other field.
    assert_eq!(shown.value(), "ababc", "what the app gives");
    app.wait_for_focus("live.secret");
    app.write("c");
    wait("one more letter", || {
        (shown.value() == "ababcc").then_some(())
    });
    app.shot("password-shown");
    app.by_id("live.check").toggle();
    let hidden = app.by_id("live.secret");
    assert!(hidden.is_password());
    let length = unsafe { SendMessageW(hidden.window(), WM_GETTEXTLENGTH, None, None) };
    assert_eq!(length.0, 6, "the password is still there");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_hint_that_is_drawn_again_looks_the_same() {
    let desktop = Desktop::take();
    let app = desktop.start(&["--lang", "en"]);
    let before = app.settled();
    let field = app.by_id("search").window();
    for _ in 0..3 {
        let now = RDW_INVALIDATE | RDW_NOERASE | RDW_UPDATENOW;
        unsafe { RedrawWindow(Some(field), None, None, now) }.unwrap();
    }
    assert!(app.settled() == before, "the hint has become bolder");
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_field_that_scrolls_away_is_cut_and_said_to_be_away() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let _theme = Theme::light();
    let app = gallery(&desktop);
    let area = app.by_id("live.pages");
    let field = app.by_id("live.inside");
    assert!(!field.is_offscreen());
    assert_eq!(field.height(), 32);
    // Until its beginning is above the area.
    let percent = (1..20)
        .map(f64::from)
        .find(|percent| {
            area.scroll_to_percent(*percent);
            field.height() < 32
        })
        .unwrap();
    app.settled();
    assert!(!field.is_offscreen(), "at {percent}%");
    let mut window = RECT::default();
    unsafe { GetWindowRect(field.window(), &mut window) }.unwrap();
    let edge = area.place().top;
    assert!(window.top < edge && window.bottom > edge, "{window:?}");
    let above = POINT {
        x: window.left + 20,
        y: edge - 1,
    };
    app.come_to_front();
    assert_ne!(unsafe { WindowFromPoint(above) }, field.window());
    let color_above = app.color_on_screen(above);
    let below = POINT {
        y: edge + 1,
        ..above
    };
    assert_eq!(unsafe { WindowFromPoint(below) }, field.window());

    // The same on the right, where a narrow window cuts the line of the fields.
    app.resize(960, 1000);
    let field_on_edge = app.by_id("field.disabled");
    unsafe { GetWindowRect(field_on_edge.window(), &mut window) }.unwrap();
    let edge = app.by_id("states").place().right;
    assert!(window.left < edge && window.right > edge + 4, "{window:?}");
    let beside = POINT {
        x: edge + 2,
        y: (window.top + window.bottom) / 2,
    };
    app.shot("field-on-edge");
    assert_ne!(unsafe { WindowFromPoint(beside) }, field_on_edge.window());
    let colors = [color_above, app.color_on_screen(beside)];
    assert_eq!(colors, [LIGHT.panel; 2], "above the area and beside it");
    app.fill_screen();

    area.scroll_to_percent(50.0);
    assert!(field.is_offscreen());
    field.scroll_into_view();
    assert!(!field.is_offscreen());
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_screen_reader_knows_the_rest_of_what_is_seen() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);
    let rotate = texts::tool_name(Lang::En, ToolId::Rotate);
    let detail = text(Lang::En, "app.file.locked");
    assert_eq!(app.by_id("detail.0").name(), format!("{rotate}, {detail}"));
    for (id, is_enabled) in [
        ("field.text", true),
        ("field.disabled", false),
        ("combo", true),
        ("combo.disabled", false),
        ("primary.0", true),
        ("primary.4", false),
    ] {
        assert_eq!(app.by_id(id).is_enabled(), is_enabled, "{id}");
    }
    app.close();
}

#[test]
#[ignore = "needs a desktop"]
fn a_click_that_another_window_interrupts_does_nothing() {
    let desktop = Desktop::take();
    let _screen = Screen::large();
    let app = gallery(&desktop);
    app.click_that_is_interrupted(&app.by_id("live.check"));
    app.click(&app.by_id("live.button"));
    assert_eq!(heard(&app, "Pressed(#live.button)"), 1);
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
