//! Gives every node of a tree its place.

use super::element::{Align, Axis, Content, Element, Kind, Length, Node, Stack, TextStyle};
use super::geometry::{Point, Rect, Size, rect, size};
use super::{Id, Picture, Surface};

/// Measures of the controls of Windows 11.
pub mod metrics {
    pub const CONTROL_HEIGHT: f32 = 32.0;
    pub const BUTTON_PADDING: f32 = 12.0;
    /// The square of a check box and the circle of a radio button.
    pub const MARK: f32 = 20.0;
    pub const MARK_GAP: f32 = 8.0;
    pub const ROW_HEIGHT: f32 = 36.0;
    pub const ROW_PADDING: f32 = 12.0;
    pub const PROGRESS_HEIGHT: f32 = 4.0;
    /// Where the pointer finds a scroll bar.
    pub const SCROLL_BAR: f32 = 12.0;
    pub const FIELD_PADDING: f32 = 10.0;
    /// The symbol at the start of a field, with its distance from the text.
    pub const FIELD_ICON: f32 = 24.0;
}

use metrics::*;

/// Knows how large a text is. The room can be infinite.
pub trait Measure {
    fn text(&mut self, text: &str, style: TextStyle, room: f32) -> Size;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    Element(Element),
    Picture(Picture),
    Surface(Surface),
}

/// Something to draw, in its place. The items are in the order in which they are drawn and
/// read; the content of a container follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub drawn: Drawn,
    pub rect: Rect,
    /// What can be seen of the window from here: the room of the scroll area it is in.
    pub clip: Rect,
    /// The element it is in.
    pub parent: Option<usize>,
    /// The items from the next one to this, excluded, are inside.
    pub end: usize,
    /// How tall the content of a scroll area is.
    pub content_height: f32,
}

impl Item {
    pub fn element(&self) -> Option<&Element> {
        match &self.drawn {
            Drawn::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn visible(&self) -> Rect {
        self.rect.intersect(&self.clip)
    }

    pub fn is_at(&self, at: Point) -> bool {
        self.rect.contains(at) && self.clip.contains(at)
    }

    /// How far a scroll area can move.
    pub fn scroll_range(&self) -> f32 {
        (self.content_height - self.rect.height).max(0.0)
    }
}

/// Lays the tree out in a window. `offset` tells how far down a scroll area is, given the most
/// it can be.
pub fn layout(
    root: Node,
    window: Size,
    measure: &mut dyn Measure,
    offset: &mut dyn FnMut(&Id, f32) -> f32,
) -> Vec<Item> {
    let mut placer = Placer {
        measure,
        offset,
        items: Vec::new(),
    };
    let room = rect(0.0, 0.0, window.width, window.height);
    placer.place(root, room, room, None);
    placer.items
}

struct Placer<'a> {
    measure: &'a mut dyn Measure,
    offset: &'a mut dyn FnMut(&Id, f32) -> f32,
    items: Vec<Item>,
}

impl Placer<'_> {
    /// `place` is the final rectangle: whoever contains the node has measured it.
    fn place(&mut self, node: Node, place: Rect, clip: Rect, parent: Option<usize>) {
        let first = self.items.len();
        let mut add = |drawn| {
            self.items.push(Item {
                drawn,
                rect: place,
                clip,
                parent,
                end: 0,
                content_height: 0.0,
            })
        };
        if let Kind::Stack(Stack { surface, .. }, _) = &node.kind
            && let Some(surface) = surface
        {
            add(Drawn::Surface(*surface));
        }
        if let Kind::Picture(picture, _) = &node.kind {
            add(Drawn::Picture(*picture));
        }
        let own = self.items.len();
        let id = node.element.as_ref().map(|element| element.id.clone());
        let mut parent = parent;
        if let Some(element) = node.element {
            self.items.push(Item {
                drawn: Drawn::Element(element),
                rect: place,
                clip,
                parent,
                end: 0,
                content_height: 0.0,
            });
            parent = Some(own);
        }
        let inside = self.items.len();

        match node.kind {
            Kind::Leaf | Kind::Picture(..) => {}
            Kind::Stack(stack, children) => self.stack(stack, children, place, clip, parent),
            Kind::Scroll(child) => {
                let mut width = place.width;
                let mut height = measure(&child, self.measure, width).height;
                if height > place.height {
                    // Nothing goes under the bar.
                    width = (width - SCROLL_BAR).max(0.0);
                    height = measure(&child, self.measure, width).height;
                }
                let height = height.max(place.height);
                self.items[own].content_height = height;
                let range = (height - place.height).max(0.0);
                let id = id.expect("a scroll area is an element");
                let down = (self.offset)(&id, range);
                let content = rect(place.x, place.y - down, width, height);
                self.place(*child, content, clip.intersect(&place), parent);
            }
        }
        let end = self.items.len();
        for item in &mut self.items[first..inside] {
            item.end = end;
        }
    }

