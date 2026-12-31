//! What is under the pointer, and what dragging does.
//!
//! `reach` is how far from something the pointer still takes it, in points of the page: the app
//! gives the same distance on the screen at every zoom.

use std::borrow::Borrow;
use std::collections::HashSet;

use crate::draw::{Draw, arrow_half_width, hand_strokes, marks};
use crate::edits::{MAX_LENGTH, MAX_SCALE, MIN_LENGTH, MIN_SCALE};
use crate::fonts::Fonts;
use crate::geometry::{Matrix, Path, Point, Quad, Rect, Segment, Size};
use crate::ink;
use crate::object::{Content, Ink, Object, ObjectId, PageKey, Placement, TextBox, on_the_plane};
use crate::pieces::{PieceId, Spot, SpotKind};
use crate::selection::{bounds_of, handles_around};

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
    pub(crate) fn side(self) -> (f64, f64) {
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
pub(crate) const ROTATE_DISTANCE: f64 = 4.0;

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
    if is_line(object) {
        handles_at(placement, &[Handle::Start, Handle::End], reach)
    } else if matches!(object.content, Content::Text(_)) {
        let shown = [Handle::Left, Handle::Right, Handle::Rotate];
        handles_at(placement, &shown, reach)
    } else {
        box_handles(placement, reach)
    }
}

/// All those of a box that can be resized and turned, or as many as it has room for.
fn box_handles(placement: &Placement, reach: f64) -> Vec<(Handle, Point)> {
    let Size { width, height } = placement.size;
    let mut shown = vec![
        Handle::TopLeft,
        Handle::TopRight,
        Handle::BottomRight,
        Handle::BottomLeft,
    ];
    if width >= 6.0 * reach {
        shown.extend([Handle::Top, Handle::Bottom]);
    }
    if height >= 6.0 * reach {
        shown.extend([Handle::Left, Handle::Right]);
    }
    shown.push(Handle::Rotate);
    handles_at(placement, &shown, reach)
}

