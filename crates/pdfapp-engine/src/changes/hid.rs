//! What hid or cut a line before it changed. It is no fault that the same thing hides it as much after.

use pdfapp_page::Rect;

use super::ink;
use super::near::Near;
use super::way::ROOM;
use crate::content::Show;

/// The four sides of a box.
type Sides = [f64; 4];

pub struct Hid {
    /// How far its letters went out of their crops, on each side.
    cut: Sides,
    /// What covered some of them, and the largest part of a letter that it covered.
    covers: Vec<(Rect, f64)>,
}

impl Hid {
    /// `inks` are where its letters were seen. `covers` are the boxes over other things, each with how many of
    /// them it can hide.
    pub fn of(inks: &[(&Show, Rect)], covers: &Near<u32>) -> Hid {
        let mut hid = Hid {
            cut: [0.0; 4],
            covers: Vec::new(),
        };
        for (show, ink) in inks {
            if let Some(clip) = show.state.clip {
                for (most, out) in hid.cut.iter_mut().zip(ink::out_of(*ink, clip)) {
                    *most = most.max(out);
                }
            }
            for (cover, over) in covers.to(*ink) {
                let part = covered(*cover, *ink);
                if *over <= show.painted || part == 0.0 {
                    continue;
                }
                match hid.covers.iter_mut().find(|(one, _)| one == cover) {
                    Some((_, most)) => *most = most.max(part),
                    None => hid.covers.push((*cover, part)),
                }
            }
        }
        hid
    }

    /// Whether a crop cuts a letter more than it cut the line, by more than `room`.
    pub fn is_cut(&self, ink: Rect, clip: Option<Rect>, room: f64) -> bool {
        clip.is_some_and(|clip| {
            let out = ink::out_of(ink, clip);
            out.iter().zip(self.cut).any(|(out, cut)| *out > cut + room)
        })
    }

    /// Whether what is painted over a letter hides more of it than it hid of the line.
    pub fn is_covered(&self, ink: Rect, cover: Rect) -> bool {
        let known = self.covers.iter().find(|(one, _)| is_same(*one, cover));
        // A hundredth, for what is written with some digits only.
        covered(cover, ink) > known.map_or(0.0, |(_, most)| most + 0.01)
    }
}

/// The part of a letter that is under a box, from 0 to 1. What only brushes it covers nothing.
fn covered(cover: Rect, ink: Rect) -> f64 {
    if !ink::meet(cover.grown(-ROOM), ink) {
        return 0.0;
    }
    let part = |from: f64, to: f64, low: f64, high: f64| {
        let size = high - low;
        if size > 0.0 {
            (to.min(high) - from.max(low)) / size
        } else {
            1.0
        }
    };
    part(cover.left, cover.right, ink.left, ink.right)
        * part(cover.top, cover.bottom, ink.top, ink.bottom)
}

fn is_same(a: Rect, b: Rect) -> bool {
    let sides = |one: Rect| [one.left, one.top, one.right, one.bottom];
    let mut both = sides(a).into_iter().zip(sides(b));
    both.all(|(a, b)| (a - b).abs() < 0.02)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::tests::plain;

    #[test]
    fn a_letter_is_excused_only_as_far_as_the_line_was_hidden() {
        let page = plain("q 40 190 60 30 re W n BT /F1 12 Tf 50 200 Td (Total) Tj ET Q");
        let show = &page.shows[0];
        let letter = |left: f64, top: f64| Rect::new(left, top, left + 10.0, top + 10.0);
        let panel = Rect::new(92.0, 150.0, 140.0, 250.0);
        let covers: Near<u32> = [(panel, 9)].into_iter().collect();
        // Out of the crop by 2 on the right, and under a panel by a half.
        let hid = Hid::of(
            &[(show, letter(60.0, 200.0)), (show, letter(92.0, 200.0))],
            &covers,
        );
        let half = Hid::of(&[(show, letter(87.0, 200.0))], &covers);
        assert!(!half.is_covered(letter(86.0, 200.0), panel));
        assert!(!half.is_covered(letter(87.0, 205.0), panel));
        assert!(half.is_covered(letter(89.0, 200.0), panel));
        assert!(half.is_covered(letter(82.0, 200.0), Rect::new(80.0, 150.0, 140.0, 250.0)));
        assert!(!hid.is_covered(letter(110.0, 200.0), panel));
        let clip = show.state.clip;
        assert!(!hid.is_cut(letter(92.2, 200.0), clip, ROOM));
        assert!(hid.is_cut(letter(93.0, 200.0), clip, ROOM));
        // On the left it was whole.
        assert!(hid.is_cut(letter(38.0, 200.0), clip, ROOM));
    }
}
