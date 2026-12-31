//! Making lines drawn by hand smooth.

use crate::geometry::{Path, Point, Segment};

/// A line drawn by hand, while it is drawn. It takes away the small steps that a mouse makes, and the
/// points that say nothing. The curve through what is left passes within `tolerance` of every point
/// drawn.
///
/// What a new point costs does not depend on how many there are: only the last ones are looked at
/// again, and what is before them is settled. So the line is the same however its points come, one at
/// a time or many together, and does not change when it ends.
#[derive(Clone, Debug)]
pub struct HandLine {
    tolerance: f64,
    /// What is left of the points looked at for the last time.
    settled: Vec<Point>,
    /// The points as they were drawn, from a few before the last one settled.
    recent: Vec<Point>,
    /// The place in `recent` of the last one settled.
    open: usize,
}

impl HandLine {
    /// In points of the page: about one pixel of the screen where it is drawn is right.
    pub fn new(tolerance: f64) -> HandLine {
        HandLine {
            tolerance,
            settled: Vec::new(),
            recent: Vec::new(),
            open: 0,
        }
    }

    pub fn push(&mut self, at: Point) {
        if !at.is_finite() || self.recent.last() == Some(&at) {
            return;
        }
        self.recent.push(at);
        if self.settled.is_empty() {
            // The line begins where the pen went down.
            self.settled.push(at);
        }
        if self.is_smoothed() && self.recent.len() > self.open + SETTLED + CLOSEST + PASSES + 1 {
            self.settle();
        }
    }

    pub fn tolerance(&self) -> f64 {
        self.tolerance
    }

    pub fn is_empty(&self) -> bool {
        self.settled.is_empty()
    }

    fn is_smoothed(&self) -> bool {
        self.tolerance.is_finite() && self.tolerance > 0.0
    }

    /// The points that the smooth line goes through.
    pub fn points(&self) -> Vec<Point> {
        let mut points = self.settled.clone();
        points.extend(self.rest());
        points
    }

    /// The first of [`HandLine::points`], which will not change any more.
    pub fn settled(&self) -> &[Point] {
        &self.settled
    }

    /// How many curves between the points are as they will always be. A curve depends on the point
    /// after its end.
    pub fn settled_curves(&self) -> usize {
        self.settled.len().saturating_sub(2)
    }

    /// The point settled before the last one.
    fn before(&self) -> Option<Point> {
        self.settled.iter().nth_back(1).copied()
    }

    /// The points after those that are settled, as they are if the line ends here.
    pub fn rest(&self) -> Vec<Point> {
        let open = &self.recent[self.open.min(self.recent.len())..];
        if !self.is_smoothed() || (self.settled.len() < 2 && open.len() < 3) {
            return open.iter().skip(1).copied().collect();
        }
        if open.len() < 2 {
            return Vec::new();
        }
        let calm = calmed(&self.recent, self.tolerance / 2.0);
        let calm = &calm[self.open..];
        let mut kept = thinned(calm, self.tolerance / 3.0, self.tolerance * LONGEST_GAP);
        keep_near(open, calm, &mut kept, self.before(), None, self.tolerance);
        left(calm, &kept).skip(1).collect()
    }

    /// Looks for the last time at the oldest of the recent points.
    ///
    /// The curve that ends at the last point settled still depends on the next one, which is not known.
    /// So two are settled that are so near to each other that the curve between them cannot go
    /// anywhere: there is nothing to look at again later.
    fn settle(&mut self) {
        let calm = calmed(&self.recent, self.tolerance / 2.0);
        let open = self.open;
        // Where the line goes straight on: the short way between the two says how the curves beside it
        // bend, and one of the steps of a mouse would say it badly.
        let turn = |at: usize| {
            let (way, near) = (calm[at + 1] - calm[at], calm[at + 3] - calm[at - 2]);
            way.cross(near).atan2(way.dot(near)).abs()
        };
        let places = open + SETTLED - CHOICE..=open + SETTLED;
        let straight = places.min_by(|&one, &other| turn(one).total_cmp(&turn(other)));
        let end = straight.unwrap_or(open + SETTLED);
        let mut last = end + 1;
        while last < end + CLOSEST && self.is_close(&calm, end, last + 1) {
            last += 1;
        }
        let part = &calm[open..=end];
        let mut kept = thinned(part, self.tolerance / 3.0, self.tolerance * LONGEST_GAP);
        let drawn = &self.recent[open..=end];
        let (before, after) = (self.before(), Some(calm[last]));
        keep_near(drawn, part, &mut kept, before, after, self.tolerance);
        self.settled.extend(left(part, &kept).skip(1));
        self.settled.push(calm[last]);
        let first = last - PASSES;
        self.recent.drain(..first);
        self.open = last - first;
    }

