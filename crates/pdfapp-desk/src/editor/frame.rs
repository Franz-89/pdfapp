//! What to paint in the window, in order, and what changed since the last time.

use std::sync::Arc;

use pdfapp_page::{Color, Handle, Matrix, ObjectId, PageKey, Point, Quad, Rect};

use super::looks::Look;
use super::pieces::{Picture, Piece};
use super::view::Screen;

/// All that is seen at a moment. Making one is cheap: make a new one at every change, and keep the
/// last to know what is different, with [`Frame::changes_from`].
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub screen: Screen,
    /// The pages in sight, from above.
    pub pages: Vec<PageFrame>,
    /// Over all the pages, and not cut by them. In order.
    pub over: Vec<Over>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageFrame {
    pub page: PageKey,
    /// The sheet, in the window, on whole pixels: paint it white, and cut by it all that is in
    /// `marks`, as a saved page is.
    pub place: Rect,
    /// From points of the page to the window, for [`Mark::Object`].
    pub to_window: Matrix,
    pub sheet: SheetState,
    /// In order, each over the one before.
    pub marks: Vec<Mark>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SheetState {
    /// Nothing of it has come yet: a plain sheet, without a word, because it does not last.
    Waiting,
    Drawn,
    /// It cannot be drawn. What is added to it is still there and can be changed. The words to
    /// show are those of [`Editor::failed_page_text`](super::Editor::failed_page_text).
    Failed,
}

/// Something on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A part of the page.
    Piece(Piece),
    /// What the annotations of the page tint, over the objects: with the multiply blend mode.
    Multiply(Piece),
    /// Something added. Paint `look.draws` with `to_window`, all moved by `by` points of the page.
    /// While an object is moved only `by` changes. A line that is being drawn is many of these with the
    /// same `id`, and only the last ones are new: what an app keeps, keep it by the number of the look.
    Object {
        id: ObjectId,
        look: Arc<Look>,
        by: Point,
    },
    /// Behind the text being written: the part selected. In the window.
    SelectedText(Vec<Quad>),
    /// Letters being composed that the fonts do not have, for a font of the system.
    Letters(Letters),
    /// Under a composition: from each first point to the second, in the window, one pixel wide or
    /// a little more.
    Underline(Vec<(Point, Point)>),
    /// The caret, in the window. Make it blink, and show it at once after each change.
    Caret { from: Point, to: Point },
}

/// To write in one go, on one line: letters can change shape beside each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Letters {
    pub text: String,
    /// Of the font, in points of the page.
    pub size: f64,
    pub color: Color,
    /// From the box of the text, in points, to the window.
    pub to_window: Matrix,
    /// In the box: where they start, on the baseline.
    pub at: Point,
    /// In the box: the room there is. Make them narrower if they need more.
    pub width: f64,
}

/// Something over the pages, which is not a part of the document. All in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Over {
    /// Around each object selected, and around the box of a text being written. A line and an arrow have
    /// none: it would cover them.
    Outline(Quad),
    /// Around all those selected, when they are several.
    Around(Rect),
    Handle {
        handle: Handle,
        at: Point,
    },
    /// Something being moved is aligned along this line.
    Guide {
        from: Point,
        to: Point,
    },
    /// The rectangle that selects.
    Sweep(Rect),
}

/// How far from its point a handle can be painted, in units of the window.
pub const HANDLE_REACH: f64 = 8.0;

/// What has to be painted again.
#[derive(Clone, Debug, PartialEq)]
pub enum Damage {
    Nothing,
    /// The pages moved, or the window is another.
    Everything,
    /// Only what is in these rectangles of the window. They can be a little larger than needed.
    Parts(Vec<Rect>),
}

impl Frame {
    /// The picture with this number, when it is in this frame: for a program in another language,
    /// where only the numbers cross at every frame.
    pub fn picture(&self, id: u64) -> Option<&Arc<Picture>> {
        let marks = self.pages.iter().flat_map(|page| &page.marks);
        let mut pictures = marks.filter_map(|mark| match mark {
            Mark::Piece(piece) | Mark::Multiply(piece) => Some(&piece.picture),
            _ => None,
        });
        pictures.find(|picture| picture.id == id)
    }

    /// The same for a look.
    pub fn look(&self, id: u64) -> Option<&Arc<Look>> {
        let marks = self.pages.iter().flat_map(|page| &page.marks);
        let mut looks = marks.filter_map(|mark| match mark {
            Mark::Object { look, .. } => Some(look),
            _ => None,
        });
        looks.find(|look| look.id == id)
    }

