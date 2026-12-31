//! What is changed of the original page: how each piece is in the end, not what was done to it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::draw::{Draw, fill_with_image};
use crate::edits::{Invalid, MAX_LENGTH, MAX_LINE_TEXT, MAX_SCALE, MAX_TEXT, MIN_SCALE, Problem};
use crate::edits::{at_most, between, not_empty};
use crate::geometry::Point;
use crate::object::{Color, ImageRef, Placement};
use crate::pieces::{Piece, PieceId, PieceKind};

/// A piece of the original that is not as it was. A list has at most one for each piece, always
/// applied to the original.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"piece\", \"was\" and \"to\""
)]
pub struct Change {
    pub piece: PieceId,
    /// What was there. When something else is, the document is not the one that was changed, and the
    /// engine must stop: see [`Change::is_about`].
    pub was: Was,
    pub to: To,
}

/// Enough of a piece to know it again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Was {
    /// Its text.
    Line(String),
    /// Its width and height in pixels.
    Picture((u32, u32)),
}

/// Without what it says: the words of a document must not reach a log.
impl fmt::Debug for Was {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Was::Line(text) => write!(f, "Line({} bytes)", text.len()),
            Was::Picture(pixels) => write!(f, "Picture({pixels:?})"),
        }
    }
}

/// How a piece is in the end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    Gone,
    Line(LineChange),
    Picture(PictureChange),
}

/// A line that is still there. What is left out stays as it was.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    default,
    expecting = "an object with \"text\", \"moved\", \"scale\" or \"color\""
)]
pub struct LineChange {
    /// All of the new text, on one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// How far its start is from where it was.
    pub moved: Point,
    /// How many times larger it is, around its start on the baseline.
    pub scale: f64,
    /// Of all its letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl Default for LineChange {
    fn default() -> LineChange {
        LineChange {
            text: None,
            moved: Point::default(),
            scale: 1.0,
            color: None,
        }
    }
}

/// Without what it says, as for [`Was`].
impl fmt::Debug for LineChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.text.as_ref().map(String::len);
        f.debug_struct("LineChange")
            .field("bytes", &bytes)
            .field("moved", &self.moved)
            .field("scale", &self.scale)
            .field("color", &self.color)
            .finish()
    }
}

/// An image that is still there, or another one in its place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"placement\" and \"image\""
)]
pub struct PictureChange {
    /// Where the box around the old image goes: see [`Piece::placement`] and [`Piece::to_page`]. A new
    /// image fills it, upright. See [`Piece::new_picture`] for one with its proportions.
    pub placement: Placement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageRef>,
}

/// Something that will not come out as a person expects, to be said before saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Warning {
    pub piece: PieceId,
    pub what: Surprise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Surprise {
    /// A crop of the original page hides a part of it.
    Cut,
    /// It covers something near it, or is covered by it.
    OverNeighbor,
    OffPage,
    /// It could be seen whole only over all the rest of the page.
    OnTop,
    /// A transparency or a blend makes its color another one.
    OtherColor,
    /// A note over it has words that someone wrote: it stays where it was.
    NoteStays,
    /// The image or the text goes from this page, and is still inside the file: something else uses it, or it
    /// could not be proved that nothing does.
    StaysElsewhere,
}

impl Change {
    pub fn new(piece: &Piece, to: To) -> Change {
        let was = match &piece.kind {
            PieceKind::Line(line) => Was::Line(line.text.clone()),
            PieceKind::Picture(picture) => Was::Picture(picture.pixels),
        };
        Change {
            piece: piece.id,
            was,
            to,
        }
    }

    /// Whether the piece is still the one that was changed.
    pub fn is_about(&self, piece: &Piece) -> bool {
        let is_same = match (&self.was, &piece.kind) {
            (Was::Line(was), PieceKind::Line(line)) => *was == line.text,
            (Was::Picture(was), PieceKind::Picture(picture)) => *was == picture.pixels,
            _ => false,
        };
        is_same && self.piece == piece.id
    }

    /// Whether it can be done, as far as can be known without the document.
    pub fn validate(&self) -> Result<(), Invalid> {
        match &self.was {
            Was::Line(text) => at_most("was.line", text.len(), MAX_TEXT)?,
            Was::Picture((width, height)) => {
                not_empty("was.picture", *width == 0 || *height == 0)?;
            }
        }
        match (&self.was, &self.to) {
            (_, To::Gone) => Ok(()),
            (Was::Line(_), To::Line(change)) => change.validate(),
            (Was::Picture(_), To::Picture(change)) => change.validate(),
            _ => Err(Invalid {
                field: "to",
                problem: Problem::OtherKind,
            }),
        }
    }

    /// Its part of [`crate::MAX_CONTENT`].
    pub fn amount(&self) -> usize {
        let was = match &self.was {
            Was::Line(text) => text.len(),
            Was::Picture(_) => 0,
        };
        let new = match &self.to {
            To::Line(change) => change.text.as_ref().map_or(0, String::len),
            To::Gone | To::Picture(_) => 0,
        };
        was + new
    }

    /// The new image that it needs.
    pub fn image(&self) -> Option<ImageRef> {
        match &self.to {
            To::Picture(change) => change.image,
            To::Gone | To::Line(_) => None,
        }
    }
}

impl LineChange {
    pub(crate) fn validate(&self) -> Result<(), Invalid> {
        if let Some(text) = &self.text {
            const FIELD: &str = "to.line.text";
            not_empty(FIELD, text.is_empty())?;
            at_most(FIELD, text.len(), MAX_LINE_TEXT)?;
            if !is_one_line(text) {
                return Err(Invalid {
                    field: FIELD,
                    problem: Problem::NotOneLine,
                });
            }
        }
        between("to.line.moved.x", self.moved.x, -MAX_LENGTH, MAX_LENGTH)?;
        between("to.line.moved.y", self.moved.y, -MAX_LENGTH, MAX_LENGTH)?;
        between("to.line.scale", self.scale, MIN_SCALE, MAX_SCALE)
    }
}

impl PictureChange {
    pub(crate) fn validate(&self) -> Result<(), Invalid> {
        self.placement.validate(false)
    }

    /// The new image where it goes, until the engine draws it. Nothing without one: the app has only
    /// the drawing of the old one, for [`Piece::bitmap_to_page`]. The crop in a shape is not seen here.
    pub fn draw(&self) -> Vec<Draw> {
        let image = self.image.filter(|_| self.validate().is_ok());
        let draw = image.map(|image| fill_with_image(&self.placement, image));
        draw.into_iter().collect()
    }
}

pub(crate) fn is_one_line(text: &str) -> bool {
    !text.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}
