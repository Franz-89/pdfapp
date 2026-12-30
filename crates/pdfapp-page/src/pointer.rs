//! What is under the pointer, and what dragging does.
//!
//! `reach` is how far from something the pointer still takes it, in points of the page: the app
//! gives the same distance on the screen at every zoom.

use crate::draw::{Draw, arrow_half_width, marks};
use crate::edits::{MAX_LENGTH, MIN_LENGTH};
use crate::geometry::{Matrix, Point, Rect, Size};
use crate::object::{Content, Object, ObjectId, PageKey, Placement, Signature};

/// The places to drag of a selected object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    /// Above the middle of the top side.
    Rotate,
    /// The first end of a line or an arrow.
    Start,
    /// The other end, where an arrow points.
    End,
}

impl Handle {
    /// The side or corner it is on: -1 for left and top, 1 for right and bottom.
    fn side(self) -> (f64, f64) {
        match self {
            Handle::TopLeft => (-1.0, -1.0),
            Handle::Top | Handle::Rotate => (0.0, -1.0),
            Handle::TopRight => (1.0, -1.0),
            Handle::Right | Handle::End => (1.0, 0.0),
            Handle::BottomRight => (1.0, 1.0),
            Handle::Bottom => (0.0, 1.0),
            Handle::BottomLeft => (-1.0, 1.0),
            Handle::Left | Handle::Start => (-1.0, 0.0),
        }
    }
}

/// How far the rotation handle is from the box, for each point of reach.
const ROTATE_DISTANCE: f64 = 4.0;

fn is_line(object: &Object) -> bool {
    matches!(&object.content, Content::Shape(shape) if shape.kind.is_line())
}

fn at_side(placement: &Placement, side: (f64, f64)) -> Point {
    let half = |length: f64, side: f64| length / 2.0 * (1.0 + side);
    placement.to_page().apply(Point::new(
        half(placement.size.width, side.0),
        half(placement.size.height, side.1),
    ))
}

