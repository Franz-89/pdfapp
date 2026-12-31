//! The parts of a window to draw again, when they are many.

use super::Rect;

fn area(of: &Rect) -> f32 {
    of.width * of.height
}

fn around(one: &Rect, other: &Rect) -> Rect {
    let (x, y) = (one.x.min(other.x), one.y.min(other.y));
    super::rect(
        x,
        y,
        one.right().max(other.right()) - x,
        one.bottom().max(other.bottom()) - y,
    )
}

/// How much is drawn for nothing when these two are drawn as one.
fn waste(one: &Rect, other: &Rect) -> f32 {
    let both = one.intersect(other);
    let both = if both.is_empty() { 0.0 } else { area(&both) };
    area(&around(one, other)) - (area(one) + area(other) - both)
}

/// At most so many, which cover all of these. Each is drawn by itself, from the background up: those that
/// lie one on the other, or nearly, are drawn as one, and then those that are the nearest.
pub fn joined(mut parts: Vec<Rect>, most: usize) -> Vec<Rect> {
    /// Every pair is looked at, so not of too many.
    const SOME: usize = 48;
    /// Of what two parts cover, what may be drawn for nothing instead of drawing twice.
    const LITTLE: f32 = 0.1;
    if parts.iter().all(Rect::is_empty) {
        // Not none at all: for who draws that is everything.
        parts.truncate(1);
        return parts;
    }
    parts.retain(|part| !part.is_empty());
    if parts.len() > SOME {
        // They come in the order of what is drawn, and those beside each other are mostly near.
        let many = parts.len().div_ceil(SOME);
        let groups = parts.chunks(many);
        let one = |group: &[Rect]| {
            group
                .iter()
                .copied()
                .reduce(|one, next| around(&one, &next))
        };
        parts = groups.filter_map(one).collect();
    }
    loop {
        // Those that are worth it by themselves come first, and then those with the least waste.
        let mut best: Option<((bool, f32), usize, usize)> = None;
        for (index, one) in parts.iter().enumerate() {
            for (after, other) in parts[index + 1..].iter().enumerate() {
                let waste = waste(one, other);
                let cost = (waste > LITTLE * area(&around(one, other)), waste);
                if best.is_none_or(|(least, ..)| cost < least) {
                    best = Some((cost, index, index + 1 + after));
                }
            }
        }
        let Some(((is_much, _), one, other)) = best else {
            return parts;
        };
        if parts.len() <= most && is_much {
            return parts;
        }
        let whole = around(&parts[one], &parts[other]);
        parts[one] = whole;
        parts.swap_remove(other);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::rect;

    fn covers(parts: &[Rect], what: &Rect) -> bool {
        parts.iter().any(|part| {
            part.x <= what.x
                && part.y <= what.y
                && part.right() >= what.right()
                && part.bottom() >= what.bottom()
        })
    }

    #[test]
    fn the_same_part_told_twice_is_drawn_once() {
        let line = rect(10.0, 20.0, 300.0, 16.0);
        assert_eq!(joined(vec![line, line, line], 8), [line]);
        assert_eq!(joined(vec![line, rect(12.0, 22.0, 5.0, 5.0)], 8), [line]);
        assert_eq!(joined(Vec::new(), 8), []);
        let nothing = rect(1.0, 1.0, 0.0, 9.0);
        assert_eq!(joined(vec![nothing, line], 8), [line]);
        assert_eq!(joined(vec![nothing, nothing], 8), [nothing]);
    }

    /// As after a letter: a line of text, the frame around it, and the caret before and after.
    #[test]
    fn many_small_parts_do_not_become_the_whole_window() {
        let mut parts = vec![rect(100.0, 100.0, 400.0, 16.0)];
        parts.extend((0..4).map(|n| rect(100.0 + n as f32 * 7.0, 98.0, 5.0, 20.0)));
        parts.extend((0..6).map(|n| rect(100.0, 100.0 + n as f32 * 3.0, 400.0, 3.0)));
        let few = joined(parts.clone(), 8);
        assert!(few.len() <= 2, "{few:?}");
        assert!(parts.iter().all(|part| covers(&few, part)));
        assert!(few.iter().map(area).sum::<f32>() < 1.5 * 400.0 * 20.0);
    }

    #[test]
    fn what_is_far_apart_stays_apart_while_there_is_room() {
        let (one, other) = (rect(0.0, 0.0, 10.0, 10.0), rect(900.0, 700.0, 10.0, 10.0));
        assert_eq!(joined(vec![one, other], 8), [one, other]);
        assert_eq!(joined(vec![one, other], 1), [rect(0.0, 0.0, 910.0, 710.0)]);
    }

    #[test]
    fn however_many_there_are_all_is_covered_and_they_are_few() {
        let mut chance = 7_u32;
        let mut next = |most: u32| {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((chance >> 8) % most) as f32
        };
        for count in [1, 9, 48, 49, 500] {
            let parts: Vec<Rect> = (0..count)
                .map(|_| rect(next(1000), next(800), 1.0 + next(60), 1.0 + next(60)))
                .collect();
            let few = joined(parts.clone(), 8);
            assert!(few.len() <= 8, "{count}: {}", few.len());
            assert!(parts.iter().all(|part| covers(&few, part)), "{count}");
        }
    }
}
