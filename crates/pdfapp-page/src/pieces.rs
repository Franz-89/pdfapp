//! What is already on a page: its lines of text and its images, where they are, and where a change
//! brings them.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::changes::{LineChange, PictureChange, To};
use crate::edits::{Invalid, MAX_LENGTH, MAX_TEXT, MIN_LENGTH, Problem};
use crate::edits::{at_most, between, not_empty};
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
    /// Its place among all the lines and the images of the page in the order in which they are painted,
    /// from 0. Those that cannot be taken count too.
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
    /// What cannot be done with it. When there are more reasons for one thing, the most important comes
    /// first. See [`Piece::may`].
    pub refused: Vec<Refusal>,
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
    /// Of its largest letters, in points as they are seen, whatever the file calls it.
    pub size: f64,
    pub is_one_size: bool,
    /// As it is seen, whatever the file calls it. `None` when it has several, and when it is one that
    /// cannot be said, such as a pattern.
    pub color: Option<Color>,
    pub is_one_color: bool,
    /// A part of it is out of sight, because a crop hides it or it is off the page. It is not in the
    /// text, and it goes with the line when that is moved, deleted or written again.
    #[serde(default)]
    pub is_cut: bool,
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
            .field("is_one_size", &self.is_one_size)
            .field("color", &self.color)
            .field("is_one_color", &self.is_one_color)
            .field("is_cut", &self.is_cut)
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
    /// Cropped in a shape that is not a box, such as a circle: a new image fills it.
    pub is_shaped: bool,
}

/// Something that a person does with a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    /// Writing in a line. Where [`Action::Delete`] is refused this is too: see [`Piece::why_not`].
    Retype,
    /// Changing the size of a line.
    Restyle,
    /// Changing the color of a line.
    Recolor,
    Move,
    /// Making an image larger or smaller.
    Resize,
    /// Turning an image.
    Turn,
    /// Putting another image in the place of one.
    Replace,
    Delete,
}

/// Something that cannot be done with a piece, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Refusal {
    pub action: Action,
    pub why: WhyNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhyNot {
    /// The text is not seen, as that over a scan: the word that is seen is in the image.
    InvisibleText,
    /// Something else is seen through the letters, and would appear whole without them.
    TextIsCrop,
    /// The font is missing or cannot be read: where a letter ends is a guess.
    UnknownFont,
    /// Drawn more than once, for a shadow or a bolder look.
    DrawnAgain,
    /// Written from the top to the bottom.
    VerticalText,
    RightToLeft,
    /// Chinese, Japanese or Korean.
    EastAsian,
    /// The file does not say which characters some letters are.
    UnknownLetters,
    /// The letters have colors of their own, as emoji do.
    ColoredLetters,
    /// Longer than [`crate::MAX_LINE_TEXT`].
    TooLong,
    /// A transparency that it shares with something else.
    SharedMask,
}

/// The pieces of a page that a person can take.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedPieces")]
pub struct Pieces {
    /// From the back to the front.
    pub pieces: Vec<Piece>,
    /// Not so for a page with more on it than is read: the rest cannot be taken.
    pub is_complete: bool,
}

#[derive(Deserialize)]
struct SavedPieces {
    pieces: Vec<Piece>,
    is_complete: bool,
}

impl TryFrom<SavedPieces> for Pieces {
    type Error = Invalid;

    fn try_from(saved: SavedPieces) -> Result<Pieces, Invalid> {
        let pieces = Pieces {
            pieces: saved.pieces,
            is_complete: saved.is_complete,
        };
        pieces.validate()?;
        Ok(pieces)
    }
}

impl Pieces {
    /// Whether each makes sense, and all are in order and of one page. Those that were read already
    /// are; one that does not make sense must be left out before they are given to an app.
    pub fn validate(&self) -> Result<(), Invalid> {
        self.pieces.iter().try_for_each(Piece::validate)?;
        let mut pairs = self.pieces.iter().zip(self.pieces.iter().skip(1));
        let is_in_order =
            pairs.all(|(one, next)| one.id.page == next.id.page && one.id.index < next.id.index);
        if is_in_order {
            Ok(())
        } else {
            Err(Invalid::new("id", Problem::NotInOrder))
        }
    }

