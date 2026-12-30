//! Positions and sizes in logical pixels: 96 to the inch, whatever the scale of the screen.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub const fn size(width: f32, height: f32) -> Size {
    Size { width, height }
}

pub const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn center(&self) -> Point {
        point(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn size(&self) -> Size {
        size(self.width, self.height)
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// The right and bottom edges belong to the next rectangle.
    pub fn contains(&self, at: Point) -> bool {
        at.x >= self.x && at.x < self.right() && at.y >= self.y && at.y < self.bottom()
    }

    /// The part in common, empty when there is none.
    pub fn intersect(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        rect(
            x,
            y,
            (self.right().min(other.right()) - x).max(0.0),
            (self.bottom().min(other.bottom()) - y).max(0.0),
        )
    }

    /// Smaller on every side, or larger with a negative amount.
    pub fn inset(&self, by: f32) -> Rect {
        rect(
            self.x + by,
            self.y + by,
            (self.width - 2.0 * by).max(0.0),
            (self.height - 2.0 * by).max(0.0),
        )
    }

    /// On whole pixels, with all those that it touches.
    pub fn outward(&self, scale: f32) -> Rect {
        // What is on a pixel but for a rounding does not take another.
        let start = |v: f32| (v * scale + 0.01).floor() / scale;
        let end = |v: f32| (v * scale - 0.01).ceil() / scale;
        let (x, y) = (start(self.x), start(self.y));
        let (right, bottom) = (end(self.right()), end(self.bottom()));
        rect(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }

    /// On whole pixels of a screen with this scale, so that edges are sharp.
    pub fn snapped(&self, scale: f32) -> Rect {
        let snap = |v: f32| (v * scale).round() / scale;
        let (x, y) = (snap(self.x), snap(self.y));
        rect(x, y, snap(self.right()) - x, snap(self.bottom()) - y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_in_common() {
        let a = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(
            a.intersect(&rect(5.0, 6.0, 10.0, 10.0)),
            rect(5.0, 6.0, 5.0, 4.0)
        );
        assert!(a.intersect(&rect(10.0, 0.0, 5.0, 5.0)).is_empty());
        assert!(a.intersect(&rect(50.0, 50.0, 5.0, 5.0)).is_empty());
    }

    #[test]
    fn neighbours_do_not_share_a_point() {
        let edge = point(10.0, 5.0);
        assert!(!rect(0.0, 0.0, 10.0, 10.0).contains(edge));
        assert!(rect(10.0, 0.0, 10.0, 10.0).contains(edge));
    }

    #[test]
    fn snapping_leaves_no_gap_between_neighbours() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let left = rect(0.0, 0.0, 33.3, 10.0).snapped(scale);
            let right = rect(33.3, 0.0, 20.0, 10.0).snapped(scale);
            assert_eq!(left.right(), right.x, "at {scale}");
            let pixels = right.x * scale;
            assert!((pixels - pixels.round()).abs() < 1e-3, "at {scale}");
        }
    }
}
