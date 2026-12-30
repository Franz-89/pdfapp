//! Making lines drawn by hand smooth.

use crate::geometry::{Point, Segment};

/// Takes away the small steps that a mouse makes, and the points that say nothing. The curve
/// through what is left stays within about `tolerance` of the points drawn.
pub(crate) fn tidy(points: &[Point], tolerance: f64) -> Vec<Point> {
    let tolerance = if tolerance.is_finite() {
        tolerance.max(0.0)
    } else {
        0.0
    };
    let mut distinct = points.to_vec();
    distinct.dedup();
    let mut calm = distinct.clone();
    for _ in 0..PASSES {
        let before = calm.clone();
        for (i, three) in before.windows(3).enumerate() {
            let average = (three[0] + three[1] * 2.0 + three[2]) * 0.25;
            // A corner made on purpose moves only this much from where it was drawn.
            let (drawn, most) = (distinct[i + 1], tolerance / 2.0);
            let change = average - drawn;
            let by = if change.length() > most {
                most / change.length()
            } else {
                1.0
            };
            calm[i + 1] = drawn + change * by;
        }
    }
    thinned(&calm, tolerance / 3.0, tolerance * LONGEST_GAP)
}

/// How many times each point is brought toward the ones beside it.
const PASSES: usize = 4;

/// How far apart, in tolerances, the points left can be when more were drawn. Between distant
/// points a curve would go its own way.
const LONGEST_GAP: f64 = 20.0;

/// The fewest points such that none of the others is farther than `tolerance` from the lines
/// between them.
fn thinned(points: &[Point], tolerance: f64, longest_gap: f64) -> Vec<Point> {
    let Some(last) = points.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut kept = vec![false; points.len()];
    kept[0] = true;
    kept[last] = true;
    let mut parts = vec![(0, last)];
    while let Some((from, to)) = parts.pop() {
        let (a, b) = (points[from], points[to]);
        let farthest = (from + 1..to)
            .map(|i| (i, points[i].distance_to(a, b)))
            .max_by(|one, other| one.1.total_cmp(&other.1));
        let Some((mut middle, distance)) = farthest else {
            continue;
        };
        if distance <= tolerance {
            if (b - a).length() <= longest_gap {
                continue;
            }
            middle = from + (to - from) / 2;
        }
        kept[middle] = true;
        parts.push((from, middle));
        parts.push((middle, to));
    }
    let mut kept = kept.into_iter();
    let mut points = points.to_vec();
    points.retain(|_| kept.next() == Some(true));
    points
}

/// A smooth line that passes through every point: a centripetal Catmull-Rom spline, the kind that
/// makes no loops between them. Without its first `Move`.
pub(crate) fn curves(points: &[Point]) -> impl Iterator<Item = Segment> + '_ {
    let reach = |a: Point, b: Point| (b - a).length().sqrt();
    points.windows(2).enumerate().map(move |(i, pair)| {
        let (from, to) = (pair[0], pair[1]);
        let long = reach(from, to);
        let handle = |outer: Option<&Point>, near: Point, far: Point| {
            let Some(&outer) = outer else {
                return near + (far - near) * (1.0 / 3.0);
            };
            let short = reach(outer, near);
            if short < 1e-6 || long < 1e-6 {
                return near;
            }
            let (s, l) = (short, long);
            let sum = far * (s * s) - outer * (l * l) + near * (2.0 * s * s + 3.0 * s * l + l * l);
            sum * (1.0 / (3.0 * s * (s + l)))
        };
        let before = i.checked_sub(1).and_then(|i| points.get(i));
        Segment::Curve(
            handle(before, from, to),
            handle(points.get(i + 2), to, from),
            to,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Path;

    fn drawn(points: &[Point]) -> Path {
        let mut path = Path {
            segments: vec![Segment::Move(points[0])],
        };
        path.segments.extend(curves(points));
        path
    }

    fn distance(path: &Path, at: Point) -> f64 {
        let lines = path.flattened(0.001);
        lines[0]
            .0
            .windows(2)
            .map(|pair| at.distance_to(pair[0], pair[1]))
            .fold(f64::INFINITY, f64::min)
    }

    /// As a mouse gives them: whole pixels.
    fn strokes() -> Vec<Vec<Point>> {
        let pixel = |x: f64, y: f64| Point::new(x.round() * 0.75, y.round() * 0.75);
        let wave = |i: i32| pixel(f64::from(i) * 2.0, 60.0 * (f64::from(i) / 15.0).sin());
        let corner = |i: i32| pixel(f64::from(i.min(60)) * 3.0, f64::from((i - 60).max(0)) * 3.0);
        let spiral = |i: i32| {
            let t = f64::from(i) / 12.0;
            pixel(t * 6.0 * t.cos(), t * 6.0 * t.sin())
        };
        let zigzag = |i: i32| pixel(f64::from(i) * 9.0, if i % 2 == 0 { 0.0 } else { 40.0 });
        let line = |i: i32| pixel(f64::from(i) * 5.0, f64::from(i) * 1.7);
        vec![
            (0..200).map(wave).collect(),
            (0..120).map(corner).collect(),
            (0..150).map(spiral).collect(),
            (0..30).map(zigzag).collect(),
            (0..100).map(line).collect(),
        ]
    }

    #[test]
    fn no_drawn_point_is_far_from_the_smooth_line() {
        let tolerance = 0.75;
        for (n, stroke) in strokes().iter().enumerate() {
            let tidy = tidy(stroke, tolerance);
            let path = drawn(&tidy);
            let worst = stroke
                .iter()
                .map(|&p| distance(&path, p))
                .fold(0.0, f64::max);
            assert!(worst <= tolerance, "stroke {n}: {worst}");
            assert_eq!(tidy.first(), stroke.first());
            assert_eq!(tidy.last(), stroke.last());
        }
    }

    #[test]
    fn a_smooth_line_needs_far_fewer_points() {
        let strokes = strokes();
        for (n, most) in [(0, 90), (1, 40), (4, 40)] {
            let left = tidy(&strokes[n], 0.75).len();
            assert!(left <= most, "stroke {n}: {left}");
        }
    }

    #[test]
    fn the_steps_of_a_mouse_become_straighter() {
        let stroke = &strokes()[4];
        let direction = |a: Point, b: Point| (b.y - a.y).atan2(b.x - a.x);
        let turns = |points: &[Point]| {
            points
                .windows(3)
                .map(|p| (direction(p[1], p[2]) - direction(p[0], p[1])).abs())
                .fold(0.0, f64::max)
        };
        assert!(turns(&tidy(stroke, 0.75)) < turns(stroke) / 2.0);
    }

    #[test]
    fn strange_strokes_are_harmless() {
        let p = Point::new(3.0, 4.0);
        assert_eq!(tidy(&[p], 1.0), [p]);
        assert_eq!(tidy(&[p, p, p], 1.0), [p]);
        assert!(tidy(&[], 1.0).is_empty());
        for tolerance in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(tidy(&[p, Point::new(5.0, 5.0)], tolerance).len(), 2);
        }
        // There and back: the point before and the one after are the same.
        let q = Point::new(10.0, 4.0);
        let back = drawn(&[p, q, p, q]);
        assert!(back.bounds().unwrap().left.is_finite());
    }
}
