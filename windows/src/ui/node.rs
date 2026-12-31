//! The tree of what a window shows, and the only ways to build it.

use pdfapp_core::Secret;

use super::board::Board;
use super::element::{
    Button, ButtonKind, Cell, Content, Element, Id, Landmark, Look, Marks, Page, Picture, Slider,
    Surface, TextStyle, Tone,
};
use super::geometry::{Rect, Size, size};
use super::grid::Grid;
use super::icons::Icon;
use super::palette::Color;

/// Where the texts are on a line, or what is inside a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    /// As much as the content needs.
    Fit,
    Fixed(f32),
    /// What the others leave, in equal parts.
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// How a container arranges its children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stack {
    pub axis: Axis,
    pub spacing: f32,
    /// Left, top, right, bottom.
    pub padding: [f32; 4],
    /// Along the axis, when there is room left.
    pub along: Align,
    /// Across the axis. A child that fills takes all the room instead.
    pub across: Align,
    pub surface: Option<Surface>,
    /// The children are in pairs: see [`Node::pairs`].
    pub is_paired: bool,
}

impl Stack {
    const fn new(axis: Axis) -> Stack {
        Stack {
            axis,
            spacing: 0.0,
            padding: [0.0; 4],
            along: Align::Start,
            across: Align::Start,
            surface: None,
            is_paired: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Leaf,
    Picture(Picture, Size),
    Drawing(Marks),
    Stack(Stack, Vec<Node>),
    Scroll(Box<Node>),
    /// One above the other, in the same place. With a dialog on top the others only look on.
    Layers(Vec<Node>),
    /// Its content is asked to the app.
    Grid,
    /// With its buttons.
    Cell(Vec<(Slot, Node)>),
    /// The things on it have their place, from its corner.
    Board(Vec<(Rect, Node)>),
    /// Only one of them, the first that is not too wide, or else the last.
    First(Vec<Node>),
}

/// Where a button of a [`Node::cell`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// On the corner of the sheet.
    Corner,
    /// Under the words.
    Below,
    /// Between the sheet and the one before, as tall as they can be.
    Before,
}

/// Between two colours.
pub const SWATCH_GAP: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub(super) element: Option<Element>,
    pub(super) kind: Kind,
    pub(super) width: Length,
    pub(super) height: Length,
    pub(super) max_width: f32,
}

impl Node {
    fn new(kind: Kind, element: Option<Element>) -> Node {
        Node {
            element,
            kind,
            width: Length::Fit,
            height: Length::Fit,
            max_width: f32::INFINITY,
        }
    }

    fn element(id: impl Into<Id>, name: impl Into<String>, content: Content, kind: Kind) -> Node {
        let (id, name) = (id.into(), name.into());
        debug_assert!(!name.trim().is_empty(), "{id:?} has no name");
        let element = Element {
            id,
            name,
            help: None,
            tip: None,
            written: None,
            keys: None,
            level: None,
            landmark: None,
            enabled: true,
            content,
            is_aside: false,
            is_shy: false,
            is_entrance: false,
            is_patient: false,
            is_silent: false,
            is_wrong: false,
            is_told: false,
            shown_as: None,
        };
        Node::new(kind, Some(element))
    }

    pub fn text(id: impl Into<Id>, text: impl Into<String>, style: TextStyle) -> Node {
        let content = Content::Text {
            style,
            tone: Tone::Normal,
            align: Align::Start,
            is_one_line: false,
        };
        let node = Node::element(id, text, content, Kind::Leaf);
        // What looks like the title of a page is one.
        if style == TextStyle::Subtitle {
            node.heading(1)
        } else {
            node
        }
    }

    pub fn button(id: impl Into<Id>, name: impl Into<String>, kind: ButtonKind) -> Node {
        Node::element(id, name, Content::Button(Button::new(kind)), Kind::Leaf)
    }

