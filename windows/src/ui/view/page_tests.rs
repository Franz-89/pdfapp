//! What a person does with a grid of pages, which have a size of their own and can be only chosen.

use std::rc::Rc;

use super::super::geometry::point;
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
    window.app.plain_selects = false;
    window.show();
    window.click(3, CTRL);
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

/// Pages that say by themselves in which file they are, as when a document is split.
fn splitting(selected: &[u32]) -> Window {
    let mut window = pages(9, Dragging::Selects);
    window.app.plain_selects = false;
    window.app.selected = Rc::new(selected.iter().copied().collect());
    window.show();
    window
}

#[test]
fn a_stray_click_changes_nothing_where_something_else_says_what_is_chosen() {
    let mut window = splitting(&[0, 1, 2]);
    window.click(5, NONE);
    assert_eq!(
        (window.focus(), window.selected()),
        ("shelf/5", vec![0, 1, 2])
    );
    let last = window.view.item(&"shelf/8".into()).unwrap().rect;
    let beside = point(last.right() + 60.0, last.y + 20.0);
    window.drag(beside, point(beside.x + 9.0, beside.y), NONE);
    assert_eq!(window.selected(), [0, 1, 2], "nor a rectangle over nothing");
    // From the page clicked, with the other keys, they are chosen as everywhere.
    window.click(6, SHIFT);
    assert_eq!(window.selected(), [5, 6]);
    window.click(6, CTRL);
    assert_eq!(window.selected(), [5]);
    window.drag(window.at(0), window.at(1), NONE);
    assert_eq!(window.selected(), [0, 1]);
}

#[test]
fn a_rectangle_that_is_given_up_leaves_what_was_there() {
    let mut window = pages(9, Dragging::Selects);
    window.click(7, NONE);
    window.view.pointer_down(window.at(0), NONE);
    window.settle();
    window.view.pointer_moved(window.at(2), NONE);
    window.settle();
    assert_eq!(window.selected(), [0, 1, 2]);
    assert!(window.view.pointer_cancelled());
    window.settle();
    assert_eq!(window.selected(), [7]);
    window.view.pointer_up(window.at(2), NONE);
    window.settle();
    assert_eq!(window.selected(), [7]);
}

#[test]
fn what_is_let_go_outside_stays_where_it_was() {
    let mut window = pages(9, Dragging::Moves);
    window.click(0, NONE);
    window.click(1, CTRL);
    let (from, room) = (
        window.at(1),
        window.view.item(&"shelf".into()).unwrap().rect,
    );
    for to in [
        point(room.right() + 5.0, from.y),
        point(from.x, room.bottom() + 5.0),
        point(from.x, -40.0),
    ] {
        window.view.pointer_down(from, NONE);
        window.settle();
        window.view.pointer_moved(window.at(4), NONE);
        assert!(window.view.drop_mark().is_some());
        window.view.pointer_moved(to, NONE);
        assert!(window.view.drop_mark().is_none(), "{to:?}");
        window.view.pointer_up(to, NONE);
        assert!(window.settle().is_empty(), "{to:?}");
        assert_eq!(window.selected(), [0, 1], "it was not a click either");
    }
}

#[test]
fn what_is_carried_is_what_was_taken() {
    let mut window = pages(900, Dragging::Moves);
    window.click(0, NONE);
    window.click(2, CTRL);
    window.view.pointer_down(window.at(2), NONE);
    window.view.pointer_moved(window.at(5), NONE);
    let sheet = |window: &Window| window.view.carried().unwrap().sheet.cloned();
    let taken = sheet(&window).expect("a sheet");
    let of = |key: u32| {
        let element = window.view.element(&format!("shelf/{key}").as_str().into());
        element.unwrap().as_sheet().unwrap().clone()
    };
    assert_eq!(taken, of(2));
    assert_ne!(taken, of(0), "not the first of those that move");
    // Also when it has scrolled away.
    window.view.scroll_to(&"shelf".into(), 5000.0);
    window.show();
    assert!(window.view.item(&"shelf/2".into()).is_none());
    window.view.drag_further(NONE);
    window.view.pointer_moved(point(200.0, 200.0), NONE);
    assert_eq!(sheet(&window), Some(taken));
}

#[test]
fn nothing_goes_on_from_one_document_to_another() {
    let mut window = pages(900, Dragging::Moves);
    window.click(7, NONE);
    let (from, to) = (window.at(7), window.at(1));
    window.view.pointer_down(from, NONE);
    window.view.pointer_moved(to, NONE);
    assert!(window.view.is_dragging());
    window.app.selected = Rc::default();
    window.show();
    window.view.start_again(&"shelf".into());
    window.view.pointer_up(to, NONE);
    assert!(window.settle().is_empty(), "nothing was let go");
    // A selection with Shift starts from the first page and not from the seventh.
    window.key(Key::Right, SHIFT);
    assert_eq!(window.selected(), [0, 1]);
}
