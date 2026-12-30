//! What a person adds to a page.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::fonts::{Family, FontId, Fonts};
use crate::geometry::{Matrix, Point, Quad, Rect, Size};
use crate::ink;

/// Which page of the original document, from 0, whatever its place becomes. In JSON it is the
/// number people use, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageKey(pub u32);

impl Serialize for PageKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(u64::from(self.0) + 1)
    }
}

impl<'de> Deserialize<'de> for PageKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<PageKey, D::Error> {
        let number = u64::deserialize(deserializer)?;
        number
            .checked_sub(1)
            .and_then(|index| u32::try_from(index).ok())
            .map(PageKey)
            .ok_or_else(|| de::Error::custom("pages are numbered from 1"))
    }
}

/// Stays the same while an object changes, and is not used twice in a list. From 1.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

/// An index in the images given together with the edits, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImageRef(pub u32);

/// Red, green and blue. In JSON, `"#rrggbb"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    pub const BLACK: Color = Color(0, 0, 0);
    /// The usual yellow of a highlighter.
    pub const HIGHLIGHT: Color = Color(0xff, 0xe6, 0x00);

    pub fn parse(text: &str) -> Option<Color> {
        let digits = text.strip_prefix('#')?.as_bytes();
        if digits.len() != 6 {
            return None;
        }
        let digit = |i: usize| char::from(digits[i]).to_digit(16).map(|d| d as u8);
        let byte = |i: usize| Some(digit(i)? * 16 + digit(i + 1)?);
        Some(Color(byte(0)?, byte(2)?, byte(4)?))
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
        let text = String::deserialize(deserializer)?;
        Color::parse(&text).ok_or_else(|| de::Error::custom("a color is written as \"#rrggbb\""))
    }
}

/// Where an object is: a box of this size, turned clockwise around its center.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a placement with \"center\" and \"size\""
)]
pub struct Placement {
    pub center: Point,
    pub size: Size,
    #[serde(default)]
    pub angle: f64,
}

impl Placement {
    pub fn new(place: Rect) -> Placement {
        Placement {
            center: place.center(),
            size: place.size(),
            angle: 0.0,
        }
    }

    /// From the box, whose top left corner is (0, 0) before it is turned, to the page.
    pub fn to_page(&self) -> Matrix {
        let middle = Point::new(self.size.width / 2.0, self.size.height / 2.0);
        let turn = Matrix::rotation(self.angle);
        let corner = self.center - turn.apply(middle);
        Matrix {
            e: corner.x,
            f: corner.y,
            ..turn
        }
    }

    /// Where a point of the page is in the box: the reverse of [`Placement::to_page`].
    pub fn to_box(&self, at: Point) -> Point {
        let back = Matrix::rotation(-self.angle).apply(at - self.center);
        back + Point::new(self.size.width / 2.0, self.size.height / 2.0)
    }

    pub fn corners(&self) -> Quad {
        let to_page = self.to_page();
        let Size { width, height } = self.size;
        Quad(
            Quad::from(Rect::new(0.0, 0.0, width, height))
                .0
                .map(|p| to_page.apply(p)),
        )
    }

    /// The box around it with its sides along the page.
    pub fn bounds(&self) -> Rect {
        Rect::around(self.corners().0).unwrap_or_default()
    }
}

/// Something added to a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"page\", \"placement\" and \"content\""
)]
pub struct Object {
    /// Zero, or left out of the JSON, means not numbered yet: reading a list gives it a number.
    #[serde(default)]
    pub id: ObjectId,
    pub page: PageKey,
    pub placement: Placement,
    /// From 0, invisible, to 1.
    #[serde(default = "opaque")]
    pub opacity: f32,
    pub content: Content,
}

fn opaque() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    Text(TextBox),
    /// Fills the box: whoever adds it chooses a box with its proportions.
    Image(ImageRef),
    Highlight(Highlight),
    Shape(Shape),
    Ink(Ink),
    Signature(Signature),
}

