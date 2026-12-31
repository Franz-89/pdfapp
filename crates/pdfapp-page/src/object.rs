//! What a person adds to a page.

use std::ops::Range;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use unicode_segmentation::GraphemeCursor;

use crate::edits::{Invalid, MAX_LENGTH, MAX_TEXT, MAX_THICKNESS, MIN_LENGTH, Problem};
use crate::fonts::{Family, FontId, Fonts};
use crate::geometry::{Matrix, Point, Quad, Rect, Size};
use crate::ink::{self, HandLine};

// What is wrong with a value, as [`crate::JsonProblem`] recognizes it.
pub(crate) const PAGE_NUMBER: &str = "a page is a whole number, and pages are numbered from 1";
pub(crate) const IMAGE_PLACE: &str = "an image is given by its place in \"images\", from 0";
pub(crate) const COLOR_CODE: &str = "a color is written as \"#rrggbb\"";
pub(crate) const PLACEMENT_FIELDS: &str =
    "a placement has \"center\" and \"size\", or \"from\" and \"to\" and nothing else";

/// Which page of the original document, from 0, whatever its place becomes. In JSON it is the
/// number people use, from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageKey(pub u32);

impl Serialize for PageKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(u64::from(self.0) + 1)
    }
}

impl<'de> Deserialize<'de> for PageKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<PageKey, D::Error> {
        let number = u64::deserialize(deserializer);
        number
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| u32::try_from(index).ok())
            .map(PageKey)
            .ok_or_else(|| de::Error::custom(PAGE_NUMBER))
    }
}

/// Stays the same while an object changes, and is not used twice in a list. From 1.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

/// An index in the images given together with the edits, from 0.
///
/// Everywhere here an image is the **upright picture**, as a person sees it. A photo can be stored
/// lying on a side, with an EXIF note that says how to turn it: whoever draws or writes the image
/// has applied that note, and its width and height are those of the upright picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ImageRef(pub u32);

impl<'de> Deserialize<'de> for ImageRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<ImageRef, D::Error> {
        u32::deserialize(deserializer)
            .map(ImageRef)
            .map_err(|_| de::Error::custom(IMAGE_PLACE))
    }
}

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
        Color::parse(&text).ok_or_else(|| de::Error::custom(COLOR_CODE))
    }
}

/// Where an object is: a box of this size, turned clockwise around its center.
///
/// In JSON a line or an arrow can have `from` and `to`, its two ends, instead of the other fields.
/// It is always written with `center`, `size` and `angle`, which are read back exactly.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Placement {
    pub center: Point,
    pub size: Size,
    pub angle: f64,
}

/// The two ways to write a placement.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a placement with \"center\" and \"size\", or with \"from\" and \"to\""
)]
struct SavedPlacement {
    center: Option<Point>,
    size: Option<Size>,
    angle: Option<f64>,
    from: Option<Point>,
    to: Option<Point>,
}

impl SavedPlacement {
    fn has_ends(&self) -> bool {
        self.from.is_some()
    }

    fn placement(&self) -> Result<Placement, &'static str> {
        match *self {
            SavedPlacement {
                center: Some(center),
                size: Some(size),
                angle,
                from: None,
                to: None,
            } => Ok(Placement {
                center,
                size,
                angle: angle.unwrap_or(0.0),
            }),
            SavedPlacement {
                center: None,
                size: None,
                angle: None,
                from: Some(from),
                to: Some(to),
            } => Ok(Placement::between(from, to)),
            _ => Err(PLACEMENT_FIELDS),
        }
    }
}

impl<'de> Deserialize<'de> for Placement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Placement, D::Error> {
        let saved = SavedPlacement::deserialize(deserializer)?;
        saved.placement().map_err(de::Error::custom)
    }
}

impl Placement {
    pub fn new(place: Rect) -> Placement {
        Placement {
            center: place.center(),
            size: place.size(),
            angle: 0.0,
        }
    }

