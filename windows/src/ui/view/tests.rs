use super::super::element::{ButtonKind, TextStyle};
use super::super::geometry::{point, size};
use super::super::layout::tests::Typewriter;
use super::super::node::{Length, Node};
use super::*;

/// A window with everything that can take the keyboard.
struct Form {
    checked: bool,
    side: usize,
    can_start: bool,
    rows: usize,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            checked: false,
            side: 1,
            can_start: true,
            rows: 20,
        }
    }
}

impl App for Form {
    fn title(&self) -> String {
        "Form".into()
    }

    fn view(&self) -> Node {
        let rows = (0..self.rows)
            .map(|n| Node::row(format!("row{n}"), format!("Row {n}")))
            .collect();
        Node::column(vec![
            Node::text("title", "Title", TextStyle::Subtitle),
            Node::edit("name", "Name", ""),
            Node::check_box("check", "Check", self.checked),
            Node::choice(
                "side",
                "Side",
                [("left", "Left"), ("middle", "Middle"), ("right", "Right")],
                Some(self.side),
            ),
            Node::button("start", "Start", ButtonKind::Primary).enabled(self.can_start),
            Node::scroll("area", "Rows", Node::list("rows", "Rows", rows)),
            Node::button("more", "More", ButtonKind::Link),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Toggled(_) => self.checked = !self.checked,
            Event::Selected(id) => {
                self.side = ["left", "middle", "right"]
                    .iter()
                    .position(|side| *side == id.as_str())
                    .unwrap();
            }
            _ => {}
        }
    }
}

struct Window {
    app: Form,
    view: View,
}

impl Window {
    fn new(app: Form) -> Window {
        let mut window = Window {
            app,
            view: View::new(),
        };
        window.show();
        window.view.take_changes();
        window
    }

    fn show(&mut self) {
        // The list has 400 - 28 - 32 - 32 - 96 - 32 - 32 = 148 pixels.
        self.view
            .show(&self.app, size(300.0, 400.0), &mut Typewriter);
    }

    fn settle(&mut self) -> Vec<String> {
        let events = self.view.take_events();
        let names = events.iter().map(|event| format!("{event:?}")).collect();
        for event in events {
            self.app.handle(event);
        }
        self.show();
        names
    }

    fn key(&mut self, key: Key) -> Vec<String> {
        self.view.key_down(key, Held::default());
        self.view.key_up(key);
        self.settle()
    }

    fn click(&mut self, id: &str) -> Vec<String> {
        let at = self.view.item(&id.into()).unwrap().rect.center();
        self.view.pointer_down(at, Held::default());
        self.view.pointer_up(at, Held::default());
        self.settle()
    }

    fn focus(&self) -> &str {
        self.view.focus().map_or("", Id::as_str)
    }

    fn look(&self, id: &str) -> Look {
        self.view.look(self.view.element(&id.into()).unwrap())
    }
}

#[test]
fn tab_goes_through_the_window_and_round() {
    let mut window = Window::new(Form::default());
    let mut order = Vec::new();
    for _ in 0..7 {
        window.key(Key::Tab);
        order.push(window.focus().to_owned());
    }
    // The choice is one stop, on what is chosen, and the list one, on its first row.
    assert_eq!(
        order,
        ["name", "check", "middle", "start", "row0", "more", "name"]
    );
    window.key(Key::BackTab);
    assert_eq!(window.focus(), "more");
}

#[test]
fn what_is_disabled_is_skipped() {
    let mut window = Window::new(Form {
        can_start: false,
        ..Form::default()
    });
    window.view.set_focus(&"middle".into());
    window.key(Key::Tab);
    assert_eq!(window.focus(), "row0");
    assert!(!window.view.set_focus(&"start".into()));
    assert!(!window.view.set_focus(&"title".into()));
    assert!(window.click("start").is_empty());
}

#[test]
fn arrows_choose_among_radio_buttons_and_go_round() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"middle".into());
    assert_eq!(window.key(Key::Down), ["Selected(#right)"]);
    assert_eq!(window.key(Key::Down), ["Selected(#left)"]);
    assert_eq!(window.key(Key::Up), ["Selected(#right)"]);
    assert_eq!((window.app.side, window.focus()), (2, "right"));
}

