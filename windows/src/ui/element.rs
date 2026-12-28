//! What a window shows, as a tree that the app builds again after every event.
//!
//! Whatever a person can read or use is an [`Element`], and the only ways to make one ask for
//! its name; the role follows from what it is. So nothing can be on the screen and be missing
//! for a screen reader. The rest, [`Node::column`], [`Node::line`] and [`Node::picture`], only
//! arranges and decorates.

use std::fmt;
use std::sync::Arc;

use pdfapp_core::Secret;

use super::geometry::{Size, size};

/// Says that an element is the same one from a tree to the next. It is also what tests and
/// assistive programs see as the automation id. Unique in the window.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(Arc<str>);

impl Id {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<T: Into<Arc<str>>> From<T> for Id {
    fn from(text: T) -> Id {
        Id(text.into())
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// What an assistive program says an element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    Heading,
    Button,
    Link,
    CheckBox,
    RadioButton,
    ProgressBar,
    List,
    ListItem,
    Edit,
    ComboBox,
    Group,
    ScrollArea,
}

/// The sizes of text of Windows 11, with the height of their lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextStyle {
    Caption,
    Body,
    Strong,
    Subtitle,
}

impl TextStyle {
    pub const ALL: [TextStyle; 4] = [
        TextStyle::Caption,
        TextStyle::Body,
        TextStyle::Strong,
        TextStyle::Subtitle,
    ];

    pub const fn font_size(self) -> f32 {
        match self {
            TextStyle::Caption => 12.0,
            TextStyle::Body | TextStyle::Strong => 14.0,
            TextStyle::Subtitle => 20.0,
        }
    }

    pub const fn line_height(self) -> f32 {
        match self {
            TextStyle::Caption => 16.0,
            TextStyle::Body | TextStyle::Strong => 20.0,
            TextStyle::Subtitle => 28.0,
        }
    }

    pub const fn is_bold(self) -> bool {
        matches!(self, TextStyle::Strong | TextStyle::Subtitle)
    }
}

/// How loud a text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Normal,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one thing to do next: filled with the green of the app.
    Primary,
    Secondary,
    Link,
}

/// The glyphs of the symbol font of Windows, with the same codes in Windows 10 and 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Search,
    Check,
}

impl Icon {
    pub const fn glyph(self) -> char {
        match self {
            Icon::Search => '\u{E721}',
            Icon::Check => '\u{E73E}',
        }
    }
}

/// Drawings that say nothing that is not also written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    /// The three sheets of paper of the empty desk.
    Papers,
}

/// The colour behind a part of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Desk,
    Panel,
    Separator,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text {
        style: TextStyle,
        tone: Tone,
        align: Align,
    },
    Button(ButtonKind),
    CheckBox {
        checked: bool,
    },
    Radio {
        selected: bool,
    },
    /// A line of a list. Its name is its text.
    Row {
        detail: Option<String>,
        /// `None` when the list is made of things to do and not of things to choose.
        selected: Option<bool>,
    },
    Progress {
        /// From 0 to 1, or `None` when it is not known.
        done: Option<f32>,
    },
    /// Windows' own field, in a frame drawn here. The text is what the app has.
    Edit {
        text: String,
        hint: String,
        icon: Option<Icon>,
    },
    /// Windows' own password field. It keeps the text itself: the app only hears of changes.
    Password {
        hint: String,
    },
    /// Windows' own drop-down list.
    Combo {
        choices: Vec<String>,
        selected: Option<usize>,
    },
    List,
    /// Of radio buttons.
    Choice,
    Group,
    Scroll,
}

/// Something with a name and a role. Made only by the constructors of [`Node`].
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub(super) id: Id,
    pub(super) name: String,
    pub(super) help: Option<String>,
    pub(super) enabled: bool,
    pub(super) content: Content,
    pub(super) shown_as: Option<Look>,
}

/// How an element looks at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub hovered: bool,
    pub pressed: bool,
    /// Has the keyboard, and it must be visible.
    pub focused: bool,
}

impl Element {
    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// All that a sighted person reads here: the name, and the second line of a row.
    pub fn spoken(&self) -> String {
        match &self.content {
            Content::Row {
                detail: Some(detail),
                ..
            } => format!("{}, {detail}", self.name),
            _ => self.name.clone(),
        }
    }

    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn role(&self) -> Role {
        match &self.content {
            Content::Text { style, .. } if *style == TextStyle::Subtitle => Role::Heading,
            Content::Text { .. } => Role::Text,
            Content::Button(ButtonKind::Link) => Role::Link,
            Content::Button(_) => Role::Button,
            Content::CheckBox { .. } => Role::CheckBox,
            Content::Radio { .. } => Role::RadioButton,
            Content::Row { .. } => Role::ListItem,
            Content::Progress { .. } => Role::ProgressBar,
            Content::Edit { .. } | Content::Password { .. } => Role::Edit,
            Content::Combo { .. } => Role::ComboBox,
            Content::List => Role::List,
            Content::Choice | Content::Group => Role::Group,
            Content::Scroll => Role::ScrollArea,
        }
    }