    fn stack(
        &mut self,
        stack: Stack,
        children: Vec<Node>,
        place: Rect,
        clip: Rect,
        parent: Option<usize>,
    ) {
        let [left, top, right, bottom] = stack.padding;
        let inner = rect(
            place.x + left,
            place.y + top,
            (place.width - left - right).max(0.0),
            (place.height - top - bottom).max(0.0),
        );
        let mut sizes = sizes(&stack, &children, self.measure, inner.width);
        let gaps = stack.spacing * children.len().saturating_sub(1) as f32;
        let (room, used): (f32, f32) = match stack.axis {
            Axis::Horizontal => (inner.width, sizes.iter().map(|s| s.width).sum()),
            Axis::Vertical => {
                let fills = |node: &Node| node.height == Length::Fill;
                let fixed: f32 = children
                    .iter()
                    .zip(&sizes)
                    .filter(|(node, _)| !fills(node))
                    .map(|(_, size)| size.height)
                    .sum();
                let filling = children.iter().filter(|node| fills(node)).count();
                let share = ((inner.height - fixed - gaps) / filling.max(1) as f32).max(0.0);
                for (node, size) in children.iter().zip(&mut sizes) {
                    if fills(node) {
                        size.height = share;
                    }
                }
                (inner.height, sizes.iter().map(|s| s.height).sum())
            }
        };
        let mut at = shift(stack.along, room - used - gaps);
        for (child, mut size) in children.into_iter().zip(sizes) {
            let place = match stack.axis {
                Axis::Horizontal => {
                    if child.height == Length::Fill {
                        size.height = inner.height;
                    }
                    let y = inner.y + shift(stack.across, inner.height - size.height);
                    let place = rect(inner.x + at, y, size.width, size.height);
                    at += size.width + stack.spacing;
                    place
                }
                Axis::Vertical => {
                    let x = inner.x + shift(stack.across, inner.width - size.width);
                    let place = rect(x, inner.y + at, size.width, size.height);
                    at += size.height + stack.spacing;
                    place
                }
            };
            self.place(child, place, clip, parent);
        }
    }
}

/// Where to start, with this much room left. What does not fit starts at the beginning.
fn shift(align: Align, left: f32) -> f32 {
    let left = left.max(0.0);
    match align {
        Align::Start => 0.0,
        Align::Center => left / 2.0,
        Align::End => left,
    }
}