    /// Of a line or an arrow with these ends. Its box has no height.
    pub fn between(from: Point, to: Point) -> Placement {
        let along = to - from;
        Placement {
            center: from + along * 0.5,
            size: Size::new(along.length(), 0.0),
            angle: along.y.atan2(along.x).to_degrees().rem_euclid(360.0) % 360.0,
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
#[serde(try_from = "SavedObject")]
pub struct Object {
    /// Zero, or left out of the JSON, means not numbered yet: reading a list gives it a number.
    pub id: ObjectId,
    pub page: PageKey,
    pub placement: Placement,
    /// From 0, invisible, to 1.
    pub opacity: f32,
    pub content: Content,
}

#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"page\", \"placement\" and \"content\""
)]
struct SavedObject {
    #[serde(default)]
    id: ObjectId,
    page: PageKey,
    placement: SavedPlacement,
    #[serde(default = "opaque")]
    opacity: f32,
    content: Content,
}

impl TryFrom<SavedObject> for Object {
    type Error = &'static str;

    fn try_from(saved: SavedObject) -> Result<Object, &'static str> {
        let is_line = matches!(&saved.content, Content::Shape(shape) if shape.kind.is_line());
        if saved.placement.has_ends() && !is_line {
            return Err("only a line or an arrow is placed with \"from\" and \"to\"");
        }
        Ok(Object {
            id: saved.id,
            page: saved.page,
            placement: saved.placement.placement()?,
            opacity: saved.opacity,
            content: saved.content,
        })
    }
}

fn opaque() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", try_from = "SavedContent")]
pub enum Content {
    Text(TextBox),
    /// Fills the box: whoever adds it chooses a box with its proportions.
    Image(ImageRef),
    Highlight(Highlight),
    Shape(Shape),
    Ink(Ink),
    Signature(Signature),
}

/// All the kinds, to say clearly that there is none or more than one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "an object with one kind of content")]
struct SavedContent {
    text: Option<TextBox>,
    image: Option<ImageRef>,
    highlight: Option<Highlight>,
    shape: Option<Shape>,
    ink: Option<Ink>,
    signature: Option<Signature>,
}

impl TryFrom<SavedContent> for Content {
    type Error = &'static str;

    fn try_from(saved: SavedContent) -> Result<Content, &'static str> {
        let found = [
            saved.text.map(Content::Text),
            saved.image.map(Content::Image),
            saved.highlight.map(Content::Highlight),
            saved.shape.map(Content::Shape),
            saved.ink.map(Content::Ink),
            saved.signature.map(Content::Signature),
        ];
        let mut found = found.into_iter().flatten();
        match (found.next(), found.next()) {
            (Some(content), None) => Ok(content),
            _ => Err(
                "\"content\" has one of \"text\", \"image\", \"highlight\", \"shape\", \"ink\", \"signature\"",
            ),
        }
    }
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
#[serde(rename_all = "snake_case", try_from = "SavedSignature")]
pub enum Signature {
    Drawn(DrawnSignature),
    Image(ImageRef),
}

#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"drawn\" or \"image\""
)]
struct SavedSignature {
    drawn: Option<DrawnSignature>,
    image: Option<ImageRef>,
}

impl TryFrom<SavedSignature> for Signature {
    type Error = &'static str;

    fn try_from(saved: SavedSignature) -> Result<Signature, &'static str> {
        match (saved.drawn, saved.image) {
            (Some(drawn), None) => Ok(Signature::Drawn(drawn)),
            (None, Some(image)) => Ok(Signature::Image(image)),
            _ => Err("a signature has \"drawn\" or \"image\""),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"strokes\" and \"width\""
)]
pub struct DrawnSignature {
    /// As in [`Ink`].
    #[serde(with = "strokes")]
    pub strokes: Vec<Vec<Point>>,
    #[serde(default = "black")]
    pub color: Color,
    /// Of the pen, in points, when the box was as large as `drawn_size`.
    pub width: f64,
    /// The box it was drawn in. A signature made smaller must have thinner lines, or it becomes a
    /// blot: the pen follows the side that has changed less when growing, more when shrinking.
    /// When left out, the pen never changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_size: Option<Size>,
}

impl DrawnSignature {
    /// How wide its lines are in a box of this size.
    pub fn pen(&self, size: Size) -> f64 {
        let scale = self.drawn_size.map_or(1.0, |drawn| {
            (size.width / drawn.width).min(size.height / drawn.height)
        });
        (self.width * scale).clamp(1e-6, MAX_THICKNESS)
    }
}

/// What [`TextBox::replace`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a part of the text may have been left out"]
pub struct Replaced {
    /// Where the new text ends: the caret goes there.
    pub end: usize,
    /// How many characters at the end of the new text did not fit. To be said to who pasted them.
    pub left_out: usize,
}

