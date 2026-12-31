//! Reads a changed page again, and wants what was asked for: each letter there, once, seen and in its order,
//! and all the others as they were. What does not come out so is refused, not saved.
//!
//! It judges what was written, not how it was decided: a fault in the rest of these files ends here.

use std::collections::{HashMap, HashSet};

use pdfapp_page::{Fonts, Point, Rect};

use super::ink;
use super::line::{Added, Glyph};
use super::near::Near;
use super::way::{ROOM, own_ink};
use crate::content::lines::Line;
use crate::content::{Letter, PageContent};

/// How far a letter can be from where it must be, in points. Numbers are written with some digits only.
const FAR: f64 = 0.02;

/// A changed line, as it must come out.
pub struct Asked<'a> {
    /// The place of the change in its list.
    pub index: usize,
    pub line: &'a Line,
    /// In the order in which they are read. None for a line that is gone.
    pub letters: Vec<Added>,
    /// Where they go, though nobody sees them.
    pub unseen: Vec<Added>,
    pub is_in_order: bool,
    /// It was told that something hides a part of it.
    pub is_cut: bool,
}

/// The change that did not come out, by its place in the list, and what is wrong.
pub type Wrong = (usize, &'static str);

/// `with_images` when an image that hides a letter is a fault.
pub fn check(
    before: &PageContent,
    after: &PageContent,
    asked: &[Asked],
    with_images: bool,
    fonts: &Fonts,
) -> Result<(), Wrong> {
    let Some(first) = asked.first() else {
        return Ok(());
    };
    if !before.is_complete || !after.is_complete {
        // What was not read cannot be compared.
        let is_as_before = before.is_complete == after.is_complete;
        return is_as_before
            .then_some(())
            .ok_or((first.index, "the page grew too much"));
    }
    let mut left = others(before, after, asked).ok_or((first.index, "another letter changed"))?;
    let fills = || after.fills.iter().map(|fill| (fill.around, fill.over));
    let after_covers: Near<u32> = if with_images {
        after.covers().into_iter().collect()
    } else {
        fills().collect()
    };
    for one in asked {
        let hid = hiding(before, one.line, fonts);
        let sight = Sight {
            after,
            covers: &after_covers,
            hid: &hid.covers,
            cut: hid.cut,
        };
        let mut last = None;
        for (letter, is_seen) in one
            .letters
            .iter()
            .map(|letter| (letter, !one.is_cut))
            .chain(one.unseen.iter().map(|letter| (letter, false)))
        {
            let from = last.filter(|_| one.is_in_order && is_seen);
            let found = left.take(before, letter, from);
            let index = found.ok_or((one.index, "a letter is not where it must be"))?;
            let looks = &before.shows[letter.looks as usize];
            let place = (letter.at, letter.scale);
            let ink = ink::around(before, looks, &letter.glyph, place, fonts);
            if is_seen && !ink.is_none_or(|ink| sight.sees(index, ink)) {
                return Err((one.index, "a letter is not seen"));
            }
            last = Some(index);
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err((first.index, "there is a letter too many"))
    }
}

fn is_near(a: Point, b: Point) -> bool {
    (a - b).length() < FAR
}

/// The letters of a page that are not of the lines that did not change, by where they start.
struct Left<'a> {
    page: &'a PageContent,
    cells: HashMap<(i64, i64), Vec<u32>>,
    count: usize,
}

/// `None` when one of the letters that nobody asked to change is not as it was, in its order.
fn others<'a>(before: &PageContent, after: &'a PageContent, asked: &[Asked]) -> Option<Left<'a>> {
    let touched: HashSet<u32> = asked
        .iter()
        .flat_map(|one| one.line.all_letters())
        .collect();
    let mut same = (0..)
        .zip(&before.letters)
        .filter(|(index, _)| !touched.contains(index))
        .map(|(_, letter)| letter)
        .peekable();
    let is_same = |a: &Letter, b: &Letter| {
        let (show, other) = (before.show(a), after.show(b));
        a.code == b.code
            && a.characters == b.characters
            && is_near(a.start, b.start)
            && is_near(a.end, b.end)
            && show.is_hidden == other.is_hidden
            && show.paint().color == other.paint().color
    };
    let mut left = Left {
        page: after,
        cells: HashMap::new(),
        count: 0,
    };
    for (index, letter) in (0..).zip(&after.letters) {
        if same.next_if(|one| is_same(one, letter)).is_none() {
            left.cells
                .entry(cell(letter.start))
                .or_default()
                .push(index);
            left.count += 1;
        }
    }
    same.next().is_none().then_some(left)
}

