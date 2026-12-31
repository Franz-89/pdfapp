use super::*;
use crate::ui::element::{ButtonKind, Cell, Page, Sheet};
use crate::ui::grid::{Dragging, Grid, Keys, Sheets};
use crate::ui::icons::Icon;

/// Every character is 8 wide.
pub struct Typewriter;

impl Measure for Typewriter {
    fn text(&mut self, text: &str, style: TextStyle, room: f32) -> Size {
        let long = text
            .lines()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let in_line = ((room / 8.0).floor() as usize).max(1);
        let lines: usize = text
            .lines()
            .map(|line| line.chars().count().div_ceil(in_line).max(1))
            .sum();
        size(
            (long.min(in_line) * 8) as f32,
            lines as f32 * style.line_height(),
        )
    }
}

fn at_offset(root: Node, width: f32, height: f32, offset: Offset) -> Vec<Item> {
    let asks = Asks {
        measure: &mut Typewriter,
        offset,
        cell: &|grid, index| Some(cell(grid, index)),
    };
    layout(root, size(width, height), asks)
}

fn cell(grid: &Id, index: usize) -> Node {
    let cell = Cell {
        sheet: Sheet {
            height_for_width: 1.25,
            angle: 0,
            picture: None,
            symbol: None,
            marks: None,
        },
        title: "File".into(),
        lines: Vec::new(),
        number: None,
        mark: None,
        is_selected: false,
        has_button: false,
    };
    let id = Id::of_cell(grid, index as u32);
    let remove = Node::symbol(format!("remove{index}"), "Remove", Icon::Close);
    Node::cell(id, "File", cell, vec![(Slot::Corner, remove)])
}

fn place(root: Node, width: f32, height: f32) -> Vec<Item> {
    at_offset(root, width, height, &mut |_, _, _| 0.0)
}

fn of<'a>(items: &'a [Item], id: &str) -> &'a Item {
    items
        .iter()
        .find(|item| item.element().is_some_and(|e| e.id().as_str() == id))
        .unwrap_or_else(|| panic!("no {id}"))
}

fn button(id: &'static str, name: &str) -> Node {
    Node::button(id, name, ButtonKind::Secondary)
}

#[test]
fn a_line_gives_what_is_left_to_what_fills() {
    let root = Node::line(vec![
        Node::group("desk", "Desk", vec![])
            .width(Length::Fill)
            .height(Length::Fill),
        Node::group("panel", "Panel", vec![])
            .width(Length::Fixed(300.0))
            .height(Length::Fill),
    ])
    .width(Length::Fill)
    .height(Length::Fill);
    let items = place(root, 1000.0, 600.0);
    assert_eq!(of(&items, "desk").rect, rect(0.0, 0.0, 700.0, 600.0));
    assert_eq!(of(&items, "panel").rect, rect(700.0, 0.0, 300.0, 600.0));
}

#[test]
fn a_centred_column_is_in_the_middle() {
    let root = Node::column(vec![button("a", "abcd"), button("b", "ab")])
        .spacing(8.0)
        .align(Align::Center, Align::Center)
        .width(Length::Fill)
        .height(Length::Fill);
    let items = place(root, 200.0, 172.0);
    // 32 + 8 + 32 = 72, so 50 are left above and below.
    assert_eq!(of(&items, "a").rect, rect(72.0, 50.0, 56.0, 32.0));
    assert_eq!(of(&items, "b").rect, rect(80.0, 90.0, 40.0, 32.0));
}

#[test]
fn what_does_not_fit_starts_at_the_beginning() {
    let root = Node::column(vec![button("a", "a"), button("b", "b")])
        .align(Align::Center, Align::Start)
        .height(Length::Fill);
    assert_eq!(of(&place(root, 200.0, 40.0), "a").rect.y, 0.0);
}

#[test]
fn text_wraps_and_makes_its_line_taller() {
    let text = "a".repeat(30);
    let root = Node::line(vec![
        Node::space(20.0, 1.0),
        Node::text("t", text, TextStyle::Body).width(Length::Fill),
    ])
    .width(Length::Fill);
    let items = place(root, 100.0, 500.0);
    // Ten characters in 80, three lines.
    assert_eq!(of(&items, "t").rect, rect(20.0, 0.0, 80.0, 60.0));
}