    /// A button that is only a symbol: its name is said, and appears near the pointer.
    pub fn symbol(id: impl Into<Id>, name: impl Into<String>, icon: Icon) -> Node {
        let name = name.into();
        let button = Button {
            icon: Some(icon),
            is_named: false,
            ..Button::new(ButtonKind::Quiet)
        };
        Node::element(id, name.clone(), Content::Button(button), Kind::Leaf).tip(name)
    }

    /// A small round button for [`Slot::Corner`].
    pub fn badge(id: impl Into<Id>, name: impl Into<String>, icon: Icon) -> Node {
        let mut node = Node::symbol(id, name, icon).aside();
        if let Some(Content::Button(button)) = node.content_mut() {
            button.kind = ButtonKind::Badge;
        }
        node.width(Length::Fixed(24.0)).height(Length::Fixed(24.0))
    }

    /// Where a document is cut, or can be, for [`Slot::Before`].
    pub fn cut(id: impl Into<Id>, name: impl Into<String>, is_made: bool) -> Node {
        let mut node = Node::symbol(id, name, Icon::Cut).aside();
        if let Some(Content::Button(button)) = node.content_mut() {
            button.kind = ButtonKind::Cut;
            button.is_on = Some(is_made);
        }
        node
    }

    pub fn slider(id: impl Into<Id>, name: impl Into<String>, slider: Slider) -> Node {
        Node::element(id, name, Content::Slider(slider), Kind::Leaf)
    }

    pub fn check_box(id: impl Into<Id>, name: impl Into<String>, checked: bool) -> Node {
        Node::element(id, name, Content::CheckBox { checked }, Kind::Leaf)
    }

    /// Radio buttons, one under the other. The name says what is being chosen: it is not drawn.
    pub fn choice<I: Into<Id>, N: Into<String>>(
        id: impl Into<Id>,
        name: impl Into<String>,
        options: impl IntoIterator<Item = (I, N)>,
        selected: Option<usize>,
    ) -> Node {
        let radios = options
            .into_iter()
            .enumerate()
            .map(|(index, (id, name))| {
                let selected = selected == Some(index);
                Node::element(id, name, Content::Radio { selected }, Kind::Leaf)
            })
            .collect();
        let stack = Kind::Stack(Stack::new(Axis::Vertical), radios);
        Node::element(id, name, Content::Choice, stack)
    }

    /// Some colours, one of which can be the one that is used, so many on a line. The name says what
    /// they are for: it is not drawn.
    pub fn colors<I: Into<Id>, N: Into<String>>(
        id: impl Into<Id>,
        name: impl Into<String>,
        colors: impl IntoIterator<Item = (I, N, Option<Color>, bool)>,
        on_line: usize,
    ) -> Node {
        let swatch = |(id, name, color, selected): (I, N, Option<Color>, bool)| {
            let name = name.into();
            let content = Content::Swatch { color, selected };
            Node::element(id, name.clone(), content, Kind::Leaf).tip(name)
        };
        let swatches: Vec<Node> = colors.into_iter().map(swatch).collect();
        let lines = swatches.chunks(on_line.max(1));
        let lines = lines.map(|line| Node::line(line.to_vec()).spacing(SWATCH_GAP));
        let mut stack = Stack::new(Axis::Vertical);
        stack.spacing = SWATCH_GAP;
        Node::element(
            id,
            name,
            Content::Choice,
            Kind::Stack(stack, lines.collect()),
        )
    }

    pub fn progress(id: impl Into<Id>, name: impl Into<String>, done: Option<f32>) -> Node {
        let done = done.map(|done| done.clamp(0.0, 1.0));
        Node::element(id, name, Content::Progress { done }, Kind::Leaf).width(Length::Fill)
    }

    /// A line of a [`Node::list`].
    pub fn row(id: impl Into<Id>, name: impl Into<String>) -> Node {
        let content = Content::Row {
            detail: None,
            selected: None,
            icon: None,
        };
        Node::element(id, name, content, Kind::Leaf).width(Length::Fill)
    }

