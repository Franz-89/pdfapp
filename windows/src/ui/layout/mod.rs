//! Gives every node of a tree its place.

pub mod metrics;
#[cfg(test)]
pub(crate) mod tests;

use super::element::{Button, ButtonKind, Cell, Content, Element, Id, Picture, Surface, TextStyle};
use super::geometry::{Point, Rect, Size, rect, size};
use super::grid::{GridPlan, PADDING};
use super::node::{Align, Axis, Kind, Length, Node, Slot, Stack};

use metrics::*;

/// Knows how large a text is. The room can be infinite.
pub trait Measure {
    fn text(&mut self, text: &str, style: TextStyle, room: f32) -> Size;

    fn metrics(&self) -> Metrics {
        Metrics::default()
    }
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
    /// Where the things of a grid are.
    pub plan: Option<GridPlan>,
    /// A dialog is open above it: it can only be looked at.
    pub is_covered: bool,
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

/// What the layout asks while it goes on.
pub struct Asks<'a> {
    pub measure: &'a mut dyn Measure,
    /// How far down a scroll area is, given the most it can be.
    pub offset: &'a mut dyn FnMut(&Id, f32) -> f32,
    /// Something of a grid, by its position.
    pub cell: &'a dyn Fn(&Id, usize) -> Option<Node>,
}

/// Lays the tree out in a window.
pub fn layout(root: Node, window: Size, asks: Asks) -> Vec<Item> {
    let mut placer = Placer {
        metrics: asks.measure.metrics(),
        measure: asks.measure,
        offset: asks.offset,
        cell: asks.cell,
        items: Vec::new(),
    };
    let room = rect(0.0, 0.0, window.width, window.height);
    placer.place(root, room, room, None);
    placer.items
}

struct Placer<'a> {
    metrics: Metrics,
    measure: &'a mut dyn Measure,
    offset: &'a mut dyn FnMut(&Id, f32) -> f32,
    cell: &'a dyn Fn(&Id, usize) -> Option<Node>,
    items: Vec<Item>,
}