fn handles_at(placement: &Placement, shown: &[Handle], reach: f64) -> Vec<(Handle, Point)> {
    let up = Matrix::rotation(placement.angle).apply(Point::new(0.0, -ROTATE_DISTANCE * reach));
    shown
        .iter()
        .map(|&handle| {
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

/// What the pointer takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Object(ObjectId),
    /// Of the selected object, or of the box around all those selected when they are several.
    Handle(Handle),
}

/// What a click at a point of a page takes: a handle of what is selected, or else the object at the
/// front among those exactly there, or else the nearest within reach.
///
/// A text, an image and a signature are taken anywhere in their box, and a text also where it goes
/// on below it. The others are taken where they are painted: what is inside an empty rectangle can
/// be reached.
pub fn hit<O: Borrow<Object>>(
    objects: &[O],
    page: PageKey,
    selected: &[ObjectId],
    at: Point,
    reach: f64,
    fonts: &Fonts,
) -> Option<Hit> {
    if !at.is_finite() || !(0.0..=MAX_LENGTH).contains(&reach) {
        return None;
    }
    let on_page = || {
        let there = objects
            .iter()
            .rev()
            .map(Borrow::borrow)
            .filter(move |object: &&Object| object.page == page);
        there.filter(|object| object.validate().is_ok())
    };
    if !selected.is_empty() {
        let selected: HashSet<ObjectId> = selected.iter().copied().collect();
        let chosen: Vec<&Object> = on_page()
            .filter(|object| selected.contains(&object.id))
            .collect();
        let handle = match chosen[..] {
            [] => None,
            [object] => handle_at(object, at, reach),
            _ => bounds_of(chosen.iter().copied()).and_then(|frame| {
                let size = frame.size();
                let inside = reach.min(size.width.min(size.height) / 3.0);
                let reach_here = if frame.contains(at) { inside } else { reach };
                nearest_handle(handles_around(frame, reach), at, reach_here)
            }),
        };
        if let Some(handle) = handle {
            return Some(Hit::Handle(handle));
        }
    }
    let mut nearest: Option<(ObjectId, f64)> = None;
    for object in on_page() {
        let Some(distance) = distance(object, at, reach, fonts) else {
            continue;
        };
        if nearest.is_none_or(|(_, before)| distance < before) {
            nearest = Some((object.id, distance));
        }
        if distance == 0.0 {
            break;
        }
    }
    nearest.map(|(object, _)| Hit::Object(object))
}

fn nearest_handle(handles: Vec<(Handle, Point)>, at: Point, reach: f64) -> Option<Handle> {
    handles
        .into_iter()
        .map(|(handle, place)| (handle, (place - at).length()))
        .filter(|&(_, distance)| distance <= reach)
        .min_by(|one, other| one.1.total_cmp(&other.1))
        .map(|(handle, _)| handle)
}

fn handle_at(object: &Object, at: Point, reach: f64) -> Option<Handle> {
    let (placement, handles) = (&object.placement, handles(object, reach));
    let width = placement.size.width;
    // Something remains in the middle of a small object, to move it.
    if is_line(object) {
        nearest_handle(handles, at, reach.min(width / 3.0))
    } else if matches!(object.content, Content::Text(_)) {
        let is_inside = is_in_box(placement, at);
        let reach_inside = reach.min(width / 4.0);
        nearest_handle(handles, at, if is_inside { reach_inside } else { reach })
    } else {
        nearest_around(placement, handles, at, reach)
    }
}

fn is_in_box(placement: &Placement, at: Point) -> bool {
    let Size { width, height } = placement.size;
    Rect::new(0.0, 0.0, width, height).contains(placement.to_box(at))
}

/// Of a box taken anywhere inside: something remains in the middle of a small one, to move it.
fn nearest_around(
    placement: &Placement,
    handles: Vec<(Handle, Point)>,
    at: Point,
    reach: f64,
) -> Option<Handle> {
    let Size { width, height } = placement.size;
    let reach_inside = reach.min(width.min(height) / 3.0);
    let is_inside = is_in_box(placement, at);
    nearest_handle(handles, at, if is_inside { reach_inside } else { reach })
}

/// Zero on the object, `None` when it is out of reach.
fn distance(object: &Object, at: Point, reach: f64, fonts: &Fonts) -> Option<f64> {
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
    if let Content::Text(text) = &object.content {
        let distance = if from_box > 0.0 {
            from_box.min(distance_from_lines(text, width, in_box, reach, fonts))
        } else {
            0.0
        };
        return (distance <= reach).then_some(distance);
    }
    if from_box > outside + reach {
        return None;
    }
    let distance = match &object.content {
        Content::Image(_) | Content::Signature(_) => from_box,
        Content::Ink(ink) => distance_from_ink(ink, placement, at, reach),
        _ => marks(object)
            .iter()
            .map(|draw| distance_from_mark(draw, at, reach))
            .fold(f64::INFINITY, f64::min),
    };
    (distance <= reach).then_some(distance)
}

/// The same as from what it paints, without making that: a pen paints all that is within half of its
/// width. The pointer moves over lines of thousands of points, and most of their curves are far from it.
fn distance_from_ink(ink: &Ink, placement: &Placement, at: Point, reach: f64) -> f64 {
    let half = ink.width / 2.0;
    let far = |place: Rect| place.distance(at) > half + reach;
    let mut nearest = f64::INFINITY;
    for points in hand_strokes(&ink.strokes, placement) {
        if let [dot] = points[..] {
            nearest = nearest.min((dot - at).length());
        }
        for (start, curve) in points.iter().zip(ink::curves(&points)) {
            let Segment::Curve(one, other, end) = curve else {
                continue;
            };
            // It is inside the box of its handles.
            if Rect::around([*start, one, other, end]).is_none_or(far) {
                continue;
            }
            let path = Path {
                segments: vec![Segment::Move(*start), curve],
            };
            let lines = path.flattened((reach / 8.0).max(0.01));
            let pieces = pieces(&lines, false);
            let distances = pieces.map(|(from, to)| at.distance_to(from, to));
            nearest = distances.fold(nearest, f64::min);
        }
    }
    (nearest - half).max(0.0)
}

/// From the lines of a text that go out of its box.
fn distance_from_lines(
    text: &TextBox,
    width: f64,
    in_box: Point,
    reach: f64,
    fonts: &Fonts,
) -> f64 {
    // A letter wider than its box goes out of it by its own width at most. Most texts are far away,
    // and need no layout.
    let most = 2.0 * text.size + reach;
    if in_box.y < -reach || in_box.x < -most || in_box.x > width + most {
        return f64::INFINITY;
    }
    let layout = fonts.layout(text, width);
    let lines = layout.lines.iter().filter(|line| line.width > 0.0);
    lines
        .map(|line| {
            let place = Rect::new(line.left, line.top, line.left + line.width, line.bottom);
            place.distance(in_box)
        })
        .fold(f64::INFINITY, f64::min)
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
    let lines = path.flattened((reach / 8.0).max(0.01));
    if is_filled && is_inside(&lines, at) {
        return 0.0;
    }
    let nearest = pieces(&lines, is_filled)
        .map(|(from, to)| at.distance_to(from, to))
        .fold(f64::INFINITY, f64::min);
    (nearest - half_width).max(0.0)
}

type Lines = [(Vec<Point>, bool)];

/// The straight pieces of some lines, with the one that closes each when it is closed.
fn pieces(lines: &Lines, is_filled: bool) -> impl Iterator<Item = (Point, Point)> + '_ {
    lines.iter().flat_map(move |(line, is_closed)| {
        let closing = (is_filled || *is_closed).then_some(line[0]);
        let ends = line.iter().skip(1).copied().chain(closing);
        line.iter().copied().zip(ends)
    })
}

// --- What was already on the page ------------------------------------------------------------------

/// What a person is working on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selected<'a> {
    /// Added to the page. None of them when nothing is selected.
    Objects(&'a [ObjectId]),
    /// Of the original page.
    Piece(PieceId),
}

/// What the pointer takes on a page, of all that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageHit {
    /// Of what is selected.
    Handle(Handle),
    Object(ObjectId),
    /// Of the original page.
    Piece(PieceId),
    /// An image as large as the page, where nothing else is. It is taken only with a second gesture,
    /// made on purpose: a click on a scan is not about the scan.
    WholePage(PieceId),
}