#[test]
fn a_check_box_grows_with_its_text() {
    let long = "a".repeat(20);
    let root = Node::column(vec![Node::check_box("c", long, false)]);
    let items = place(root, 108.0, 500.0);
    assert_eq!(of(&items, "c").rect.height, 52.0);
}

#[test]
fn the_most_wide_is_respected() {
    let root = Node::column(vec![
        Node::edit("e", "Field", "")
            .width(Length::Fill)
            .max_width(120.0),
    ])
    .align(Align::Start, Align::Center)
    .width(Length::Fill);
    assert_eq!(
        of(&place(root, 200.0, 100.0), "e").rect,
        rect(40.0, 0.0, 120.0, 32.0)
    );
}

#[test]
fn a_scroll_area_moves_and_cuts_its_content() {
    let rows = (0..10).map(|n| Node::row(format!("r{n}"), "Row")).collect();
    let root = Node::column(vec![
        Node::space(10.0, 20.0),
        Node::scroll("s", "Rows", Node::list("l", "Rows", rows)),
    ])
    .width(Length::Fill)
    .height(Length::Fill);
    let mut asked = 0.0;
    let items = at_offset(root, 100.0, 120.0, &mut |_, most, _| {
        asked = most;
        50.0
    });
    let area = of(&items, "s");
    assert_eq!(area.rect, rect(0.0, 20.0, 100.0, 100.0));
    assert_eq!(area.scroll_range(), 260.0);
    assert_eq!(asked, 260.0);
    assert_eq!(of(&items, "r0").rect.y, -30.0);
    assert!(of(&items, "r0").visible().is_empty());
    // The bar has its own room.
    assert_eq!(of(&items, "r1").visible(), rect(0.0, 20.0, 88.0, 22.0));
}

#[test]
fn an_area_in_another_is_cut_by_both() {
    let row = Node::list("l", "Rows", vec![Node::row("r", "Row")]);
    let inner = Node::scroll("inner", "Inner", row).height(Length::Fixed(90.0));
    let inside = Node::column(vec![Node::space(10.0, 80.0), inner]).width(Length::Fill);
    let items = place(Node::scroll("outer", "Outer", inside), 100.0, 100.0);
    assert_eq!(of(&items, "r").rect, rect(0.0, 80.0, 88.0, 36.0));
    assert_eq!(of(&items, "r").clip, rect(0.0, 80.0, 88.0, 20.0));
}

#[test]
fn items_know_what_they_are_in() {
    let root = Node::group(
        "g",
        "Group",
        vec![
            Node::column(vec![button("a", "a")]).on(Surface::Panel),
            button("b", "b"),
        ],
    );
    let items = place(root, 100.0, 100.0);
    let names: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item.element().map(|e| e.id().as_str()),
                item.parent,
                item.end,
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            (Some("g"), None, 4),
            (None, Some(0), 3),
            (Some("a"), Some(0), 3),
            (Some("b"), Some(0), 4),
        ]
    );
}

#[test]
fn a_grid_makes_only_what_can_be_seen() {
    let grid = Grid {
        keys: Keys::new((0..5000).collect()),
        selected: Default::default(),
        sheets: Sheets::Fit { aspect: 1.25 },
        dragging: Dragging::Nothing,
        plain_selects: true,
    };
    let root = || Node::grid("g", "Files", grid.clone());
    let items = place(root(), 640.0, 560.0);
    let plan = of(&items, "g").plan.unwrap();
    assert_eq!(of(&items, "g").content_height, plan.height);
    assert!(items.len() < 80, "{}", items.len());
    assert_eq!(of(&items, "g/0").parent, Some(0));
    // The button is on the corner of its sheet, inside the element.
    let button = of(&items, "remove0");
    assert!(
        items[button.parent.unwrap()]
            .element()
            .unwrap()
            .id()
            .as_str()
            == "g/0"
    );

    let far = at_offset(root(), 640.0, 560.0, &mut |_, most, _| most);
    assert!(
        far.iter()
            .any(|item| item.element().unwrap().id().as_str() == "g/4999")
    );
    assert!(
        !far.iter()
            .any(|item| item.element().unwrap().id().as_str() == "g/0")
    );
    assert_eq!(of(&far, "g/4999").visible(), of(&far, "g/4999").rect);
}

