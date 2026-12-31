//! Fonts, colours and widths: those of what is selected, or of what is made next.

use pdfapp_page::{
    Action, Align, Color, Content, Family, LineChange, LineLook, Object, PieceId, ShapeKind,
    Signature, Stroke, TextBox, To,
};

use super::writing::Writing;
use super::{Editor, Merge, Property, Tool};

/// A property of what is selected.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shared<T> {
    /// Nothing selected has it: do not show it.
    #[default]
    Absent,
    /// All those that have it have this one.
    Same(T),
    /// Not the same for all.
    Mixed,
}

impl<T: PartialEq + Copy> Shared<T> {
    fn add(&mut self, value: T) {
        *self = match self {
            Shared::Absent => Shared::Same(value),
            Shared::Same(old) if *old == value => Shared::Same(value),
            _ => Shared::Mixed,
        };
    }

    pub fn is_absent(&self) -> bool {
        matches!(self, Shared::Absent)
    }

    pub fn same(self) -> Option<T> {
        match self {
            Shared::Same(value) => Some(value),
            _ => None,
        }
    }
}

/// What the panel of the properties shows: of what is selected or being written, or else of what the
/// tool makes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Properties {
    pub font: Shared<Family>,
    pub bold: Shared<bool>,
    pub italic: Shared<bool>,
    /// In points.
    pub text_size: Shared<f64>,
    pub align: Shared<Align>,
    /// 1 is the one of the font.
    pub line_spacing: Shared<f64>,
    /// Of a text, a highlight, a line, an arrow, a drawing, a signature drawn by hand.
    pub color: Shared<Color>,
    /// Around a rectangle or an ellipse.
    pub border: Shared<Option<Color>>,
    /// Inside a rectangle or an ellipse.
    pub fill: Shared<Option<Color>>,
    /// Of a line, of a border, of the pen, in points.
    pub width: Shared<f64>,
    /// From 0 to 1.
    pub opacity: Shared<f32>,
}

/// A property to change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Font(Family),
    Bold(bool),
    Italic(bool),
    TextSize(f64),
    Align(Align),
    LineSpacing(f64),
    Color(Color),
    /// A rectangle or an ellipse has a border or a fill, or both: the last of them stays.
    Border(Option<Color>),
    Fill(Option<Color>),
    Width(f64),
    Opacity(f32),
}

impl Change {
    /// A new value for a property that is a number, in the units of its field: hundredths for the
    /// opacity. `None` for the other properties.
    pub fn number(property: Property, value: f64) -> Option<Change> {
        Some(match property {
            Property::TextSize => Change::TextSize(value),
            Property::LineSpacing => Change::LineSpacing(value),
            Property::Width => Change::Width(value),
            Property::Opacity => Change::Opacity((value / 100.0) as f32),
            _ => return None,
        })
    }

    /// A new colour, or none. `None` for the properties that are not a colour, and for no colour
    /// where there must be one.
    pub fn color(property: Property, color: Option<Color>) -> Option<Change> {
        Some(match (property, color) {
            (Property::Color, Some(color)) => Change::Color(color),
            (Property::Border, color) => Change::Border(color),
            (Property::Fill, color) => Change::Fill(color),
            _ => return None,
        })
    }

    pub(super) fn of_color(property: Property, color: Option<Color>) -> Change {
        Change::color(property, color).unwrap_or(Change::Color(Color::BLACK))
    }

    /// A number out of its limits becomes the nearest inside. `None` for what is not a number.
    fn within_limits(self) -> Option<Change> {
        let (property, value) = match self {
            Change::TextSize(size) => (Property::TextSize, size),
            Change::LineSpacing(spacing) => (Property::LineSpacing, spacing),
            Change::Width(width) => (Property::Width, width),
            Change::Opacity(opacity) => (Property::Opacity, f64::from(opacity) * 100.0),
            _ => return Some(self),
        };
        let limits = property.limits().filter(|_| !value.is_nan())?;
        Change::number(property, value.clamp(limits.least, limits.most))
    }

