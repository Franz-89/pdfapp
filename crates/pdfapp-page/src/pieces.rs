//! What is already on a page: its lines of text and its images, where they are, and where a change
//! brings them.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::changes::{LineChange, PictureChange, To};
use crate::edits::{Invalid, MAX_LENGTH, MAX_LINE_TEXT, MIN_LENGTH, between};
use crate::geometry::{Matrix, Point, Quad, Rect, Size};
use crate::object::{Color, ImageRef, PageKey, Placement, on_the_plane};

/// A piece of the original page: the same for as long as the original is, whatever is changed.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(
    deny_unknown_fields,
    expecting = "an object with \"page\" and \"index\""
)]
pub struct PieceId {
    pub page: PageKey,
    /// Its place among the pieces of the page, from 0, from the back to the front.
    pub index: u32,
}

/// Something of the original page that a person can take, as the engine finds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub id: PieceId,
    /// Around what is seen of it. For a line, from the top left corner of its first letter, as it is
    /// read, along its top and back along its bottom.
    pub quad: Quad,
    pub kind: PieceKind,
    pub can: Can,
    /// When something cannot be done. If there are more reasons, that for what is tried first:
    /// writing in a line, moving an image.
    pub why_not: Option<WhyNot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PieceKind {
    Line(Line),
    Picture(Picture),
}

/// A line of text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// In points as it is seen, whatever the file calls it: that of most of its letters.
    pub size: f64,
    /// `None` when it has several.
    pub color: Option<Color>,
    /// All its letters have one size.
    pub is_uniform: bool,
    /// Where it starts on its baseline: what stays still when its size changes.
    pub start: Point,
    /// The direction in which it is read, clockwise: 0 from left to right.
    pub angle: f64,
}

/// Without what it says: the words of a document must not reach a log.
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Line")
            .field("bytes", &self.text.len())
            .field("size", &self.size)
            .field("color", &self.color)
            .field("is_uniform", &self.is_uniform)
            .field("start", &self.start)
            .field("angle", &self.angle)
            .finish()
    }
}

/// An image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Its width and height.
    pub pixels: (u32, u32),
    /// Where it would be if nothing cropped it, from the top left corner of the image.
    pub whole: Quad,
    /// As large as the page, as a scan or a background is: it is taken only on purpose.
    pub is_page: bool,
    /// The same image is used elsewhere too, and stays there.
    pub is_shared: bool,
    /// Cropped in a shape that is not a box, such as a circle: a new image fills it.
    pub is_shaped: bool,
}

/// What can be done with a piece.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Can {
    pub be_deleted: bool,
    pub be_moved: bool,
    /// For an image, also turned.
    pub be_scaled: bool,
    /// Its text. Only a line.
    pub be_rewritten: bool,
    /// Only a line.
    pub be_colored: bool,
    /// With another image. Only an image.
    pub be_replaced: bool,
}

/// Why something cannot be done with a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhyNot {
    /// Something else is seen through the letters, and would appear whole without them.
    TextIsCrop,
    /// The invisible text over a scan: the word that is seen is in the image.
    InvisibleText,
    RightToLeft,
    /// Written from the top to the bottom.
    VerticalText,
    /// Chinese, Japanese or Korean.
    EastAsian,
    /// The file does not say which characters its letters are.
    UnknownLetters,
    /// The letters have colors of their own, as emoji do.
    ColoredLetters,
    /// A transparency that it shares with something else.
    SharedMask,
}

/// A line around its start: how much of it is over the baseline and under it, and how long it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineBox {
    pub above: f64,
    pub below: f64,
    pub width: f64,
}

/// Where a piece is after its change: what is taken with the pointer, and what has handles.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub id: PieceId,
    pub quad: Quad,
    /// For a line, the box to write in with [`crate::Typing`]; for an image, what is dragged.
    pub placement: Placement,
    pub can: Can,
    pub kind: SpotKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpotKind {
    /// Where it starts on its baseline, and its [`LineChange::scale`].
    Line {
        start: Point,
        scale: f64,
    },
    Picture {
        is_page: bool,
    },
}

fn near_the_page(field: &'static str, quad: &Quad) -> Result<(), Invalid> {
    quad.0.iter().try_for_each(|p| {
        between(field, p.x, -MAX_LENGTH, MAX_LENGTH)?;
        between(field, p.y, -MAX_LENGTH, MAX_LENGTH)
    })
}

impl Piece {
    /// Whether it makes sense. The functions here do nothing with one that does not.
    pub fn validate(&self) -> Result<(), Invalid> {
        near_the_page("quad", &self.quad)?;
        match &self.kind {
            PieceKind::Line(line) => {
                between("line.size", line.size, 0.0, MAX_LENGTH)?;
                between("line.start.x", line.start.x, -MAX_LENGTH, MAX_LENGTH)?;
                between("line.start.y", line.start.y, -MAX_LENGTH, MAX_LENGTH)?;
                between("line.angle", line.angle, -MAX_LENGTH, MAX_LENGTH)
            }
            PieceKind::Picture(picture) => near_the_page("picture.whole", &picture.whole),
        }
    }