/// Larger than what a letter can be away.
fn cell(at: Point) -> (i64, i64) {
    ((at.x * 10.0).floor() as i64, (at.y * 10.0).floor() as i64)
}

impl Left<'_> {
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Takes the first letter that is as it was asked for, after another one if it must be.
    fn take(&mut self, before: &PageContent, asked: &Added, after: Option<u32>) -> Option<u32> {
        let looks = &before.shows[asked.looks as usize];
        let font = before.font(looks);
        let says = match &asked.glyph {
            Glyph::Own(letter) => before.letters[*letter as usize].characters.clone(),
            Glyph::Same(code) => font.glyph(*code).characters,
            Glyph::Similar(_, _, text) => Some(text.as_str().into()),
        };
        // The second glyph of a character that needs two.
        let is_part = says.as_deref() == Some("");
        let size = looks.size() * asked.scale;
        let is_it = |index: &u32| {
            let letter = &self.page.letters[*index as usize];
            let is_large = (self.page.show(letter).size() - size).abs() <= 0.01 * size.abs();
            after.is_none_or(|after| *index > after)
                && is_near(letter.start, asked.at)
                && (is_part || letter.characters == says)
                && is_large
        };
        let (x, y) = cell(asked.at);
        let near = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
        let found = near.filter_map(|cell| {
            let all = self.cells.get(&cell)?;
            let index = all.iter().copied().find(is_it)?;
            Some((index, cell))
        });
        let (index, cell) = found.min()?;
        self.cells.get_mut(&cell)?.retain(|one| *one != index);
        self.count -= 1;
        Some(index)
    }
}

/// What hid a part of a line before it changed.
struct Hiding {
    covers: Vec<Rect>,
    cut: f64,
}

fn hiding(page: &PageContent, line: &Line, fonts: &Fonts) -> Hiding {
    let inks = own_ink(page, line, fonts);
    let covers = page.covers().into_iter().filter(|(cover, over)| {
        let mut inks = inks.iter();
        inks.any(|(show, ink)| *over > show.painted && ink::meet(cover.grown(-ROOM), *ink))
    });
    let cut = inks
        .iter()
        .filter_map(|(show, ink)| Some(ink::beyond(*ink, show.state.clip?)));
    Hiding {
        covers: covers.map(|(cover, _)| cover).collect(),
        cut: cut.fold(0.0, f64::max),
    }
}

struct Sight<'a> {
    after: &'a PageContent,
    covers: &'a Near<u32>,
    hid: &'a [Rect],
    cut: f64,
}

impl Sight<'_> {
    /// Whether a letter is seen on the changed page, but for what hid its line before.
    fn sees(&self, index: u32, ink: Rect) -> bool {
        let show = self.after.show(&self.after.letters[index as usize]);
        let is_cut = show
            .state
            .clip
            .is_some_and(|clip| ink::beyond(ink, clip) > self.cut + 2.0 * ROOM);
        let is_same = |a: Rect, b: Rect| {
            is_near(Point::new(a.left, a.top), Point::new(b.left, b.top))
                && is_near(Point::new(a.right, a.bottom), Point::new(b.right, b.bottom))
        };
        let mut covers = self
            .covers
            .to(ink)
            .filter(|(cover, over)| *over > show.painted && ink::meet(cover.grown(-ROOM), ink));
        let is_covered = covers.any(|(cover, _)| !self.hid.iter().any(|one| is_same(*one, *cover)));
        !show.is_hidden && !is_cut && !is_covered
    }
}