    /// The same for changes of the same property.
    pub(super) fn kind(&self) -> u8 {
        match self {
            Change::Font(_) => 0,
            Change::Bold(_) => 1,
            Change::Italic(_) => 2,
            Change::TextSize(_) => 3,
            Change::Align(_) => 4,
            Change::LineSpacing(_) => 5,
            Change::Color(_) => 6,
            Change::Border(_) => 7,
            Change::Fill(_) => 8,
            Change::Width(_) => 9,
            Change::Opacity(_) => 10,
        }
    }

    fn of_text(&self, text: &mut TextBox) {
        match *self {
            Change::Font(font) => text.font = font,
            Change::Bold(bold) => text.bold = bold,
            Change::Italic(italic) => text.italic = italic,
            Change::TextSize(size) => text.size = size,
            Change::Align(align) => text.align = align,
            Change::LineSpacing(spacing) => text.line_spacing = spacing,
            Change::Color(color) => text.color = color,
            _ => {}
        }
    }

    fn of_stroke(&self, stroke: &mut Stroke) {
        match *self {
            Change::Color(color) => stroke.color = color,
            Change::Width(width) => stroke.width = width,
            _ => {}
        }
    }

    fn of_object(&self, object: &mut Object) {
        if let Change::Opacity(opacity) = *self {
            object.opacity = opacity;
            return;
        }
        match &mut object.content {
            Content::Text(text) => self.of_text(text),
            Content::Highlight(highlight) => {
                if let Change::Color(color) = *self {
                    highlight.color = color;
                }
            }
            Content::Shape(shape) if shape.kind.is_line() => {
                if let Some(stroke) = &mut shape.stroke {
                    self.of_stroke(stroke);
                }
            }
            Content::Shape(shape) => match *self {
                Change::Border(color) => {
                    let width = shape.stroke.map_or(USUAL_BORDER, |stroke| stroke.width);
                    let border = color.map(|color| Stroke { color, width });
                    if border.is_some() || shape.fill.is_some() {
                        shape.stroke = border;
                    }
                }
                Change::Fill(fill) if fill.is_some() || shape.stroke.is_some() => {
                    shape.fill = fill;
                }
                Change::Width(width) => {
                    if let Some(stroke) = &mut shape.stroke {
                        stroke.width = width;
                    }
                }
                _ => {}
            },
            Content::Ink(ink) => match *self {
                Change::Color(color) => ink.color = color,
                Change::Width(width) => ink.width = width,
                _ => {}
            },
            Content::Signature(Signature::Drawn(drawn)) => match *self {
                Change::Color(color) => drawn.color = color,
                Change::Width(width) => drawn.width = width,
                _ => {}
            },
            Content::Image(_) | Content::Signature(Signature::Image(_)) => {}
        }
    }
}

const USUAL_BORDER: f64 = 1.5;

/// What the next object of each kind will be like: as the last one, for as long as the window is
/// open.
#[derive(Clone, Debug)]
pub(crate) struct Styles {
    /// Without words.
    pub text: TextBox,
    pub text_opacity: f32,
    pub border: Option<Stroke>,
    pub fill: Option<Color>,
    pub shape_opacity: f32,
    pub line: Stroke,
    pub line_opacity: f32,
    pub highlight: Color,
    pub highlight_opacity: f32,
    pub ink: Stroke,
    pub ink_opacity: f32,
}

/// The blue of a pen.
const PEN: Color = Color(0x1a, 0x3f, 0xb8);
const RED: Color = Color(0xd6, 0x2b, 0x2b);

impl Default for Styles {
    fn default() -> Styles {
        let line = Stroke {
            color: RED,
            width: USUAL_BORDER,
        };
        Styles {
            text: TextBox::new(""),
            text_opacity: 1.0,
            border: Some(line),
            fill: None,
            shape_opacity: 1.0,
            line,
            line_opacity: 1.0,
            highlight: Color::HIGHLIGHT,
            highlight_opacity: 1.0,
            ink: Stroke {
                color: PEN,
                width: 2.0,
            },
            ink_opacity: 1.0,
        }
    }
}