#[test]
fn arrows_move_in_a_list_and_enter_uses_the_row() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"row0".into());
    assert!(window.key(Key::Up).is_empty());
    assert_eq!(window.focus(), "row0");
    window.key(Key::Down);
    assert_eq!(window.focus(), "row1");
    assert_eq!(window.key(Key::Enter), ["Pressed(#row1)"]);
    window.key(Key::End);
    assert_eq!(window.focus(), "row19");
    window.key(Key::PageUp);
    assert_eq!(window.focus(), "row15");
    // Tab goes back to where the keyboard was in the list.
    window.key(Key::Tab);
    window.key(Key::BackTab);
    assert_eq!(window.focus(), "row15");
}

#[test]
fn the_focus_scrolls_into_view() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"row0".into());
    window.key(Key::End);
    let row = window.view.item(&"row19".into()).unwrap();
    assert_eq!(row.visible(), row.rect);
    window.key(Key::Home);
    let row = window.view.item(&"row0".into()).unwrap();
    assert_eq!(row.visible(), row.rect);
}

#[test]
fn space_acts_when_it_goes_up() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"check".into());
    window.view.key_down(Key::Space, Held::default());
    assert!(window.look("check").pressed);
    assert!(window.view.take_events().is_empty());
    window.view.key_up(Key::Space);
    assert_eq!(window.settle(), ["Toggled(#check)"]);
    assert!(window.app.checked);
    assert!(!window.look("check").pressed);
}

#[test]
fn a_click_that_ends_elsewhere_does_nothing() {
    let mut window = Window::new(Form::default());
    let at = window.view.item(&"check".into()).unwrap().rect.center();
    window.view.pointer_down(at, Held::default());
    assert!(window.look("check").pressed);
    window
        .view
        .pointer_moved(point(200.0, 5.0), Held::default());
    assert!(!window.look("check").pressed);
    window.view.pointer_up(point(200.0, 5.0), Held::default());
    assert!(window.settle().is_empty());
    assert_eq!(window.click("check"), ["Toggled(#check)"]);
}

#[test]
fn the_focus_is_drawn_only_for_the_keyboard() {
    let mut window = Window::new(Form::default());
    window.click("check");
    assert_eq!(window.focus(), "check");
    assert!(!window.look("check").focused);
    window.key(Key::Space);
    assert!(window.look("check").focused);
}

#[test]
fn when_what_has_the_keyboard_goes_the_next_one_gets_it() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"start".into());
    window.view.take_changes();
    window.app.can_start = false;
    window.show();
    assert_eq!(window.focus(), "row0");
    let changes = window.view.take_changes();
    assert!(changes.contains(&Change::Enabled("start".into())));
    assert!(changes.contains(&Change::Focus(Some("row0".into()))));

    window.app.rows = 0;
    window.show();
    assert_eq!(window.focus(), "more");
    assert!(window.view.take_changes().contains(&Change::Structure));
}

#[test]
fn changes_are_told_once_and_only_when_there_are() {
    let mut window = Window::new(Form::default());
    window.show();
    assert!(window.view.take_changes().is_empty());
    window.click("check");
    let changes = window.view.take_changes();
    assert_eq!(
        changes,
        [
            Change::Focus(Some("check".into())),
            Change::Checked("check".into())
        ]
    );
    assert!(window.view.take_changes().is_empty());
}