impl TextBox {
    /// Puts `with` in place of a part of the text, as typing and pasting do. The text never becomes
    /// longer than [`MAX_TEXT`]: what is too much is left out, and counted. No character is cut in
    /// two, also one made of many, such as a flag. When nothing at all fits, what was there stays.
    pub fn replace(&mut self, range: Range<usize>, with: &str) -> Replaced {
        self.replace_within(range, with, MAX_TEXT)
    }

    /// The same with another limit for the text, in bytes.
    pub(crate) fn replace_within(
        &mut self,
        range: Range<usize>,
        with: &str,
        most: usize,
    ) -> Replaced {
        let start = self.text.floor_char_boundary(range.start);
        let end = self.text.floor_char_boundary(range.end).max(start);
        let room = most.saturating_sub(self.text.len() - (end - start));
        let mut cut = with.floor_char_boundary(room);
        if cut < with.len() {
            let mut cursor = GraphemeCursor::new(cut, with.len(), true);
            if cursor.is_boundary(with, 0) != Ok(true) {
                cut = cursor.prev_boundary(with, 0).ok().flatten().unwrap_or(0);
            }
            if cut == 0 {
                return Replaced {
                    end,
                    left_out: with.chars().count(),
                };
            }
        }
        self.text.replace_range(start..end, &with[..cut]);
        Replaced {
            end: start + cut,
            left_out: with[cut..].chars().count(),
        }
    }
}

impl Object {
    fn new(
        id: ObjectId,
        page: PageKey,
        placement: Placement,
        content: Content,
    ) -> Result<Object, Invalid> {
        let object = Object {
            id,
            page,
            placement,
            opacity: 1.0,
            content,
        };
        object.validate_look()?;
        Ok(object)
    }

    /// A highlight over these places of the page.
    pub fn highlight(
        id: ObjectId,
        page: PageKey,
        on_page: &[Quad],
        color: Color,
    ) -> Result<Object, Invalid> {
        let placement = place_around(on_page.iter().flat_map(|quad| quad.0))?;
        let quads = on_page
            .iter()
            .map(|quad| Quad(quad.0.map(|p| part_of(&placement, p))).in_order());
        let quads = quads.collect();
        let content = Content::Highlight(Highlight { color, quads });
        Object::new(id, page, placement, content)
    }

    /// Lines drawn by hand on the page, made smooth. The smooth line passes within `tolerance`
    /// points of every point drawn: about one pixel of the screen they were drawn on is right.
    pub fn ink(
        id: ObjectId,
        page: PageKey,
        on_page: &[Vec<Point>],
        stroke: Stroke,
        tolerance: f64,
    ) -> Result<Object, Invalid> {
        let (placement, strokes) = drawn_by_hand(on_page, tolerance)?;
        let content = Content::Ink(Ink {
            strokes,
            color: stroke.color,
            width: stroke.width,
        });
        Object::new(id, page, placement, content)
    }

    /// The same for a line that was made smooth while it was drawn.
    pub fn hand_line(
        id: ObjectId,
        page: PageKey,
        line: &HandLine,
        stroke: Stroke,
    ) -> Result<Object, Invalid> {
        let (placement, strokes) = made_smooth(vec![line.points()])?;
        let content = Content::Ink(Ink {
            strokes,
            color: stroke.color,
            width: stroke.width,
        });
        Object::new(id, page, placement, content)
    }

    /// Like [`Object::ink`], but the lines become thicker and thinner with the box.
    pub fn signature(
        id: ObjectId,
        page: PageKey,
        on_page: &[Vec<Point>],
        stroke: Stroke,
        tolerance: f64,
    ) -> Result<Object, Invalid> {
        let (placement, strokes) = drawn_by_hand(on_page, tolerance)?;
        let content = Content::Signature(Signature::Drawn(DrawnSignature {
            strokes,
            color: stroke.color,
            width: stroke.width,
            drawn_size: Some(placement.size),
        }));
        Object::new(id, page, placement, content)
    }