/// What a click at a point of a page takes: a handle of what is selected, or else what a person added,
/// as [`hit`] says, or else a piece of the original page. Of the pieces that are exactly there it is the
/// smallest, or else the nearest within reach.
///
/// `spots` are where the pieces are now, from the back to the front.
pub fn hit_page<O: Borrow<Object>>(
    objects: &[O],
    spots: &[Spot],
    page: PageKey,
    selected: Selected,
    at: Point,
    reach: f64,
    fonts: &Fonts,
) -> Option<PageHit> {
    if !at.is_finite() || !(0.0..=MAX_LENGTH).contains(&reach) {
        return None;
    }
    let on_page = || {
        let there = spots.iter().filter(|spot| spot.id.page == page);
        there.filter(|spot| spot.placement.validate(false).is_ok())
    };
    let chosen = match selected {
        Selected::Objects(chosen) => chosen,
        Selected::Piece(piece) => {
            let spot = on_page().find(|spot| spot.id == piece);
            if let Some(handle) = spot.and_then(|spot| {
                nearest_around(&spot.placement, piece_handles(spot, reach), at, reach)
            }) {
                return Some(PageHit::Handle(handle));
            }
            &[]
        }
    };
    match hit(objects, page, chosen, at, reach, fonts) {
        Some(Hit::Object(object)) => return Some(PageHit::Object(object)),
        Some(Hit::Handle(handle)) => return Some(PageHit::Handle(handle)),
        None => {}
    }
    let is_page = |spot: &Spot| matches!(spot.kind, SpotKind::Picture { is_page: true });
    let mut best: Option<(&Spot, (bool, f64, f64))> = None;
    for spot in on_page() {
        let corners = [(spot.quad.in_order().0.to_vec(), true)];
        let area = area(&corners[0].0);
        let distance = if is_inside(&corners, at) {
            0.0
        } else {
            let sides = pieces(&corners, true);
            let distances = sides.map(|(from, to)| at.distance_to(from, to));
            distances.fold(f64::INFINITY, f64::min)
        };
        if distance > reach || !(distance + area).is_finite() {
            continue;
        }
        let rank = (is_page(spot), distance, area);
        // Of two that are equal, the one at the front.
        if best.is_none_or(|(_, before)| rank <= before) {
            best = Some((spot, rank));
        }
    }
    best.map(|(spot, _)| {
        if is_page(spot) {
            PageHit::WholePage(spot.id)
        } else {
            PageHit::Piece(spot.id)
        }
    })
}