/// A progress moves many times in a second, and a text that has to be heard is new only once.
#[test]
fn who_listens_is_not_told_too_much() {
    let tree = |done: f32, words: Option<&str>, name: &str| {
        let words = words.map(|words| Node::text("words", words, TextStyle::Body).told());
        let others = [
            Node::progress("progress", "Progress", Some(done)),
            Node::button("button", name, ButtonKind::Secondary),
        ];
        Node::column(others.into_iter().chain(words).collect())
    };
    let mut view = View::new();
    show(&mut view, tree(0.1, None, "One"));
    view.take_changes();
    show(&mut view, tree(0.104, None, "One"));
    assert_eq!(view.take_changes(), []);
    show(&mut view, tree(0.11, Some("Wrong"), "One"));
    let changes = view.take_changes();
    assert!(
        changes.contains(&Change::Told("words".into())),
        "{changes:?}"
    );
    assert!(
        changes.contains(&Change::Value("progress".into())),
        "{changes:?}"
    );
    show(&mut view, tree(0.11, Some("Wrong"), "One"));
    assert_eq!(view.take_changes(), []);

    // The name is part of what is said when the keyboard comes, and only where it stays.
    show(&mut view, tree(0.11, Some("Wrong"), "Two"));
    assert!(view.set_focus(&"button".into()));
    assert_eq!(view.take_changes(), [Change::Focus(Some("button".into()))]);

    // Of two places in a moment only the last is told.
    let two = || {
        let buttons = ["one", "two"].map(|id| Node::button(id, id, ButtonKind::Secondary));
        Node::column(buttons.into())
    };
    show(&mut view, two());
    view.take_changes();
    view.set_focus(&"one".into());
    view.set_focus(&"two".into());
    assert_eq!(view.take_changes(), [Change::Focus(Some("two".into()))]);
}

/// Pressed twice on what goes, the second time is for nothing. But who goes quickly from one thing
/// to another, near it and new, wants it.
#[test]
fn a_quick_press_is_lost_only_on_what_has_taken_the_place() {
    let small = |id: &str| {
        Node::button(id, id, ButtonKind::Secondary)
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(24.0))
    };
    let line = |ids: [&str; 2]| Node::line(ids.map(small).into());
    let mut view = View::new();
    let pressed = |view: &mut View| -> Vec<String> {
        let events = view.take_events().into_iter();
        let of = |event| match event {
            Event::Pressed(id) => Some(id.as_str().to_owned()),
            _ => None,
        };
        events.filter_map(of).collect()
    };
    let mut press = |after: [&str; 2], x: f32, scrolls: bool| {
        show(&mut view, line(["a", "b"]));
        view.take_events();
        view.pointer_down(point(25.0, 10.0), Held::default());
        view.pointer_up(point(25.0, 10.0), Held::default());
        assert_eq!(pressed(&mut view), ["a"]);
        show(&mut view, line(after));
        if scrolls {
            view.forget_press();
        }
        view.pointer_again(point(x, 10.0), Held::default());
        view.pointer_up(point(x, 10.0), Held::default());
        pressed(&mut view)
    };
    assert_eq!(press(["c", "d"], 22.0, false), [""; 0]);
    assert_eq!(press(["c", "d"], 35.0, false), ["d"]);
    assert_eq!(press(["a", "d"], 22.0, false), ["a"]);
    assert_eq!(press(["c", "d"], 22.0, true), ["c"]);
}

/// The words that say more go to who is using the window: with the keyboard, or with the mouse.
#[test]
fn the_tip_is_of_the_last_thing_used() {
    let button = |id: &str| Node::button(id, id, ButtonKind::Secondary).tip("More");
    let mut view = View::new();
    show(&mut view, Node::column(vec![button("one"), button("two")]));
    view.pointer_moved(point(5.0, 5.0), Held::default());
    assert_eq!(view.hovered(), Some(&"one".into()));
    view.key_down(Key::Tab, Held::default());
    view.key_down(Key::Tab, Held::default());
    assert_eq!(view.hovered(), None, "the pointer only lies there");
    assert_eq!(view.tip_of_focus().map(|tip| tip.0), Some(&"two".into()));
    // Windows says where the pointer is also when it has not moved.
    view.pointer_moved(point(5.0, 5.0), Held::default());
    assert!(view.tip_of_focus().is_some());
    // Nor when it is the window that moves.
    view.moved_under_pointer(point(9.0, 5.0));
    view.pointer_moved(point(9.0, 5.0), Held::default());
    assert!(view.tip_of_focus().is_some());
    view.pointer_moved(point(6.0, 5.0), Held::default());
    assert_eq!(view.hovered(), Some(&"one".into()));
    assert!(view.tip_of_focus().is_none());
    // A shortcut is a key too, after a click as well.
    view.pointer_down(point(6.0, 5.0), Held::default());
    view.pointer_up(point(6.0, 5.0), Held::default());
    view.uses_keys();
    assert_eq!(view.tip_of_focus().map(|tip| tip.0), Some(&"one".into()));
}

