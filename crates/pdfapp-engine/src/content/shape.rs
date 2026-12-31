//! Shapes with straight sides.

use pdfapp_page::{Point, Quad};

/// Twice the area, with the sign of the direction in which the corners go.
fn turn(shape: &[Point]) -> f64 {
    let next = shape.iter().cycle().skip(1);
    let pairs = shape.iter().zip(next);
    pairs.map(|(a, b)| a.x * b.y - b.x * a.y).sum()
}

pub fn area(shape: &[Point]) -> f64 {
    turn(shape).abs() / 2.0
}

/// How far a point is from the line of a side, positive inside. The side has a length.
fn inside(a: Point, b: Point, direction: f64, point: Point) -> f64 {
    let side = b - a;
    let across = side.x * (point.y - a.y) - side.y * (point.x - a.x);
    direction * across / side.length()
}

fn sides(shape: &[Point; 4]) -> impl Iterator<Item = (Point, Point)> {
    let sides = (0..4).map(|index| (shape[index], shape[(index + 1) % 4]));
    sides.filter(|(a, b)| (*b - *a).length() > 0.0)
}

/// Whether a shape does not go out of a crop by more than `within`.
pub fn holds(crop: &[Point; 4], shape: &[Point], within: f64) -> bool {
    let direction = turn(crop).signum();
    let is_in = |point: Point| sides(crop).all(|(a, b)| inside(a, b, direction, point) >= -within);
    area(crop) > 0.0 && shape.iter().all(|&point| is_in(point))
}

/// What is left of a shape inside a crop. Neither goes in towards its middle.
pub fn cropped(shape: Vec<Point>, crop: &[Point; 4]) -> Vec<Point> {
    let direction = turn(crop).signum();
    if area(crop) == 0.0 {
        return Vec::new();
    }
    sides(crop).fold(shape, |shape, (a, b)| {
        let far = |point: Point| inside(a, b, direction, point);
        let mut left = Vec::with_capacity(shape.len() + 1);
        for (index, &to) in shape.iter().enumerate() {
            let from = shape[(index + shape.len() - 1) % shape.len()];
            let (before, after) = (far(from), far(to));
            if (before >= 0.0) != (after >= 0.0) {
                left.push(from + (to - from) * (before / (before - after)));
            }
            if after >= 0.0 {
                left.push(to);
            }
        }
        left
    })
}

/// The four corners of a path, when that is all it is: a box, turned or slanted too.
pub fn corners(points: &[Point]) -> Option<[Point; 4]> {
    let mut points = points.to_vec();
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let corners = <[Point; 4]>::try_from(points).ok()?;
    let turns = [0, 1, 2, 3].map(|index| {
        let [a, b, c] = [0, 1, 2].map(|next| corners[(index + next) % 4]);
        turn(&[a, b, c])
    });
    let is_convex = turns.iter().all(|turn| *turn > 0.0) || turns.iter().all(|turn| *turn < 0.0);
    is_convex.then_some(corners)
}

/// Whether one side of a shape is where one of another is, as for the strips of one picture.
pub fn share_a_side(a: &Quad, b: &Quad, within: f64) -> bool {
    let is_near = |a: Point, b: Point| (a - b).length() <= within;
    (0..4).any(|index| {
        // Strips are placed in the same way: the bottom of one is the top of another.
        let [a1, a2] = [a.0[index], a.0[(index + 1) % 4]];
        let [b1, b2] = [b.0[(index + 3) % 4], b.0[(index + 2) % 4]];
        is_near(a1, b1) && is_near(a2, b2)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape<const N: usize>(corners: [(f64, f64); N]) -> [Point; N] {
        corners.map(|(x, y)| Point::new(x, y))
    }

    const BOX: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];

    #[test]
    fn a_crop_holds_what_does_not_go_out_of_it() {
        let mut crop = shape(BOX);
        for _ in 0..2 {
            assert!(holds(
                &crop,
                &shape([(0.0, -0.04), (10.0, 0.0), (5.0, 9.0)]),
                0.05
            ));
            assert!(!holds(
                &crop,
                &shape([(0.0, -0.1), (10.0, 0.0), (5.0, 9.0)]),
                0.05
            ));
            crop.reverse();
        }
        assert!(!holds(&shape([(0.0, 0.0); 4]), &shape([(0.0, 0.0)]), 0.05));
    }

    #[test]
    fn what_is_left_inside_a_crop() {
        let left = |corners: &[(f64, f64)]| {
            let shape = corners.iter().map(|&(x, y)| Point::new(x, y)).collect();
            area(&cropped(shape, &shape_of_box()))
        };
        let half_out = left(&[(5.0, 5.0), (15.0, 5.0), (15.0, 8.0), (5.0, 8.0)]);
        assert!((half_out - 15.0).abs() < 1e-9);
        assert_eq!(left(&[(20.0, 5.0), (25.0, 5.0), (25.0, 8.0)]), 0.0);
        // A square on its corner, a quarter of which is inside.
        let on_a_corner = left(&[(0.0, 5.0), (-5.0, 0.0), (0.0, -5.0), (5.0, 0.0)]);
        assert!((on_a_corner - 12.5).abs() < 1e-9);
    }

    fn shape_of_box() -> [Point; 4] {
        shape(BOX)
    }

    #[test]
    fn four_corners_are_a_box() {
        assert_eq!(corners(&shape(BOX)), Some(shape(BOX)));
        let closed = shape([(0.0, 0.0), (9.0, 1.0), (8.0, 10.0), (-1.0, 9.0), (0.0, 0.0)]);
        assert!(corners(&closed).is_some());
        assert_eq!(corners(&closed[..3]), None);
        let crossed = shape([(0.0, 0.0), (9.0, 9.0), (9.0, 0.0), (0.0, 9.0)]);
        assert_eq!(corners(&crossed), None);
        let hollow = shape([(0.0, 0.0), (9.0, 0.0), (2.0, 2.0), (0.0, 9.0)]);
        assert_eq!(corners(&hollow), None);
    }

    #[test]
    fn strips_share_a_side() {
        let at = |x: f64, y: f64| {
            Quad(shape([
                (x, y),
                (x + 9.0, y),
                (x + 9.0, y + 3.0),
                (x, y + 3.0),
            ]))
        };
        assert!(share_a_side(&at(0.0, 0.0), &at(0.0, 3.1), 0.2));
        assert!(share_a_side(&at(0.0, 0.0), &at(9.0, 0.0), 0.2));
        assert!(!share_a_side(&at(0.0, 0.0), &at(0.0, 4.0), 0.2));
        assert!(!share_a_side(&at(0.0, 0.0), &at(2.0, 3.0), 0.2));
        assert!(!share_a_side(&at(0.0, 0.0), &at(0.0, 0.0), 0.2));
    }
}
