//! What dragging does to several objects selected together.
//!
//! They are resized only with their proportions kept: an object that is turned cannot become
//! slanted. The text and the lines grow with them, so the whole selection looks the same, larger or
//! smaller. The objects given are always those of when the drag started.

use crate::edits::{MAX_LENGTH, MAX_THICKNESS, MIN_LENGTH};
use crate::geometry::{Matrix, Point, Rect};
use crate::object::{Content, Object, Placement, on_the_plane};
use crate::pointer::{Handle, ROTATE_DISTANCE, SMALLEST, Turning, angle_toward};

/// The box of the page around some objects: to draw it, and for [`crate::align`].
pub fn bounds_of<'a>(objects: impl IntoIterator<Item = &'a Object>) -> Option<Rect> {
    let bounds = objects.into_iter().map(Object::bounds);
    bounds.reduce(Rect::and)
}

/// The handles to draw around a selection with these bounds, and where on the page. For one object
/// alone, see [`crate::handles`].
pub fn handles_around(bounds: Rect, reach: f64) -> Vec<(Handle, Point)> {
    let middle = bounds.center().x;
    vec![
        (Handle::TopLeft, Point::new(bounds.left, bounds.top)),
        (Handle::TopRight, Point::new(bounds.right, bounds.top)),
        (Handle::BottomRight, Point::new(bounds.right, bounds.bottom)),
        (Handle::BottomLeft, Point::new(bounds.left, bounds.bottom)),
        (
            Handle::Rotate,
            Point::new(middle, bounds.top - ROTATE_DISTANCE * reach),
        ),
    ]
}

/// The objects moved by the same distance, or by as much of it as all of them can.
pub fn move_objects(objects: &[Object], by: Point) -> Vec<Object> {
    let mut by = if by.is_finite() { by } else { Point::default() };
    for object in objects {
        let center = object.placement.center;
        if center.is_finite() && on_the_plane(center) == center {
            by.x = by.x.max(-MAX_LENGTH - center.x).min(MAX_LENGTH - center.x);
            by.y = by.y.max(-MAX_LENGTH - center.y).min(MAX_LENGTH - center.y);
        }
    }
    changed(objects, |object| {
        object.placement.center = on_the_plane(object.placement.center + by);
    })
}

/// The objects after a corner of the box around them is dragged to a point of the page. The
/// opposite corner does not move. Other handles change nothing.
pub fn resize_objects(objects: &[Object], handle: Handle, to: Point) -> Vec<Object> {
    let (side_x, side_y) = handle.side();
    let is_corner = side_x != 0.0 && side_y != 0.0;
    let Some(bounds) = bounds_of(objects).filter(|_| is_corner && to.is_finite()) else {
        return objects.to_vec();
    };
    let size = bounds.size();
    let half = Point::new(side_x * size.width / 2.0, side_y * size.height / 2.0);
    let fixed = bounds.center() - half;
    let diagonal = half * 2.0;
    // The point of the diagonal nearest to the pointer.
    let wanted = (on_the_plane(to) - fixed).dot(diagonal) / diagonal.dot(diagonal);
    let mut least = SMALLEST / size.width.max(size.height);
    let mut most = MAX_LENGTH;
    for (length, min, max) in objects.iter().flat_map(lengths) {
        if length > 0.0 {
            least = least.max(min / length * (1.0 + 1e-9));
            most = most.min(max / length * (1.0 - 1e-9));
        }
    }
    let scale = wanted.max(least.min(1.0)).min(most.max(1.0));
    if !scale.is_finite() {
        return objects.to_vec();
    }
    changed(objects, |object| {
        let placement = &mut object.placement;
        placement.center = fixed + (placement.center - fixed) * scale;
        placement.size.width *= scale;
        placement.size.height *= scale;
        match &mut object.content {
            Content::Text(text) => text.size *= scale,
            Content::Shape(shape) => {
                if let Some(stroke) = &mut shape.stroke {
                    stroke.width *= scale;
                }
            }
            Content::Ink(ink) => ink.width *= scale,
            // The pen of a signature follows its box, and a highlight is only its box.
            Content::Signature(_) | Content::Image(_) | Content::Highlight(_) => {}
        }
    })
}

/// What changes with the scale, and the limits it must stay between.
fn lengths(object: &Object) -> Vec<(f64, f64, f64)> {
    let size = object.placement.size;
    let thickness = match &object.content {
        Content::Text(text) => Some(text.size),
        Content::Shape(shape) => shape.stroke.map(|stroke| stroke.width),
        Content::Ink(ink) => Some(ink.width),
        _ => None,
    };
    [size.width, size.height]
        .map(|side| (side, MIN_LENGTH, MAX_LENGTH))
        .into_iter()
        .chain(thickness.map(|width| (width, MIN_LENGTH, MAX_THICKNESS)))
        .collect()
}

/// The objects after the rotation handle of the box around them is dragged to a point of the page.
/// They turn together around the center of that box.
pub fn rotate_objects(objects: &[Object], to: Point, turning: Turning) -> Vec<Object> {
    let center = bounds_of(objects).map(Rect::center);
    let Some((center, angle)) =
        center.and_then(|center| Some((center, angle_toward(center, to, turning)?)))
    else {
        return objects.to_vec();
    };
    let turn = Matrix::rotation(angle);
    changed(objects, |object| {
        let Placement {
            center: at,
            angle: before,
            ..
        } = &mut object.placement;
        *at = center + turn.apply(*at - center);
        *before = (*before + angle).rem_euclid(360.0) % 360.0;
    })
}

/// All of them changed, or none if one could not be used any more: they stay together.
fn changed(objects: &[Object], change: impl Fn(&mut Object)) -> Vec<Object> {
    let mut after = objects.to_vec();
    after.iter_mut().for_each(change);
    let is_lost = |(before, after): (&Object, &Object)| {
        before.validate().is_ok() && after.validate().is_err()
    };
    if objects.iter().zip(&after).any(is_lost) {
        return objects.to_vec();
    }
    after
}