/// Text that starts at the top of the box and wraps at its width. It is never cut: when it is
/// taller than the box it goes on below. [`Object::fit_text`] gives the box the right height.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, expecting = "an object with \"text\"")]
pub struct TextBox {
    pub text: String,
    #[serde(default)]
    pub font: Family,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// In points.
    #[serde(default = "text_size")]
    pub size: f64,
    #[serde(default = "black")]
    pub color: Color,
    #[serde(default)]
    pub align: Align,
    /// The distance between lines, where 1 is the one the font asks for.
    #[serde(default = "single")]
    pub line_spacing: f64,
}

fn text_size() -> f64 {
    12.0
}

fn black() -> Color {
    Color::BLACK
}

fn single() -> f64 {
    1.0
}

impl TextBox {
    pub fn new(text: impl Into<String>) -> TextBox {
        TextBox {
            text: text.into(),
            font: Family::Sans,
            bold: false,
            italic: false,
            size: text_size(),
            color: Color::BLACK,
            align: Align::Left,
            line_spacing: single(),
        }
    }

    pub fn font_id(&self) -> FontId {
        FontId {
            family: self.font,
            bold: self.bold,
            italic: self.italic,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Color over the words, which stay readable: it multiplies what is below.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"color\" or \"quads\""
)]
pub struct Highlight {
    #[serde(default = "highlighter")]
    pub color: Color,
    /// Usually one for each line of text. The corners are parts of the box, from 0 to 1, so that
    /// they follow it when it is moved, resized or turned. The whole box when left out of the JSON.
    #[serde(default = "whole_box", with = "quads")]
    pub quads: Vec<Quad>,
}

fn highlighter() -> Color {
    Color::HIGHLIGHT
}

fn whole_box() -> Vec<Quad> {
    vec![Rect::new(0.0, 0.0, 1.0, 1.0).into()]
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, expecting = "an object with \"kind\"")]
pub struct Shape {
    pub kind: ShapeKind,
    /// The line around it, half inside the box and half outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
}

/// A line and an arrow go from the middle of the left side of the box to the middle of the right
/// one: the width of the box is their length, its angle their direction, its height does not count
/// and can be zero. The arrow points to the right side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Line,
    Arrow,
}

impl ShapeKind {
    /// Made only of its two ends.
    pub fn is_line(self) -> bool {
        matches!(self, ShapeKind::Line | ShapeKind::Arrow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"color\" and \"width\""
)]
pub struct Stroke {
    pub color: Color,
    /// In points.
    pub width: f64,
}

/// Lines drawn by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"strokes\" and \"width\""
)]
pub struct Ink {
    /// The points of each line, as parts of the box, from 0 to 1. A line of one point is a dot.
    #[serde(with = "strokes")]
    pub strokes: Vec<Vec<Point>>,
    #[serde(default = "black")]
    pub color: Color,
    /// In points: it does not change with the box.
    pub width: f64,
}

/// A picture of a signature. It is not a digital signature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signature {
    Drawn(DrawnSignature),
    Image(ImageRef),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"strokes\" and \"relative_width\""
)]
pub struct DrawnSignature {
    /// As in [`Ink`].
    #[serde(with = "strokes")]
    pub strokes: Vec<Vec<Point>>,
    #[serde(default = "black")]
    pub color: Color,
    /// The width of the pen, as a part of the width of the box: a signature made smaller must have
    /// thinner lines, or it becomes a blot.
    pub relative_width: f64,
}

impl Object {
    /// A highlight over these places of the page. `None` when they are not places at all.
    pub fn highlight(
        id: ObjectId,
        page: PageKey,
        on_page: &[Quad],
        color: Color,
    ) -> Option<Object> {
        let placement = place_around(on_page.iter().flat_map(|quad| quad.0))?;
        let quads = on_page
            .iter()
            .map(|quad| Quad(quad.0.map(|p| part_of(&placement, p))).in_order());
        Some(Object {
            id,
            page,
            placement,
            opacity: 1.0,
            content: Content::Highlight(Highlight {
                color,
                quads: quads.collect(),
            }),
        })
    }

    /// Lines drawn by hand on the page, made smooth. No point is moved by more than `tolerance`,
    /// in points: about one pixel of the screen they were drawn on.
    pub fn ink(
        id: ObjectId,
        page: PageKey,
        on_page: &[Vec<Point>],
        stroke: Stroke,
        tolerance: f64,
    ) -> Option<Object> {
        let (placement, strokes) = drawn_by_hand(on_page, tolerance)?;
        Some(Object {
            id,
            page,
            placement,
            opacity: 1.0,
            content: Content::Ink(Ink {
                strokes,
                color: stroke.color,
                width: stroke.width,
            }),
        })
    }

