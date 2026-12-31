//! What PDFium shows of a page before and after a change, and what is wrong with it.

use std::collections::HashSet;

use pdfapp_core::InputFile;
use pdfapp_engine::changes::letters;
use pdfapp_engine::content::PageContent;
use pdfapp_engine::content::lines::Line;
use pdfapp_engine::open;
use pdfapp_page::{Color, Fonts, Matrix, Piece, Point, Rect, Surprise, To};
use pdfium_render::prelude::{PdfDocument, PdfPageTextRenderMode, PdfRenderConfig, Pdfium};

use crate::read::{self, Reading};

/// Pixels in a point.
pub const SCALE: f64 = 2.0;

/// In a word, and with its numbers.
pub type Wrong = (&'static str, String);

/// A page as PDFium shows it.
#[derive(Clone)]
pub struct Shown {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub letters: Vec<Letter>,
    /// In the order in which it is read, with the spaces that PDFium adds.
    pub text: String,
}

#[derive(Clone)]
pub struct Letter {
    pub c: char,
    /// On the page as it is seen, in points.
    pub at: Point,
    /// Of what is seen of it: of its edge when it has only that.
    pub color: Color,
    /// Around its ink, on the page as it is seen.
    pub around: Rect,
}

pub fn shown(
    library: &Pdfium,
    input: &InputFile,
    page: u32,
    to_view: pdfapp_page::Matrix,
) -> Option<Shown> {
    let document: PdfDocument = open::pdfium(library, input).ok()?;
    let page = document.pages().get(page as _).ok()?;
    let width = (f64::from(page.width().value) * SCALE).round() as i32;
    let config = PdfRenderConfig::new()
        .set_target_width(width.clamp(1, 4000))
        .render_form_data(false);
    let bitmap = page.render_with_config(&config).ok()?;
    let text = page.text().ok()?;
    let chars = text.chars();
    let letters = chars
        .iter()
        .filter(|one| !one.is_generated().unwrap_or(true));
    let letters = letters.filter_map(|one| {
        let (x, y) = one.origin().ok()?;
        let is_edge = one.render_mode().is_ok_and(|mode| {
            use PdfPageTextRenderMode::{StrokedUnfilled, StrokedUnfilledClipping};
            matches!(mode, StrokedUnfilled | StrokedUnfilledClipping)
        });
        let color = if is_edge {
            one.stroke_color()
        } else {
            one.fill_color()
        };
        let color = color.ok()?;
        let ink = one.tight_bounds().ok()?;
        let corners = [(ink.left(), ink.top()), (ink.right(), ink.bottom())];
        let corners = corners.map(|(x, y)| Point::new(x.value.into(), y.value.into()));
        Some(Letter {
            // PDFium's mark for a hyphen, when it takes it for the end of a line.
            c: one
                .unicode_char()
                .map_or('\u{fffd}', |c| if c == '\u{2}' { '-' } else { c }),
            at: to_view.apply(Point::new(x.value.into(), y.value.into())),
            color: Color(color.red(), color.green(), color.blue()),
            around: Rect::around(corners.map(|corner| to_view.apply(corner)))?,
        })
    });
    Some(Shown {
        width: bitmap.width() as usize,
        height: bitmap.height() as usize,
        letters: letters.collect(),
        text: text.all(),
        pixels: bitmap.as_rgba_bytes(),
    })
}

/// How many boxes have hardly any of these pixels. `size` is that of the page.
pub fn letters_without_ink(
    boxes: &[Area],
    inked: &HashSet<usize>,
    (width, height): (usize, usize),
) -> usize {
    let is_empty = |area: &&Area| {
        let side = |value: f64, most: usize| (value.max(0.0) as usize).min(most - 1);
        let (left, right) = (side(area[0], width), side(area[2], width));
        let (top, bottom) = (side(area[1], height), side(area[3], height));
        let pixels = (top..=bottom).flat_map(|y| (left..=right).map(move |x| y * width + x));
        let found = pixels.filter(|pixel| inked.contains(pixel)).count();
        // The thinnest letters fill a tenth of their box.
        found * 12 < (right - left + 1) * (bottom - top + 1)
    };
    boxes.iter().filter(is_empty).count()
}

/// Boxes in pixels: left, top, right, bottom.
pub type Area = [f64; 4];

pub fn around(corners: &[Point], room: f64) -> Area {
    let side = |f: fn(f64, f64) -> f64, of: fn(&Point) -> f64| {
        corners.iter().map(of).reduce(f).unwrap_or(0.0) * SCALE
    };
    [
        side(f64::min, |p| p.x) - room,
        side(f64::min, |p| p.y) - room,
        side(f64::max, |p| p.x) + room,
        side(f64::max, |p| p.y) + room,
    ]
}

impl Shown {
    /// The pixels that are not as in another picture, by their number.
    pub fn changes<'a>(&'a self, other: &'a Shown) -> impl Iterator<Item = usize> + 'a {
        let pairs = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.pixels.as_chunks::<4>().0);
        let changed = pairs
            .enumerate()
            .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 8));
        changed.map(|(index, _)| index)
    }

    /// How many times a letter is in a place, with a color if it matters.
    fn count(&self, c: char, at: Point, most: f64, color: Option<Color>) -> usize {
        let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
        let is_it = |one: &&Letter| {
            let is_color = color.is_none_or(|color| {
                let (one, color) = (one.color, color);
                near(one.0, color.0) && near(one.1, color.1) && near(one.2, color.2)
            });
            one.c == c && (one.at - at).length() < most && is_color
        };
        self.letters.iter().filter(is_it).count()
    }

    pub fn is_in(&self, area: &Area, pixel: usize) -> bool {
        let (x, y) = (pixel % self.width, pixel / self.width);
        let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
        (area[0]..=area[2]).contains(&x) && (area[1]..=area[3]).contains(&y)
    }
}