    pub fn list(id: impl Into<Id>, name: impl Into<String>, rows: Vec<Node>) -> Node {
        let stack = Kind::Stack(Stack::new(Axis::Vertical), rows);
        Node::element(id, name, Content::List, stack).width(Length::Fill)
    }

    /// Room for `child`, which moves when it is taller.
    pub fn scroll(id: impl Into<Id>, name: impl Into<String>, child: Node) -> Node {
        Node::element(id, name, Content::Scroll, Kind::Scroll(Box::new(child)))
            .width(Length::Fill)
            .height(Length::Fill)
    }

    pub fn edit(id: impl Into<Id>, name: impl Into<String>, text: impl Into<String>) -> Node {
        let content = Content::Edit {
            text: text.into(),
            hint: String::new(),
            icon: None,
            is_number: false,
        };
        Node::element(id, name, content, Kind::Leaf).width(Length::Fill)
    }

    pub fn password(id: impl Into<Id>, name: impl Into<String>, text: Secret) -> Node {
        let content = Content::Password {
            text,
            hint: String::new(),
            is_shown: false,
        };
        Node::element(id, name, content, Kind::Leaf).width(Length::Fill)
    }

    pub fn combo(
        id: impl Into<Id>,
        name: impl Into<String>,
        choices: Vec<String>,
        selected: Option<usize>,
    ) -> Node {
        let content = Content::Combo { choices, selected };
        Node::element(id, name, content, Kind::Leaf).width(Length::Fill)
    }

    /// A column that a screen reader names when it enters: a part of the window.
    pub fn group(id: impl Into<Id>, name: impl Into<String>, children: Vec<Node>) -> Node {
        let stack = Kind::Stack(Stack::new(Axis::Vertical), children);
        Node::element(id, name, Content::Group, stack)
    }

    /// Something that must be answered first. It goes on top of [`Node::layers`].
    pub fn dialog(id: impl Into<Id>, name: impl Into<String>, children: Vec<Node>) -> Node {
        let stack = Kind::Stack(Stack::new(Axis::Vertical), children);
        Node::element(id, name, Content::Dialog, stack).on(Surface::Dialog)
    }

    /// Fills its room, and scrolls. What is in it comes from [`App::cell`](super::App::cell).
    pub fn grid(id: impl Into<Id>, name: impl Into<String>, grid: Grid) -> Node {
        Node::element(id, name, Content::Grid(grid), Kind::Grid)
            .width(Length::Fill)
            .height(Length::Fill)
    }

    /// Something in a grid. The name is all that there is to say about it.
    pub fn cell(id: Id, name: impl Into<String>, cell: Cell, buttons: Vec<(Slot, Node)>) -> Node {
        Node::element(id, name, Content::Cell(Box::new(cell)), Kind::Cell(buttons))
    }

    /// The same for a page of a document.
    pub fn page(id: Id, name: impl Into<String>, page: Page, buttons: Vec<(Slot, Node)>) -> Node {
        Node::element(id, name, Content::Page(Box::new(page)), Kind::Cell(buttons))
    }

    /// The large pages of a document, with the places of what is on them. What has no height is as
    /// high as it needs, and goes above its place when there is no room under it.
    pub fn board(
        id: impl Into<Id>,
        name: impl Into<String>,
        board: Board,
        things: Vec<(Rect, Node)>,
    ) -> Node {
        Node::element(id, name, Content::Board(board), Kind::Board(things))
            .width(Length::Fill)
            .height(Length::Fill)
    }

    /// A sheet to draw on, this large. It has its own size, whatever the size of the texts: the points
    /// of what is drawn start at its corner. The name is written while it is empty.
    pub fn pad(
        id: impl Into<Id>,
        name: impl Into<String>,
        marks: Option<Marks>,
        size: Size,
    ) -> Node {
        Node::element(id, name, Content::Pad { marks }, Kind::Leaf)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
    }