    /// Like [`Object::ink`], but the lines grow with the box.
    pub fn signature(
        id: ObjectId,
        page: PageKey,
        on_page: &[Vec<Point>],
        stroke: Stroke,
        tolerance: f64,
    ) -> Option<Object> {
        let (placement, strokes) = drawn_by_hand(on_page, tolerance)?;
        Some(Object {
            id,
            page,
            placement,
            opacity: 1.0,
            content: Content::Signature(Signature::Drawn(DrawnSignature {
                strokes,
                color: stroke.color,
                relative_width: stroke.width / placement.size.width,
            })),
        })
    }

    /// Gives a text box the height of its text. The top stays where it is, also when it is turned.
    /// To call after every change of the text, its look or its width.
    pub fn fit_text(&mut self, fonts: &Fonts) {
        let Content::Text(text) = &self.content else {
            return;
        };
        let height = fonts.layout(text, self.placement.size.width).height;
        let change = height - self.placement.size.height;
        let down = Matrix::rotation(self.placement.angle).apply(Point::new(0.0, change / 2.0));
        self.placement.center = self.placement.center + down;
        self.placement.size.height = height;
    }
}

/// Boxes of drawings are at least this wide and tall: a perfectly straight line has no height.
const THINNEST: f64 = 1.0;

fn place_around(points: impl Iterator<Item = Point> + Clone) -> Option<Placement> {
    if !points.clone().all(|p| p.is_finite()) {
        return None;
    }
    let mut placement = Placement::new(Rect::around(points)?);
    placement.size.width = placement.size.width.max(THINNEST);
    placement.size.height = placement.size.height.max(THINNEST);
    Some(placement)
}

/// Rounded to a ten-millionth, a thousandth of a point on the largest page: enough, and the saved
/// list is half as long.
fn part_of(placement: &Placement, at: Point) -> Point {
    let inside = placement.to_box(at);
    let part = |at: f64, of: f64| ((at / of * 1e7).round() / 1e7).clamp(0.0, 1.0);
    Point::new(
        part(inside.x, placement.size.width),
        part(inside.y, placement.size.height),
    )
}

fn drawn_by_hand(on_page: &[Vec<Point>], tolerance: f64) -> Option<(Placement, Vec<Vec<Point>>)> {
    if !on_page.iter().flatten().all(|p| p.is_finite()) {
        return None;
    }
    let smooth: Vec<Vec<Point>> = on_page
        .iter()
        .filter(|stroke| !stroke.is_empty())
        .map(|stroke| ink::tidy(stroke, tolerance))
        .collect();
    let placement = place_around(smooth.iter().flatten().copied())?;
    let parts = smooth.iter().map(|stroke| {
        let mut parts: Vec<Point> = stroke.iter().map(|&p| part_of(&placement, p)).collect();
        parts.dedup();
        parts
    });
    Some((placement, parts.collect()))
}

/// Points as pairs, `[x, y]`: a drawing has hundreds of them.
mod strokes {
    use super::*;

    pub fn serialize<S: Serializer>(
        strokes: &[Vec<Point>],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            strokes
                .iter()
                .map(|stroke| stroke.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()),
        )
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Vec<Point>>, D::Error> {
        let strokes = Vec::<Vec<[f64; 2]>>::deserialize(deserializer)?;
        Ok(strokes
            .into_iter()
            .map(|stroke| stroke.into_iter().map(|[x, y]| Point { x, y }).collect())
            .collect())
    }
}

mod quads {
    use super::*;

    pub fn serialize<S: Serializer>(quads: &[Quad], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(quads.iter().map(|quad| quad.0.map(|p| [p.x, p.y])))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Quad>, D::Error> {
        let quads = Vec::<[[f64; 2]; 4]>::deserialize(deserializer)?;
        Ok(quads
            .into_iter()
            .map(|quad| Quad(quad.map(|[x, y]| Point { x, y })))
            .collect())
    }
}