/// A tree that a test changes as it likes.
struct Any(Node);

impl App for Any {
    fn title(&self) -> String {
        "Any".into()
    }
    fn view(&self) -> Node {
        self.0.clone()
    }
    fn handle(&mut self, _: Event) {}
}

fn show(view: &mut View, node: Node) {
    view.show(&Any(node), size(200.0, 100.0), &mut Typewriter);
}

#[test]
fn every_kind_of_change_is_told() {
    let tree = |name: &str, detail: &str, done: f32, chosen: bool| {
        Node::column(vec![
            Node::text("name", name, TextStyle::Body),
            Node::row("row", "Row").detail(detail),
            Node::progress("progress", "Progress", Some(done)),
            Node::choice("side", "Side", [("left", "Left")], chosen.then_some(0)),
        ])
    };
    let mut view = View::new();
    let mut told = |node| {
        show(&mut view, node);
        view.take_changes()
    };
    told(tree("One", "Reading", 0.1, false));
    assert_eq!(told(tree("One", "Reading", 0.1, false)), []);
    assert_eq!(
        told(tree("Two", "Reading", 0.1, false)),
        [Change::Name("name".into())]
    );
    assert_eq!(
        told(tree("Two", "Damaged", 0.1, false)),
        [Change::Name("row".into())]
    );
    assert_eq!(
        told(tree("Two", "Damaged", 0.2, false)),
        [Change::Value("progress".into())]
    );
    assert_eq!(
        told(tree("Two", "Damaged", 0.2, true)),
        [Change::Selected("left".into())]
    );
}

