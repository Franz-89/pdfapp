//! What a person does with a grid of many things.

use std::cell::Cell as Counter;
use std::collections::BTreeSet;
use std::rc::Rc;

use super::super::element::{ButtonKind, Cell, Sheet};
use super::super::geometry::{point, size};
use super::super::grid::{Dragging, Grid, Keys, Sheets};
use super::super::icons::Icon;
use super::super::layout::tests::Typewriter;
use super::super::node::{Align, Length, Node, Slot};
use super::super::{MenuPlace, Moved, Surface};
use super::*;

struct Shelf {
    keys: Rc<Keys>,
    selected: Rc<BTreeSet<u32>>,
    sheets: Sheets,
    dragging: Dragging,
    arrows_select: bool,
    question: bool,
    made: Counter<usize>,
}

impl App for Shelf {
    fn title(&self) -> String {
        "Shelf".into()
    }

    fn view(&self) -> Node {
        let grid = Grid {
            keys: Rc::clone(&self.keys),
            selected: Rc::clone(&self.selected),
            sheets: self.sheets,
            dragging: self.dragging,
            arrows_select: self.arrows_select,
        };
        let line = Node::line(vec![
            Node::grid("shelf", "Files", grid),
            Node::button("start", "Start", ButtonKind::Primary),
        ])
        .width(Length::Fill)
        .height(Length::Fill);
        let question = || {
            let buttons = vec![
                Node::button("yes", "Yes", ButtonKind::Primary),
                Node::button("no", "No", ButtonKind::Secondary).entrance(),
            ];
            Node::column(vec![Node::dialog("question", "Question", buttons)])
                .align(Align::Center, Align::Center)
                .width(Length::Fill)
                .height(Length::Fill)
                .on(Surface::Shade)
        };
        let layers = [line].into_iter().chain(self.question.then(question));
        Node::layers(layers.collect())
    }

    fn cell(&self, grid: &Id, index: usize) -> Option<Node> {
        self.made.set(self.made.get() + 1);
        let key = self.keys.at(index)?;
        let cell = Cell {
            sheet: Sheet {
                height_for_width: 1.25,
                angle: 0,
                picture: None,
                symbol: None,
            },
            title: format!("File {key}"),
            lines: Vec::new(),
            number: None,
            mark: None,
            is_selected: self.selected.contains(&key),
            has_button: false,
        };
        let remove = Node::symbol(format!("remove.{key}"), "Remove", Icon::Close).aside();
        let buttons = vec![(Slot::Corner, remove)];
        let name = cell.title.clone();
        Some(Node::cell(Id::of_cell(grid, key), name, cell, buttons))
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Chosen(_, keys) => self.selected = Rc::new(keys),
            Event::Pressed(id) => {
                let key = id.as_str().strip_prefix("remove.").map(str::parse);
                if let Some(Ok(key)) = key {
                    self.remove(key);
                }
            }
            _ => {}
        }
    }
}

impl Shelf {
    fn remove(&mut self, key: u32) {
        let keys = self.keys.list().iter().copied();
        self.keys = Keys::new(keys.filter(|other| *other != key).collect());
    }
}

struct Window {
    app: Shelf,
    view: View,
}

const CTRL: Held = Held {
    ctrl: true,
    shift: false,
    alt: false,
};
const SHIFT: Held = Held {
    ctrl: false,
    shift: true,
    alt: false,
};
const NONE: Held = Held {
    ctrl: false,
    shift: false,
    alt: false,
};

impl Window {
    fn new(count: u32) -> Window {
        let app = Shelf {
            keys: Keys::new((0..count).collect()),
            selected: Rc::default(),
            sheets: Sheets::Fit { aspect: 1.25 },
            dragging: Dragging::Moves,
            arrows_select: true,
            question: false,
            made: Counter::new(0),
        };
        let mut window = Window {
            app,
            view: View::new(),
        };
        window.show();
        window.view.take_changes();
        window
    }

    fn show(&mut self) {
        self.view
            .show(&self.app, size(700.0, 560.0), &mut Typewriter);
    }

    /// Gives the events to the app, and what is left of them besides the selections.
    fn settle(&mut self) -> Vec<Event> {
        let events = self.view.take_events();
        for event in &events {
            self.app.handle(event.clone());
        }
        if !events.is_empty() || self.view.is_stale() {
            self.show();
        }
        let is_other = |event: &Event| !matches!(event, Event::Chosen(..));
        events.into_iter().filter(is_other).collect()
    }

