//! Outlines computed as filled shapes. Every program draws the outline of a tight curve in its own
//! way: a flat ellipse with a thick line gets spikes in one, hollow ends in another. A filled shape
//! is the same everywhere.

use std::f64::consts::{FRAC_PI_2, PI};

use crate::geometry::{Matrix, Path, Point, Rect, Segment, Size};

/// How far the curves made here can be from the exact ones, in points. More for what is very large.
fn precision(size: f64) -> f64 {
    (size * 1e-5).max(0.002)
}

/// All that is within half a `width` from the ellipse in the box from (0, 0).
pub(crate) fn ellipse(size: Size, width: f64) -> Path {
    let half = width / 2.0;
    let is_tall = size.height > size.width;
    // Computed lying down and with its center in the origin.
    let (a, b) = if is_tall {
        (size.height / 2.0, size.width / 2.0)
    } else {
        (size.width / 2.0, size.height / 2.0)
    };
    let place = |p: Point| {
        let p = if is_tall { Point::new(p.y, p.x) } else { p };
        Point::new(p.x + size.width / 2.0, p.y + size.height / 2.0)
    };
    let precision = precision(a + half);

    let mut path = Path::default();
    let outside = Parallel { a, b, by: half };
    let start = outside.at(0.0);
    path.segments.push(Segment::Move(place(start)));
    for quarter in 0..4 {
        let from = f64::from(quarter) * FRAC_PI_2;
        outside.add(from, from + FRAC_PI_2, precision, &place, &mut path);
    }
    path.segments.push(Segment::Close);

    // Nothing is left inside when the line is as wide as the ellipse is high.
    if half < b {
        // Near the ends of a flat ellipse the line from one side reaches the other: the hole is a
        // lens, with its corners where the two sides meet.
        let reached = (half * a / b).powi(2) - b * b;
        let first = if reached > 0.0 {
            (reached / (a * a - b * b)).sqrt().min(1.0).asin()
        } else {
            0.0
        };
        let inside = Parallel { a, b, by: -half };
        let last = Point::new(inside.at(first).x, 0.0);
        path.segments.push(Segment::Move(place(last)));
        // The other way around, or it would be filled too.
        for (from, to) in [
            (2.0 * PI - first, 1.5 * PI),
            (1.5 * PI, PI + first),
            (PI - first, FRAC_PI_2),
            (FRAC_PI_2, first),
        ] {
            inside.add(from, to, precision, &place, &mut path);
        }
        path.segments.push(Segment::Close);
    }
    path
}

/// The line at the same distance from every point of an ellipse, outside or, if negative, inside.
struct Parallel {
    a: f64,
    b: f64,
    by: f64,
}

impl Parallel {
    fn at(&self, t: f64) -> Point {
        let (sin, cos) = t.sin_cos();
        let normal = Point::new(self.b * cos, self.a * sin);
        let normal = normal * (1.0 / normal.length());
        Point::new(self.a * cos, self.b * sin) + normal * self.by
    }

    /// How fast [`Parallel::at`] moves.
    fn speed(&self, t: f64) -> Point {
        let (sin, cos) = t.sin_cos();
        let along = Point::new(-self.a * sin, self.b * cos);
        let bend = self.a * self.b / along.length().powi(3);
        along * (1.0 + self.by * bend)
    }

    /// Adds curves until they are close enough.
    fn add(
        &self,
        from: f64,
        to: f64,
        precision: f64,
        place: &impl Fn(Point) -> Point,
        path: &mut Path,
    ) {
        let mut waiting = vec![(from, to, 0)];
        while let Some((from, to, depth)) = waiting.pop() {
            let third = (to - from) / 3.0;
            let (start, end) = (self.at(from), self.at(to));
            let control = start + self.speed(from) * third;
            let other = end - self.speed(to) * third;
            let is_close = [0.25_f64, 0.5, 0.75].into_iter().all(|part| {
                let rest = 1.0 - part;
                let near = start * rest.powi(3)
                    + control * (3.0 * rest * rest * part)
                    + other * (3.0 * rest * part * part)
                    + end * part.powi(3);
                (near - self.at(from + (to - from) * part)).length() <= precision
            });
            if is_close || depth == 40 {
                path.segments
                    .push(Segment::Curve(place(control), place(other), place(end)));
            } else {
                let middle = (from + to) / 2.0;
                waiting.push((middle, to, depth + 1));
                waiting.push((from, middle, depth + 1));
            }
        }
    }
}