    pub fn line(&self) -> Option<&Line> {
        match &self.kind {
            PieceKind::Line(line) => Some(line),
            PieceKind::Picture(_) => None,
        }
    }

    pub fn picture(&self) -> Option<&Picture> {
        match &self.kind {
            PieceKind::Picture(picture) => Some(picture),
            PieceKind::Line(_) => None,
        }
    }

    /// The box around it on the original page. That of an image is as upright as it can be, however
    /// the image is turned or mirrored inside it. `None` when its corners make no sense.
    pub fn placement(&self) -> Option<Placement> {
        self.validate().ok()?;
        Some(match &self.kind {
            PieceKind::Line(line) => {
                let around = self.line_box(line);
                line_placement(line.start, line.angle, &around, 1.0)
            }
            PieceKind::Picture(_) => upright_box(&self.quad),
        })
    }

    /// Without looking at whether the piece makes sense.
    pub(crate) fn line_box(&self, line: &Line) -> LineBox {
        let back = Matrix::rotation(-line.angle);
        let corners = self.quad.0.map(|p| back.apply(p - line.start));
        let around = Rect::around(corners).unwrap_or_default();
        let side = |length: f64| length.clamp(MIN_LENGTH, MAX_LENGTH / 2.0);
        LineBox {
            above: side(-around.top),
            below: side(around.bottom),
            width: side(around.right),
        }
    }

    /// Where it is after a change, or as it was with none. `None` when it is gone, and when the piece
    /// or the change make no sense.
    ///
    /// `width` is that of a line with a new text, as [`crate::TextLayout::width`] or
    /// [`crate::Rewritten::width`] times the scale say it.
    pub fn spot(&self, to: Option<&To>, width: Option<f64>) -> Option<Spot> {
        let start = self.placement()?;
        let spot = |quad, placement, kind| {
            Some(Spot {
                id: self.id,
                quad,
                placement,
                can: self.can,
                kind,
            })
        };
        match (&self.kind, to) {
            (PieceKind::Line(line), None | Some(To::Line(_))) => {
                let same = LineChange::default();
                let change = match to {
                    Some(To::Line(change)) => change,
                    _ => &same,
                };
                change.validate().ok()?;
                let mut around = self.line_box(line);
                if let Some(width) = width.filter(|width| width.is_finite()) {
                    around.width = width / change.scale;
                }
                let start = on_the_plane(line.start + change.moved);
                let placement = line_placement(start, line.angle, &around, change.scale);
                let kind = SpotKind::Line {
                    start,
                    scale: change.scale,
                };
                spot(placement.corners(), placement, kind)
            }
            (PieceKind::Picture(picture), None) => {
                let is_page = picture.is_page;
                spot(self.quad, start, SpotKind::Picture { is_page })
            }
            (PieceKind::Picture(picture), Some(to @ To::Picture(change))) => {
                let to_page = self.to_page(to)?;
                let quad = if change.image.is_some() {
                    change.placement.corners()
                } else {
                    Quad(self.quad.0.map(|p| to_page.apply(p)))
                };
                let is_page = picture.is_page;
                spot(quad, change.placement, SpotKind::Picture { is_page })
            }
            _ => None,
        }
    }

    /// From where each point of it is on the original page to where the change brings it. The engine
    /// moves an image with this, so that one that is slanted or mirrored stays so. For a line with a
    /// new text it is about the letters that stay. `None` as for [`Piece::spot`].
    pub fn to_page(&self, to: &To) -> Option<Matrix> {
        let before = self.placement()?;
        match (&self.kind, to) {
            (PieceKind::Line(line), To::Line(change)) => {
                change.validate().ok()?;
                let LineChange { moved, scale, .. } = *change;
                let start = Matrix {
                    e: line.start.x + moved.x,
                    f: line.start.y + moved.y,
                    ..Matrix::IDENTITY
                };
                Some(start.after(scale, scale, line.start * -scale))
            }
            (PieceKind::Picture(_), To::Picture(change)) => {
                change.validate().ok()?;
                let now = change.placement;
                let to_middle = Matrix {
                    e: -before.center.x,
                    f: -before.center.y,
                    ..Matrix::IDENTITY
                };
                let upright = Matrix::rotation(-before.angle).following(to_middle);
                let scale = Matrix::IDENTITY.after(
                    now.size.width / before.size.width,
                    now.size.height / before.size.height,
                    Point::default(),
                );
                let turn = Matrix {
                    e: now.center.x,
                    f: now.center.y,
                    ..Matrix::rotation(now.angle)
                };
                Some(turn.following(scale.following(upright)))
            }
            _ => None,
        }
    }

    /// For a piece that the engine has drawn alone, because the app cannot: from the square between
    /// (0, 0) and (1, 1), as in [`crate::Draw::Image`], to where that drawing goes. `place` is the part
    /// of the original page that is in it.
    pub fn bitmap_to_page(&self, to: &To, place: Rect) -> Option<Matrix> {
        let size = place.size();
        let corner = Point::new(place.left, place.top);
        Some(self.to_page(to)?.after(size.width, size.height, corner))
    }

