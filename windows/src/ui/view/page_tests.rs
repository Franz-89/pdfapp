//! What a person does with a grid of pages, which have a size of their own and can be only chosen.

use std::rc::Rc;

use super::super::grid::{Dragging, Sheets};
use super::grid_tests::{CTRL, NONE, SHIFT, Window};
use super::*;

/// Pages as wide as this, to be chosen or moved.
fn pages(count: u32, dragging: Dragging) -> Window {
    let mut window = Window::new(count);
    window.app.sheets = Sheets::Pages {
        width: 122,
        tallest: Some(1.25),
        has_details: false,
    };
    window.app.dragging = dragging;
    window.show();
    window
}

#[test]
fn where_pages_are_only_chosen_a_rectangle_starts_on_them_too() {
    let mut window = pages(9, Dragging::Selects);
    let (from, to) = (window.at(1), window.at(2));
    assert!(window.drag(from, to, NONE).is_empty());
    assert_eq!(window.selected(), [1, 2]);
    window.click(0, CTRL);
    assert_eq!(window.selected(), [0, 1, 2]);
}

#[test]
fn the_second_click_on_a_page_can_move_it() {
    let mut window = pages(9, Dragging::Moves);
    window.click(1, NONE);
    let (from, to) = (window.at(1), window.at(3));
    window.view.pointer_twice(from, NONE);
    window.view.pointer_moved(to, NONE);
    window.view.pointer_up(to, NONE);
    let events = window.settle();
    assert!(
        matches!(events.as_slice(), [Event::Moved(..)]),
        "{events:?}"
    );
}

#[test]
fn where_something_else_says_what_is_chosen_the_arrows_only_move() {
    let mut window = pages(9, Dragging::Selects);
    window.app.arrows_select = false;
    window.show();
    window.click(3, NONE);
    window.key(Key::Right, NONE);
    assert_eq!((window.focus(), window.selected()), ("shelf/4", vec![3]));
    window.key(Key::Space, NONE);
    assert_eq!(window.selected(), [3, 4]);
    window.key(Key::Space, NONE);
    assert_eq!(window.selected(), [3]);
    window.key(Key::Right, SHIFT);
    assert_eq!(window.selected(), [4, 5]);
}

#[test]
fn larger_pages_leave_the_person_where_they_were() {
    let mut window = pages(900, Dragging::Moves);
    window.view.set_focus(&"shelf/500".into());
    window.show();
    let under = window.at(500);
    assert!(window.view.zoom(under, 1.0));
    let events = window.view.take_events();
    assert!(matches!(events.as_slice(), [Event::Zoomed(_, 1.0)]));
    window.app.sheets = Sheets::Pages {
        width: 160,
        tallest: Some(1.25),
        has_details: false,
    };
    window.show();
    // It is in another column, and its row is under the pointer as before.
    assert!((window.at(500).y - under.y).abs() < 1.0);
    // Files have only one size.
    window.app.sheets = Sheets::Fit { aspect: 1.25 };
    window.show();
    assert!(!window.view.zoom(under, 1.0));
}

#[test]
fn what_was_selected_by_the_app_is_shown() {
    let mut window = pages(900, Dragging::Moves);
    window.view.set_focus(&"shelf/4".into());
    window.app.selected = Rc::new([500, 501, 502].into());
    window.show();
    window.view.show_cell(&"shelf/500".into());
    window.show();
    assert_eq!(window.focus(), "shelf/500");
    assert!(window.view.item(&"shelf/500".into()).is_some());
    // From there Shift goes on from the other end.
    window.key(Key::Left, SHIFT);
    assert_eq!(window.selected(), [499, 500, 501, 502]);
    // The keyboard stays on what is still selected.
    window.app.selected = Rc::new([498, 499].into());
    window.show();
    window.view.show_cell(&"shelf/498".into());
    assert_eq!(window.focus(), "shelf/499");
}

#[test]
fn another_thing_with_the_same_keys_starts_from_the_top() {
    let mut window = pages(900, Dragging::Moves);
    let grid: Id = "shelf".into();
    window.view.set_focus(&"shelf/500".into());
    window.settle();
    let number = window.view.number(&grid);
    window.view.take_changes();
    window.view.start_again(&grid);
    assert_eq!(window.view.scrolled(&grid), 0.0);
    assert_eq!(window.focus(), "shelf/0");
    assert_ne!(window.view.number(&grid), number);
    assert!(window.view.take_changes().contains(&Change::Structure));
}