    /// Looks as it is, and not as an example of a state.
    pub fn is_live(&self) -> bool {
        self.shown_as.is_none()
    }

    /// Is a control of Windows, hosted among the elements drawn here.
    pub fn is_native(&self) -> bool {
        matches!(
            self.content,
            Content::Edit { .. } | Content::Password { .. } | Content::Combo { .. }
        )
    }

    /// Can be used with the mouse and the keyboard.
    pub fn is_control(&self) -> bool {
        self.is_native()
            || matches!(
                self.content,
                Content::Button(_)
                    | Content::CheckBox { .. }
                    | Content::Radio { .. }
                    | Content::Row { .. }
            )
    }

    /// Is entered once with Tab, and then the arrows move inside.
    pub fn is_roving(&self) -> bool {
        matches!(self.content, Content::List | Content::Choice)
    }

    /// Chosen among its neighbours, when it is of the kind that can be.
    pub fn is_selected(&self) -> Option<bool> {
        match self.content {
            Content::Radio { selected } => Some(selected),
            Content::Row { selected, .. } => selected,
            _ => None,
        }
    }
}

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
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Leaf,
    Picture(Picture, Size),
    Stack(Stack, Vec<Node>),
    Scroll(Box<Node>),
}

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
            enabled: true,
            content,
            shown_as: None,
        };
        Node::new(kind, Some(element))
    }

    pub fn text(id: impl Into<Id>, text: impl Into<String>, style: TextStyle) -> Node {
        let content = Content::Text {
            style,
            tone: Tone::Normal,
            align: Align::Start,
        };
        Node::element(id, text, content, Kind::Leaf)
    }

    pub fn button(id: impl Into<Id>, name: impl Into<String>, kind: ButtonKind) -> Node {
        Node::element(id, name, Content::Button(kind), Kind::Leaf)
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

    pub fn progress(id: impl Into<Id>, name: impl Into<String>, done: Option<f32>) -> Node {
        let done = done.map(|done| done.clamp(0.0, 1.0));
        Node::element(id, name, Content::Progress { done }, Kind::Leaf).width(Length::Fill)
    }

    /// A line of a [`Node::list`].
    pub fn row(id: impl Into<Id>, name: impl Into<String>) -> Node {
        let content = Content::Row {
            detail: None,
            selected: None,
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
        };
        Node::element(id, name, content, Kind::Leaf).width(Length::Fill)
    }

    pub fn password(id: impl Into<Id>, name: impl Into<String>) -> Node {
        let content = Content::Password {
            hint: String::new(),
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

    pub fn column(children: Vec<Node>) -> Node {
        Node::new(Kind::Stack(Stack::new(Axis::Vertical), children), None)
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
            Kind::Stack(_, children) => {
                *children = std::mem::take(children).into_iter().map(change).collect();
            }
            Kind::Scroll(child) => {
                let inside = std::mem::replace(&mut **child, Node::column(Vec::new()));
                **child = change(inside);
            }
            Kind::Leaf | Kind::Picture(..) => {}
        }
        self
    }

    /// More than the name says, for a screen reader.
    pub fn help(mut self, help: impl Into<String>) -> Node {
        if let Some(element) = &mut self.element {
            element.help = Some(help.into());
        }
        self
    }

    /// The grey text of an empty field.
    pub fn hint(mut self, text: impl Into<String>) -> Node {
        if let Some(Content::Edit { hint, .. } | Content::Password { hint }) = self.content_mut() {
            *hint = text.into();
        }
        self
    }

    pub fn icon(mut self, symbol: Icon) -> Node {
        if let Some(Content::Edit { icon, .. }) = self.content_mut() {
            *icon = Some(symbol);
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

    pub fn secondary(mut self) -> Node {
        if let Some(Content::Text { tone, .. }) = self.content_mut() {
            *tone = Tone::Secondary;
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

/// What a person did.
#[derive(Clone, Debug)]
pub enum Event {
    /// A button, a link or a row was used.
    Pressed(Id),
    /// A check box was used: the app decides whether it changes.
    Toggled(Id),
    /// A radio button or a row that can be chosen.
    Selected(Id),
    Edited(Id, String),
    PasswordEdited(Id, Secret),
    /// Enter in a field.
    Submitted(Id),
    /// Another line of a drop-down list.
    Picked(Id, usize),
}

/// What a window shows and how it answers. The window calls `view` after every event.
///
/// Both run on the thread that draws. They must not wait for anything, nor open a window that
/// waits, such as a dialog: Windows would call back while they are running.
pub trait App {
    fn title(&self) -> String;
    fn view(&self) -> Node;
    fn handle(&mut self, event: Event);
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