    fn at(&self, key: u32) -> Point {
        let id = Id::of_cell(&"shelf".into(), key);
        self.view.item(&id).unwrap().rect.center()
    }

    fn click(&mut self, key: u32, held: Held) {
        let at = self.at(key);
        self.view.pointer_down(at, held);
        self.settle();
        self.view.pointer_up(at, held);
        self.settle();
    }

    fn key(&mut self, key: Key, held: Held) -> Vec<Event> {
        self.view.key_down(key, held);
        self.view.key_up(key);
        self.settle()
    }

    fn drag(&mut self, from: Point, to: Point, held: Held) -> Vec<Event> {
        self.view.pointer_down(from, held);
        self.settle();
        self.view.pointer_moved(to, held);
        self.settle();
        self.view.pointer_up(to, held);
        self.settle()
    }

    fn selected(&self) -> Vec<u32> {
        self.app.selected.iter().copied().collect()
    }

    fn focus(&self) -> &str {
        self.view.focus().map_or("", Id::as_str)
    }
}

#[test]
fn clicks_select_as_in_the_file_manager() {
    let mut window = Window::new(9);
    window.click(2, NONE);
    assert_eq!(window.selected(), [2]);
    window.click(5, SHIFT);
    assert_eq!(window.selected(), [2, 3, 4, 5]);
    window.click(1, SHIFT);
    assert_eq!(window.selected(), [1, 2], "from where it started");
    window.click(7, CTRL);
    window.click(1, CTRL);
    assert_eq!(window.selected(), [2, 7]);
    window.click(7, NONE);
    assert_eq!(
        window.selected(),
        [7],
        "one of many, when the button goes up"
    );
    assert_eq!(window.focus(), "shelf/7");
    // Where there is nothing.
    window.view.pointer_down(point(3.0, 3.0), NONE);
    window.view.pointer_up(point(3.0, 3.0), NONE);
    window.settle();
    assert!(window.selected().is_empty());
}

#[test]
fn arrows_select_and_scroll() {
    let mut window = Window::new(300);
    window.key(Key::Tab, NONE);
    assert_eq!((window.focus(), window.selected()), ("shelf/0", vec![]));
    window.key(Key::Right, NONE);
    assert_eq!((window.focus(), window.selected()), ("shelf/1", vec![1]));
    window.key(Key::Right, SHIFT);
    window.key(Key::Right, SHIFT);
    assert_eq!(window.selected(), [1, 2, 3]);
    window.key(Key::Left, SHIFT);
    assert_eq!(window.selected(), [1, 2]);
    window.key(Key::Right, CTRL);
    assert_eq!((window.focus(), window.selected()), ("shelf/3", vec![1, 2]));
    window.key(Key::Space, CTRL);
    assert_eq!(window.selected(), [1, 2, 3]);
    window.key(Key::Space, CTRL);
    assert_eq!(window.selected(), [1, 2]);
    window.key(Key::End, NONE);
    assert_eq!(
        (window.focus(), window.selected()),
        ("shelf/299", vec![299])
    );
    let last = window.view.item(&"shelf/299".into()).unwrap();
    assert_eq!(last.visible(), last.rect);
    window.key(Key::Tab, NONE);
    assert_eq!(window.focus(), "start");
    window.key(Key::BackTab, NONE);
    assert_eq!(window.focus(), "shelf/299");
    window.key(Key::Home, NONE);
    assert_eq!(window.focus(), "shelf/0");
    assert_eq!(window.view.scrolled(&"shelf".into()), 0.0);
}

#[test]
fn enter_and_two_clicks_open() {
    let mut window = Window::new(4);
    window.click(1, NONE);
    let opened = |events: Vec<Event>| match events.as_slice() {
        [Event::Opened(id)] => id.as_str().to_owned(),
        other => panic!("{other:?}"),
    };
    let events = window.key(Key::Enter, NONE);
    assert_eq!(opened(events), "shelf/1");
    window.click(2, NONE);
    window.view.pointer_twice(window.at(2), NONE);
    let events = window.settle();
    assert_eq!(opened(events), "shelf/2");
}

