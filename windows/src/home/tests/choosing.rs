//! Choosing some pages of a document, for the tools that take a range.

use super::bench::{ALT_SHIFT, CTRL, NONE, SHIFT, Window};
use super::pages::{text, use_button};
use super::*;
use crate::ui::point;

#[test]
fn the_range_and_the_pages_are_the_same_thing() {
    let mut window = Window::new(&["9 a.pdf"]);
    window.press("tool.extract");
    window.does(Event::Edited("option.pages".into(), "2-3, 5".into()));
    assert_eq!(window.chosen(), [2, 3, 5]);
    assert_eq!(
        window.name("pages.count"),
        "3 of 9 pages selected · 9 a.pdf"
    );
    window.click_page(4, CTRL);
    assert_eq!(window.range(), "2-5");
    window.click_page(7, NONE);
    window.click_page(9, SHIFT);
    assert_eq!(window.range(), "7-9");
    // What is wrong chooses nothing, and stays to be corrected.
    window.does(Event::Edited("option.pages".into(), "4, 99".into()));
    assert_eq!((window.chosen(), window.range()), (vec![], "4, 99".into()));
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    assert_eq!(window.range(), "1-9");
    // They cannot be moved.
    window.pressing(ShortcutKey::Right, ALT_SHIFT);
    assert_eq!(window.order(), (1..=9).collect::<Vec<_>>());
    window.press("pages.remove-file");
    assert!(window.files().is_empty());
}

#[test]
fn the_pages_turn_as_they_will_be() {
    let mut window = Window::new(&["3 a.pdf"]);
    window.press("tool.rotate");
    let angles = |window: &Window| {
        [1, 2, 3].map(|number| match window.element_of(number).content() {
            Content::Page(page) => page.sheet.angle,
            _ => panic!("a page"),
        })
    };
    assert_eq!(angles(&window), [90, 90, 90]);
    window.click_page(2, NONE);
    window.press("option.angle.180");
    assert_eq!(angles(&window), [0, 180, 0]);
    assert_eq!(window.page(2), "Page 2, rotated by 180°");
}

#[test]
fn a_document_is_cut_between_two_pages() {
    let mut window = Window::new(&["6 a.pdf"]);
    window.press("tool.split");
    assert_eq!(window.name("page.cut.3"), "Cut here");
    window.press("page.cut.3");
    assert_eq!(window.range(), "1-3, 4-6");
    assert_eq!(window.name("page.cut.3"), "Join here");
    assert_eq!(window.page(4), "Page 4, File 2");
    // With the keyboard: the arrows only move it, or they would change the files.
    window.view.set_focus(&window.home.pages_key(3));
    window.key(Key::Right);
    assert_eq!(window.range(), "1-3, 4-6");
    window.pressing(ShortcutKey::Letter('X'), CTRL);
    assert_eq!(window.range(), "1-3, 4, 5-6");
    assert!(window.is_said("Cut made. Page 5, File 3"));
    window.pressing(ShortcutKey::Letter('X'), CTRL);
    assert_eq!(window.range(), "1-3, 4-6");
    window.key(Key::Space);
    assert_eq!(window.range(), "1-3, 4, 6");
    assert_eq!(window.page(5), "Page 5, not in the result");
    // Every so many pages: the parts are seen, and nothing can be cut.
    window.press("option.mode.every");
    window.does(Event::Edited("option.every".into(), "4".into()));
    assert_eq!(window.page(5), "Page 5, File 2");
    let cut = window.element("page.cut.4").unwrap();
    assert!(!cut.is_enabled());
    assert!(!window.has("page.cut.3"));
    assert_eq!(window.name("pages.count"), "6 pages · 6 a.pdf");
}

#[test]
fn a_file_is_made_of_the_selected_pages() {
    let mut window = Window::new(&["6 a.pdf"]);
    window.press("tool.split");
    window.click_page(3, NONE);
    window.click_page(4, SHIFT);
    window.does(Event::MenuAsked(
        Some(window.home.pages_key(3)),
        MenuPlace::Pointer,
    ));
    let menu = window.menu();
    let names: Vec<&str> = menu.iter().map(|(_, name, _)| name.as_str()).collect();
    let expected = ["app.pages.cut-key", "app.pages.divide"].map(text);
    assert_eq!(names, expected);
    window.does(Event::MenuPicked(menu[1].0));
    assert_eq!(window.range(), "1-2, 3-4, 5-6");
}

