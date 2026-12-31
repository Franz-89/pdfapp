//! Where the letters of a line are seen, and whether something cuts them.

use pdfapp_page::{Point, Quad, Rect};

use super::Out;
use super::line::Glyph;
use crate::content::{PageContent, Show};

/// Of a letter whose shape is not known: how far it goes over its base line and under it, where the
/// size is 1.
const OVER: f64 = 0.75;
const UNDER: f64 = 0.2;

/// The box around what is seen of a letter that starts at a point of the page as it is written, shown
/// as in `show` but for its scale. `None` for a space.
pub fn around(
    page: &PageContent,
    show: &Show,
    glyph: &Glyph,
    (at, scale): (Point, f64),
    out: &Out,
) -> Option<Rect> {
    let font = page.font(show);
    let (outline, width, em) = match glyph {
        Glyph::Own(letter) => {
            let letter = &page.letters[*letter as usize];
            let is_blank = letter.characters.as_deref();
            if is_blank.is_some_and(|characters| characters.trim().is_empty()) {
                return None;
            }
            (font.outline(letter.code), letter.width, 1.0)
        }
        Glyph::Same(code) => (font.outline(*code), font.glyph(*code).width, 1.0),
        Glyph::Similar(id, glyph, _) => {
            let fonts = out.shared.fonts;
            let outline = fonts.outline(*id, *glyph).clone();
            (Some(outline), fonts.advance(*id, *glyph), font.em)
        }
    };
    let sides = match outline {
        Some(outline) => outline.bounds()?,
        None if font.is_vertical => Rect::new(-0.5, 0.0, 0.5, 1.0),
        None => Rect::new(0.0, -OVER * font.em, width, UNDER * font.em),
    };
    let state = &show.state;
    let size = state.size * scale * em;
    let to_page = show
        .to_page()
        .after(size * state.stretch, -size, Point::default());
    let origin = Point::new(to_page.e, to_page.f);
    let corners = Quad::from(sides)
        .0
        .map(|corner| to_page.apply(corner) - origin + at);
    Rect::around(corners)
}

/// How far out of a box another one goes, in points. Less than 0 when it is inside.
pub fn beyond(sides: Rect, of: Rect) -> f64 {
    let out = [
        of.left - sides.left,
        sides.right - of.right,
        of.top - sides.top,
        sides.bottom - of.bottom,
    ];
    out.into_iter().fold(f64::NEG_INFINITY, f64::max)
}

/// Whether two boxes have something in common.
pub fn meet(a: Rect, b: Rect) -> bool {
    a.left.max(b.left) < a.right.min(b.right) && a.top.max(b.top) < a.bottom.min(b.bottom)
}