fn area(corners: &[Point]) -> f64 {
    let sides = corners.iter().zip(corners.iter().cycle().skip(1));
    sides.map(|(&a, &b)| a.cross(b)).sum::<f64>().abs() / 2.0
}

/// The handles to draw around a piece of the original page, and where. An image has those of one that
/// was added. A line has one, which makes it larger or smaller: see [`scale_line`]. A piece that can
/// only be moved has none.
pub fn piece_handles(spot: &Spot, reach: f64) -> Vec<(Handle, Point)> {
    let mut handles = match spot.kind {
        SpotKind::Line { .. } => handles_at(&spot.placement, &[Handle::BottomRight], reach),
        SpotKind::Picture { .. } => box_handles(&spot.placement, reach),
    };
    handles.retain(|(handle, _)| match handle {
        Handle::Rotate => spot.can_turn,
        _ => spot.can_resize,
    });
    handles
}

/// Where the box of an image of the original page is after its handle is dragged to a point of the page,
/// as [`resize`] says for one that was added. `start` is where it was when the drag started. To turn it,
/// see [`rotate`].
pub fn resize_picture(
    start: &Placement,
    handle: Handle,
    to: Point,
    keep_proportions: bool,
) -> Placement {
    let is_of_a_box = !matches!(handle, Handle::Rotate | Handle::Start | Handle::End);
    if !is_of_a_box || !to.is_finite() || start.validate(false).is_err() {
        return *start;
    }
    resize_box(start, handle, on_the_plane(to), keep_proportions)
}

/// The [`crate::LineChange::scale`] of a line after its handle is dragged to a point of the page. Its
/// start on the baseline does not move. `spot` is where it was when the drag started.
pub fn scale_line(spot: &Spot, to: Point) -> f64 {
    let SpotKind::Line { start, scale } = spot.kind else {
        return 1.0;
    };
    let along = at_side(&spot.placement, Handle::BottomRight.side()) - start;
    // The point of the diagonal nearest to the pointer.
    let wanted = (to - start).dot(along) / along.dot(along);
    if !wanted.is_finite() {
        return scale;
    }
    let height = spot.placement.size.height;
    let least = scale * (SMALLEST / height).min(1.0);
    (scale * wanted).max(least).clamp(MIN_SCALE, MAX_SCALE)
}

/// Whether a filled shape covers a point, by the nonzero rule.
fn is_inside(lines: &Lines, at: Point) -> bool {
    let mut turns = 0;
    for (from, to) in pieces(lines, true) {
        if (from.y <= at.y) != (to.y <= at.y) {
            let side = (to - from).cross(at - from);
            if to.y > from.y && side > 0.0 {
                turns += 1;
            } else if to.y <= from.y && side < 0.0 {
                turns -= 1;
            }
        }
    }
    turns != 0
}

/// The smallest side that dragging can leave, in points. An object that is already smaller can be
/// kept as it is.
pub(crate) const SMALLEST: f64 = 1.0;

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
    let to = on_the_plane(to);
    let (side_x, side_y) = handle.side();
    let fixed = at_side(&start, (-side_x, -side_y));
    if matches!(handle, Handle::Start | Handle::End) {
        return line_between(&start, fixed, to, handle, keep_proportions);
    }
    if is_line(object) {
        // It has no sides to drag.
        return start;
    }
    let keep_proportions = keep_proportions && !matches!(object.content, Content::Text(_));
    resize_box(&start, handle, to, keep_proportions)
}

/// The same for a box, dragged by one of its sides or corners to a point not too far.
fn resize_box(start: &Placement, handle: Handle, to: Point, keep_proportions: bool) -> Placement {
    let (side_x, side_y) = handle.side();
    let fixed = at_side(start, (-side_x, -side_y));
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
    Placement {
        center: on_the_plane(fixed + Matrix::rotation(start.angle).apply(from_fixed)),
        size,
        angle: start.angle,
    }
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
    let center = if handle == Handle::End {
        fixed + half
    } else {
        fixed - half
    };
    Placement {
        center: on_the_plane(center),
        size: Size::new(length, start.size.height),
        angle: angle.rem_euclid(360.0) % 360.0,
    }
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
    match angle_toward(start.center, to, turning) {
        Some(angle) => Placement { angle, ..*start },
        None => *start,
    }
}