    /// Leaves half of the points, of a line that has too many. What is left of it passes a little farther from
    /// the points drawn: each time by the tolerance, which doubles, three times at most. Returns false when
    /// more than half are left, because the line has a corner nearly everywhere.
    pub fn simplify(&mut self) -> bool {
        let most = self.settled.len() / 2;
        for _ in 0..3 {
            if self.settled.len() <= most.max(4) {
                break;
            }
            self.tolerance *= 2.0;
            // The last two stay: the end of the line goes on from them.
            let last = self.settled.len() - 2;
            let part = &self.settled[..=last];
            let mut kept = thinned(part, self.tolerance / 3.0, self.tolerance * LONGEST_GAP);
            let after = Some(self.settled[last + 1]);
            keep_near(part, part, &mut kept, None, after, self.tolerance);
            let mut simple: Vec<Point> = left(part, &kept).collect();
            simple.push(self.settled[last + 1]);
            self.settled = simple;
        }
        self.settled.len() <= most
    }

    /// Whether any curve between two points passes near enough to those drawn between them. The
    /// handles of a curve are at most two thirds as long as the way from one end to the other, so it goes
    /// aside by half of that way at most.
    fn is_close(&self, calm: &[Point], from: usize, to: usize) -> bool {
        let (a, b) = (calm[from], calm[to]);
        let mut between = self.recent[from + 1..to].iter();
        (b - a).length() <= self.tolerance * 0.8
            && between.all(|p| p.distance_to(a, b) <= self.tolerance * 0.5)
    }
}

/// How many points are settled at a time.
const SETTLED: usize = 64;
/// They end at the best of so many places.
const CHOICE: usize = 24;
/// Two points settled together are at most as many points apart.
const CLOSEST: usize = 8;

pub(crate) fn tidy(points: &[Point], tolerance: f64) -> Vec<Point> {
    let mut line = HandLine::new(tolerance);
    points.iter().for_each(|&point| line.push(point));
    line.points()
}

fn left<'a>(points: &'a [Point], kept: &'a [bool]) -> impl Iterator<Item = Point> + 'a {
    let all = points.iter().zip(kept);
    all.filter(|(_, is_kept)| **is_kept)
        .map(|(point, _)| *point)
}

/// Brings each point toward the ones beside it. A corner made on purpose moves by `most` only from
/// where it was drawn.
fn calmed(drawn: &[Point], most: f64) -> Vec<Point> {
    let mut calm = drawn.to_vec();
    for _ in 0..PASSES {
        let before = calm.clone();
        for (i, three) in before.windows(3).enumerate() {
            let average = (three[0] + three[1] * 2.0 + three[2]) * 0.25;
            let drawn = drawn[i + 1];
            let change = average - drawn;
            let by = if change.length() > most {
                most / change.length()
            } else {
                1.0
            };
            calm[i + 1] = drawn + change * by;
        }
    }
    calm
}

/// Between the points kept, the curve can go its own way: keeps more of them where one that was
/// drawn is left too far. It ends, because a point that is kept is near enough. The points before and
/// after the part, if there are, have their say in how it bends.
fn keep_near(
    drawn: &[Point],
    calm: &[Point],
    kept: &mut [bool],
    before: Option<Point>,
    after: Option<Point>,
    tolerance: f64,
) {
    // The rest is for the rounding of what is saved.
    let allowed = tolerance * 0.95;
    for round in 0.. {
        let places: Vec<usize> = (0..kept.len()).filter(|&i| kept[i]).collect();
        let inside = places.iter().map(|&i| calm[i]);
        let points: Vec<Point> = before.into_iter().chain(inside).chain(after).collect();
        let first = usize::from(before.is_some());
        let mut is_near = true;
        let starts = points.iter().zip(curves(&points)).skip(first);
        for (pair, (start, curve)) in places.windows(2).zip(starts) {
            if pair[1] == pair[0] + 1 {
                continue;
            }
            let path = Path {
                segments: vec![Segment::Move(*start), curve],
            };
            let lines = path.flattened(tolerance / 50.0);
            let distance = |i: usize| {
                let pieces = lines[0].0.windows(2);
                pieces
                    .map(|piece| drawn[i].distance_to(piece[0], piece[1]))
                    .fold(f64::INFINITY, f64::min)
            };
            let farthest = (pair[0] + 1..pair[1])
                .map(|i| (i, distance(i)))
                .max_by(|one, other| one.1.total_cmp(&other.1));
            if let Some((i, distance)) = farthest
                && distance > allowed
            {
                is_near = false;
                if round < 8 {
                    kept[i] = true;
                } else {
                    kept[pair[0]..pair[1]].fill(true);
                }
            }
        }
        if is_near {
            return;
        }
    }
}

/// How many times each point is brought toward the ones beside it.
const PASSES: usize = 4;