#[test]
fn the_menu_of_a_page_changes_no_choice_and_cuts_there() {
    let mut window = Window::new(&["6 a.pdf"]);
    use_button(&mut window, "tool.split");
    window.does(Event::Edited("option.ranges".into(), "1-2, 3-5".into()));
    // Not one of those chosen, and then one of them.
    for (number, range, said) in [
        // Why nothing happened is said.
        (6, "1-2, 3-5", "Page 6, not in the result"),
        (5, "1-2, 3-4, 5", "Cut made. Page 5, File 3"),
    ] {
        let at = window.middle_of(number);
        window.view.menu_at(at);
        window.settle();
        assert_eq!(window.range(), "1-2, 3-5");
        let cut = window.menu()[0].clone();
        assert_eq!(cut.1, text("app.pages.cut-key"));
        window.does(Event::MenuPicked(cut.0));
        assert_eq!(window.range(), range);
        assert!(window.is_said(said), "{said}");
    }
}

#[test]
fn what_was_typed_comes_back_and_the_file_stays() {
    let mut window = Window::new(&["6 a.pdf"]);
    use_button(&mut window, "tool.extract");
    window.does(Event::Edited("option.pages".into(), "5, 1-2".into()));
    window.click_page(3, NONE);
    assert_eq!(window.range(), "3");
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(
        (window.range(), window.chosen()),
        ("5, 1-2".into(), vec![1, 2, 5])
    );
    let choose = text("app.pages.choose").to_lowercase();
    assert!(window.is_said(&format!("Undo: {choose}")));

    // A rectangle is one change, from the page where it starts, and Escape gives it up.
    let sweep = |window: &mut Window| {
        window.view.pointer_down(window.middle_of(2), NONE);
        window.settle();
        for number in [3, 4] {
            window.view.pointer_moved(window.middle_of(number), NONE);
            window.settle();
        }
        assert_eq!(window.range(), "2-4");
    };
    sweep(&mut window);
    window.view.pointer_cancelled();
    window.settle();
    assert_eq!(
        (window.range(), window.chosen()),
        ("5, 1-2".into(), vec![1, 2, 5])
    );
    sweep(&mut window);
    window.view.pointer_up(window.middle_of(4), NONE);
    window.settle();
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.range(), "5, 1-2");
    for _ in 0..3 {
        window.pressing(ShortcutKey::Letter('Z'), CTRL);
    }
    assert_eq!((window.range().as_str(), window.files().len()), ("", 1));
}

#[test]
fn a_stray_click_does_not_touch_the_cuts() {
    let mut window = Window::new(&["6 a.pdf"]);
    use_button(&mut window, "tool.split");
    window.does(Event::Edited("option.ranges".into(), "1-2, 3-5".into()));
    window.click_page(6, NONE);
    window.click_page(1, NONE);
    assert_eq!(window.range(), "1-2, 3-5");
    assert_eq!(window.page_with_keyboard(), Some(1));
    let last = window.view.item(&window.home.pages_key(5)).unwrap().rect;
    let beside = point(last.center().x, last.bottom() + 40.0);
    window.view.pointer_down(beside, NONE);
    window.view.pointer_up(beside, NONE);
    window.settle();
    assert_eq!(window.range(), "1-2, 3-5");
    window.pressing(ShortcutKey::Letter('X'), CTRL);
    window.press("page.cut.1");
    assert_eq!(window.range(), "1, 2, 3-5");
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.range(), "1-2, 3-5");
}

#[test]
fn what_is_typed_does_not_move_the_pages() {
    let mut window = Window::new(&["900 a.pdf"]);
    use_button(&mut window, "tool.extract");
    window.does(Event::Edited("option.pages".into(), "800-820".into()));
    assert_eq!(window.chosen().len(), 21);
    assert_eq!(window.view.scrolled(&PAGES.into()), 0.0);
    let moves = |task: &Task| matches!(task, Task::Show(_));
    assert!(!window.tasks.iter().any(moves));
}
