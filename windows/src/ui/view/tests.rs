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