impl Styles {
    /// A shape with the colours of now.
    pub fn shape(&self, kind: ShapeKind, mut object: Object) -> Object {
        if let Content::Shape(shape) = &mut object.content {
            if kind.is_line() {
                shape.stroke = Some(self.line);
                object.opacity = self.line_opacity;
            } else {
                shape.stroke = self.border;
                shape.fill = self.fill;
                object.opacity = self.shape_opacity;
            }
        }
        object
    }

    /// Those that come after will be like this one.
    fn learn(&mut self, object: &Object) {
        let opacity = object.opacity;
        match &object.content {
            Content::Text(text) => {
                self.text = TextBox {
                    text: String::new(),
                    ..text.clone()
                };
                self.text_opacity = opacity;
            }
            Content::Highlight(highlight) => {
                (self.highlight, self.highlight_opacity) = (highlight.color, opacity);
            }
            Content::Shape(shape) if shape.kind.is_line() => {
                self.line = shape.stroke.unwrap_or(self.line);
                self.line_opacity = opacity;
            }
            Content::Shape(shape) => {
                (self.border, self.fill) = (shape.stroke, shape.fill);
                self.shape_opacity = opacity;
            }
            Content::Ink(ink) => {
                self.ink = Stroke {
                    color: ink.color,
                    width: ink.width,
                };
                self.ink_opacity = opacity;
            }
            Content::Image(_) | Content::Signature(_) => {}
        }
    }

    /// What a tool makes, to show and change its properties.
    fn sample(&self, tool: Tool) -> Option<Object> {
        use pdfapp_page::{Highlight, Ink, Placement, Point, Rect, Shape};
        let place = Rect::new(0.0, 0.0, 10.0, 10.0);
        let object = |opacity, content| Object {
            id: super::acting::UNBORN,
            page: Default::default(),
            placement: Placement::new(place),
            opacity,
            content,
        };
        let shape = |kind| {
            let empty = Shape {
                kind,
                stroke: None,
                fill: None,
            };
            self.shape(kind, object(1.0, Content::Shape(empty)))
        };
        Some(match tool {
            Tool::Text => object(self.text_opacity, Content::Text(self.text.clone())),
            Tool::Highlight => {
                let highlight = Highlight {
                    color: self.highlight,
                    quads: vec![place.into()],
                };
                object(self.highlight_opacity, Content::Highlight(highlight))
            }
            Tool::Rectangle => shape(ShapeKind::Rectangle),
            Tool::Ellipse => shape(ShapeKind::Ellipse),
            Tool::Line => shape(ShapeKind::Line),
            Tool::Arrow => shape(ShapeKind::Arrow),
            Tool::Ink => {
                let ink = Ink {
                    strokes: vec![vec![Point::default()]],
                    color: self.ink.color,
                    width: self.ink.width,
                };
                object(self.ink_opacity, Content::Ink(ink))
            }
            Tool::Select | Tool::Image | Tool::Signature => return None,
        })
    }
}

impl Properties {
    fn add(&mut self, object: &Object) {
        self.opacity.add(object.opacity);
        match &object.content {
            Content::Text(text) => self.add_text(text),
            Content::Highlight(highlight) => self.color.add(highlight.color),
            Content::Shape(shape) if shape.kind.is_line() => {
                if let Some(stroke) = shape.stroke {
                    self.color.add(stroke.color);
                    self.width.add(stroke.width);
                }
            }
            Content::Shape(shape) => {
                self.border.add(shape.stroke.map(|stroke| stroke.color));
                self.fill.add(shape.fill);
                if let Some(stroke) = shape.stroke {
                    self.width.add(stroke.width);
                }
            }
            Content::Ink(ink) => {
                self.color.add(ink.color);
                self.width.add(ink.width);
            }
            Content::Signature(Signature::Drawn(drawn)) => {
                self.color.add(drawn.color);
                self.width.add(drawn.width);
            }
            Content::Image(_) | Content::Signature(Signature::Image(_)) => {}
        }
    }