/// How much something is turned when the handle above its center is dragged to a point.
pub(crate) fn angle_toward(center: Point, to: Point, turning: Turning) -> Option<f64> {
    let arm = to - center;
    if !arm.is_finite() || arm.length() < MIN_LENGTH {
        return None;
    }
    let angle = arm.x.atan2(-arm.y).to_degrees();
    let right_angle = (angle / 90.0).round() * 90.0;
    let angle = match turning {
        Turning::Steps => (angle / STEP).round() * STEP,
        Turning::Pulled if (angle - right_angle).abs() <= PULL => right_angle,
        _ => angle,
    };
    // A tiny negative angle becomes exactly 360, which is 0.
    Some(angle.rem_euclid(360.0) % 360.0)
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

/// How much to move some objects so that none of them is lost out of the page: the least that puts
/// some point of each at least `margin` points inside it, where it can be taken again. What counts
/// is where they are painted, not the empty corners around it. Zero for objects that are all on the
/// page. When they are too far from each other to be all on it, as many as possible are.
///
/// Add it with [`crate::move_objects`].
pub fn keep_on_page(objects: &[Object], page: Size, margin: f64, fonts: &Fonts) -> Point {
    const NONE: Point = Point::new(0.0, 0.0);
    let is_usable = |length: f64| (0.0..=MAX_LENGTH).contains(&length);
    if ![page.width, page.height, margin].into_iter().all(is_usable) {
        return NONE;
    }
    let whole = Rect::new(0.0, 0.0, page.width, page.height).grown(1e-9);
    let away: Vec<_> = objects
        .iter()
        .filter(|object| object.validate().is_ok())
        .map(|object| {
            let size = object.bounds().size();
            let across = margin.min(size.width).min(page.width / 2.0);
            let down = margin.min(size.height).min(page.height / 2.0);
            let place = Rect::new(across, down, page.width - across, page.height - down);
            let (lines, is_filled) = painted(object, fonts);
            (lines, is_filled, place)
        })
        .collect();
    let mut by = NONE;
    for _ in 0..100 {
        let before = by;
        for (lines, is_filled, place) in &away {
            let points = lines.iter().flat_map(|(line, _)| line).copied();
            let is_whole =
                Rect::around(points).is_none_or(|bounds| whole.and(bounds.moved(by)) == whole);
            if !is_whole {
                by = by + shift_into(lines, *is_filled, place.moved(NONE - by));
            }
        }
        if (by - before).length() < 1e-9 {
            break;
        }
    }
    if by.is_finite() { by } else { NONE }
}

/// The same for a piece of the original page, by the corners of its [`Spot`]. Add it with
/// [`crate::Piece::moved`].
pub fn keep_quad_on_page(quad: Quad, page: Size, margin: f64) -> Point {
    const NONE: Point = Point::new(0.0, 0.0);
    let is_usable = |length: f64| (0.0..=MAX_LENGTH).contains(&length);
    let bounds = Rect::around(quad.0).unwrap_or_default();
    let is_near = quad.0.iter().all(|&p| p.is_finite());
    if !is_near || ![page.width, page.height, margin].into_iter().all(is_usable) {
        return NONE;
    }
    let whole = Rect::new(0.0, 0.0, page.width, page.height).grown(1e-9);
    if whole.and(bounds) == whole {
        return NONE;
    }
    let size = bounds.size();
    let across = margin.min(size.width).min(page.width / 2.0);
    let down = margin.min(size.height).min(page.height / 2.0);
    let place = Rect::new(across, down, page.width - across, page.height - down);
    let by = shift_into(&[(quad.in_order().0.to_vec(), true)], true, place);
    if by.is_finite() { by } else { NONE }
}

/// The lines around, or along, all that can be taken of an object, and whether their inside can.
fn painted(object: &Object, fonts: &Fonts) -> (Vec<(Vec<Point>, bool)>, bool) {
    let placement = &object.placement;
    let mut all = Path::default();
    let mut is_filled = true;
    match &object.content {
        Content::Text(text) => {
            all.add_polygon(placement.corners().0);
            let to_page = placement.to_page();
            for line in fonts.layout(text, placement.size.width).lines {
                let place = Rect::new(line.left, line.top, line.left + line.width, line.bottom);
                all.add_polygon(Quad::from(place).0.map(|p| to_page.apply(p)));
            }
        }
        Content::Image(_) | Content::Signature(_) => all.add_polygon(placement.corners().0),
        _ => {
            for draw in marks(object) {
                match draw {
                    Draw::Fill { path, .. } => all.segments.extend(path.segments),
                    Draw::Stroke { path, .. } => {
                        is_filled = false;
                        all.segments.extend(path.segments);
                    }
                    _ => {}
                }
            }
        }
    }
    let size = object.bounds().size();
    let precision = (size.width.max(size.height) / 1000.0).max(0.01);
    (all.flattened(precision), is_filled)
}

/// The shortest way to bring some lines, or what is inside them, to touch a place.
fn shift_into(lines: &Lines, is_filled: bool, place: Rect) -> Point {
    if is_filled && is_inside(lines, place.center()) {
        return Point::default();
    }
    let mut shortest: Option<Point> = None;
    let mut try_one = |by: Point| {
        if shortest.is_none_or(|before| by.length() < before.length()) {
            shortest = Some(by);
        }
    };
    for (from, to) in pieces(lines, is_filled) {
        if crosses(from, to, place) {
            return Point::default();
        }
        // Two things that do not touch are nearest at a corner of one of them.
        for end in [from, to] {
            try_one(place.point_nearest_to(end) - end);
        }
        let along = to - from;
        let square = along.dot(along);
        for corner in Quad::from(place).0 {
            if square > 0.0 {
                let t = ((corner - from).dot(along) / square).clamp(0.0, 1.0);
                try_one(corner - (from + along * t));
            }
        }
    }
    shortest.unwrap_or_default()
}

/// Whether a piece of a line has some point in a place.
fn crosses(from: Point, to: Point, place: Rect) -> bool {
    let along = to - from;
    let (mut first, mut last) = (0.0_f64, 1.0_f64);
    for (start, step, low, high) in [
        (from.x, along.x, place.left, place.right),
        (from.y, along.y, place.top, place.bottom),
    ] {
        if step == 0.0 {
            if start < low || start > high {
                return false;
            }
        } else {
            let (one, other) = ((low - start) / step, (high - start) / step);
            first = first.max(one.min(other));
            last = last.min(one.max(other));
        }
    }
    first <= last
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Color, Stroke};

    /// It is found without making what it paints, and is the same.
    #[test]
    fn a_line_drawn_by_hand_is_taken_where_it_is_painted() {
        let hand = |i: i32| {
            let t = f64::from(i) / 9.0;
            Point::new(
                100.0 + 60.0 * (t * 0.7).sin(),
                100.0 + 50.0 * (t * 1.3).cos(),
            )
        };
        let line: Vec<Point> = (0..300).map(hand).collect();
        let corner = vec![
            Point::new(20.0, 20.0),
            Point::new(60.0, 22.0),
            Point::new(20.0, 24.0),
        ];
        for (width, strokes) in [
            (0.5, vec![line.clone()]),
            (3.0, vec![line.clone(), corner.clone()]),
            (20.0, vec![line, corner, vec![Point::new(200.0, 30.0)]]),
        ] {
            let stroke = Stroke {
                color: Color::BLACK,
                width,
            };
            let object = Object::ink(ObjectId(1), PageKey(0), &strokes, stroke, 0.5).unwrap();
            for i in 0..1000 {
                let at = Point::new(f64::from(i % 50) * 5.0, f64::from(i / 50) * 10.0);
                let painted = marks(&object)
                    .iter()
                    .map(|draw| distance_from_mark(draw, at, 4.0))
                    .fold(f64::INFINITY, f64::min);
                let found = distance(&object, at, 4.0, &Fonts::default()).unwrap_or(f64::INFINITY);
                // Both follow the curves within an eighth of the reach.
                if painted <= 3.4 || found <= 3.4 {
                    assert!(
                        (painted - found).abs() < 0.55,
                        "{width}, {at:?}: {painted}, {found}"
                    );
                }
            }
        }
    }
}