#[test]
fn ctrl_adds_the_rectangle_to_what_is_selected() {
    // All of them can be seen.
    let mut window = Window::new(6);
    window.click(5, NONE);
    assert_eq!(window.selected(), [5]);
    window.drag(point(2.0, 2.0), window.at(1), CTRL);
    assert_eq!(window.selected(), [0, 1, 5]);
    window.drag(point(2.0, 2.0), window.at(1), NONE);
    assert_eq!(window.selected(), [0, 1]);
}

#[test]
fn things_are_dragged_together_and_only_when_they_can() {
    let mut window = Window::new(6);
    window.click(0, NONE);
    window.click(1, CTRL);
    let (from, last) = (window.at(1), window.at(4));
    let beyond = point(last.x + 50.0, last.y);
    let events = window.drag(from, beyond, NONE);
    let moved = |is_copy| Moved {
        keys: [0, 1].into(),
        to: 5,
        is_copy,
    };
    let what = |events: Vec<Event>| match events.as_slice() {
        [Event::Moved(_, moved)] => moved.clone(),
        _ => panic!("{events:?}"),
    };
    assert_eq!(what(events), moved(false));
    assert_eq!(window.selected(), [0, 1], "still selected");

    // A hand that trembles only clicks.
    let near = point(from.x + 2.0, from.y);
    assert!(window.drag(from, near, NONE).is_empty());

    // Only where there can be two of the same thing Ctrl makes copies.
    window.click(0, CTRL);
    assert_eq!(what(window.drag(from, beyond, CTRL)), moved(false));
    window.app.dragging = Dragging::MovesOrCopies;
    window.show();
    assert_eq!(what(window.drag(from, beyond, CTRL)), moved(true));
    assert_eq!(window.selected(), [0, 1], "nothing was taken away");

    window.app.dragging = Dragging::Nothing;
    window.show();
    assert!(window.drag(from, beyond, NONE).is_empty());
}

#[test]
fn the_mark_shows_where_things_go_until_the_person_gives_up() {
    let mut window = Window::new(6);
    let (from, to) = (window.at(0), window.at(3));
    window.view.pointer_down(from, NONE);
    window.settle();
    assert!(window.view.drop_mark().is_none());
    window.view.pointer_moved(to, NONE);
    let (mark, _) = window.view.drop_mark().unwrap();
    assert!((mark.center().x - to.x).abs() < 120.0);
    assert!(window.view.carried().is_some() && window.view.is_dragging());
    assert!(window.view.pointer_cancelled());
    window.view.pointer_up(to, NONE);
    assert!(window.settle().is_empty());
    assert!(!window.view.pointer_cancelled());
}

#[test]
fn a_rectangle_selects_and_scrolls_at_the_edge() {
    let mut window = Window::new(300);
    let far = window.at(1);
    window.drag(point(2.0, 2.0), far, NONE);
    assert_eq!(window.selected(), [0, 1]);

    window.view.pointer_down(point(2.0, 2.0), NONE);
    window.view.pointer_moved(point(far.x, 559.0), NONE);
    window.settle();
    let before = window.selected().len();
    for _ in 0..30 {
        window.view.drag_further(NONE);
        window.settle();
    }
    assert!(window.view.scrolled(&"shelf".into()) > 300.0);
    assert!(window.selected().len() > before);
    assert!(window.view.band().is_some());
}

#[test]
fn the_menu_is_about_what_is_selected() {
    let mut window = Window::new(6);
    window.click(0, NONE);
    window.click(1, CTRL);
    window.view.menu_at(window.at(1));
    let events = window.settle();
    let [Event::MenuAsked(Some(id), MenuPlace::Pointer)] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!((id.as_str(), window.selected()), ("shelf/1", vec![0, 1]));
    window.view.menu_at(window.at(4));
    window.settle();
    assert_eq!(window.selected(), [4]);
    window.view.menu_by_key();
    let events = window.settle();
    assert!(matches!(
        events.as_slice(),
        [Event::MenuAsked(Some(_), MenuPlace::At(_))]
    ));
}