pub struct Trial<'a> {
    pub library: &'a Pdfium,
    pub input: &'a InputFile,
    pub piece: &'a Piece,
    pub content: &'a PageContent,
    pub line: &'a Line,
    pub before: &'a Shown,
    /// Of the letters of the line, on the page as it is seen.
    pub starts: Vec<Point>,
    pub to_view: pdfapp_page::Matrix,
}

impl Trial<'_> {
    /// A letter of the line that PDFium gives in another way, as one of a ligature.
    fn is_ligature(&self, c: char) -> bool {
        let is_known = self.before.letters.iter().any(|one| one.c == c);
        !is_known && self.line.text.contains(c)
    }

    /// What is wrong with a page after a change, or else where it can be another one.
    pub fn wrong(&self, to: &To, after: &Shown, without: &Shown) -> Result<Vec<Area>, Wrong> {
        if (after.width, after.height) != (self.before.width, self.before.height) {
            return Err(("another size of the page", String::new()));
        }
        let old = around(&self.piece.quad.0, 6.0);
        // Where the line was in ink, which can go out of its box.
        let ink: HashSet<usize> = self.before.changes(without).collect();
        let stray = |areas: &[Area]| {
            let changes = after.changes(self.before);
            let outside = changes.filter(|&at| !areas.iter().any(|area| after.is_in(area, at)));
            outside.filter(|at| !ink.contains(at)).count()
        };
        let line = self.piece.line().expect("only lines are tried");
        let far = |a: Point, b: Point| (a - b).length();
        // PDFium cuts the widths of some fonts, and what is after them drifts.
        let is_of_line = |letter: &&Letter| {
            self.starts
                .iter()
                .any(|&start| far(start, letter.at) < 0.45)
        };
        let find = |c: char, at: Point, most: f64| {
            let mut all = after.letters.iter();
            all.find(|one| one.c == c && far(one.at, at) < most)
        };
        // The other letters are where they were, but for the widths that PDFium cuts.
        let others = self.before.letters.iter().filter(|one| !is_of_line(one));
        // It leaves out a space, or a copy, that is under another letter.
        let others = others.filter(|one| !one.c.is_whitespace());
        let mut lost = others
            .clone()
            .filter(|one| find(one.c, one.at, 0.5).is_none());
        if let Some(first) = lost.next() {
            let (more, at) = (lost.count(), first.at);
            let what = format!("{:?} at {:.1} {:.1} and {more} more", first.c, at.x, at.y);
            return Err(("other letters are lost", what));
        }
        let drifted = others
            .filter(|one| find(one.c, one.at, 0.06).is_none())
            .count();
        let has_letters = line.text.chars().any(|c| !c.is_whitespace());
        if has_letters && !self.before.letters.iter().any(|one| is_of_line(&one)) {
            return Err(("PDFium has no letter there", String::new()));
        }
        let change = match to {
            To::Gone => {
                let here = |all: &Shown| all.letters.iter().filter(is_of_line).count();
                let gone = self.before.letters.iter().filter(is_of_line);
                let left = gone
                    .filter(|one| find(one.c, one.at, 0.1).is_some())
                    .count();
                if left > 0 {
                    // Another line can be in the same place.
                    let what = format!("{left} of {}", here(self.before));
                    return Err(("letters are left", what));
                }
                let stray = stray(&[old]);
                if stray > 0 {
                    let what = format!("{stray}, drifted {drifted}");
                    return Err(("pixels change elsewhere", what));
                }
                let count = here(self.before);
                if after.letters.len() + count > self.before.letters.len() {
                    let what = format!(
                        "{} + {count} > {}",
                        after.letters.len(),
                        self.before.letters.len()
                    );
                    return Err(("there are more letters", what));
                }
                if read::compare(&self.before.text, &after.text, &line.text, to) == Reading::Wrong {
                    return Err((
                        "PDFium reads another text",
                        read::difference(&self.before.text, &after.text),
                    ));
                }
                return Ok(vec![old]);
            }
            To::Line(change) => change,
            To::Picture(_) => return Ok(Vec::new()),
        };
        let nowhere = || ("no place", String::new());
        let spot = self.piece.spot(Some(to), None).ok_or_else(nowhere)?;
        let mut new = vec![around(&spot.quad.0, 6.0 * change.scale)];
        // Its ink can go out of its box, there as here.
        let at = |&pixel: &usize| {
            let (x, y) = (pixel % self.before.width, pixel / self.before.width);
            Point::new(x as f64 / SCALE, y as f64 / SCALE)
        };
        let to_page = self.piece.to_page(to).ok_or_else(nowhere)?;
        let inked: Vec<Point> = ink.iter().map(at).map(|p| to_page.apply(p)).collect();
        if !inked.is_empty() {
            new.push(around(&inked, 4.0));
        }
        if let Some(text) = &change.text {
            let letters = letters::of(self.content, self.line, false);
            let letters = letters.map_err(|_| nowhere())?.letters;
            let written = letters.rewrite(text, &Fonts::new());
            let turn = Matrix::rotation(line.angle);
            let placed = written.letters.iter().filter(|one| !one.text.is_empty());
            let mut missing = Vec::new();
            for one in placed.clone() {
                let at = line.start + turn.apply(one.at);
                let c = text[one.text.clone()].chars().next().unwrap_or(' ');
                let is_there = c.is_whitespace() || find(c, at, 0.5).is_some();
                if !is_there && !self.is_ligature(c) {
                    missing.push(c);
                }
            }
            if !missing.is_empty() {
                let count = placed.count();
                let what = format!("{} of {count}, {:?}", missing.len(), missing[0]);
                return Err(("letters are missing", what));
            }
            let end = line.start + turn.apply(Point::new(written.width, 0.0));
            let across = turn.apply(Point::new(0.0, line.size));
            let corners = [
                line.start - across,
                line.start + across,
                end - across,
                end + across,
            ];
            new = vec![around(&corners, 6.0)];
        } else {
            let letters = self.before.letters.iter().filter(is_of_line);
            let letters = letters.filter(|one| !one.c.is_whitespace());
            let most = 0.5 * change.scale.max(1.0);
            // Some letters are drawn twice in the same place, to be bolder.
            let missing = letters.clone().filter(|one| {
                after.count(one.c, to_page.apply(one.at), most, None)
                    < self.before.count(one.c, one.at, 0.1, None)
            });
            let missing: Vec<&Letter> = missing.collect();
            let all = letters.clone().count();
            if let Some(first) = missing.first() {
                let at = to_page.apply(first.at);
                let same = after.letters.iter().filter(|one| one.c == first.c);
                let away = same
                    .map(|one| far(one.at, at))
                    .fold(f64::INFINITY, f64::min);
                let count = missing.len();
                let what = format!("{count} of {all}, {:?} is {away:.2} away", first.c);
                return Err(("letters out of place", what));
            }
            if let Some(color) = change.color {
                // A shadow keeps its color.
                let other = letters.filter(|one| {
                    let same = self.before.count(one.c, one.at, 0.1, Some(one.color));
                    let new = after.count(one.c, one.at, 0.5, Some(color));
                    let kept = after.count(one.c, one.at, 0.5, Some(one.color));
                    new < same && !(kept == same && new > 0)
                });
                let other = other.count();
                if other > 0 {
                    return Err(("another color", format!("{other} of {all}")));
                }
            }
        }
        new.push(old);
        let stray = stray(&new);
        if stray > 0 {
            return Err((
                "pixels change elsewhere",
                format!("{stray}, drifted {drifted}"),
            ));
        }
        // As much ink as before, or something hides it.
        let inked = after.changes(without).count() as f64;
        let expected = ink.len() as f64 * change.scale * change.scale;
        let is_off = |area: &Area| {
            area[0] < 0.0
                || area[1] < 0.0
                || area[2] > after.width as f64
                || area[3] > after.height as f64
        };
        if change.text.is_none() && inked < 0.85 * expected - 20.0 {
            let what = if new.iter().any(is_off) {
                "less ink, near the edge"
            } else {
                "less ink"
            };
            return Err((what, format!("{inked} of {expected:.0}")));
        }
        if self.have_ink(after, without) == Some(false) {
            return Err(("a letter has no ink", String::new()));
        }
        match read::compare(&self.before.text, &after.text, &line.text, to) {
            Reading::Right | Reading::Unknown => {}
            Reading::OtherSpaces => {
                return Err((
                    "PDFium reads other spaces",
                    read::difference(&self.before.text, &after.text),
                ));
            }
            // It sorts the letters that are over each other, and leaves out those off the page.
            Reading::Wrong if self.is_mixed(after) => {}
            Reading::Wrong => {
                return Err((
                    "PDFium reads another text",
                    read::difference(&self.before.text, &after.text),
                ));
            }
        }
        if change.text.is_none() && after.letters.len() > self.before.letters.len() {
            let what = format!("{} > {}", after.letters.len(), self.before.letters.len());
            return Err(("there are more letters", what));
        }
        Ok(new)
    }

    /// The boxes in pixels of the letters of the line on a page, but for spaces.
    pub fn boxes(&self, page: &Shown) -> Vec<Area> {
        let same = |a: &Letter, b: &Letter| a.c == b.c && (a.at - b.at).length() < 0.06;
        let others = self.before.letters.iter();
        let others =
            others.filter(|one| !self.starts.iter().any(|&at| (at - one.at).length() < 0.45));
        let others: Vec<&Letter> = others.collect();
        let letters = page.letters.iter().filter(|one| !one.c.is_whitespace());
        let own = letters.filter(|one| !others.iter().any(|other| same(one, other)));
        let own = own.map(|one| one.around);
        own.map(|a| [a.left, a.top, a.right, a.bottom].map(|side| side * SCALE))
            .collect()
    }

    /// Whether each letter has its ink on the page, when each had it before.
    pub fn have_ink(&self, after: &Shown, without: &Shown) -> Option<bool> {
        let size = (after.width, after.height);
        let before = self.before.changes(without).collect();
        if letters_without_ink(&self.boxes(self.before), &before, size) > 0 || self.is_mixed(after)
        {
            return None;
        }
        let now = after.changes(without).collect();
        Some(letters_without_ink(&self.boxes(after), &now, size) == 0)
    }

    /// Whether the line is over other letters where it was not, or goes off the page.
    pub fn is_mixed(&self, after: &Shown) -> bool {
        let (is_over, is_off) = self.goes(after);
        is_over || is_off
    }

    fn goes(&self, after: &Shown) -> (bool, bool) {
        let said = |one: &&Letter| !one.c.is_whitespace();
        let is_of_line =
            |one: &&Letter| self.starts.iter().any(|&at| (at - one.at).length() < 0.45);
        let same = |a: &Letter, b: &Letter| a.c == b.c && (a.at - b.at).length() < 0.06;
        let old: Vec<&Letter> = self
            .before
            .letters
            .iter()
            .filter(said)
            .filter(is_of_line)
            .collect();
        let others = self
            .before
            .letters
            .iter()
            .filter(said)
            .filter(|one| !is_of_line(one));
        let others: Vec<&Letter> = others.collect();
        let new = after.letters.iter().filter(said);
        let new: Vec<&Letter> = new
            .filter(|one| !others.iter().any(|other| same(one, other)))
            .collect();
        let meet = |a: &Letter, b: &Letter| {
            let (a, b) = (a.around, b.around.grown(-0.5));
            a.left.max(b.left) < a.right.min(b.right) && a.top.max(b.top) < a.bottom.min(b.bottom)
        };
        let touches = |all: &[&Letter], other: &Letter| all.iter().any(|one| meet(one, other));
        let is_over = others
            .iter()
            .any(|other| touches(&new, other) && !touches(&old, other));
        let (width, height) = (after.width as f64 / SCALE, after.height as f64 / SCALE);
        let out = |all: &[&Letter]| {
            let beyond = all.iter().map(|one| one.around).map(|a| {
                let sides = [-a.left, -a.top, a.right - width, a.bottom - height];
                sides.into_iter().fold(0.0, f64::max)
            });
            beyond.fold(0.0, f64::max)
        };
        let is_off = out(&new) > out(&old) + 0.5;
        (is_over, is_off)
    }

    /// What was foreseen of a change that is right, and what PDFium shows of it: over other letters, off the
    /// page, or hidden.
    pub fn foreseen(
        &self,
        to: &To,
        told: &[Surprise],
        after: &Shown,
        without: &Shown,
    ) -> Vec<String> {
        let (is_over, is_off) = self.goes(after);
        let ink = |page: &Shown| page.changes(without).count() as f64;
        let scale = match to {
            To::Line(change) => change.scale,
            _ => 1.0,
        };
        let least = 0.7 * ink(self.before) * scale * scale - 20.0;
        let is_same_text = matches!(to, To::Line(change) if change.text.is_none());
        let is_less = is_same_text && ink(after) < least;
        let has = |what: &[Surprise]| what.iter().any(|one| told.contains(one));
        let over = [Surprise::OverNeighbor];
        let hidden = [Surprise::Cut, Surprise::OffPage, Surprise::OverNeighbor];
        let mut all = Vec::new();
        for (what, told, seen) in [
            ("over another letter", has(&over), is_over),
            ("off the page", has(&[Surprise::OffPage]), is_off),
            ("less ink", has(&hidden), is_less),
        ] {
            let said = match (told, seen) {
                (true, true) => "told and seen",
                (false, true) => "NOT TOLD",
                (false, false) => "neither",
                // An image, or a shape, can be there.
                (true, false) if what == "less ink" => "neither",
                (true, false) => "told and not seen",
            };
            all.push(format!("foresee, {what}: {said}"));
        }
        all
    }
}