    /// Something drawn on a white sheet, this large, only to be looked at.
    pub fn drawing(marks: Marks, size: Size) -> Node {
        Node::new(Kind::Drawing(marks), None)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
    }

    /// A page of a [`Node::board`]. Its things have their place on the board.
    pub fn leaf(id: impl Into<Id>, name: impl Into<String>, things: Vec<(Rect, Node)>) -> Node {
        Node::element(id, name, Content::Leaf, Kind::Board(things))
    }

    /// Something on a page, which was added or `is_of_page`.
    pub fn object(
        id: impl Into<Id>,
        name: impl Into<String>,
        selected: bool,
        is_of_page: bool,
    ) -> Node {
        let content = Content::Object {
            selected,
            is_writing: false,
            is_of_page,
        };
        Node::element(id, name, content, Kind::Leaf)
    }

    /// The text that is being written on a page.
    pub fn writing(id: impl Into<Id>, name: impl Into<String>) -> Node {
        let content = Content::Object {
            selected: true,
            is_writing: true,
            is_of_page: false,
        };
        Node::element(id, name, content, Kind::Leaf)
    }

    /// The same content in several forms, from the widest: the first that fits is there.
    pub fn first_that_fits(forms: Vec<Node>) -> Node {
        debug_assert!(!forms.is_empty(), "there is nothing to choose from");
        Node::new(Kind::First(forms), None).width(Length::Fill)
    }

    /// One above the other, each with all the room.
    pub fn layers(layers: Vec<Node>) -> Node {
        Node::new(Kind::Layers(layers), None)
            .width(Length::Fill)
            .height(Length::Fill)
    }

    pub fn column(children: Vec<Node>) -> Node {
        Node::new(Kind::Stack(Stack::new(Axis::Vertical), children), None)
    }

    /// Two in every line, all as wide, or one under the other when some do not fit, as with larger
    /// texts. An odd one at the end has a line of its own.
    pub fn pairs(children: Vec<Node>) -> Node {
        let mut node = Node::column(children).width(Length::Fill);
        if let Some(stack) = node.stack_mut() {
            stack.is_paired = true;
        }
        node
    }

    pub fn line(children: Vec<Node>) -> Node {
        Node::new(Kind::Stack(Stack::new(Axis::Horizontal), children), None)
    }

    pub fn picture(picture: Picture, width: f32, height: f32) -> Node {
        Node::new(Kind::Picture(picture, size(width, height)), None)
    }

    /// Empty room.
    pub fn space(width: f32, height: f32) -> Node {
        Node::column(Vec::new())
            .width(Length::Fixed(width))
            .height(Length::Fixed(height))
    }

    pub fn width(mut self, width: Length) -> Node {
        self.width = width;
        self
    }

    pub fn height(mut self, height: Length) -> Node {
        self.height = height;
        self
    }

    pub fn max_width(mut self, width: f32) -> Node {
        self.max_width = width;
        self
    }

    /// What is disabled cannot be used, and neither can anything inside it.
    pub fn enabled(self, enabled: bool) -> Node {
        let mut node = if enabled {
            self
        } else {
            self.each_inside(|child| child.enabled(false))
        };
        if let Some(element) = &mut node.element {
            element.enabled = enabled;
        }
        node
    }

    fn each_inside(mut self, change: impl Fn(Node) -> Node) -> Node {
        match &mut self.kind {
            Kind::Stack(_, children) | Kind::Layers(children) => {
                *children = std::mem::take(children).into_iter().map(change).collect();
            }
            Kind::Scroll(child) => {
                let inside = std::mem::replace(&mut **child, Node::column(Vec::new()));
                **child = change(inside);
            }
            Kind::Cell(buttons) => {
                let all = std::mem::take(buttons).into_iter();
                *buttons = all.map(|(slot, node)| (slot, change(node))).collect();
            }
            Kind::First(forms) => *forms = std::mem::take(forms).into_iter().map(change).collect(),
            Kind::Board(things) => {
                let all = std::mem::take(things).into_iter();
                *things = all.map(|(place, node)| (place, change(node))).collect();
            }
            // What is in a grid is asked for later.
            Kind::Leaf | Kind::Picture(..) | Kind::Drawing(_) | Kind::Grid => {}
        }
        self
    }

