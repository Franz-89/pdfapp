//! A highlight that follows the lines of text of a page.

use pdfapp_core::{PageText, TextLine};
use pdfapp_page::{Point, Quad};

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

/// The line nearest to a point, and how far it is.
fn nearest(text: &PageText, at: Point) -> Option<(usize, f64)> {
    let lines = text.lines.iter().enumerate();
    lines
        .filter(|(_, line)| !line.chars.is_empty())
        .map(|(number, line)| (number, distance(line, at)))
        .min_by(|one, other| one.1.total_cmp(&other.1))
}

/// Whether a drag from here follows the text, and does not draw a rectangle.
pub(crate) fn starts_on_text(text: &PageText, at: Point, reach: f64) -> bool {
    nearest(text, at).is_some_and(|(_, far)| far <= reach)
}

/// A letter of a script that is written from right to left.
fn is_leftward(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Whether most letters are of a script that goes from right to left, or `None` without letters.
/// The order in which a file gives them does not tell: it can be that of reading or that of the
/// sheet.
fn reads_leftward<'a>(lines: impl IntoIterator<Item = &'a TextLine>) -> Option<bool> {
    let mut balance = 0_i64;
    let mut has_letters = false;
    let letters = lines.into_iter().flat_map(|line| line.text.chars());
    for c in letters.filter(|c| c.is_alphabetic()) {
        has_letters = true;
        balance += if is_leftward(c) { 1 } else { -1 };
    }
    has_letters.then_some(balance > 0)
}

/// The parts of the lines between two points, in the order of the text of the page: one quad for
/// each line, as high as the line.
///
/// A letter is taken for where it is on the sheet, and not for its place in the text: in a line that
/// goes from right to left, or both ways, the two orders are not the same. Over many lines the first
/// one is taken from its point to where it ends for a reader, and the last from where it starts.
pub(crate) fn between(text: &PageText, from: Point, to: Point) -> Vec<Quad> {
    let (Some((from_line, _)), Some((to_line, _))) = (nearest(text, from), nearest(text, to))
    else {
        return Vec::new();
    };
    let ((first, from), (last, to)) = if from_line <= to_line {
        ((from_line, from), (to_line, to))
    } else {
        ((to_line, to), (from_line, from))
    };
    let touched = &text.lines[first..=last];
    // A line of numbers goes as those around it.
    let usual = reads_leftward(touched).unwrap_or(false);
    let mut parts = Vec::new();
    for (number, line) in (first..).zip(touched) {
        let place = |point: Point| inside(&line.quad, point).0;
        let everything = (f64::NEG_INFINITY, f64::INFINITY);
        let (least, most) = if first == last {
            let (one, other) = (place(from), place(to));
            (one.min(other), one.max(other))
        } else {
            let is_leftward = reads_leftward([line]).unwrap_or(usual);
            // What is on one side of a point: what is read after it, or before it.
            let after = |point, is_leftward: bool| {
                if is_leftward {
                    (everything.0, place(point))
                } else {
                    (place(point), everything.1)
                }
            };
            if number == first {
                after(from, is_leftward)
            } else if number == last {
                after(to, !is_leftward)
            } else {
                everything
            }
        };
        let middle = |quad: &Quad| {
            let [a, b, c, d] = quad.0;
            place((a + b + c + d) * 0.25)
        };
        let letters = line.text.chars().zip(&line.chars);
        let some: Vec<_> = letters
            .filter(|(_, quad)| (least..most).contains(&middle(quad)))
            .collect();
        // A space at an end, as where a line goes on below, is not worth a mark.
        if some.iter().all(|(c, _)| c.is_whitespace()) {
            continue;
        }
        let along = some.iter().flat_map(|(_, quad)| quad.0).map(place);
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

    /// The letters in the order of reading, each at its place counted from the left.
    fn placed(letters: &[(&str, &[usize])], top: f64) -> TextLine {
        let text: String = letters.iter().map(|(text, _)| *text).collect();
        let places = letters.iter().flat_map(|(_, places)| places.iter());
        let count = text.chars().count();
        let flat = line(&text, 100.0, top);
        let chars: Vec<Quad> = places.map(|&place| flat.chars[place]).collect();
        assert_eq!(chars.len(), count);
        TextLine { chars, ..flat }
    }

    /// Both ways of the drag.
    fn dragged(text: &PageText, from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64, f64)> {
        let (from, to) = (Point::new(from.0, from.1), Point::new(to.0, to.1));
        let some = between(text, from, to);
        assert_eq!(between(text, to, from), some);
        sides(&some)
    }

    #[test]
    fn a_line_from_right_to_left() {
        let leftward = |text: &str, top| {
            let count = text.chars().count();
            let places: Vec<usize> = (0..count).rev().collect();
            placed(&[(text, &places)], top)
        };
        let text = PageText {
            lines: vec![
                leftward("مرحبا بكم", 100.0),
                leftward("في هذا", 120.0),
                leftward("12345", 140.0),
                leftward("المكان", 160.0),
            ],
            complete: true,
        };
        assert_eq!(
            dragged(&text, (129.0, 105.0), (156.0, 107.0)),
            [(130.0, 160.0, 100.0)]
        );
        // From the beginning of a line, that is at its right.
        assert_eq!(
            dragged(&text, (300.0, 105.0), (171.0, 105.0)),
            [(170.0, 190.0, 100.0)]
        );
        // Over many lines, the first goes on to its left and the last starts at its right.
        assert_eq!(
            dragged(&text, (129.0, 105.0), (121.0, 168.0)),
            [
                (100.0, 130.0, 100.0),
                (100.0, 160.0, 120.0),
                (100.0, 150.0, 140.0),
                (120.0, 160.0, 160.0)
            ]
        );
        // One of numbers goes as the others.
        assert_eq!(
            dragged(&text, (131.0, 145.0), (131.0, 168.0)),
            [(100.0, 130.0, 140.0), (130.0, 160.0, 160.0)]
        );
    }

    #[test]
    fn a_line_that_goes_both_ways() {
        // On the sheet: "PDF" and a space at the left, then the words, that are read before it.
        let mixed = placed(
            &[
                ("ملف جديد ", &[12, 11, 10, 9, 8, 7, 6, 5, 4]),
                ("PDFs", &[0, 1, 2, 3]),
            ],
            100.0,
        );
        let text = PageText {
            lines: vec![mixed, line("page 2 of 3", 100.0, 120.0)],
            complete: true,
        };
        assert_eq!(
            dragged(&text, (119.0, 105.0), (171.0, 105.0)),
            [(120.0, 170.0, 100.0)],
            "across the change of way, only what is between"
        );
        assert_eq!(
            dragged(&text, (101.0, 105.0), (121.0, 105.0)),
            [(100.0, 120.0, 100.0)]
        );
        // Each line goes on as most of its letters.
        assert_eq!(
            dragged(&text, (171.0, 105.0), (139.0, 125.0)),
            [(100.0, 170.0, 100.0), (100.0, 140.0, 120.0)]
        );
    }

    #[test]
    fn letters_given_as_they_are_on_the_sheet() {
        // Some files have the letters of a line from right to left in the order of the sheet.
        let given = PageText {
            lines: vec![line("ابحرم", 100.0, 100.0), line("مكب", 100.0, 120.0)],
            complete: true,
        };
        assert_eq!(
            dragged(&given, (121.0, 105.0), (119.0, 125.0)),
            [(100.0, 120.0, 100.0), (120.0, 130.0, 120.0)]
        );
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