    /// The same for lines that were made smooth while they were drawn.
    pub fn hand_signature<'a>(
        id: ObjectId,
        page: PageKey,
        lines: impl IntoIterator<Item = &'a HandLine>,
        stroke: Stroke,
    ) -> Result<Object, Invalid> {
        let lines = lines.into_iter().filter(|line| !line.is_empty());
        let (placement, strokes) = made_smooth(lines.map(HandLine::points).collect())?;
        let content = Content::Signature(Signature::Drawn(DrawnSignature {
            strokes,
            color: stroke.color,
            width: stroke.width,
            drawn_size: Some(placement.size),
        }));
        Object::new(id, page, placement, content)
    }

    /// Gives a text box the height of its text. The top stays where it is, also when it is turned.
    /// To call after every change of the text, its look or its width.
    ///
    /// The box stops at [`MAX_LENGTH`], so it is never refused for its height: the text goes on
    /// below it, and nothing of it is lost.
    pub fn fit_text(&mut self, fonts: &Fonts) {
        let Content::Text(text) = &self.content else {
            return;
        };
        let height = fonts.layout(text, self.placement.size.width).height;
        self.fit_height(height);
    }

    /// The same for a text already laid out, as while it is being written: `height` is that of its
    /// [`crate::TextLayout`].
    pub fn fit_height(&mut self, height: f64) {
        let height = height.clamp(MIN_LENGTH, MAX_LENGTH);
        let change = height - self.placement.size.height;
        let down = Matrix::rotation(self.placement.angle).apply(Point::new(0.0, change / 2.0));
        self.placement.center = on_the_plane(self.placement.center + down);
        self.placement.size.height = height;
    }

    /// The box of the page around it: for a line or an arrow, around its two ends.
    pub fn bounds(&self) -> Rect {
        match &self.content {
            Content::Shape(shape) if shape.kind.is_line() => Placement {
                size: Size::new(self.placement.size.width, 0.0),
                ..self.placement
            }
            .bounds(),
            _ => self.placement.bounds(),
        }
    }
}

/// Not farther than anything can be.
pub(crate) fn on_the_plane(at: Point) -> Point {
    let bound = |at: f64| at.clamp(-MAX_LENGTH, MAX_LENGTH);
    Point::new(bound(at.x), bound(at.y))
}

/// Boxes of drawings are at least this wide and tall: a perfectly straight line has no height.
const THINNEST: f64 = 1.0;

fn place_around(points: impl Iterator<Item = Point> + Clone) -> Result<Placement, Invalid> {
    let is_on_plane = |p: Point| p.is_finite() && on_the_plane(p) == p;
    if !points.clone().all(is_on_plane) {
        let (min, max) = (-MAX_LENGTH, MAX_LENGTH);
        return Err(Invalid {
            field: "points",
            problem: Problem::NotBetween { min, max },
        });
    }
    let around = Rect::around(points).ok_or(Invalid {
        field: "points",
        problem: Problem::Empty,
    })?;
    let mut placement = Placement::new(around);
    placement.size.width = placement.size.width.max(THINNEST);
    placement.size.height = placement.size.height.max(THINNEST);
    Ok(placement)
}

/// Rounded to a billionth, far less than can be seen on the largest page: the saved list is half as
/// long.
fn part_of(placement: &Placement, at: Point) -> Point {
    let inside = placement.to_box(at);
    let part = |at: f64, of: f64| ((at / of * 1e9).round() / 1e9).clamp(0.0, 1.0);
    Point::new(
        part(inside.x, placement.size.width),
        part(inside.y, placement.size.height),
    )
}

fn drawn_by_hand(
    on_page: &[Vec<Point>],
    tolerance: f64,
) -> Result<(Placement, Vec<Vec<Point>>), Invalid> {
    // Before anything is computed with them.
    place_around(on_page.iter().flatten().copied())?;
    let strokes = on_page.iter().filter(|stroke| !stroke.is_empty());
    made_smooth(strokes.map(|stroke| ink::tidy(stroke, tolerance)).collect())
}

/// The box around some lines that are smooth already, and their points as parts of it.
fn made_smooth(smooth: Vec<Vec<Point>>) -> Result<(Placement, Vec<Vec<Point>>), Invalid> {
    let placement = place_around(smooth.iter().flatten().copied())?;
    let parts = smooth.iter().map(|stroke| {
        let mut parts: Vec<Point> = stroke.iter().map(|&p| part_of(&placement, p)).collect();
        parts.dedup();
        parts
    });
    Ok((placement, parts.collect()))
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
