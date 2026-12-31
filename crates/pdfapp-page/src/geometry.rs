//! Points, boxes and paths. Everything is in PDF points on the page as it is seen: the origin is
//! the top left corner, y goes down, angles are in degrees, clockwise.

use std::ops::{Add, Mul, Sub};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, expecting = "a point with \"x\" and \"y\"")]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn dot(self, other: Point) -> f64 {
        self.x * other.x + self.y * other.y
    }

    pub(crate) fn cross(self, other: Point) -> f64 {
        self.x * other.y - self.y * other.x
    }

    /// The distance from the segment between `a` and `b`.
    pub(crate) fn distance_to(self, a: Point, b: Point) -> f64 {
        let along = b - a;
        let square = along.dot(along);
        let t = if square > 0.0 {
            ((self - a).dot(along) / square).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self - (a + along * t)).length()
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f64> for Point {
    type Output = Point;
    fn mul(self, by: f64) -> Point {
        Point::new(self.x * by, self.y * by)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a size with \"width\" and \"height\""
)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Size {
        Size { width, height }
    }
}

/// A box with its sides along the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Rect {
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The smallest one with all the points inside. `None` without points.
    pub fn around(points: impl IntoIterator<Item = Point>) -> Option<Rect> {
        points
            .into_iter()
            .map(|p| Rect::new(p.x, p.y, p.x, p.y))
            .reduce(Rect::and)
    }

    /// The smallest one with both inside.
    pub fn and(self, other: Rect) -> Rect {
        Rect::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }

    pub fn grown(self, by: f64) -> Rect {
        Rect::new(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }

    pub fn moved(self, by: Point) -> Rect {
        Rect::new(
            self.left + by.x,
            self.top + by.y,
            self.right + by.x,
            self.bottom + by.y,
        )
    }

    pub fn size(self) -> Size {
        Size::new(self.right - self.left, self.bottom - self.top)
    }

    pub fn center(self) -> Point {
        Point::new(
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    pub fn contains(self, at: Point) -> bool {
        self.left <= at.x && at.x <= self.right && self.top <= at.y && at.y <= self.bottom
    }

    pub(crate) fn point_nearest_to(self, at: Point) -> Point {
        Point::new(
            at.x.max(self.left).min(self.right),
            at.y.max(self.top).min(self.bottom),
        )
    }

    /// Zero inside.
    pub(crate) fn distance(self, at: Point) -> f64 {
        let x = (self.left - at.x).max(at.x - self.right).max(0.0);
        let y = (self.top - at.y).max(at.y - self.bottom).max(0.0);
        x.hypot(y)
    }
}

/// Four corners, one after the other around the shape. It can be slanted, as the words of a
/// slanted scan are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quad(pub [Point; 4]);

impl From<Rect> for Quad {
    fn from(r: Rect) -> Quad {
        Quad([
            Point::new(r.left, r.top),
            Point::new(r.right, r.top),
            Point::new(r.right, r.bottom),
            Point::new(r.left, r.bottom),
        ])
    }
}

impl Quad {
    /// The same corners, always clockwise and one after the other. PDF files list them crossed,
    /// and shapes that turn in opposite ways would cut holes in each other.
    pub(crate) fn in_order(self) -> Quad {
        let mut corners = self.0;
        let middle = corners.iter().fold(Point::default(), |sum, &p| sum + p) * 0.25;
        corners.sort_by(|&a, &b| {
            let angle = |p: Point| (p.y - middle.y).atan2(p.x - middle.x);
            angle(a).total_cmp(&angle(b))
        });
        Quad(corners)
    }
}

/// Turns, scales and moves: `x' = a x + c y + e`, `y' = b x + d y + f`, in the order of a PDF.
///
/// Between programs it is a list of its six numbers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f64; 6]", into = "[f64; 6]")]
pub struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl From<[f64; 6]> for Matrix {
    fn from([a, b, c, d, e, f]: [f64; 6]) -> Matrix {
        Matrix { a, b, c, d, e, f }
    }
}

impl From<Matrix> for [f64; 6] {
    fn from(m: Matrix) -> [f64; 6] {
        [m.a, m.b, m.c, m.d, m.e, m.f]
    }
}

impl Matrix {
    pub const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Turns clockwise around the origin. Right angles are exact.
    pub fn rotation(degrees: f64) -> Matrix {
        let degrees = degrees.rem_euclid(360.0);
        let (sin, cos) = if degrees == 90.0 {
            (1.0, 0.0)
        } else if degrees == 180.0 {
            (0.0, -1.0)
        } else if degrees == 270.0 {
            (-1.0, 0.0)
        } else {
            degrees.to_radians().sin_cos()
        };
        Matrix {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    pub fn apply(self, p: Point) -> Point {
        Point::new(
            self.a * p.x + self.c * p.y + self.e,
            self.b * p.x + self.d * p.y + self.f,
        )
    }

    /// First the other one, then this one.
    pub fn following(self, first: Matrix) -> Matrix {
        let origin = self.apply(Point::new(first.e, first.f));
        Matrix {
            a: self.a * first.a + self.c * first.b,
            b: self.b * first.a + self.d * first.b,
            c: self.a * first.c + self.c * first.d,
            d: self.b * first.c + self.d * first.d,
            e: origin.x,
            f: origin.y,
        }
    }

    /// First a scale, then a move, then this one.
    pub fn after(self, scale_x: f64, scale_y: f64, by: Point) -> Matrix {
        let origin = self.apply(by);
        Matrix {
            a: self.a * scale_x,
            b: self.b * scale_x,
            c: self.c * scale_y,
            d: self.d * scale_y,
            e: origin.x,
            f: origin.y,
        }
    }
}

/// A line made of straight and curved pieces. Filled, it covers what its pieces go around at least
/// once, in whatever direction: the "nonzero" rule.
///
/// Between programs each piece is a list of the coordinates of its points: two for a line, six for a
/// curve, none to close. A move is a line with a third number, 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub segments: Vec<Segment>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    /// The two control points and the end of a cubic Bézier curve.
    Curve(Point, Point, Point),
    Close,
}

impl Serialize for Path {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.segments.iter().map(|segment| match *segment {
            Segment::Move(p) => vec![p.x, p.y, 0.0],
            Segment::Line(p) => vec![p.x, p.y],
            Segment::Curve(a, b, p) => vec![a.x, a.y, b.x, b.y, p.x, p.y],
            Segment::Close => Vec::new(),
        }))
    }
}

impl<'de> Deserialize<'de> for Path {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Path, D::Error> {
        let segments = Vec::<Vec<f64>>::deserialize(deserializer)?;
        let segments = segments.iter().map(|numbers| match numbers[..] {
            [x, y, _] => Ok(Segment::Move(Point::new(x, y))),
            [x, y] => Ok(Segment::Line(Point::new(x, y))),
            [ax, ay, bx, by, x, y] => Ok(Segment::Curve(
                Point::new(ax, ay),
                Point::new(bx, by),
                Point::new(x, y),
            )),
            [] => Ok(Segment::Close),
            _ => Err(de::Error::custom("a path has an unknown piece")),
        });
        Ok(Path {
            segments: segments.collect::<Result<_, _>>()?,
        })
    }
}

impl Path {
    pub fn polygon(points: impl IntoIterator<Item = Point>) -> Path {
        let mut path = Path::default();
        path.add_polygon(points);
        path
    }

    pub(crate) fn add_polygon(&mut self, points: impl IntoIterator<Item = Point>) {
        for (i, p) in points.into_iter().enumerate() {
            self.segments.push(if i == 0 {
                Segment::Move(p)
            } else {
                Segment::Line(p)
            });
        }
        self.segments.push(Segment::Close);
    }

    /// Touches the four sides of the box.
    pub fn ellipse(inside: Rect) -> Path {
        // How far the control points of a quarter of circle are.
        const K: f64 = 0.552_284_749_830_793_4;
        let (c, size) = (inside.center(), inside.size());
        let at =
            |x: f64, y: f64| Point::new(c.x + x * size.width / 2.0, c.y + y * size.height / 2.0);
        Path {
            segments: vec![
                Segment::Move(at(1.0, 0.0)),
                Segment::Curve(at(1.0, K), at(K, 1.0), at(0.0, 1.0)),
                Segment::Curve(at(-K, 1.0), at(-1.0, K), at(-1.0, 0.0)),
                Segment::Curve(at(-1.0, -K), at(-K, -1.0), at(0.0, -1.0)),
                Segment::Curve(at(K, -1.0), at(1.0, -K), at(1.0, 0.0)),
                Segment::Close,
            ],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn transformed(&self, by: Matrix) -> Path {
        let segments = self.segments.iter().map(|segment| match *segment {
            Segment::Move(p) => Segment::Move(by.apply(p)),
            Segment::Line(p) => Segment::Line(by.apply(p)),
            Segment::Curve(a, b, p) => Segment::Curve(by.apply(a), by.apply(b), by.apply(p)),
            Segment::Close => Segment::Close,
        });
        Path {
            segments: segments.collect(),
        }
    }

    /// A box with the whole path inside, without its width. It can be a little larger than needed
    /// around curves.
    pub fn bounds(&self) -> Option<Rect> {
        Rect::around(self.segments.iter().flat_map(|segment| {
            let (points, count) = match *segment {
                Segment::Move(p) | Segment::Line(p) => ([p; 3], 1),
                Segment::Curve(a, b, p) => ([a, b, p], 3),
                Segment::Close => ([Point::default(); 3], 0),
            };
            points.into_iter().take(count)
        }))
    }

    /// The path as straight lines, nowhere farther from it than `tolerance`. Each line says
    /// whether it is closed.
    pub(crate) fn flattened(&self, tolerance: f64) -> Vec<(Vec<Point>, bool)> {
        let mut lines: Vec<(Vec<Point>, bool)> = Vec::new();
        let mut last = Point::default();
        for segment in &self.segments {
            match *segment {
                Segment::Move(p) => {
                    lines.push((vec![p], false));
                    last = p;
                }
                Segment::Line(p) => {
                    if let Some(line) = lines.last_mut() {
                        line.0.push(p);
                    }
                    last = p;
                }
                Segment::Curve(a, b, p) => {
                    let bend = (last - a * 2.0 + b)
                        .length()
                        .max((a - b * 2.0 + p).length());
                    let pieces = (0.75 * bend / tolerance.max(1e-9)).sqrt().ceil();
                    let pieces = pieces.clamp(1.0, 500.0) as u32;
                    if let Some(line) = lines.last_mut() {
                        line.0.extend((1..=pieces).map(|i| {
                            let t = f64::from(i) / f64::from(pieces);
                            let s = 1.0 - t;
                            last * (s * s * s)
                                + a * (3.0 * s * s * t)
                                + b * (3.0 * s * t * t)
                                + p * (t * t * t)
                        }));
                    }
                    last = p;
                }
                Segment::Close => {
                    if let Some(line) = lines.last_mut() {
                        line.1 = true;
                        last = line.0[0];
                    }
                }
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_is_clockwise_and_exact_at_right_angles() {
        let right = Point::new(1.0, 0.0);
        assert_eq!(Matrix::rotation(90.0).apply(right), Point::new(0.0, 1.0));
        assert_eq!(Matrix::rotation(-90.0).apply(right), Point::new(0.0, -1.0));
        assert_eq!(Matrix::rotation(540.0).apply(right), Point::new(-1.0, 0.0));
        let down = Matrix::rotation(45.0).apply(right);
        assert!(down.x > 0.7 && down.y > 0.7);
    }

    #[test]
    fn a_scale_and_a_move_come_before_the_turn() {
        let m = Matrix::rotation(90.0).after(2.0, 3.0, Point::new(10.0, 20.0));
        // (1, 1) is scaled to (2, 3), moved to (12, 23) and turned.
        assert_eq!(m.apply(Point::new(1.0, 1.0)), Point::new(-23.0, 12.0));
    }

    #[test]
    fn one_matrix_follows_another() {
        let first = Matrix::rotation(30.0).after(2.0, 3.0, Point::new(10.0, 20.0));
        let then = Matrix::rotation(90.0).after(-1.0, 5.0, Point::new(1.0, 2.0));
        let p = Point::new(7.0, -4.0);
        let (one, two) = (then.following(first).apply(p), then.apply(first.apply(p)));
        assert!((one - two).length() < 1e-9);
    }

    #[test]
    fn a_path_and_a_matrix_go_from_a_program_to_another() {
        let mut path = Path::ellipse(Rect::new(0.1, 0.2, 10.0 / 3.0, 10.0));
        path.add_polygon(Quad::from(Rect::new(0.0, 0.0, 1.0, 1.0)).0);
        let json = serde_json::to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<Path>(&json).unwrap(), path);
        assert!(serde_json::from_str::<Path>("[[1,2,3,4]]").is_err());
        let matrix = Matrix::rotation(33.0).after(1.0, 2.0, Point::new(3.0, 4.0));
        let json = serde_json::to_string(&matrix).unwrap();
        assert_eq!(serde_json::from_str::<Matrix>(&json).unwrap(), matrix);
    }

    #[test]
    fn crossed_corners_are_put_in_order() {
        let square = Quad::from(Rect::new(0.0, 0.0, 10.0, 10.0));
        let [a, b, c, d] = square.0;
        let expected = square.in_order();
        for other in [[a, b, d, c], [d, c, b, a], [c, a, d, b]] {
            assert_eq!(Quad(other).in_order(), expected);
        }
    }

    #[test]
    fn an_ellipse_touches_its_box_and_flattens_close_to_the_curve() {
        let circle = Path::ellipse(Rect::new(-1000.0, -1000.0, 1000.0, 1000.0));
        assert_eq!(
            circle.bounds(),
            Some(Rect::new(-1000.0, -1000.0, 1000.0, 1000.0))
        );
        let lines = circle.flattened(0.5);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].1);
        for pair in lines[0].0.windows(2) {
            let middle = ((pair[0] + pair[1]) * 0.5).length();
            assert!((middle - 1000.0).abs() < 0.8, "{middle}");
        }
    }
}