#[test]
fn a_dialog_covers_what_is_under_it() {
    let dialog = Node::dialog("d", "Question", vec![button("yes", "Yes")]);
    let shade = Node::column(vec![dialog])
        .align(Align::Center, Align::Center)
        .width(Length::Fill)
        .height(Length::Fill)
        .on(Surface::Shade);
    let root = Node::layers(vec![Node::column(vec![button("a", "a")]), shade]);
    let items = place(root, 200.0, 100.0);
    assert!(of(&items, "a").is_covered);
    assert!(!of(&items, "yes").is_covered);
    assert_eq!(
        of(&items, "yes").rect.center(),
        crate::ui::point(100.0, 50.0)
    );
}

#[test]
fn a_turned_sheet_is_inside_its_room() {
    let place = rect(0.0, 0.0, 200.0, 300.0);
    let parts = |angle| {
        let mut element = cell(&"g".into(), 0).into_element().unwrap();
        if let Content::Cell(cell) = &mut element.content {
            cell.sheet.angle = angle;
        }
        CellParts::new(place, &element, &Metrics::default()).unwrap()
    };
    let (upright, turned) = (parts(0).sheet, parts(90).sheet);
    assert!((upright.height / upright.width - 1.25).abs() < 0.01);
    assert!((turned.width / turned.height - 1.25).abs() < 0.01);
    for sheet in [upright, turned] {
        assert!(sheet.x >= PADDING && sheet.right() <= 200.0 - PADDING);
        assert_eq!(sheet.bottom(), upright.bottom());
    }
}

#[test]
fn a_cut_is_between_a_page_and_the_one_before() {
    let page = |grid: &Id, index: usize| {
        let page = Page {
            sheet: Sheet {
                height_for_width: 1.414,
                angle: 0,
                picture: None,
                symbol: None,
                marks: None,
            },
            number: (index + 1).to_string(),
            detail: None,
            has_details: true,
            tint: None,
            is_selected: false,
            hides_selection: true,
            is_left_out: false,
        };
        let cut = Node::cut(format!("cut{index}"), "Cut here", false);
        let id = Id::of_cell(grid, index as u32);
        Node::page(id, "Page", page, vec![(Slot::Before, cut)])
    };
    let grid = Grid {
        keys: Keys::new((0..9).collect()),
        selected: Default::default(),
        sheets: Sheets::Pages {
            width: 122,
            tallest: Some(1.414),
            has_details: true,
        },
        dragging: Dragging::Selects,
        plain_selects: false,
    };
    let asks = Asks {
        measure: &mut Typewriter,
        offset: &mut |_, _, _| 0.0,
        cell: &|grid, index| Some(page(grid, index)),
    };
    let items = layout(Node::grid("g", "Pages", grid), size(660.0, 560.0), asks);
    let cut = of(&items, "cut1").rect;
    let middle = (of(&items, "g/0").rect.right() + of(&items, "g/1").rect.x) / 2.0;
    assert!((cut.center().x - middle).abs() < 0.01);
    // Also at the start of a row, in the room beside it.
    let cut = of(&items, "cut4").rect;
    assert!(cut.x >= 0.0 && cut.right() <= of(&items, "g/4").rect.x + PADDING);
}

#[test]
fn buttons_are_in_pairs_when_all_of_them_fit() {
    let names = ["Turn", "Copy", "Delete pages"];
    let pairs = |room| {
        let pairs = Node::pairs(names.map(|name| button(name, name)).into()).spacing(8.0);
        let items = place(
            Node::column(vec![pairs, button("next", "Next")]),
            room,
            400.0,
        );
        ["Turn", "Copy", "Delete pages", "next"].map(|name| of(&items, name).rect)
    };
    let [first, second, last, next] = pairs(300.0);
    assert_eq!((first.y, first.width), (second.y, 146.0));
    assert_eq!((last.x, last.width), (0.0, 300.0));
    assert_eq!((last.y, next.y), (first.bottom() + 8.0, last.bottom()));
    let [first, second, last, next] = pairs(220.0);
    assert_eq!((second.x, second.width), (0.0, 220.0));
    assert_eq!(second.y, first.bottom() + 8.0);
    assert_eq!(next.y, last.bottom());
}

#[test]
fn a_text_can_stay_on_one_line() {
    let text = |room| {
        let text = Node::text("t", "Annual report", TextStyle::Body).one_line();
        of(&place(Node::column(vec![text]), room, 100.0), "t").rect
    };
    assert_eq!(text(500.0).width, 104.0);
    assert_eq!((text(50.0).width, text(50.0).height), (50.0, 20.0));
}
