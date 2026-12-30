//! A highlight that follows the lines of text of a page.

use pdfapp_core::{PageText, TextLine};
use pdfapp_page::{Point, Quad};

/// A place in the text of a page: before the character with this number, in this line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    line: usize,
    character: usize,
}

/// The corners in the order of the text: where the line starts above, where it ends above, and the
/// two below.
fn corners(quad: &Quad) -> [Point; 4] {
    quad.0
}

/// How far along a line a point is, from 0 at its start to 1 at its end, and how far across it,
/// from 0 above to 1 below.
fn inside(quad: &Quad, at: Point) -> (f64, f64) {
    let [start, end, _, below] = corners(quad);
    let part = |direction: Point| {
        let square = direction.dot(direction);
        if square > 0.0 {
            (at - start).dot(direction) / square
        } else {
            0.0
        }
    };
    (part(end - start), part(below - start))
}

/// How far a point is from a line of text, in points.
fn distance(line: &TextLine, at: Point) -> f64 {
    let [start, end, _, below] = corners(&line.quad);
    let (along, across) = inside(&line.quad, at);
    let nearest =
        start + (end - start) * along.clamp(0.0, 1.0) + (below - start) * across.clamp(0.0, 1.0);
    (at - nearest).length()
}

fn nearest(text: &PageText, at: Point) -> Option<(Place, f64)> {
    let lines = text.lines.iter().enumerate();
    let (number, line, far) = lines
        .filter(|(_, line)| !line.chars.is_empty())
        .map(|(number, line)| (number, line, distance(line, at)))
        .min_by(|one, other| one.2.total_cmp(&other.2))?;
    let along = inside(&line.quad, at).0;
    // Before the first character whose middle is after the point.
    let middle = |quad: &Quad| {
        let [a, b, c, d] = quad.0;
        inside(&line.quad, (a + b + c + d) * 0.25).0
    };
    let character = line.chars.iter().take_while(|quad| middle(quad) < along);
    let place = Place {
        line: number,
        character: character.count(),
    };
    Some((place, far))
}

/// Whether a drag from here follows the text, and does not draw a rectangle.
pub(crate) fn starts_on_text(text: &PageText, at: Point, reach: f64) -> bool {
    nearest(text, at).is_some_and(|(_, far)| far <= reach)
}

/// The parts of the lines between two points, in the order of the text of the page: one quad for
/// each line, as high as the line.
pub(crate) fn between(text: &PageText, from: Point, to: Point) -> Vec<Quad> {
    let (Some((from, _)), Some((to, _))) = (nearest(text, from), nearest(text, to)) else {
        return Vec::new();
    };
    let (first, last) = (from.min(to), from.max(to));
    let mut parts = Vec::new();
    let touched = text.lines.iter().enumerate().take(last.line + 1);
    for (number, line) in touched.skip(first.line) {
        let start = if number == first.line {
            first.character
        } else {
            0
        };
        let end = if number == last.line {
            last.character
        } else {
            line.chars.len()
        };
        let Some(some) = line.chars.get(start..end).filter(|some| !some.is_empty()) else {
            continue;
        };
        // A space at an end, as where a line goes on below, is not worth a mark.
        let is_space = |place: usize| line.text.chars().nth(place).is_none_or(char::is_whitespace);
        if (start..end).all(is_space) {
            continue;
        }
        let along = some
            .iter()
            .flat_map(|quad| quad.0)
            .map(|corner| inside(&line.quad, corner).0);
        let (left, right) = along.fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), at| {
            (least.min(at), most.max(at))
        });
        let [start, end, _, below] = corners(&line.quad);
        let (along, down) = (end - start, below - start);
        let (one, two) = (start + along * left, start + along * right);
        parts.push(Quad([one, two, two + down, one + down]));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_page::Rect;

    /// Letters of 10 by 10 points.
    fn line(text: &str, left: f64, top: f64) -> TextLine {
        let letter = |i: usize| {
            let x = left + i as f64 * 10.0;
            Quad::from(Rect::new(x, top, x + 10.0, top + 10.0))
        };
        let count = text.chars().count();
        TextLine {
            quad: Rect::new(left, top, left + count as f64 * 10.0, top + 10.0).into(),
            text: text.to_owned(),
            chars: (0..count).map(letter).collect(),
        }
    }

    fn page() -> PageText {
        PageText {
            lines: vec![
                line("first line ", 100.0, 100.0),
                line("second", 100.0, 120.0),
                line("third one", 100.0, 140.0),
            ],
            complete: true,
        }
    }

    fn sides(quads: &[Quad]) -> Vec<(f64, f64, f64)> {
        let one = |quad: &Quad| (quad.0[0].x, quad.0[1].x, quad.0[0].y);
        quads.iter().map(one).collect()
    }

    #[test]
    fn a_drag_takes_the_letters_between_its_ends() {
        let text = page();
        let from = Point::new(129.0, 105.0);
        let some = between(&text, from, Point::new(156.0, 107.0));
        assert_eq!(sides(&some), [(130.0, 160.0, 100.0)]);
        // The other way it is the same.
        assert_eq!(between(&text, Point::new(156.0, 107.0), from), some);
        // Over many lines, those between are whole.
        let many = between(&text, from, Point::new(121.0, 148.0));
        assert_eq!(
            sides(&many),
            [
                (130.0, 210.0, 100.0),
                (100.0, 160.0, 120.0),
                (100.0, 120.0, 140.0)
            ]
        );
        assert!(between(&text, from, from).is_empty());
        // Only the space at the end.
        let space = between(&text, Point::new(201.0, 105.0), Point::new(300.0, 105.0));
        assert!(space.is_empty());
    }

    #[test]
    fn where_there_is_no_text_it_does_not_start() {
        let text = page();
        assert!(starts_on_text(&text, Point::new(150.0, 112.0), 3.0));
        assert!(!starts_on_text(&text, Point::new(150.0, 300.0), 3.0));
        let nothing = PageText {
            lines: Vec::new(),
            complete: true,
        };
        assert!(!starts_on_text(&nothing, Point::new(0.0, 0.0), 3.0));
        assert!(between(&nothing, Point::default(), Point::default()).is_empty());
    }

    #[test]
    fn text_that_goes_up_the_page() {
        // From below to above, as on a page scanned on its side.
        let up = |x: f64, y: f64| Point::new(100.0 + y, 300.0 - x);
        let turned = |quad: &Quad| Quad(quad.0.map(|p| up(p.x, p.y)));
        let flat = line("up the page", 0.0, 0.0);
        let text = PageText {
            lines: vec![TextLine {
                quad: turned(&flat.quad),
                text: flat.text.clone(),
                chars: flat.chars.iter().map(turned).collect(),
            }],
            complete: true,
        };
        let part = between(&text, up(1.0, 5.0), up(22.0, 3.0));
        assert_eq!(part.len(), 1);
        assert_eq!(
            part[0].0,
            [up(0.0, 0.0), up(20.0, 0.0), up(20.0, 10.0), up(0.0, 10.0)]
        );
    }
}
