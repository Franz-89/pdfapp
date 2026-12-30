//! What will be hidden by the things that a PDF draws over the content of its pages.

use crate::draw::{draw, drawn_bounds};
use crate::fonts::Fonts;
use crate::geometry::{Matrix, Quad, Rect};
use crate::object::{Object, ObjectId, PageKey, Placement};

/// The objects of a page that have something over them, in their order. `above` are the boxes of the
/// form fields and annotations of that page, as it is seen: they are always drawn after what is
/// added, whoever draws the page.
pub fn covered(objects: &[Object], page: PageKey, above: &[Rect], fonts: &Fonts) -> Vec<ObjectId> {
    let on_page = objects.iter().filter(|object| object.page == page);
    on_page
        .filter(|object| {
            // The box around a turned object also has its empty corners: it is compared before it
            // is turned, and what is above is turned back with it.
            let Placement { center, angle, .. } = object.placement;
            let mut upright = (*object).clone();
            upright.placement.angle = 0.0;
            let turned = |rect: Rect, degrees: f64| {
                let turn = Matrix::rotation(degrees);
                let corners = Quad::from(rect).0;
                Rect::around(corners.map(|p| turn.apply(p - center) + center)).unwrap_or(rect)
            };
            drawn_bounds(&draw(&upright, fonts), fonts).is_some_and(|drawn| {
                above.iter().any(|&box_above| {
                    overlap(drawn, turned(box_above, -angle))
                        && overlap(turned(drawn, angle), box_above)
                })
            })
        })
        .map(|object| object.id)
        .collect()
}

/// Two boxes that only touch do not hide anything.
fn overlap(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Content, Point, Shape, ShapeKind, Size, Stroke, TextBox};

    fn object(id: u64, page: u32, content: Content) -> Object {
        Object {
            id: ObjectId(id),
            page: PageKey(page),
            placement: Placement {
                center: Point::new(100.0, 100.0),
                size: Size::new(100.0, 20.0),
                angle: 0.0,
            },
            opacity: 1.0,
            content,
        }
    }

    fn line(angle: f64) -> Object {
        let shape = Shape {
            kind: ShapeKind::Line,
            stroke: Some(Stroke {
                color: Color::BLACK,
                width: 2.0,
            }),
            fill: None,
        };
        let mut line = object(1, 0, Content::Shape(shape));
        line.placement.angle = angle;
        line
    }

    #[test]
    fn only_what_is_under_something_is_covered() {
        let fonts = Fonts::new();
        let field = |left, top| [Rect::new(left, top, left + 20.0, top + 20.0)];
        let is_covered = |object: &Object, above: &[Rect]| {
            !covered(std::slice::from_ref(object), PageKey(0), above, &fonts).is_empty()
        };
        assert!(is_covered(&line(0.0), &field(90.0, 90.0)));
        assert!(!is_covered(&line(0.0), &field(90.0, 102.0)), "just below");
        assert!(!is_covered(&line(0.0), &[]));
        // In the empty corner of the box around it, then on it.
        assert!(!is_covered(&line(45.0), &field(110.0, 70.0)));
        assert!(is_covered(&line(45.0), &field(110.0, 110.0)));
        // Text goes on below its box.
        let text = object(1, 0, Content::Text(TextBox::new("a\nb\nc")));
        assert!(is_covered(&text, &field(45.0, 120.0)));
        assert!(!is_covered(&text, &field(120.0, 120.0)));
        // Another page.
        let elsewhere = object(1, 3, line(0.0).content);
        assert!(!is_covered(&elsewhere, &field(90.0, 90.0)));
    }
}