#[test]
fn a_row_that_goes_leaves_the_keyboard_to_its_neighbour() {
    let rows = |ids: &[usize]| {
        let rows = ids
            .iter()
            .map(|n| Node::row(format!("row{n}"), format!("Row {n}")))
            .collect();
        Node::column(vec![
            Node::button("before", "Before", ButtonKind::Primary),
            Node::scroll("area", "Rows", Node::list("rows", "Rows", rows)),
            Node::button("after", "After", ButtonKind::Primary),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
    };
    let mut ids: Vec<usize> = (0..50).collect();
    let mut view = View::new();
    show(&mut view, rows(&ids));
    view.set_focus(&"row30".into());
    let down = view.scrolled(&"area".into());
    assert!(down > 0.0);
    ids.retain(|id| *id != 30);
    show(&mut view, rows(&ids));
    assert_eq!(view.focus(), Some(&"row31".into()));
    assert_eq!(view.scrolled(&"area".into()), down);

    // The last one leaves it to the one before, and the only one to what follows the list.
    view.set_focus(&"row49".into());
    ids.retain(|id| *id != 49);
    show(&mut view, rows(&ids));
    assert_eq!(view.focus(), Some(&"row48".into()));
    show(&mut view, rows(&[]));
    assert_eq!(view.focus(), Some(&"after".into()));
}

#[test]
fn nothing_in_a_disabled_area_can_be_used() {
    let rows = Node::list("rows", "Rows", vec![Node::row("row", "Row")]);
    let mut view = View::new();
    show(&mut view, Node::scroll("area", "Rows", rows).enabled(false));
    let at = view.item(&"row".into()).unwrap().rect.center();
    view.pointer_down(at, Held::default());
    view.pointer_up(at, Held::default());
    assert!(view.take_events().is_empty());
    assert!(view.stops().is_empty());
}

#[test]
fn a_pointer_that_is_taken_away_uses_nothing() {
    let mut window = Window::new(Form::default());
    let at = window.view.item(&"check".into()).unwrap().rect.center();
    window.view.pointer_down(at, Held::default());
    window.view.pointer_cancelled();
    assert!(!window.look("check").pressed);
    window.view.pointer_up(at, Held::default());
    assert!(window.settle().is_empty());

    let area: Id = "area".into();
    let bar = window
        .view
        .scroll_bar(window.view.item(&area).unwrap())
        .unwrap();
    window
        .view
        .pointer_down(bar.0.thumb.center(), Held::default());
    window.view.pointer_cancelled();
    window
        .view
        .pointer_moved(point(0.0, 5000.0), Held::default());
    assert_eq!(window.view.scrolled(&area), 0.0);
}

#[test]
fn what_is_disabled_while_pressed_is_not_used_when_it_comes_back() {
    let mut window = Window::new(Form::default());
    let at = window.view.item(&"start".into()).unwrap().rect.center();
    window.view.pointer_down(at, Held::default());
    for can_start in [false, true] {
        window.app.can_start = can_start;
        window.show();
    }
    assert!(!window.look("start").pressed);
    window.view.pointer_up(at, Held::default());
    assert!(window.settle().is_empty());
}

#[test]
fn tab_with_space_held_down_uses_nothing() {
    let mut window = Window::new(Form::default());
    window.view.set_focus(&"check".into());
    window.view.key_down(Key::Space, Held::default());
    window.view.key_down(Key::Tab, Held::default());
    assert!(!window.look("check").pressed);
    window.view.key_up(Key::Space);
    assert!(window.settle().is_empty());
}

/// An area of 100 with, inside, another that begins at 60 and is as tall as asked.
fn area_in_area(inner: f32) -> View {
    let long = Node::space(50.0, 1000.0);
    let inside = Node::column(vec![
        Node::space(10.0, 60.0),
        Node::scroll("inner", "Inner", long).height(Length::Fixed(inner)),
        Node::space(10.0, 60.0),
    ])
    .width(Length::Fill);
    let mut view = View::new();
    show(&mut view, Node::scroll("outer", "Outer", inside));
    view
}

#[test]
fn a_bar_that_is_out_of_sight_cannot_be_used() {
    let mut view = area_in_area(80.0);
    let inner = view.item(&"inner".into()).unwrap();
    assert_eq!(inner.visible().bottom(), 100.0);
    let (bar, _) = view.scroll_bar(inner).unwrap();
    // The end of the bar is at 138, under the edge of the outer area.
    let at = point(bar.track.center().x, 120.0);
    assert!(bar.track.contains(at));
    view.pointer_down(at, Held::default());
    view.pointer_up(at, Held::default());
    assert_eq!(view.scrolled(&"inner".into()), 0.0);
}

#[test]
fn the_wheel_goes_to_the_area_that_can_move() {
    let mut view = area_in_area(2000.0);
    let inner = view.item(&"inner".into()).unwrap();
    assert_eq!(inner.scroll_range(), 0.0);
    view.wheel(point(20.0, 80.0), 30.0);
    assert_eq!(view.scrolled(&"outer".into()), 30.0);
}

#[test]
fn the_wheel_moves_what_is_under_it_and_stops_at_the_ends() {
    let mut window = Window::new(Form::default());
    let area: Id = "area".into();
    let inside = window.view.item(&area).unwrap().rect.center();
    window.view.wheel(point(5.0, 5.0), 100.0);
    assert_eq!(window.view.scrolled(&area), 0.0);
    // A touchpad sends small amounts.
    for _ in 0..10 {
        window.view.wheel(inside, 1.5);
    }
    assert_eq!(window.view.scrolled(&area), 15.0);
    let row = window.view.item(&"row0".into()).unwrap().rect;
    window.show();
    assert_eq!(window.view.item(&"row0".into()).unwrap().rect, row);
    window.view.wheel(inside, 1e6);
    assert_eq!(window.view.scrolled(&area), 20.0 * 36.0 - 148.0);
    window.view.wheel(inside, -1e6);
    assert_eq!(window.view.scrolled(&area), 0.0);
}

#[test]
fn a_shorter_list_is_not_scrolled_past_its_end() {
    let mut window = Window::new(Form::default());
    let area: Id = "area".into();
    window.view.scroll_to(&area, 1e6);
    window.app.rows = 5;
    window.show();
    assert_eq!(window.view.scrolled(&area), 5.0 * 36.0 - 148.0);
    window.app.rows = 2;
    window.show();
    assert_eq!(window.view.scrolled(&area), 0.0);
    assert!(
        window
            .view
            .scroll_bar(window.view.item(&area).unwrap())
            .is_none()
    );
}

#[test]
fn the_bar_can_be_dragged() {
    let mut window = Window::new(Form::default());
    let area: Id = "area".into();
    let bar = |window: &Window| {
        let item = window.view.item(&area).unwrap();
        window.view.scroll_bar(item).unwrap()
    };
    let (start, _) = bar(&window);
    window
        .view
        .pointer_down(start.thumb.center(), Held::default());
    window
        .view
        .pointer_moved(point(0.0, 5000.0), Held::default());
    let (end, active) = bar(&window);
    assert!(active);
    assert_eq!(end.thumb.bottom(), end.track.bottom());
    window.view.pointer_up(point(0.0, 5000.0), Held::default());
    assert!(!bar(&window).1);
    // No row was used on the way.
    assert!(window.settle().is_empty());
}

#[test]
fn hidden_rows_cannot_be_clicked() {
    let mut window = Window::new(Form::default());
    let more = window.view.item(&"more".into()).unwrap().rect;
    let under = window
        .view
        .items()
        .iter()
        .filter(|item| item.rect.contains(more.center()))
        .count();
    assert!(under > 1, "rows continue below the list");
    assert_eq!(window.click("more"), ["Pressed(#more)"]);
}

#[test]
fn a_long_text_can_be_read_with_the_keyboard() {
    struct Licenses;
    impl App for Licenses {
        fn title(&self) -> String {
            "Licenses".into()
        }
        fn view(&self) -> Node {
            let text = Node::text("text", "line\n".repeat(50), TextStyle::Body);
            Node::scroll("area", "Licenses", text)
        }
        fn handle(&mut self, _: Event) {}
    }
    let mut view = View::new();
    view.show(&Licenses, size(200.0, 100.0), &mut Typewriter);
    let area: Id = "area".into();
    assert_eq!(view.stops(), std::slice::from_ref(&area));
    view.key_down(Key::Tab, Held::default());
    view.key_down(Key::PageDown, Held::default());
    assert_eq!(view.scrolled(&area), 90.0);
    view.key_down(Key::End, Held::default());
    assert_eq!(view.scrolled(&area), 900.0);
}

#[test]
fn elements_are_a_tree_for_screen_readers() {
    let window = Window::new(Form::default());
    let view = &window.view;
    let names =
        |ids: Vec<&Id>| -> Vec<String> { ids.iter().map(|id| id.as_str().to_owned()).collect() };
    assert_eq!(
        names(view.children(None)),
        ["title", "name", "check", "side", "start", "area", "more"]
    );
    assert_eq!(
        names(view.children(Some(&"side".into()))),
        ["left", "middle", "right"]
    );
    assert_eq!(view.parent(&"row3".into()), Some("rows".into()));
    assert_eq!(view.parent(&"rows".into()), Some("area".into()));
    let at = view.item(&"left".into()).unwrap().rect.center();
    assert_eq!(view.element_at(at), Some(&"left".into()));
    let number = view.number(&"row3".into());
    assert!(number.is_some() && number != view.number(&"row4".into()));
}