impl Placer<'_> {
    /// `place` is the final rectangle: whoever contains the node has measured it.
    fn place(&mut self, node: Node, place: Rect, clip: Rect, parent: Option<usize>) {
        let first = self.items.len();
        let item = |drawn, parent| Item {
            drawn,
            rect: place,
            clip,
            parent,
            end: 0,
            content_height: 0.0,
            plan: None,
            is_covered: false,
        };
        if let Kind::Stack(Stack { surface, .. }, _) = &node.kind
            && let Some(surface) = surface
        {
            self.items.push(item(Drawn::Surface(*surface), parent));
        }
        if let Kind::Picture(picture, _) = &node.kind {
            self.items.push(item(Drawn::Picture(*picture), parent));
        }
        let own = self.items.len();
        let id = node.element.as_ref().map(|element| element.id.clone());
        let mut inner = parent;
        if let Some(element) = node.element {
            self.items.push(item(Drawn::Element(element), parent));
            inner = Some(own);
        }
        let parent = inner;
        let inside = self.items.len();

        match node.kind {
            Kind::Leaf | Kind::Picture(..) => {}
            Kind::Stack(stack, children) => self.stack(stack, children, place, clip, parent),
            Kind::Scroll(child) => {
                let mut width = place.width;
                let mut height = measure(&child, self.measure, &self.metrics, width).height;
                if height > place.height {
                    // Nothing goes under the bar.
                    width = (width - SCROLL_BAR).max(0.0);
                    height = measure(&child, self.measure, &self.metrics, width).height;
                }
                let height = height.max(place.height);
                self.items[own].content_height = height;
                let range = (height - place.height).max(0.0);
                let id = id.expect("a scroll area is an element");
                let down = (self.offset)(&id, range);
                let content = rect(place.x, place.y - down, width, height);
                self.place(*child, content, clip.intersect(&place), parent);
            }
            Kind::Layers(layers) => {
                for layer in layers {
                    if has_dialog(&layer) {
                        for item in &mut self.items {
                            item.is_covered = true;
                        }
                    }
                    self.place(layer, place, clip, parent);
                }
            }
            Kind::Grid => self.grid(own, &id.expect("a grid is an element"), place, clip),
            Kind::Cell(buttons) => {
                let Some(Content::Cell(cell)) = self.items[own].element().map(Element::content)
                else {
                    unreachable!("made by Node::cell");
                };
                let parts = CellParts::new(place, cell, &self.metrics);
                for (slot, button) in buttons {
                    let size = measure(&button, self.measure, &self.metrics, place.width);
                    let at = parts.slot(slot, size);
                    self.place(button, at, clip, parent);
                }
            }
        }
        let end = self.items.len();
        for item in &mut self.items[first..inside] {
            item.end = end;
        }
    }

    /// Only what can be seen, and a row more on each side for the keyboard.
    fn grid(&mut self, own: usize, id: &Id, place: Rect, clip: Rect) {
        let element = self.items[own].element().expect("a grid is an element");
        let grid = element.as_grid().expect("made by Node::grid");
        let count = grid.keys.len();
        let mut plan = GridPlan::new(count, place.size(), grid, &self.metrics);
        if plan.height > place.height {
            let room = size(place.width - SCROLL_BAR, place.height);
            plan = GridPlan::new(count, room, grid, &self.metrics);
        }
        let range = (plan.height - place.height).max(0.0);
        let down = (self.offset)(id, range);
        self.items[own].content_height = plan.height;
        self.items[own].plan = Some(plan);
        let row = plan.cell.height;
        for index in plan.rows_between(down - row, down + place.height + row) {
            if let Some(node) = (self.cell)(id, index) {
                let at = plan.place(index);
                let at = rect(at.x + place.x, at.y + place.y - down, at.width, at.height);
                self.place(node, at, clip.intersect(&place), Some(own));
            }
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
        let mut sizes = sizes(&stack, &children, self.measure, &self.metrics, inner.width);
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

fn measure(node: &Node, texts: &mut dyn Measure, metrics: &Metrics, room: f32) -> Size {
    let room = match node.width {
        Length::Fixed(width) => width,
        _ => room.min(node.max_width),
    };
    let content = match &node.kind {
        Kind::Leaf => {
            let element = node.element.as_ref().expect("a leaf is an element");
            leaf(element, texts, metrics, room)
        }
        Kind::Picture(_, size) => *size,
        Kind::Scroll(child) => measure(child, texts, metrics, room),
        // They fill what there is.
        Kind::Layers(_) | Kind::Grid | Kind::Cell(_) => Size::default(),
        Kind::Stack(stack, children) => {
            let [left, top, right, bottom] = stack.padding;
            let sizes = sizes(stack, children, texts, metrics, room - left - right);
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
fn sizes(
    stack: &Stack,
    children: &[Node],
    texts: &mut dyn Measure,
    metrics: &Metrics,
    room: f32,
) -> Vec<Size> {
    let room = room.max(0.0);
    if stack.axis == Axis::Vertical {
        return children
            .iter()
            .map(|child| measure(child, texts, metrics, room))
            .collect();
    }
    let fills = |node: &Node| node.width == Length::Fill;
    let mut left = room - stack.spacing * children.len().saturating_sub(1) as f32;
    let mut sizes = vec![Size::default(); children.len()];
    for (child, size) in children.iter().zip(&mut sizes) {
        if !fills(child) {
            *size = measure(child, texts, metrics, left.max(0.0));
            left -= size.width;
        }
    }
    let filling = children.iter().filter(|child| fills(child)).count();
    let share = (left / filling.max(1) as f32).max(0.0);
    for (child, size) in children.iter().zip(&mut sizes) {
        if fills(child) {
            *size = measure(child, texts, metrics, share);
        }
    }
    sizes
}

fn leaf(element: &Element, texts: &mut dyn Measure, metrics: &Metrics, room: f32) -> Size {
    let name = element.name.as_str();
    let control = metrics.control();
    match &element.content {
        Content::Text { style, .. } => texts.text(element.written(), *style, room),
        Content::Button(button) if !button.is_named => size(control, control),
        Content::Button(button) => {
            let text = texts.text(name, TextStyle::Body, f32::INFINITY);
            let (before, after) = beside_text(button, metrics);
            size(text.width + before + after, control)
        }
        Content::CheckBox { .. } | Content::Radio { .. } => {
            let mark = MARK + MARK_GAP;
            let text = texts.text(name, TextStyle::Body, (room - mark).max(0.0));
            let around = control - metrics.line(TextStyle::Body);
            size(mark + text.width, (text.height + around).max(control))
        }
        Content::Row { detail, icon, .. } => {
            let text = texts.text(name, TextStyle::Body, f32::INFINITY);
            let more = detail.as_ref().map_or(Size::default(), |detail| {
                let text = texts.text(detail, TextStyle::Caption, f32::INFINITY);
                size(text.width, metrics.line(TextStyle::Caption))
            });
            let before = icon.map_or(0.0, |_| metrics.icon() + ROW_ICON_GAP);
            size(
                before + text.width.max(more.width) + 2.0 * ROW_PADDING,
                metrics.row() + more.height,
            )
        }
        Content::Progress { .. } => size(0.0, PROGRESS_HEIGHT),
        Content::Edit { .. } | Content::Password { .. } | Content::Combo { .. } => {
            size(0.0, control)
        }
        _ => Size::default(),
    }
}

/// A link with a symbol starts where the other texts do.
pub fn side_padding(button: &Button) -> f32 {
    if button.kind == ButtonKind::Link && button.icon.is_some() {
        0.0
    } else {
        BUTTON_PADDING
    }
}

/// The room that a button has before and after its text, on the outside of its symbols too.
pub fn beside_text(button: &Button, metrics: &Metrics) -> (f32, f32) {
    let before = button.icon.map_or(0.0, |_| metrics.small_icon() + ICON_GAP);
    let after = if button.has_menu {
        metrics.arrow() + ICON_GAP
    } else {
        0.0
    };
    let padding = side_padding(button);
    (padding + before, padding + after)
}

fn has_dialog(node: &Node) -> bool {
    let is_dialog = |element: &Element| matches!(element.content, Content::Dialog);
    node.element.as_ref().is_some_and(is_dialog)
        || match &node.kind {
            Kind::Stack(_, children) | Kind::Layers(children) => children.iter().any(has_dialog),
            _ => false,
        }
}

/// Where the parts of something in a grid are.
pub struct CellParts {
    pub sheet: Rect,
    /// The words under the sheet.
    pub words: Rect,
    /// How far under the start of the words a button goes.
    button: f32,
}

impl CellParts {
    pub fn new(place: Rect, cell: &Cell, metrics: &Metrics) -> CellParts {
        let caption = metrics.caption();
        let room = rect(
            place.x + PADDING,
            place.y + PADDING,
            (place.width - 2.0 * PADDING).max(0.0),
            (place.height - 2.0 * PADDING - caption).max(0.0),
        );
        // All the sheets of a row stand on the same line.
        let aspect = cell.sheet.aspect().clamp(0.05, 20.0);
        let width = room.width.min(room.height / aspect);
        let height = width * aspect;
        CellParts {
            sheet: rect(
                room.x + (room.width - width) / 2.0,
                room.bottom() - height,
                width,
                height,
            ),
            words: rect(
                place.x + PADDING / 2.0,
                room.bottom() + UNDER_SHEET,
                place.width - PADDING,
                caption - UNDER_SHEET,
            ),
            button: metrics.line(TextStyle::Body) + metrics.line(TextStyle::Caption) + 6.0,
        }
    }

    fn slot(&self, slot: Slot, size: Size) -> Rect {
        match slot {
            Slot::Corner => rect(
                self.sheet.right() - size.width / 2.0 - 1.0,
                self.sheet.y - size.height / 2.0 + 1.0,
                size.width,
                size.height,
            ),
            Slot::Below => rect(
                self.words.x + (self.words.width - size.width).max(0.0) / 2.0,
                self.words.y + self.button,
                size.width.min(self.words.width),
                size.height,
            ),
        }
    }
}