    pub fn find(&self, id: PieceId) -> Option<&Piece> {
        let place = self.pieces.binary_search_by_key(&id, |piece| piece.id);
        place.ok().map(|index| &self.pieces[index])
    }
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
    /// Has the handles to change its size.
    pub can_resize: bool,
    /// Has the handle to turn it.
    pub can_turn: bool,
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
                at_most("line.text", line.text.len(), MAX_TEXT)?;
                between("line.size", line.size, 0.0, MAX_LENGTH)?;
                between("line.start.x", line.start.x, -MAX_LENGTH, MAX_LENGTH)?;
                between("line.start.y", line.start.y, -MAX_LENGTH, MAX_LENGTH)?;
                between("line.angle", line.angle, -MAX_LENGTH, MAX_LENGTH)
            }
            PieceKind::Picture(picture) => {
                let (width, height) = picture.pixels;
                not_empty("picture.pixels", width == 0 || height == 0)?;
                near_the_page("picture.whole", &picture.whole)
            }
        }
    }

    /// Whether something can be done with it. An image is never retyped, nor a line turned.
    pub fn may(&self, action: Action) -> bool {
        use Action::*;
        let is_for_it = match self.kind {
            PieceKind::Line(_) => matches!(action, Retype | Restyle | Recolor | Move | Delete),
            PieceKind::Picture(_) => matches!(action, Resize | Turn | Replace | Move | Delete),
        };
        is_for_it && self.why_not(action).is_none()
    }

    /// Why something cannot be done, to be said to the person. `None` when it can, and for what is never
    /// done with this kind of piece.
    ///
    /// A line that cannot be deleted cannot be written in either: its letters would stay under the new
    /// ones, and who takes them all away deletes it.
    pub fn why_not(&self, action: Action) -> Option<WhyNot> {
        let of = |action| {
            let mut refused = self.refused.iter();
            refused.find(|refusal| refusal.action == action)
        };
        let found = of(action).or_else(|| {
            let is_retype = action == Action::Retype;
            is_retype.then(|| of(Action::Delete)).flatten()
        });
        found.map(|refusal| refusal.why)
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
                can_resize: self.may(Action::Resize) || self.may(Action::Restyle),
                can_turn: self.may(Action::Turn),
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
    /// of the original page that is in it: see [`Piece::drawn_place`].
    pub fn bitmap_to_page(&self, to: &To, place: Rect) -> Option<Matrix> {
        let size = place.size();
        let corner = Point::new(place.left, place.top);
        Some(self.to_page(to)?.after(size.width, size.height, corner))
    }

    /// The part of the original page to show when a piece is drawn alone: around all that it paints. The
    /// letters of a line can go out of its box.
    pub fn drawn_place(&self) -> Option<Rect> {
        self.validate().ok()?;
        let around = Rect::around(self.quad.0)?;
        Some(match &self.kind {
            PieceKind::Line(line) => {
                let around_line = self.line_box(line);
                around.grown((around_line.above + around_line.below) / 2.0)
            }
            PieceKind::Picture(_) => {
                // Not without a side.
                let size = around.size();
                let least = MIN_LENGTH - size.width.min(size.height);
                around.grown(least.max(0.0))
            }
        })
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
        let may = |action, is_done: bool| !is_done || self.may(action);
        match (&self.kind, to) {
            (_, To::Gone) => self.may(Action::Delete),
            (PieceKind::Line(_), To::Line(change)) => {
                may(Action::Retype, change.text.is_some())
                    && may(Action::Move, change.moved != Point::default())
                    && may(Action::Restyle, change.scale != 1.0)
                    && may(Action::Recolor, change.color.is_some())
            }
            (PieceKind::Picture(_), To::Picture(change)) => {
                let Some(before) = self.placement() else {
                    return false;
                };
                let now = change.placement;
                // The size of a new image changes with its proportions.
                let is_new = change.image.is_some();
                may(Action::Replace, is_new)
                    && may(Action::Move, now.center != before.center)
                    && may(Action::Resize, now.size != before.size && !is_new)
                    && may(Action::Turn, now.angle != before.angle)
            }
            _ => false,
        }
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