    /// Appears near the pointer when it stays on the element.
    pub fn tip(self, tip: impl Into<String>) -> Node {
        let tip = tip.into();
        self.with(|element| element.tip = Some(tip))
    }

    /// Tab does not stop here: there is another way with the keyboard.
    pub fn aside(self) -> Node {
        self.with(|element| element.is_aside = true)
    }

    /// For what is beside a board: the mouse uses it, and the keyboard goes to the board.
    pub fn shy(self) -> Node {
        self.each_inside(Node::shy)
            .with(|element| element.is_shy = true)
    }

    /// Gets the keyboard when what had it is gone, instead of what took its place.
    pub fn entrance(self) -> Node {
        self.with(|element| element.is_entrance = true)
    }

    /// When it is disabled for a moment while it has the keyboard, it keeps it.
    pub fn patient(self) -> Node {
        self.with(|element| element.is_patient = true)
    }

    fn with(mut self, change: impl FnOnce(&mut Element)) -> Node {
        if let Some(element) = &mut self.element {
            change(element);
        }
        self
    }

    /// More than the name says, for a screen reader.
    pub fn help(self, help: impl Into<String>) -> Node {
        let help = help.into();
        self.with(|element| element.help = Some(help))
    }

    /// The keys that do the same from anywhere, for a screen reader.
    pub fn keys(self, keys: Option<String>) -> Node {
        self.with(|element| element.keys = keys)
    }

    /// A text that is a title: a screen reader goes from one to the next.
    pub fn heading(self, level: u8) -> Node {
        self.with(|element| element.level = Some(level))
    }

    /// One of the parts of the window: see [`Landmark`].
    pub fn landmark(self, landmark: Landmark) -> Node {
        self.with(|element| element.landmark = Some(landmark))
    }

    /// Already said with something else, such as the label of a field with the field.
    pub fn silent(self) -> Node {
        self.with(|element| element.is_silent = true)
    }

    /// The field has something to correct: the help says what.
    pub fn wrong(self, is_wrong: bool) -> Node {
        self.with(|element| element.is_wrong = is_wrong)
    }

    /// Who listens hears it when it appears and when it changes, without going there.
    pub fn told(self) -> Node {
        self.with(|element| element.is_told = true)
    }

    /// The grey text of an empty field.
    pub fn hint(mut self, text: impl Into<String>) -> Node {
        if let Some(Content::Edit { hint, .. } | Content::Password { hint, .. }) =
            self.content_mut()
        {
            *hint = text.into();
        }
        self
    }

    /// Before the text of a button, a row or a field.
    pub fn icon(mut self, symbol: Icon) -> Node {
        match self.content_mut() {
            Some(Content::Edit { icon, .. } | Content::Row { icon, .. }) => *icon = Some(symbol),
            Some(Content::Button(button)) => button.icon = Some(symbol),
            _ => {}
        }
        self
    }

    /// A colour in the place of the symbol of a button.
    pub fn sample(mut self, color: Color) -> Node {
        if let Some(Content::Button(button)) = self.content_mut() {
            button.sample = Some(color);
        }
        self
    }

    /// The button opens a menu.
    pub fn opens_menu(mut self) -> Node {
        if let Some(Content::Button(button)) = self.content_mut() {
            button.has_menu = true;
        }
        self
    }

    /// The button stays down until it is used again.
    pub fn stays_down(mut self, is_on: bool) -> Node {
        if let Some(Content::Button(button)) = self.content_mut() {
            button.is_on = Some(is_on);
        }
        self
    }

    /// The button turns something on and off, and says which it is.
    pub fn toggles(self, is_on: bool) -> Node {
        let mut node = self.stays_down(is_on);
        if let Some(Content::Button(button)) = node.content_mut() {
            button.toggles = true;
        }
        node
    }