    fn add_text(&mut self, text: &TextBox) {
        self.font.add(text.font);
        self.bold.add(text.bold);
        self.italic.add(text.italic);
        self.text_size.add(text.size);
        self.align.add(text.align);
        self.line_spacing.add(text.line_spacing);
        self.color.add(text.color);
    }
}

impl Editor {
    /// What to show in the panel of the properties. [`Editor::change`] changes them.
    pub fn properties(&self) -> Properties {
        let mut found = Properties::default();
        if let Some(writing) = &self.writing {
            if let Some(line) = writing.line() {
                let look = writing.typing.line_look();
                self.add_line(&mut found, line, look.unwrap_or_default());
                return found;
            }
            found.opacity.add(writing.object.opacity);
            found.add_text(writing.typing.text_box());
        } else if let Some(piece) = self.state.piece() {
            let to = self.piece(piece).and_then(|piece| self.to_now(piece));
            if let Some(To::Line(LineChange { scale, color, .. })) = to {
                self.add_line(&mut found, piece, LineLook { scale, color });
            }
        } else if !self.state.selected.is_empty() {
            for object in self.state.chosen() {
                found.add(&object);
            }
        } else if let Some(sample) = self.styles.sample(self.tool) {
            found.add(&sample);
        }
        found
    }

    /// Only what can be changed of a line of the document.
    fn add_line(&self, found: &mut Properties, id: PieceId, look: LineLook) {
        let Some(piece) = self.piece(id) else { return };
        let Some(line) = piece.line() else { return };
        if piece.may(Action::Restyle) {
            found.text_size.add(line.size * look.scale);
        }
        if piece.may(Action::Recolor) {
            found.color = match look.color.or(line.color) {
                Some(color) => Shared::Same(color),
                // Several, or one that cannot be said.
                None => Shared::Mixed,
            };
        }
    }

    /// Changes a property of what is selected or being written, or of what the tool makes. What is
    /// made next will be the same. A colour or a size that changes many times while it is being
    /// chosen is one step of undo. A number out of its limits, which are those of
    /// [`Editor::panel`], becomes the nearest inside.
    pub fn change(&mut self, change: Change) {
        self.touched();
        let Some(change) = change.within_limits() else {
            return;
        };
        if let Some(line) = self.writing.as_ref().and_then(Writing::line) {
            return self.restyle_line(line, change);
        }
        if let Some(piece) = self.state.piece().filter(|_| self.writing.is_none()) {
            return self.restyle_piece(piece, change);
        }
        if self.writing.is_some() {
            self.confirm();
            if let Change::Opacity(opacity) = change {
                if let Some(writing) = &mut self.writing {
                    writing.object.opacity = opacity;
                }
                self.styles.text_opacity = opacity;
            }
            if let Some(writing) = &self.writing {
                let mut look = writing.typing.text_box().clone();
                change.of_text(&mut look);
                if look.font_id() != writing.typing.text_box().font_id()
                    && !self.fit_to_font(look.font_id())
                {
                    return;
                }
            }
            self.with_typing(|typing| typing.restyle(|text| change.of_text(text)));
            if let Some(writing) = &self.writing {
                let look = writing.typing.text_box().clone();
                self.styles.text = TextBox {
                    text: String::new(),
                    ..look
                };
            }
            return;
        }
        if self.state.selected.is_empty() {
            if let Some(mut sample) = self.styles.sample(self.tool) {
                change.of_object(&mut sample);
                if sample.validate().is_ok() {
                    self.styles.learn(&sample);
                    self.changed();
                }
            }
            return;
        }
        let mut changed = Vec::new();
        for object in self.state.chosen() {
            let mut object = (*object).clone();
            change.of_object(&mut object);
            if object.validate().is_err() {
                return;
            }
            object.fit_text(super::fonts());
            self.styles.learn(&object);
            changed.push(object);
        }
        let merge = Merge::Style(change.kind());
        self.replace("app.editor.did.style", merge, changed);
    }
}