/// Whether a round pen that follows these lines turns so tightly that programs do not agree on what
/// it paints: around less than an eighth of its width, or in a corner.
fn is_tight(lines: &[(Vec<Point>, bool)], width: f64) -> bool {
    lines.iter().any(|(points, _)| {
        points.windows(3).any(|three| {
            let (before, after) = (three[1] - three[0], three[2] - three[1]);
            let turn = before.cross(after).atan2(before.dot(after)).abs();
            let radius = before.length().min(after.length()) / turn;
            turn > 0.5 || radius < width / 8.0
        })
    })
}

/// What a round pen paints along a path, as a filled shape. `None` when every program paints the
/// same by itself.
pub(crate) fn pen(path: &Path, width: f64) -> Option<Path> {
    let half = width / 2.0;
    let size = path
        .bounds()
        .map_or(0.0, |bounds| bounds.size().width.max(bounds.size().height));
    let precision = (half / 20.0).min(0.01).max(size * 1e-5);
    let mut lines = path.flattened(precision);
    for (points, _) in &mut lines {
        points.dedup_by(|one, other| (*one - *other).length() < size * 1e-12);
    }
    if !is_tight(&lines, width) {
        return None;
    }
    let mut painted = Path::default();
    for (points, _) in &lines {
        paint(points, half, precision, &mut painted);
    }
    Some(painted)
}