    /// What to paint again when `before` was the last frame painted.
    pub fn changes_from(&self, before: &Frame) -> Damage {
        let is_in_place = |(one, other): (&PageFrame, &PageFrame)| {
            one.page == other.page && one.place == other.place
        };
        if self.screen != before.screen
            || self.pages.len() != before.pages.len()
            || !self.pages.iter().zip(&before.pages).all(is_in_place)
        {
            return Damage::Everything;
        }
        let mut parts = Vec::new();
        for (page, old) in self.pages.iter().zip(&before.pages) {
            if page.sheet != old.sheet {
                parts.push(page.place);
                continue;
            }
            let start = parts.len();
            // A line that is being drawn changes only at its end.
            let (marks, drawn) = without_drawn(&page.marks);
            let (mut old_marks, old_drawn) = without_drawn(&old.marks);
            if std::env::var("PDFAPP_LATE").is_ok_and(|late| late == "caret") {
                old_marks.retain(|mark| !matches!(mark, Mark::Caret { .. }));
            }
            changed(&marks, &old_marks, &mut parts, |mark| {
                mark.bounds(page.to_window)
            });
            let same = drawn.iter().zip(&old_drawn);
            let same = same.take_while(|(new, old)| new.0 == old.0).count();
            let different = drawn[same..].iter().chain(&old_drawn[same..]);
            parts.extend(different.filter_map(|(_, bounds)| {
                let corners = Quad::from(*bounds).0;
                around(corners.map(|corner| page.to_window.apply(corner)))
            }));
            // Nothing is painted out of the sheet.
            for part in &mut parts[start..] {
                *part = common(*part, page.place);
            }
        }
        // A trial: some of them do not say where they were.
        let late = std::env::var("PDFAPP_LATE").unwrap_or_default();
        let is_told = |over: &&Over| match over {
            Over::Handle { .. } => late != "handles",
            Over::Guide { .. } => late != "guides",
            _ => true,
        };
        // Only of those that have gone: one that is still there would be told as new.
        let is_told = |over: &&Over| is_told(over) || self.over.contains(over);
        let told: Vec<Over> = before.over.iter().filter(is_told).cloned().collect();
        changed(&self.over, &told, &mut parts, |over| Some(over.bounds()));
        parts.retain(|part| part.left < part.right && part.top < part.bottom);
        if parts.is_empty() {
            Damage::Nothing
        } else {
            Damage::Parts(parts)
        }
    }
}

/// The parts of the line that is being drawn, if there is one, and all the other marks.
fn without_drawn(marks: &[Mark]) -> (Vec<&Mark>, Vec<(u64, Rect)>) {
    let mut parts = Vec::new();
    let others = marks.iter().filter(|mark| match mark {
        Mark::Object { look, .. } if !look.parts.is_empty() => {
            parts.extend_from_slice(&look.parts);
            false
        }
        _ => true,
    });
    (others.collect(), parts)
}

fn common(one: Rect, other: Rect) -> Rect {
    Rect::new(
        one.left.max(other.left),
        one.top.max(other.top),
        one.right.min(other.right),
        one.bottom.min(other.bottom),
    )
}

/// Adds the places of what is in only one of two lists. Things painted one over the other change
/// also when only their order does.
fn changed<T: PartialEq>(
    now: &[T],
    before: &[T],
    parts: &mut Vec<Rect>,
    bounds: impl Fn(&T) -> Option<Rect>,
) {
    if now.len() == before.len() {
        for (new, old) in now.iter().zip(before) {
            if new != old {
                parts.extend(bounds(new));
                parts.extend(bounds(old));
            }
        }
        return;
    }
    let same = now.iter().zip(before).take_while(|(new, old)| new == old);
    let start = same.count();
    let (now, before) = (&now[start..], &before[start..]);
    let ends = now.iter().rev().zip(before.iter().rev());
    let end = ends.take_while(|(new, old)| new == old).count();
    parts.extend(now[..now.len() - end].iter().filter_map(&bounds));
    parts.extend(before[..before.len() - end].iter().filter_map(&bounds));
}

/// For the soft edges of what is painted.
const EDGE: f64 = 2.0;

fn around(corners: impl IntoIterator<Item = Point>) -> Option<Rect> {
    Rect::around(corners).map(|place| place.grown(EDGE))
}

impl Mark {
    fn bounds(&self, to_window: Matrix) -> Option<Rect> {
        match self {
            Mark::Piece(piece) | Mark::Multiply(piece) => Some(piece.to),
            Mark::Object { look, by, .. } => {
                let place = Quad::from(look.bounds?.moved(*by));
                around(place.0.map(|corner| to_window.apply(corner)))
            }
            Mark::SelectedText(quads) => around(quads.iter().flat_map(|quad| quad.0)),
            Mark::Letters(letters) => {
                // Those of other alphabets can be taller, and wider when they are not squeezed.
                let Letters {
                    at, width, size, ..
                } = letters;
                let place = Rect::new(at.x, at.y - size, at.x + width, at.y + size / 2.0);
                let corners = Quad::from(place.grown(size / 2.0)).0;
                around(corners.map(|corner| letters.to_window.apply(corner)))
            }
            Mark::Underline(lines) => around(lines.iter().flat_map(|&(from, to)| [from, to])),
            Mark::Caret { from, to } => around([*from, *to]),
        }
    }
}

impl Over {
    fn bounds(&self) -> Rect {
        let place = match self {
            Over::Outline(quad) => around(quad.0),
            Over::Around(place) | Over::Sweep(place) => Some(place.grown(EDGE)),
            Over::Handle { at, .. } => {
                Rect::around([*at]).map(|place| place.grown(HANDLE_REACH + EDGE))
            }
            Over::Guide { from, to } => around([*from, *to]),
        };
        place.unwrap_or_default()
    }
}
