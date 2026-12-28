use super::*;
use crate::ui::element::{ButtonKind, Sheet};
use crate::ui::grid::{Grid, Keys};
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

fn at_offset(
    root: Node,
    width: f32,
    height: f32,
    offset: &mut dyn FnMut(&Id, f32) -> f32,
) -> Vec<Item> {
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
    at_offset(root, width, height, &mut |_, _| 0.0)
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
    let items = at_offset(root, 100.0, 120.0, &mut |_, most| {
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
        aspect: 1.25,
        side: None,
        can_move: false,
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

    let far = at_offset(root(), 640.0, 560.0, &mut |_, most| most);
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
    let Node { element, .. } = cell(&"g".into(), 0);
    let Content::Cell(mut cell) = element.unwrap().content else {
        panic!("not a cell")
    };
    let metrics = Metrics::default();
    let upright = CellParts::new(place, &cell, &metrics).sheet;
    cell.sheet.angle = 90;
    let turned = CellParts::new(place, &cell, &metrics).sheet;
    assert!((upright.height / upright.width - 1.25).abs() < 0.01);
    assert!((turned.width / turned.height - 1.25).abs() < 0.01);
    for sheet in [upright, turned] {
        assert!(sheet.x >= PADDING && sheet.right() <= 200.0 - PADDING);
        assert_eq!(sheet.bottom(), upright.bottom());
    }
}