/// Follows a line of straight pieces with a round pen. Where it turns gently it makes one strip,
/// because pieces side by side would show a thin gap between them. The strip ends at a tight turn,
/// under a disc that covers the ends. They all go around in the same direction, so they add up.
fn paint(points: &[Point], half: f64, precision: f64, painted: &mut Path) {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return;
    };
    let mut disc = |at: Point| {
        let around = Rect::new(at.x, at.y, at.x, at.y).grown(half);
        painted.segments.extend(Path::ellipse(around).segments);
    };
    disc(first);
    disc(last);

    let mut strips = Vec::new();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    // The largest turn that a straight side can stand for.
    let step = 2.0 * (1.0 - (precision / half).min(0.5)).acos();
    let mut before: Option<(Point, Point)> = None;
    for pair in points.windows(2) {
        let (at, along) = (pair[0], pair[1] - pair[0]);
        let side = Point::new(along.y, -along.x) * (half / along.length());
        match before {
            None => {
                left.push(at + side);
                right.push(at - side);
            }
            Some((along_before, side_before)) => {
                let turn = along_before.cross(along).atan2(along_before.dot(along));
                let shortest = along_before.length().min(along.length());
                if half * turn.abs() > 0.9 * shortest {
                    // The inner side would go back over itself.
                    left.push(at + side_before);
                    right.push(at - side_before);
                    strips.push((std::mem::take(&mut left), std::mem::take(&mut right)));
                    disc(at);
                    left.push(at + side);
                    right.push(at - side);
                } else {
                    let inner = (side_before + side) * (1.0 / (1.0 + turn.cos()));
                    let arcs = (turn.abs() / step).ceil().max(1.0);
                    let outer = (0..=arcs as u32).map(|i| {
                        let part = turn * f64::from(i) / arcs;
                        Matrix::rotation(part.to_degrees()).apply(side_before)
                    });
                    if turn > 0.0 {
                        left.extend(outer.map(|side| at + side));
                        right.push(at - inner);
                    } else {
                        left.push(at + inner);
                        right.extend(outer.map(|side| at - side));
                    }
                }
            }
        }
        before = Some((along, side));
    }
    if let Some((_, side)) = before {
        left.push(last + side);
        right.push(last - side);
        strips.push((left, right));
    }
    for (left, right) in strips {
        painted.add_polygon(left.into_iter().chain(right.into_iter().rev()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns(path: &Path, at: Point) -> i32 {
        let mut turns = 0;
        for (line, _) in path.flattened(0.0005) {
            for (i, &from) in line.iter().enumerate() {
                let to = line[(i + 1) % line.len()];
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
        turns
    }

    /// Everything within half a width from the line is painted, and nothing else.
    fn check(painted: &Path, line: &Path, width: f64) {
        let center: Vec<(Vec<Point>, bool)> = line.flattened(0.0001);
        let bounds = line.bounds().unwrap().grown(width);
        let size = bounds.size();
        let mut inside = 0;
        for i in 0..60 {
            for j in 0..60 {
                let at = Point::new(
                    bounds.left + size.width * (f64::from(i) + 0.371) / 60.0,
                    bounds.top + size.height * (f64::from(j) + 0.613) / 60.0,
                );
                let distance = center
                    .iter()
                    .flat_map(|(points, _)| points.windows(2))
                    .map(|pair| at.distance_to(pair[0], pair[1]))
                    .fold(f64::INFINITY, f64::min);
                if (distance - width / 2.0).abs() > 0.02 {
                    let is_inside = distance < width / 2.0;
                    inside += i32::from(is_inside);
                    let turns = turns(painted, at);
                    assert_eq!(turns != 0, is_inside, "{at:?} {distance} of {width}");
                }
            }
        }
        assert!(inside > 20);
    }

    #[test]
    fn the_outline_of_an_ellipse_is_what_is_near_to_it() {
        for (size, widths) in [
            (Size::new(60.0, 1.0), [30.0, 0.9, 0.2]),
            (Size::new(200.0, 3.0), [10.0, 2.9, 1.0]),
            (Size::new(200.0, 0.02), [30.0, 1.0, 0.5]),
            (Size::new(100.0, 60.0), [70.0, 40.0, 2.0]),
            (Size::new(20.0, 100.0), [6.0, 19.0, 21.0]),
            (Size::new(50.0, 50.0), [49.0, 51.0, 3.0]),
        ] {
            let place = Rect::new(0.0, 0.0, size.width, size.height);
            for width in widths {
                check(&ellipse(size, width), &Path::ellipse(place), width);
            }
        }
    }

    #[test]
    fn the_outline_of_an_ellipse_is_short() {
        for (width, height) in [(100.0, 60.0), (200.0, 1.0), (1e6, 0.01), (0.01, 0.01)] {
            for line in [0.01, 2.0, 1e4] {
                let segments = ellipse(Size::new(width, height), line).segments.len();
                assert!(segments < 200, "{width} x {height}, {line}: {segments}");
            }
        }
    }

    #[test]
    fn a_pen_is_painted_here_only_where_it_turns_tightly() {
        let through = |points: &[(f64, f64)]| {
            let points: Vec<Point> = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
            let mut path = Path {
                segments: vec![Segment::Move(points[0])],
            };
            path.segments.extend(crate::ink::curves(&points));
            path
        };
        let line = through(&[(0.0, 0.0), (60.0, 20.0)]);
        assert_eq!(pen(&line, 20.0), None);
        let gentle = through(&[(0.0, 0.0), (30.0, 20.0), (60.0, 0.0)]);
        assert_eq!(pen(&gentle, 10.0), None);
        for tight in [
            through(&[(0.0, 0.0), (60.0, 0.0), (0.0, 3.0)]),
            through(&[(0.0, 0.0), (60.0, 0.0), (0.0, 0.0)]),
            through(&[(0.0, 0.0), (3.0, 0.0), (3.0, 3.0), (0.0, 3.0), (0.0, 1.0)]),
        ] {
            check(&pen(&tight, 18.0).unwrap(), &tight, 18.0);
        }
    }
}