#[test]
fn a_button_on_a_sheet_does_not_take_the_keyboard() {
    let mut window = Window::new(6);
    window.click(2, NONE);
    let remove = window.view.item(&"remove.4".into()).unwrap().rect;
    let at = remove.center();
    window.view.pointer_down(at, NONE);
    window.view.pointer_up(at, NONE);
    window.settle();
    assert_eq!(window.app.keys.list(), [0, 1, 2, 3, 5]);
    assert_eq!((window.focus(), window.selected()), ("shelf/2", vec![2]));
    let stops: Vec<String> = window
        .view
        .stops()
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();
    assert_eq!(stops, ["shelf/2", "start"]);
}

#[test]
fn the_keyboard_goes_to_what_took_the_place() {
    let mut window = Window::new(4);
    window.click(1, NONE);
    window.app.remove(1);
    window.show();
    assert_eq!(window.focus(), "shelf/2");
    window.click(3, NONE);
    window.app.remove(3);
    window.show();
    assert_eq!(window.focus(), "shelf/2");
}

#[test]
fn a_dialog_takes_the_keyboard_and_gives_it_back() {
    let mut window = Window::new(4);
    window.click(1, NONE);
    window.app.question = true;
    window.show();
    assert_eq!(window.focus(), "no");
    window.key(Key::Tab, NONE);
    window.key(Key::Tab, NONE);
    assert_eq!(window.focus(), "no", "Tab stays inside");
    assert!(!window.view.set_focus(&"start".into()));
    let under = window.view.item(&"shelf/1".into()).unwrap().rect.center();
    window.view.pointer_down(under, CTRL);
    window.view.pointer_up(under, CTRL);
    window.settle();
    assert_eq!(window.selected(), [1], "what is under does not answer");
    let children = window.view.children(None);
    assert_eq!(children, [&Id::from("question")]);
    window.app.question = false;
    window.show();
    assert_eq!(window.focus(), "shelf/1");
}

#[test]
fn all_of_a_grid_is_there_for_who_listens() {
    let mut window = Window::new(5000);
    let view = &window.view;
    let grid: Id = "shelf".into();
    assert_eq!(view.first_child(Some(&grid), false), Some("shelf/0".into()));
    assert_eq!(
        view.first_child(Some(&grid), true),
        Some("shelf/4999".into())
    );
    let far: Id = "shelf/3000".into();
    assert_eq!(view.sibling(&far, true), Some("shelf/3001".into()));
    assert_eq!(view.sibling(&far, false), Some("shelf/2999".into()));
    assert_eq!(view.sibling(&"shelf/4999".into(), true), None);
    assert_eq!(view.parent(&far), Some(grid.clone()));
    assert_eq!(view.place_in_group(&far), Some((3000, 5000)));
    assert_eq!(view.number(&far).unwrap().len(), 2);
    assert!(view.can_focus(&far) && view.item(&far).is_none());

    // Scrolling makes other things, and is not a change of what there is.
    window.app.made.set(0);
    window.view.set_focus(&far);
    assert!(window.view.is_stale());
    window.show();
    assert!(window.app.made.get() < 60, "{:?}", window.app.made);
    assert!(window.view.item(&far).is_some());
    assert!(!window.view.take_changes().contains(&Change::Structure));
    let (_, sight) = window.view.in_sight(2.0).remove(0);
    let Sight { seen, near, .. } = &sight;
    assert!(seen.contains(&3000) && seen.len() < 40);
    assert!(near.start < seen.start && near.end > seen.end && near.len() < 60);
    assert!(sight.pixels > 200.0 && sight.columns > 1 && sight.rows > 1);

    window.view.choose_cell(&far, How::Only);
    window.settle();
    window.view.choose_cell(&"shelf/7".into(), How::Add);
    window.settle();
    let changes = window.view.take_changes();
    assert!(changes.contains(&Change::Selected(far.clone())));
    assert!(changes.contains(&Change::Selection(grid.clone())));
    assert_eq!(window.view.chosen_ids(&grid), ["shelf/7".into(), far]);
}

#[test]
fn files_from_outside_have_a_place() {
    let mut window = Window::new(6);
    let second = window.view.item(&"shelf/1".into()).unwrap().rect;
    let at = point(second.x + 4.0, second.center().y);
    assert_eq!(window.view.drop_over(Some(at)), Some(1));
    assert!(window.view.drop_mark().is_some());
    assert_eq!(window.view.drop_over(Some(point(690.0, 10.0))), None);
    window.view.drop_over(Some(at));
    assert_eq!(window.view.drop_over(None), None);
    assert!(window.view.drop_mark().is_none());
}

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