    /// The change that moves it so much more. `None` for a piece that is gone.
    pub fn moved(&self, to: Option<&To>, by: Point) -> Option<To> {
        let by = if by.is_finite() { by } else { Point::default() };
        let start = self.placement()?;
        match (&self.kind, to) {
            (PieceKind::Line(_), None | Some(To::Line(_))) => {
                let mut change = match to {
                    Some(To::Line(change)) => change.clone(),
                    _ => LineChange::default(),
                };
                change.moved = on_the_plane(change.moved + by);
                Some(To::Line(change))
            }
            (PieceKind::Picture(_), None | Some(To::Picture(_))) => {
                let mut change = match to {
                    Some(To::Picture(change)) => *change,
                    _ => PictureChange {
                        placement: start,
                        image: None,
                    },
                };
                change.placement.center = on_the_plane(change.placement.center + by);
                Some(To::Picture(change))
            }
            _ => None,
        }
    }

    /// The change that puts another image, of so many pixels, in the place of this one, which may have
    /// been changed before. It is seen whole, with its proportions, in the box of the old one; in a
    /// shape it takes all the box, and the engine crops it.
    pub fn new_picture(
        &self,
        now: Option<&PictureChange>,
        image: ImageRef,
        pixels: (u32, u32),
    ) -> Option<PictureChange> {
        let picture = self.picture()?;
        let old = self.placement()?;
        if pixels.0 == 0 || pixels.1 == 0 {
            return None;
        }
        let mut place = now.map_or(old, |change| change.placement);
        if !picture.is_shaped {
            if now.is_some_and(|change| change.image.is_some()) {
                // What is there is itself inside the box of the old one.
                place.size = around(old.size, place.size);
            }
            let size = Size::new(pixels.0.into(), pixels.1.into());
            let scale = (place.size.width / size.width).min(place.size.height / size.height);
            let side = |length: f64| (length * scale).clamp(MIN_LENGTH, MAX_LENGTH);
            place.size = Size::new(side(size.width), side(size.height));
        }
        let change = PictureChange {
            placement: place,
            image: Some(image),
        };
        change.validate().ok()?;
        Some(change)
    }

    /// Whether all that a change does can be done with it.
    pub fn accepts(&self, to: &To) -> bool {
        let can = &self.can;
        match (&self.kind, to) {
            (_, To::Gone) => can.be_deleted,
            (PieceKind::Line(_), To::Line(change)) => {
                (can.be_rewritten || change.text.is_none())
                    && (can.be_moved || change.moved == Point::default())
                    && (can.be_scaled || change.scale == 1.0)
                    && (can.be_colored || change.color.is_none())
            }
            (PieceKind::Picture(_), To::Picture(change)) => {
                let Some(before) = self.placement() else {
                    return false;
                };
                let now = change.placement;
                if change.image.is_some() {
                    // Its size changes with its proportions.
                    return can.be_replaced && (can.be_moved || now.center == before.center);
                }
                (can.be_moved || now.center == before.center)
                    && (can.be_scaled || (now.size, now.angle) == (before.size, before.angle))
            }
            _ => false,
        }
    }

    /// Whether a line can have at most so many bytes of text and be written in.
    pub(crate) fn is_writable(&self) -> bool {
        self.can.be_rewritten
            && self
                .line()
                .is_some_and(|line| line.text.len() <= MAX_LINE_TEXT)
    }
}

/// The smallest box with the proportions of `shape` and a box of this size inside.
fn around(shape: Size, inside: Size) -> Size {
    let scale = (inside.width / shape.width).max(inside.height / shape.height);
    Size::new(shape.width * scale, shape.height * scale)
}

/// The box of a line whose baseline starts at a point of the page.
fn line_placement(start: Point, angle: f64, around: &LineBox, scale: f64) -> Placement {
    let side = |length: f64| (length * scale).clamp(MIN_LENGTH, MAX_LENGTH);
    let size = Size::new(side(around.width), side(around.above + around.below));
    let middle = Point::new(size.width / 2.0, size.height / 2.0 - around.above * scale);
    Placement {
        center: on_the_plane(start + Matrix::rotation(angle).apply(middle)),
        size,
        angle,
    }
}

/// The box around some corners that is turned as they are, but never by more than 45 degrees.
fn upright_box(quad: &Quad) -> Placement {
    let [a, b, c, d] = quad.in_order().0;
    let along = if (b - a).length() > 0.0 { b - a } else { c - d };
    let angle = along.y.atan2(along.x).to_degrees();
    let angle = angle - (angle / 90.0).round() * 90.0;
    let back = Matrix::rotation(-angle);
    let place = Rect::around(quad.0.map(|p| back.apply(p))).unwrap_or_default();
    let side = |length: f64| length.clamp(MIN_LENGTH, MAX_LENGTH);
    Placement {
        center: on_the_plane(Matrix::rotation(angle).apply(place.center())),
        size: Size::new(side(place.size().width), side(place.size().height)),
        angle: angle.rem_euclid(360.0) % 360.0,
    }
}