/// The handles to draw around an object, and where on the page. The height of a text comes from its
/// lines, so it has none for it. A box too small for all of them has only those at the corners.
pub fn handles(object: &Object, reach: f64) -> Vec<(Handle, Point)> {
    let placement = &object.placement;
    let Size { width, height } = placement.size;
    let mut shown = Vec::with_capacity(9);
    if is_line(object) {
        shown.extend([Handle::Start, Handle::End]);
    } else if matches!(object.content, Content::Text(_)) {
        shown.extend([Handle::Left, Handle::Right, Handle::Rotate]);
    } else {
        shown.extend([
            Handle::TopLeft,
            Handle::TopRight,
            Handle::BottomRight,
            Handle::BottomLeft,
        ]);
        if width >= 6.0 * reach {
            shown.extend([Handle::Top, Handle::Bottom]);
        }
        if height >= 6.0 * reach {
            shown.extend([Handle::Left, Handle::Right]);
        }
        shown.push(Handle::Rotate);
    }
    let up = Matrix::rotation(placement.angle).apply(Point::new(0.0, -ROTATE_DISTANCE * reach));
    shown
        .into_iter()
        .map(|handle| {
            let at = at_side(placement, handle.side());
            let at = if handle == Handle::Rotate {
                at + up
            } else {
                at
            };
            (handle, at)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hit {
    pub object: ObjectId,
    /// `None` for the object itself. Only the selected object has handles.
    pub handle: Option<Handle>,
}

/// What a click at a point of a page takes: a handle of the selected object, or else the object at
/// the front among those exactly there, or else the nearest within reach.
///
/// A text, an image and a signature are taken anywhere in their box, the others where they are
/// painted: what is inside an empty rectangle can be reached.
pub fn hit(
    objects: &[Object],
    page: PageKey,
    selected: Option<ObjectId>,
    at: Point,
    reach: f64,
) -> Option<Hit> {
    if !at.is_finite() || !(0.0..=MAX_LENGTH).contains(&reach) {
        return None;
    }
    let on_page = || {
        let there = objects
            .iter()
            .rev()
            .filter(move |object| object.page == page);
        there.filter(|object| object.validate().is_ok())
    };
    if let Some(object) = on_page().find(|object| Some(object.id) == selected)
        && let Some(handle) = handle_at(object, at, reach)
    {
        return Some(Hit {
            object: object.id,
            handle: Some(handle),
        });
    }
    let mut nearest: Option<(ObjectId, f64)> = None;
    for object in on_page() {
        let Some(distance) = distance(object, at, reach) else {
            continue;
        };
        if nearest.is_none_or(|(_, before)| distance < before) {
            nearest = Some((object.id, distance));
        }
        if distance == 0.0 {
            break;
        }
    }
    nearest.map(|(object, _)| Hit {
        object,
        handle: None,
    })
}

fn handle_at(object: &Object, at: Point, reach: f64) -> Option<Handle> {
    let Size { width, height } = object.placement.size;
    let whole = Rect::new(0.0, 0.0, width, height);
    // Something remains in the middle of a small object, to move it.
    let reach_inside = if is_line(object) {
        reach.min(width / 3.0)
    } else if matches!(object.content, Content::Text(_)) {
        reach.min(width / 4.0)
    } else {
        reach.min(width.min(height) / 3.0)
    };
    let reach_here = if is_line(object) || whole.contains(object.placement.to_box(at)) {
        reach_inside
    } else {
        reach
    };
    handles(object, reach)
        .into_iter()
        .map(|(handle, place)| (handle, (place - at).length()))
        .filter(|&(_, distance)| distance <= reach_here)
        .min_by(|one, other| one.1.total_cmp(&other.1))
        .map(|(handle, _)| handle)
}

/// Zero on the object, `None` when it is out of reach.
fn distance(object: &Object, at: Point, reach: f64) -> Option<f64> {
    let placement = &object.placement;
    let in_box = placement.to_box(at);
    let Size { width, height } = placement.size;
    let whole = Rect::new(0.0, 0.0, width, height);
    // How far out of the box it is painted: the shapes are made only when it can matter.
    let outside = match &object.content {
        Content::Shape(shape) => shape.stroke.map_or(0.0, |s| arrow_half_width(s.width)),
        Content::Ink(ink) => ink.width + ink_overshoot(placement),
        _ => 0.0,
    };
    let from_box = whole.distance(in_box);
    if from_box > outside + reach {
        return None;
    }
    let distance = match &object.content {
        Content::Text(_) | Content::Image(_) | Content::Signature(Signature::Image(_)) => from_box,
        Content::Signature(Signature::Drawn(_)) => from_box,
        _ => marks(object)
            .iter()
            .map(|draw| distance_from_mark(draw, at, reach))
            .fold(f64::INFINITY, f64::min),
    };
    (distance <= reach).then_some(distance)
}

/// A smooth line can go out of the box of its points a little.
fn ink_overshoot(placement: &Placement) -> f64 {
    placement.size.width.max(placement.size.height) / 4.0
}

fn distance_from_mark(draw: &Draw, at: Point, reach: f64) -> f64 {
    let (path, is_filled, half_width) = match draw {
        Draw::Fill { path, .. } => (path, true, 0.0),
        Draw::Stroke { path, width, .. } => (path, false, width / 2.0),
        _ => return f64::INFINITY,
    };
    let mut turns = 0;
    let mut nearest = f64::INFINITY;
    for (line, is_closed) in path.flattened((reach / 8.0).max(0.01)) {
        let first = line[0];
        let closing = (is_filled || is_closed).then_some(first);
        let ends = line.iter().skip(1).copied().chain(closing);
        for (from, to) in line.iter().copied().zip(ends) {
            nearest = nearest.min(at.distance_to(from, to));
            if (from.y <= at.y) != (to.y <= at.y) {
                let side = (to - from).cross(at - from);
                if to.y > from.y && side > 0.0 {
                    turns += 1;
                } else if to.y <= from.y && side < 0.0 {
                    turns -= 1;
                }
            }
        }
    }
    if is_filled && turns != 0 {
        0.0
    } else {
        (nearest - half_width).max(0.0)
    }
}

/// The smallest side that dragging can leave, in points. An object that is already smaller can be
/// kept as it is.
const SMALLEST: f64 = 1.0;

/// Where an object is after its handle is dragged to a point of the page. What is opposite to the
/// handle does not move, also when the object is turned. `object` is as it was when the drag
/// started.
///
/// With `keep_proportions` the width and the height change together; a line, which has none, turns
/// by steps of 15 degrees. After changing the width of a text, call [`Object::fit_text`].
/// [`Handle::Rotate`] changes nothing: see [`rotate`].
pub fn resize(object: &Object, handle: Handle, to: Point, keep_proportions: bool) -> Placement {
    let start = object.placement;
    if handle == Handle::Rotate || !to.is_finite() || object.validate().is_err() {
        return start;
    }
    let to = Point::new(
        to.x.clamp(-2.0 * MAX_LENGTH, 2.0 * MAX_LENGTH),
        to.y.clamp(-2.0 * MAX_LENGTH, 2.0 * MAX_LENGTH),
    );
    let (side_x, side_y) = handle.side();
    let fixed = at_side(&start, (-side_x, -side_y));
    if matches!(handle, Handle::Start | Handle::End) {
        return line_between(&start, fixed, to, handle, keep_proportions);
    }
    let keep_proportions = keep_proportions && !matches!(object.content, Content::Text(_));

    let Size { width, height } = start.size;
    let dragged = Matrix::rotation(-start.angle).apply(to - fixed);
    let wanted = Size::new(
        if side_x == 0.0 {
            width
        } else {
            dragged.x * side_x
        },
        if side_y == 0.0 {
            height
        } else {
            dragged.y * side_y
        },
    );
    let limits = |now: f64| (SMALLEST.min(now), MAX_LENGTH);
    let size = if keep_proportions {
        let scale = if side_x == 0.0 {
            wanted.height / height
        } else if side_y == 0.0 {
            wanted.width / width
        } else {
            // The point of the diagonal nearest to the pointer.
            (wanted.width * width + wanted.height * height) / (width * width + height * height)
        };
        let (long, short) = (width.max(height), width.min(height));
        let scale = scale.clamp(limits(short).0 / short, MAX_LENGTH / long);
        // The largest scale can be a little too large after rounding.
        let scaled = |now: f64| (now * scale).min(MAX_LENGTH);
        Size::new(scaled(width), scaled(height))
    } else {
        let bounded = |wanted: f64, now: f64| wanted.clamp(limits(now).0, limits(now).1);
        Size::new(bounded(wanted.width, width), bounded(wanted.height, height))
    };
    let from_fixed = Point::new(side_x * size.width / 2.0, side_y * size.height / 2.0);
    bounded(Placement {
        center: fixed + Matrix::rotation(start.angle).apply(from_fixed),
        size,
        angle: start.angle,
    })
}

fn line_between(
    start: &Placement,
    fixed: Point,
    to: Point,
    handle: Handle,
    by_steps: bool,
) -> Placement {
    let along = if handle == Handle::End {
        to - fixed
    } else {
        fixed - to
    };
    let mut length = along.length();
    if length < MIN_LENGTH {
        return *start;
    }
    let mut angle = along.y.atan2(along.x).to_degrees();
    if by_steps {
        angle = (angle / STEP).round() * STEP;
        let direction = Matrix::rotation(angle).apply(Point::new(1.0, 0.0));
        length = along.dot(direction).max(MIN_LENGTH);
    }
    let length = length.min(MAX_LENGTH);
    let half = Matrix::rotation(angle).apply(Point::new(length / 2.0, 0.0));
    bounded(Placement {
        center: if handle == Handle::End {
            fixed + half
        } else {
            fixed - half
        },
        size: Size::new(length, start.size.height),
        angle: angle.rem_euclid(360.0),
    })
}

fn bounded(mut placement: Placement) -> Placement {
    let bound = |at: f64| at.clamp(-MAX_LENGTH, MAX_LENGTH);
    placement.center = Point::new(bound(placement.center.x), bound(placement.center.y));
    placement
}

/// The steps of a turn, in degrees.
const STEP: f64 = 15.0;
/// How near a right angle has to be to attract a turn, in degrees.
const PULL: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Turning {
    Free,
    /// Free, but near a right angle it is exactly that.
    Pulled,
    /// By 15 degrees at a time.
    Steps,
}

/// Where an object is after its rotation handle is dragged to a point of the page. The center does
/// not move.
pub fn rotate(start: &Placement, to: Point, turning: Turning) -> Placement {
    let arm = to - start.center;
    if !arm.is_finite() || arm.length() < MIN_LENGTH {
        return *start;
    }
    // The handle is above the center when nothing is turned.
    let angle = arm.x.atan2(-arm.y).to_degrees();
    let right_angle = (angle / 90.0).round() * 90.0;
    let angle = match turning {
        Turning::Steps => (angle / STEP).round() * STEP,
        Turning::Pulled if (angle - right_angle).abs() <= PULL => right_angle,
        _ => angle,
    };
    Placement {
        // A tiny negative angle becomes exactly 360, which is 0.
        angle: angle.rem_euclid(360.0) % 360.0,
        ..*start
    }
}

/// A line to show while something is aligned with something else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub from: Point,
    pub to: Point,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aligned {
    /// How much more to move, to be aligned.
    pub by: Point,
    pub guides: Vec<Guide>,
}

/// Aligns something being moved with the sides and the center of the page and of the other objects
/// on it, when they are within reach. `moving` is where it would be: the bounds of the objects
/// moved, or, while resizing, a box without size at the pointer.
pub fn align(moving: Rect, page: Size, others: &[Rect], reach: f64) -> Aligned {
    let whole = Rect::new(0.0, 0.0, page.width, page.height);
    let is_usable = |r: &Rect| {
        [r.left, r.top, r.right, r.bottom]
            .iter()
            .all(|side| side.abs() <= 4.0 * MAX_LENGTH)
    };
    if !is_usable(&moving) || !is_usable(&whole) || !(0.0..=MAX_LENGTH).contains(&reach) {
        return Aligned::default();
    }
    let targets: Vec<Rect> = std::iter::once(whole)
        .chain(others.iter().copied().filter(is_usable))
        .collect();
    let columns = |r: Rect| [r.left, r.center().x, r.right];
    let rows = |r: Rect| [r.top, r.center().y, r.bottom];
    let by = Point::new(
        shortest(columns(moving), targets.iter().map(|&r| columns(r)), reach),
        shortest(rows(moving), targets.iter().map(|&r| rows(r)), reach),
    );
    let moved = moving.moved(by);

    let mut guides: Vec<Guide> = Vec::new();
    let mut add = |guide: Guide| {
        // One for each line: the longest.
        let is_vertical = guide.from.x == guide.to.x;
        let same = guides.iter_mut().find(|other| {
            if is_vertical {
                other.from.x == other.to.x && (other.from.x - guide.from.x).abs() < SAME
            } else {
                other.from.y == other.to.y && (other.from.y - guide.from.y).abs() < SAME
            }
        });
        match same {
            Some(other) if is_vertical => {
                other.from.y = other.from.y.min(guide.from.y);
                other.to.y = other.to.y.max(guide.to.y);
            }
            Some(other) => {
                other.from.x = other.from.x.min(guide.from.x);
                other.to.x = other.to.x.max(guide.to.x);
            }
            None => guides.push(guide),
        }
    };
    for target in &targets {
        let both = moved.and(*target);
        for x in columns(*target) {
            if columns(moved).iter().any(|at| (at - x).abs() < SAME) {
                add(Guide {
                    from: Point::new(x, both.top),
                    to: Point::new(x, both.bottom),
                });
            }
        }
        for y in rows(*target) {
            if rows(moved).iter().any(|at| (at - y).abs() < SAME) {
                add(Guide {
                    from: Point::new(both.left, y),
                    to: Point::new(both.right, y),
                });
            }
        }
    }
    Aligned { by, guides }
}

/// Closer than this, in points, two lines are one.
const SAME: f64 = 1e-6;

/// The smallest movement that puts one of three lines on one of the others, or none.
fn shortest(moving: [f64; 3], targets: impl Iterator<Item = [f64; 3]>, reach: f64) -> f64 {
    targets
        .flatten()
        .flat_map(|target| moving.map(|at| target - at))
        .filter(|by| by.abs() <= reach)
        .min_by(|one, other| one.abs().total_cmp(&other.abs()))
        .unwrap_or(0.0)
}

/// Brings back something moved out of the page, just enough that `margin` points of it stay inside
/// and can be taken again.
pub fn keep_on_page(placement: &Placement, page: Size, margin: f64) -> Placement {
    let bounds = placement.bounds();
    let size = bounds.size();
    let back = |low: f64, high: f64, length: f64, page: f64| {
        let margin = margin.min(length).min(page);
        if high < margin {
            margin - high
        } else if low > page - margin {
            page - margin - low
        } else {
            0.0
        }
    };
    let by = Point::new(
        back(bounds.left, bounds.right, size.width, page.width),
        back(bounds.top, bounds.bottom, size.height, page.height),
    );
    if !by.is_finite() {
        return *placement;
    }
    Placement {
        center: placement.center + by,
        ..*placement
    }
}