fn measure(node: &Node, texts: &mut dyn Measure, room: f32) -> Size {
    let room = match node.width {
        Length::Fixed(width) => width,
        _ => room.min(node.max_width),
    };
    let content = match &node.kind {
        Kind::Leaf => {
            let element = node.element.as_ref().expect("a leaf is an element");
            leaf(element, texts, room)
        }
        Kind::Picture(_, size) => *size,
        Kind::Scroll(child) => measure(child, texts, room),
        Kind::Stack(stack, children) => {
            let [left, top, right, bottom] = stack.padding;
            let sizes = sizes(stack, children, texts, room - left - right);
            let gaps = stack.spacing * children.len().saturating_sub(1) as f32;
            let sum = |of: fn(&Size) -> f32| sizes.iter().map(of).sum::<f32>() + gaps;
            let most = |of: fn(&Size) -> f32| sizes.iter().map(of).fold(0.0, f32::max);
            let (width, height) = match stack.axis {
                Axis::Horizontal => (sum(|s| s.width), most(|s| s.height)),
                Axis::Vertical => (most(|s| s.width), sum(|s| s.height)),
            };
            size(width + left + right, height + top + bottom)
        }
    };
    let width = match node.width {
        Length::Fixed(width) => width,
        Length::Fill if room.is_finite() => room,
        _ => content.width.min(room),
    };
    let height = match node.height {
        Length::Fixed(height) => height,
        _ => content.height,
    };
    size(width, height)
}

/// The sizes of the children of a stack this wide. Along a line, those that fill share what
/// the others leave.
fn sizes(stack: &Stack, children: &[Node], texts: &mut dyn Measure, room: f32) -> Vec<Size> {
    let room = room.max(0.0);
    if stack.axis == Axis::Vertical {
        return children
            .iter()
            .map(|child| measure(child, texts, room))
            .collect();
    }
    let fills = |node: &Node| node.width == Length::Fill;
    let mut left = room - stack.spacing * children.len().saturating_sub(1) as f32;
    let mut sizes = vec![Size::default(); children.len()];
    for (child, size) in children.iter().zip(&mut sizes) {
        if !fills(child) {
            *size = measure(child, texts, left.max(0.0));
            left -= size.width;
        }
    }
    let filling = children.iter().filter(|child| fills(child)).count();
    let share = (left / filling.max(1) as f32).max(0.0);
    for (child, size) in children.iter().zip(&mut sizes) {
        if fills(child) {
            *size = measure(child, texts, share);
        }
    }
    sizes
}

fn leaf(element: &Element, texts: &mut dyn Measure, room: f32) -> Size {
    let name = element.name.as_str();
    match &element.content {
        Content::Text { style, .. } => texts.text(name, *style, room),
        Content::Button(_) => {
            let text = texts.text(name, TextStyle::Body, f32::INFINITY);
            size(text.width + 2.0 * BUTTON_PADDING, CONTROL_HEIGHT)
        }
        Content::CheckBox { .. } | Content::Radio { .. } => {
            let mark = MARK + MARK_GAP;
            let text = texts.text(name, TextStyle::Body, (room - mark).max(0.0));
            let around = CONTROL_HEIGHT - TextStyle::Body.line_height();
            size(
                mark + text.width,
                (text.height + around).max(CONTROL_HEIGHT),
            )
        }
        Content::Row { detail, .. } => {
            let text = texts.text(name, TextStyle::Body, f32::INFINITY);
            let more = match detail {
                Some(detail) => texts.text(detail, TextStyle::Caption, f32::INFINITY),
                None => Size::default(),
            };
            let detail_height = if detail.is_some() {
                TextStyle::Caption.line_height()
            } else {
                0.0
            };
            size(
                text.width.max(more.width) + 2.0 * ROW_PADDING,
                ROW_HEIGHT + detail_height,
            )
        }
        Content::Progress { .. } => size(0.0, PROGRESS_HEIGHT),
        Content::Edit { .. } | Content::Password { .. } | Content::Combo { .. } => {
            size(0.0, CONTROL_HEIGHT)
        }
        Content::List | Content::Choice | Content::Group | Content::Scroll => Size::default(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ui::element::ButtonKind;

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

    fn place(root: Node, width: f32, height: f32) -> Vec<Item> {
        layout(root, size(width, height), &mut Typewriter, &mut |_, _| 0.0)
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
        let items = layout(root, size(100.0, 120.0), &mut Typewriter, &mut |_, most| {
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
}