/// How far apart, in tolerances, the points left can be when more were drawn. Between distant
/// points a curve would go its own way.
const LONGEST_GAP: f64 = 20.0;

/// Which points to keep: the fewest such that none of the others is farther than `tolerance` from the lines
/// between them.
fn thinned(points: &[Point], tolerance: f64, longest_gap: f64) -> Vec<bool> {
    let last = points.len() - 1;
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
    kept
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

    /// Slow and fast, smooth and nervous.
    fn random_stroke(seed: u64) -> Vec<Point> {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut chance = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 10_000) as f64 / 10_000.0
        };
        let (speed, nervous) = (0.3 + 30.0 * chance().powi(3), chance());
        let (mut at, mut angle) = (Point::new(300.0, 300.0), 6.3 * chance());
        (0..3 + (chance() * 120.0) as usize)
            .map(|_| {
                angle += (chance() - 0.5) * 6.0 * nervous;
                let step = speed * (0.2 + 1.6 * chance());
                at = at + Point::new(angle.cos(), angle.sin()) * step;
                at
            })
            .collect()
    }

    #[test]
    fn no_point_of_a_random_line_is_left_too_far() {
        for seed in 1..3_000 {
            let stroke = random_stroke(seed);
            let tolerance = [0.1, 0.75, 3.0][seed as usize % 3];
            let path = drawn(&tidy(&stroke, tolerance));
            let lines = path.flattened(tolerance / 200.0);
            for &p in &stroke {
                let pieces = lines[0].0.windows(2);
                let distance = pieces
                    .map(|piece| p.distance_to(piece[0], piece[1]))
                    .fold(f64::INFINITY, f64::min);
                assert!(distance <= tolerance, "{seed}: {distance} of {tolerance}");
            }
        }
    }

    /// Long ones, which are settled little by little: the same however the points come, and what is
    /// settled never changes.
    #[test]
    fn a_long_line_is_settled_little_by_little() {
        for seed in 1..60 {
            let tolerance = [0.1, 0.75, 3.0][seed as usize % 3];
            let mut stroke = random_stroke(seed);
            for more in 1..12 {
                let next = random_stroke(seed * 1000 + more);
                let by = *stroke.last().unwrap() - next[0];
                stroke.extend(next.iter().map(|&p| p + by));
            }
            let mut line = HandLine::new(tolerance);
            let mut settled: Vec<Point> = Vec::new();
            for &p in &stroke {
                line.push(p);
                assert!(line.recent.len() < 100, "only the last ones are looked at");
                if line.settled().len() != settled.len() {
                    assert!(line.settled().starts_with(&settled), "{seed}");
                    settled = line.settled().to_vec();
                }
            }
            assert!(stroke.len() < 200 || settled.len() > 4, "{seed}");
            let points = line.points();
            assert_eq!(points, tidy(&stroke, tolerance));
            assert_eq!(
                (points.first(), points.last()),
                (stroke.first(), stroke.last())
            );
            let lines = drawn(&points).flattened(tolerance / 50.0);
            for &p in &stroke {
                let pieces = lines[0].0.windows(2);
                let distance = pieces
                    .map(|piece| p.distance_to(piece[0], piece[1]))
                    .fold(f64::INFINITY, f64::min);
                assert!(distance <= tolerance, "{seed}: {distance} of {tolerance}");
            }
        }
    }

    #[test]
    fn a_line_with_too_many_points_is_made_simpler_and_goes_on() {
        // Smooth, but for a hand that shakes a little.
        let hand = |i: i32| {
            let (t, shakes) = (f64::from(i) / 400.0, f64::from(i * i % 17) / 40.0);
            Point::new(200.0 * (t * 0.7).sin() + shakes, 200.0 * t.cos() - shakes)
        };
        let stroke: Vec<Point> = (0..6000).map(hand).collect();
        let mut line = HandLine::new(0.1);
        let half = stroke.len() / 2;
        stroke[..half].iter().for_each(|&p| line.push(p));
        let before = line.settled().to_vec();
        assert!(line.simplify());
        let after = line.settled();
        assert!(
            after.len() <= before.len() / 2,
            "{} of {}",
            after.len(),
            before.len()
        );
        assert_eq!(after[after.len() - 2..], before[before.len() - 2..]);
        stroke[half..].iter().for_each(|&p| line.push(p));
        let points = line.points();
        assert_eq!(
            (points[0], points[points.len() - 1]),
            (stroke[0], stroke[stroke.len() - 1])
        );
        let most = line.tolerance() * 2.0;
        assert!(line.tolerance() <= 0.8);
        let lines = drawn(&points).flattened(0.05);
        for &p in &stroke {
            let pieces = lines[0].0.windows(2);
            let distances = pieces.map(|piece| p.distance_to(piece[0], piece[1]));
            assert!(distances.fold(f64::INFINITY, f64::min) <= most);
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