    /// The field has a number, which the arrows change.
    pub fn number(mut self) -> Node {
        if let Some(Content::Edit { is_number, .. }) = self.content_mut() {
            *is_number = true;
        }
        self
    }

    /// Shows what is in a password field, as the person has asked.
    pub fn shown(mut self, shown: bool) -> Node {
        if let Some(Content::Password { is_shown, .. }) = self.content_mut() {
            *is_shown = shown;
        }
        self
    }

    /// The second line of a row.
    pub fn detail(mut self, text: impl Into<String>) -> Node {
        if let Some(Content::Row { detail, .. }) = self.content_mut() {
            *detail = Some(text.into());
        }
        self
    }

    /// Makes a row something to choose, and says whether it is chosen.
    pub fn selected(mut self, is_selected: bool) -> Node {
        if let Some(Content::Row { selected, .. }) = self.content_mut() {
            *selected = Some(is_selected);
        }
        self
    }

    /// Draws this in the place of the name, such as a sign that is not read well.
    pub fn written(self, text: impl Into<String>) -> Node {
        let text = text.into();
        self.with(|element| element.written = Some(text))
    }

    /// A text that ends with dots where there is no more room.
    pub fn one_line(mut self) -> Node {
        if let Some(Content::Text { is_one_line, .. }) = self.content_mut() {
            *is_one_line = true;
        }
        self
    }

    /// A text on a sheet of paper.
    pub fn on_paper(self) -> Node {
        self.tone(Tone::OnPaper)
    }

    pub fn secondary(self) -> Node {
        self.tone(Tone::Secondary)
    }

    pub fn tone(mut self, how: Tone) -> Node {
        if let Some(Content::Text { tone, .. }) = self.content_mut() {
            *tone = how;
        }
        self
    }

    pub fn text_align(mut self, to: Align) -> Node {
        if let Some(Content::Text { align, .. }) = self.content_mut() {
            *align = to;
        }
        self
    }

    /// Always drawn like this, to look at every state together. In a choice it is for the radio
    /// buttons.
    pub fn shown_as(self, look: Look) -> Node {
        let mut node = self.each_inside(|child| child.shown_as(look));
        if let Some(element) = node.element.as_mut().filter(|element| element.is_control()) {
            element.shown_as = Some(look);
        }
        node
    }

    pub fn spacing(mut self, spacing: f32) -> Node {
        if let Some(stack) = self.stack_mut() {
            stack.spacing = spacing;
        }
        self
    }

    /// Left, top, right, bottom.
    pub fn padding(mut self, padding: [f32; 4]) -> Node {
        if let Some(stack) = self.stack_mut() {
            stack.padding = padding;
        }
        self
    }

    pub fn align(mut self, along: Align, across: Align) -> Node {
        if let Some(stack) = self.stack_mut() {
            (stack.along, stack.across) = (along, across);
        }
        self
    }

    pub fn on(mut self, surface: Surface) -> Node {
        if let Some(stack) = self.stack_mut() {
            stack.surface = Some(surface);
        }
        self
    }

    /// Alone, without what is inside it.
    pub fn into_element(self) -> Option<Element> {
        self.element
    }

    fn content_mut(&mut self) -> Option<&mut Content> {
        self.element.as_mut().map(|element| &mut element.content)
    }

    fn stack_mut(&mut self) -> Option<&mut Stack> {
        match &mut self.kind {
            Kind::Stack(stack, _) => Some(stack),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_inside_something_disabled_is_too() {
        let choice = Node::choice("side", "Side", [("left", "Left")], None).enabled(false);
        let Kind::Stack(_, radios) = &Node::column(vec![choice]).kind else {
            panic!("a column is a stack");
        };
        let Kind::Stack(_, radios) = &radios[0].kind else {
            panic!("a choice is a stack");
        };
        assert!(!radios[0].element.as_ref().unwrap().is_enabled());
    }
}
