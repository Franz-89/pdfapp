//! Where the words go that appear beside what has the keyboard.

use super::geometry::{Point, Rect, Size, point, rect};

/// Over it, under it, or at one side: where they cover the least of what can be used, and never what
/// they are about. `others` is what can be used around it. All in the same units, inside `screen`.
pub fn beside(size: Size, of: Rect, apart: f32, screen: Rect, others: &[Rect]) -> Point {
    // Along the other direction they may move, to stay on the screen.
    let within = |at: f32, length: f32, from: f32, to: f32| at.min(to - length).max(from);
    let x = within(of.x, size.width, screen.x, screen.right());
    let middle = of.center().y - size.height / 2.0;
    let y = within(middle, size.height, screen.y, screen.bottom());
    let places = [
        point(x, of.y - apart - size.height),
        point(x, of.bottom() + apart),
        point(of.x - apart - size.width, y),
        point(of.right() + apart, y),
    ];
    let at = |place: Point| rect(place.x, place.y, size.width, size.height);
    let covered = |place: &Point| -> f32 {
        let areas = others.iter().map(|other| {
            let both = other.intersect(&at(*place));
            both.width.max(0.0) * both.height.max(0.0)
        });
        areas.sum()
    };
    let fits = |place: &Point| {
        let place = at(*place);
        place.x >= screen.x
            && place.y >= screen.y
            && place.right() <= screen.right()
            && place.bottom() <= screen.bottom()
    };
    let possible = places.into_iter().filter(fits);
    // The first of those that cover as much.
    let best = possible.min_by(|a, b| covered(a).total_cmp(&covered(b)));
    best.unwrap_or(point(x, screen.y))
}

#[cfg(test)]
mod tests {
    use super::super::geometry::size;
    use super::*;

    const SCREEN: Rect = rect(0.0, 0.0, 1000.0, 700.0);
    const APART: f32 = 6.0;

    #[test]
    fn the_words_stay_on_the_screen_and_off_what_they_are_about() {
        let words = size(200.0, 20.0);
        for of in [
            rect(400.0, 300.0, 100.0, 30.0),
            rect(0.0, 0.0, 30.0, 30.0),
            rect(960.0, 0.0, 40.0, 30.0),
            rect(960.0, 670.0, 40.0, 30.0),
            rect(0.0, 0.0, 1000.0, 600.0),
        ] {
            let at = beside(words, of, APART, SCREEN, &[]);
            let place = rect(at.x, at.y, words.width, words.height);
            assert_eq!(place.intersect(&SCREEN), place, "{of:?}");
            assert!(place.intersect(&of).is_empty(), "{of:?} {place:?}");
        }
        let at = beside(words, rect(400.0, 300.0, 100.0, 30.0), APART, SCREEN, &[]);
        assert_eq!(at, point(400.0, 274.0));
    }

    /// The rows of a list touch each other: over one there is always another.
    #[test]
    fn in_a_list_they_go_at_the_side() {
        let row = |index: f32| rect(700.0, 100.0 + index * 36.0, 300.0, 36.0);
        let others = [row(0.0), row(1.0), row(3.0), row(4.0)];
        let at = beside(size(226.0, 20.0), row(2.0), APART, SCREEN, &others);
        assert_eq!(at, point(468.0, 180.0));
        // Where a sheet is there too, over the least of the two.
        let sheet = rect(100.0, 0.0, 590.0, 600.0);
        let all = [&others[..], &[sheet]].concat();
        let at = beside(size(226.0, 20.0), row(2.0), APART, SCREEN, &all);
        assert!(at.x < 700.0 || at.y < row(2.0).y, "{at:?}");
    }
}
