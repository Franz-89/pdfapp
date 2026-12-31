//! Changes lines of text: where they are, what they say, their size, their color, whether they are
//! there.
//!
//! The operators that show a line are written again: the letters that stay keep their codes, those
//! that leave become the distance that they took, and those in a new place are shown after, each
//! reached from the one before. What follows on the page starts from where it did.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use pdfapp_core::PdfError;
use pdfapp_page::{
    Color, FontId, Fonts, LineChange, Matrix, PlacedLetter, Point, Rect, Rewritten, Source,
    Surprise, To,
};

use super::check::Asked;
use super::follow::{Moved, NewPlace};
use super::letters::{self, LineLetters};
use super::near::Near;
use super::out::Untold;
use super::picture::is_only_about;
use super::show::{self, ShowChange};
use super::way::{Judge, ROOM, Way, Ways, Written, own_ink};
use super::{Out, ink, marks, not_possible};
use crate::content::font::Code;
use crate::content::lines::Line;
use crate::content::reading::is_right_to_left;
use crate::content::{At, Letter, PageContent, Show};
use crate::edits::{missing_characters, place, wrong_way};

/// What is shown where a letter goes.
#[derive(Clone, Debug)]
pub enum Glyph {
    /// One that was there, in [`PageContent::letters`].
    Own(u32),
    /// Another one of the font of its show.
    Same(Code),
    /// Of an included font, and what it says.
    Similar(FontId, u16, String),
}

/// A letter in a new place.
#[derive(Clone, Debug)]
pub struct Added {
    pub glyph: Glyph,
    /// Where it starts on its baseline, on the page as it is written.
    pub at: Point,
    /// How many times larger it is than the letters of its show.
    pub scale: f64,
    /// `None` when it stays as it was.
    pub color: Option<Color>,
    /// The show whose looks it has.
    pub looks: u32,
    /// The show among whose letters it stands.
    pub stands: u32,
}

/// A line that changes, with the place of the change in its list.
pub type LineTo<'a> = (usize, &'a Line, &'a To);

/// Where the changes send the lines of a page. `None` for one that goes away.
pub fn places(
    page: &PageContent,
    changes: &[LineTo],
    fonts: &Fonts,
) -> Result<Vec<Option<Places>>, PdfError> {
    let covers: Near<u32> = page.covers().into_iter().collect();
    let of = |&(index, line, to): &LineTo| match to {
        To::Gone => Ok(None),
        To::Line(change) => Places::of(page, line, change, index, fonts, &covers).map(Some),
        To::Picture(_) => Err(super::refused(index, "a line is not an image")),
    };
    changes.iter().map(of).collect()
}

/// Writes all the lines of a page that change. Once for each page: two lines can share an operator.
pub fn write<'a>(
    page: &PageContent,
    changes: impl Iterator<Item = (&'a Line, Option<&'a Places>)>,
    out: &mut Out,
) -> Result<(), PdfError> {
    let mut plan = Plan::default();
    for (line, places) in changes {
        match places {
            None => plan.remove_line(page, line),
            Some(places) => plan.change(page, line, places.clone()),
        }
    }
    plan.forget_words(page, out);
    for (index, change) in &plan.shows {
        show::write(page, &page.shows[*index as usize], change, out)?;
    }
    for line in &plan.lifted {
        let line = show::lifted(page, line, out)?;
        out.draw_after(&line);
    }
    Ok(())
}

/// A person sees where they move a line. Of a new letter that is hidden nobody would know.
pub fn hidden(index: usize) -> PdfError {
    not_possible(index, "something would hide a letter")
}

/// How the lines must come out.
pub fn asked<'a>(changes: &[LineTo<'a>], places: &[Option<Places>]) -> Vec<Asked<'a>> {
    let all = changes.iter().zip(places);
    let asked = all.map(|(&(index, line, _), places)| match places {
        Some(places) => places.asked(index, line),
        None => Asked {
            index,
            line,
            letters: Vec::new(),
            unseen: Vec::new(),
            is_in_order: true,
            is_clear: true,
        },
    });
    asked.collect()
}

/// Where the lines go, for what is over them.
pub fn moved<'a>(changes: &[LineTo<'a>], places: &[Option<Places>]) -> Vec<Moved<'a>> {
    let all = changes.iter().zip(places);
    let moved = all.map(|(&(_, line, _), places)| Moved {
        line,
        to: places.as_ref().map(Places::new_place),
    });
    moved.collect()
}

/// What happens to the shows of a page.
#[derive(Default)]
struct Plan {
    /// By their number in [`PageContent::shows`].
    shows: BTreeMap<u32, ShowChange>,
    /// The marks around letters that do not say any more what they said.
    marks: BTreeSet<u32>,
    /// Those letters.
    unsaid: HashSet<u32>,
    /// The lines drawn over all the rest, where nothing cuts them.
    lifted: Vec<Vec<Added>>,
}

impl Plan {
    fn show_of(&mut self, page: &PageContent, letter: u32) -> &mut ShowChange {
        let show = page.letters[letter as usize].show;
        self.shows.entry(show).or_default()
    }

    /// The marks around a letter say something that is not true any more.
    fn unsay(&mut self, page: &PageContent, letter: u32) {
        self.unsaid.insert(letter);
        let mut mark = page.show(&page.letters[letter as usize]).mark;
        // Those around one that is known are known.
        while let Some(index) = mark.filter(|&index| self.marks.insert(index)) {
            mark = page.marks[index as usize].parent;
        }
    }

    /// Takes away the words of the marks, and asks for those of the accessibility tags.
    fn forget_words(&self, page: &PageContent, out: &mut Out) {
        if self.marks.is_empty() {
            return;
        }
        // Where nothing is shown but those letters.
        let is_blank = |letter: u32| {
            let says = page.letters[letter as usize].characters.as_deref();
            says.is_some_and(|text| text.chars().all(char::is_whitespace))
        };
        let shows = page.shows.iter().filter(|show| {
            let mut letters = show.letters.clone();
            letters.all(|letter| self.unsaid.contains(&letter) || is_blank(letter))
        });
        let places: HashSet<At> = shows.map(|show| show.at).collect();
        for &mark in &self.marks {
            let at = page.marks[mark as usize].at;
            let is_all = page.is_complete && is_only_about(page, at, &places);
            marks::forget_text(page, mark, is_all, out);
            let number = marks::number_of(page, mark);
            out.untold.push(Untold {
                run: at.run,
                at: mark,
                mark: number,
                is_all,
                is_text: true,
            });
        }
    }

    fn remove_line(&mut self, page: &PageContent, line: &Line) {
        for letter in line.all_letters() {
            self.show_of(page, letter).gone.insert(letter);
            self.unsay(page, letter);
        }
    }

    fn change(&mut self, page: &PageContent, line: &Line, to: Places) {
        let mut left: BTreeSet<u32> = line.letters.iter().map(|one| one.letter).collect();
        let is_on_top = matches!(to.way, Way::OnTop(_));
        if let Way::OnTop(letters) = to.way {
            left.extend(&line.unseen);
            self.lifted.push(letters);
        } else if let Way::InOperators(letters) = to.way {
            for one in letters.into_iter().chain(to.unseen) {
                let own = match one.letter.glyph {
                    Glyph::Own(letter) => Some(letter),
                    _ => None,
                };
                let host = self.shows.entry(one.host).or_default();
                if let Some(letter) = own.filter(|_| one.stays) {
                    left.remove(&letter);
                    let color = one.letter.color.map(|color| (letter, color));
                    host.colors.extend(color);
                    continue;
                }
                host.added.push((one.before, one.letter));
                if let Some(letter) = own {
                    self.show_of(page, letter).gone.insert(letter);
                }
            }
        }
        if to.says_other || is_on_top {
            for letter in line.all_letters() {
                self.unsay(page, letter);
            }
        }
        if to.says_other {
            // Those that nobody sees were a part of what the line said.
            left.extend(&line.unseen);
        }
        for letter in left {
            self.show_of(page, letter).gone.insert(letter);
        }
    }
}

/// Where the letters of a changed line go, and what writes them.
#[derive(Clone)]
pub struct Places {
    way: Way,
    /// The ways to take when a drawing shows that something hides a letter, from the best.
    others: VecDeque<Way>,
    /// The one that was taken first, when it is not this one.
    first: Option<Way>,
    /// How many of the others, and whether the one taken, are out of all that is known to hide something.
    clear: usize,
    is_clear: bool,
    /// Those that nobody sees go with the line too.
    unseen: Vec<Written>,
    says_other: bool,
    /// Each letter is where it was.
    pub is_still: bool,
    /// Something on the page hides a part of it where it goes.
    pub is_cut: bool,
    /// A part of it has there the color of what is under it.
    pub is_lost: bool,
    /// The two ends of the line, and how many times larger it is.
    start: Point,
    end: Point,
    scale: f64,
}

impl Places {
    /// The letters of a line where they are, over the rest of the page.
    pub fn over_all(page: &PageContent, line: &Line) -> Places {
        let letters = line.letters.iter().map(|one| {
            let letter = &page.letters[one.letter as usize];
            Added {
                glyph: Glyph::Own(one.letter),
                at: letter.start,
                scale: 1.0,
                color: None,
                looks: letter.show,
                stands: letter.show,
            }
        });
        Places::only(Way::OnTop(letters.collect()))
    }

    /// The same letters, over the rest of the page.
    pub fn lifted(&self) -> Places {
        Places::only(Way::OnTop(self.letters().into_iter().cloned().collect()))
    }

    fn only(way: Way) -> Places {
        Places {
            way,
            others: VecDeque::new(),
            first: None,
            clear: 0,
            is_clear: true,
            unseen: Vec::new(),
            says_other: false,
            is_still: false,
            is_cut: false,
            is_lost: false,
            start: Point::default(),
            end: Point::default(),
            scale: 1.0,
        }
    }

    /// Takes the next way to write the line. When there is none it stays as it is, and is cut.
    pub fn take_next(&mut self) {
        let first = self.first.take();
        match self.others.pop_front() {
            Some(way) => {
                let last = std::mem::replace(&mut self.way, way);
                self.first = first.or(Some(last));
                self.is_clear = self.clear > 0;
                self.clear = self.clear.saturating_sub(1);
            }
            None => {
                self.way = first.unwrap_or_else(|| self.way.clone());
                self.is_cut = true;
            }
        }
    }

    /// Whether the way taken is good only if a drawing shows it.
    pub fn is_unsure(&self) -> bool {
        !self.is_clear && !self.is_cut
    }

    /// How it must come out.
    fn asked<'a>(&self, index: usize, line: &'a Line) -> Asked<'a> {
        let is_in_order = match &self.way {
            Way::OnTop(_) => true,
            Way::InOperators(letters) => letters.is_sorted_by_key(|one| (one.host, one.before)),
        };
        let was_in_order = line.letters.iter().is_sorted_by_key(|one| one.letter);
        let is_on_top = matches!(self.way, Way::OnTop(_));
        let unseen = self.unseen.iter().filter(|_| !is_on_top);
        Asked {
            index,
            line,
            letters: self.letters().into_iter().cloned().collect(),
            unseen: unseen.map(|one| one.letter.clone()).collect(),
            is_in_order: self.says_other && (is_in_order || was_in_order),
            is_clear: self.is_clear && !self.is_cut,
        }
    }

    pub fn letters(&self) -> Vec<&Added> {
        match &self.way {
            Way::InOperators(letters) => letters.iter().map(|one| &one.letter).collect(),
            Way::OnTop(letters) => letters.iter().collect(),
        }
    }

    /// For what is over the line.
    fn new_place(&self) -> NewPlace {
        let own = self
            .letters()
            .into_iter()
            .filter_map(|new| match new.glyph {
                Glyph::Own(letter) => Some((letter, new.at)),
                _ => None,
            });
        NewPlace {
            letters: own.collect(),
            start: self.start,
            end: self.end,
            scale: self.scale,
        }
    }

    /// `index` is that of the change in its list.
    fn of(
        page: &PageContent,
        line: &Line,
        change: &LineChange,
        index: usize,
        fonts: &Fonts,
        covers: &Near<u32>,
    ) -> Result<Places, PdfError> {
        let shadows = shadows(page, line);
        let color = |glyph: &Glyph| match glyph {
            Glyph::Own(letter) if shadows.contains(letter) => None,
            _ => change.color,
        };
        let along = |at: Point| (at - line.start).dot(line.direction);
        // Without the spaces at its end, that no mark is over.
        let says = |letter: &&Letter| {
            let text = letter.characters.as_deref();
            !text.is_some_and(|text| text.chars().all(char::is_whitespace))
        };
        let ends = line
            .letters
            .iter()
            .map(|one| &page.letters[one.letter as usize]);
        let ends = ends.filter(says);
        let length = ends
            .map(|one| along(one.start).max(along(one.end)))
            .fold(0.0, f64::max);
        let own = |letter: u32, at: Point| {
            let glyph = Glyph::Own(letter);
            let looks = page.letters[letter as usize].show;
            Added {
                color: color(&glyph),
                glyph,
                at,
                scale: change.scale,
                looks,
                stands: looks,
            }
        };
        let judge = Judge::new(page, line, fonts, covers);
        let is_still = change.moved == Point::default() && change.scale == 1.0;
        if is_still && change.text.is_none() {
            let letters = line.letters.iter().map(|one| one.letter);
            let still = letters.map(|letter| own(letter, page.letters[letter as usize].start));
            let own = judge.in_own(&still.collect::<Vec<_>>());
            return Ok(Places {
                is_still: true,
                start: line.start,
                end: line.start + line.direction * length,
                scale: change.scale,
                ..Places::only(Way::InOperators(own))
            });
        }
        let to_line = letters::to_line(page, line);
        let from_line = place::reverse(to_line);
        let moved = in_line(page, to_line, change.moved);
        let letters = letters::of(page, line, false)?;
        // From the page as it is written to the line as it is seen.
        let unit = page.to_view.a.hypot(page.to_view.b);
        let mut shown = Vec::new();
        // The last show of each look.
        let mut hosts: HashMap<u32, u32> = HashMap::new();
        let (new, width) = new_letters(&letters, change, index, fonts)?;
        let to_page = |along: f64| from_line.apply(Point::new(along, 0.0) * change.scale + moved);
        let (start, end) = (to_page(0.0), to_page(width.unwrap_or(length * unit)));
        for new in new {
            let at = from_line.apply(new.at * change.scale + moved);
            let first = letters.styles[new.style as usize].show;
            let known = *hosts.get(&new.style).unwrap_or(&first);
            let (stands, style) = letters.among(page, new.among).unwrap_or((known, new.style));
            let letter = match new.glyph {
                Glyph::Own(letter) => own(letter, at),
                glyph => Added {
                    color: color(&glyph),
                    glyph,
                    at,
                    scale: change.scale,
                    looks: if style == new.style { stands } else { known },
                    stands,
                },
            };
            hosts.insert(new.style, letter.looks);
            shown.push(letter);
        }
        let says_other = change.text.as_ref().is_some_and(|text| *text != line.text);
        let mut unseen = Vec::new();
        if change.text.is_none() {
            let all = line.unseen.iter().map(|&letter| {
                let at = to_line.apply(page.letters[letter as usize].start);
                own(letter, from_line.apply(at * change.scale + moved))
            });
            unseen = judge.in_own(&all.collect::<Vec<_>>());
        }
        let Ways { all, clear } = judge.ways(&shown, says_other);
        let mut others = VecDeque::from(all);
        let way = others.pop_front().ok_or_else(|| hidden(index))?;
        Ok(Places {
            way,
            others,
            first: None,
            clear: clear.saturating_sub(1),
            is_clear: clear > 0,
            unseen,
            says_other,
            is_still: false,
            is_cut: false,
            is_lost: false,
            start,
            end,
            scale: change.scale,
        })
    }
}

/// What will not come out as a person expects, for each of the changes of a page made together. `images`
/// are those that change too, and `above` the boxes of the fields and notes over the page.
pub fn foresee(
    page: &PageContent,
    changes: &[LineTo],
    places: &[Option<Places>],
    images: &HashSet<u32>,
    above: &[Rect],
    fonts: &Fonts,
) -> Vec<Vec<Surprise>> {
    let mut all = Vec::with_capacity(changes.len());
    for ((_, line, _), places) in changes.iter().zip(places) {
        let after = places
            .as_ref()
            .map(|places| new_ink(page, &places.letters(), fonts));
        all.push(Inked {
            places: places.as_ref(),
            before: own_ink(page, line, fonts),
            after: after.unwrap_or_default(),
        });
    }
    let touched = changes
        .iter()
        .flat_map(|(_, line, _)| line.all_letters())
        .collect();
    let mut neighbors = Neighbors::new(page, touched, images, &all, fonts);
    neighbors.images.extend(above);
    let found = changes.iter().enumerate().map(|(at, (_, line, to))| {
        let one = &all[at];
        let (To::Line(change), Some(places)) = (to, one.places) else {
            return Vec::new();
        };
        let off = |inks: &[(&Show, Rect)]| {
            let beyond = inks.iter().map(|(_, ink)| ink::beyond(*ink, page.sides));
            beyond.fold(0.0, f64::max)
        };
        let is_mixed = line.letters.iter().any(|one| {
            let state = &page.show(&page.letters[one.letter as usize]).state;
            let is_seen_through = (state.fills() && state.fill_alpha != 1.0)
                || (state.strokes() && state.stroke_alpha != 1.0);
            is_seen_through || state.is_blended || state.is_masked
        });
        let found = [
            (places.is_cut || places.is_lost, Surprise::Cut),
            (off(&one.after) > off(&one.before) + ROOM, Surprise::OffPage),
            (neighbors.are_touched_by(at), Surprise::OverNeighbor),
            (matches!(places.way, Way::OnTop(_)), Surprise::OnTop),
            (change.color.is_some() && is_mixed, Surprise::OtherColor),
        ];
        let found = found.into_iter().filter(|(is, _)| *is);
        found.map(|(_, what)| what).collect()
    });
    found.collect()
}

/// A changed line with the boxes of its letters before and after.
struct Inked<'a> {
    /// `None` when it is gone.
    places: Option<&'a Places>,
    before: Vec<(&'a Show, Rect)>,
    after: Vec<(&'a Show, Rect)>,
}

/// What a line can come over: all that stays where it was, and the other lines where they go.
struct Neighbors<'a> {
    page: &'a PageContent,
    fonts: &'a Fonts,
    lines: &'a [Inked<'a>],
    images: Vec<Rect>,
    /// Each letter with a box that is surely larger: finding its shape takes longer than seeing that
    /// it is far.
    letters: Near<u32>,
    /// The letters of the other lines, before and after, with the place of the line in the list.
    before: Near<usize>,
    after: Near<usize>,
}

impl<'a> Neighbors<'a> {
    fn new(
        page: &'a PageContent,
        touched: HashSet<u32>,
        images: &HashSet<u32>,
        lines: &'a [Inked<'a>],
        fonts: &'a Fonts,
    ) -> Neighbors<'a> {
        let is_seen = |(index, letter): &(u32, &Letter)| {
            !touched.contains(index) && !page.show(letter).is_hidden
        };
        let letters = (0..).zip(&page.letters).filter(is_seen);
        let letters = letters.filter_map(|(index, letter)| {
            let around = Rect::around([letter.start, letter.end])?;
            Some((around.grown(page.show(letter).size() * 2.0), index))
        });
        let stay = (0..).zip(&page.images);
        let stay = stay.filter(|(index, image)| !image.is_hidden && !images.contains(index));
        let of_lines = |of: fn(&'a Inked<'a>) -> &'a Vec<(&'a Show, Rect)>| {
            let all = lines.iter().enumerate();
            all.flat_map(move |(at, line)| of(line).iter().map(move |(_, ink)| (*ink, at)))
        };
        Neighbors {
            page,
            fonts,
            lines,
            images: stay.filter_map(|(_, image)| image.around()).collect(),
            letters: letters.collect(),
            before: of_lines(|line| &line.before).collect(),
            after: of_lines(|line| &line.after).collect(),
        }
    }

    /// Whether a line comes over something that it was not over before.
    fn are_touched_by(&self, at: usize) -> bool {
        let line = &self.lines[at];
        // Letters that only brush each other are nothing to tell.
        let touches = |inks: &[(&Show, Rect)], other: Rect| {
            let other = other.grown(-ROOM);
            inks.iter().any(|(_, ink)| ink::meet(*ink, other))
        };
        let is_new = |other: Rect| touches(&line.after, other) && !touches(&line.before, other);
        if self.images.iter().any(|image| is_new(*image)) {
            return true;
        }
        let near: HashSet<u32> = line
            .after
            .iter()
            .flat_map(|(_, ink)| self.letters.to(*ink).map(|(_, letter)| *letter))
            .collect();
        let is_letter_new = |index: u32| {
            let letter = &self.page.letters[index as usize];
            let (show, place) = (self.page.show(letter), (letter.start, 1.0));
            let ink = ink::around(self.page, show, &Glyph::Own(index), place, self.fonts);
            ink.is_some_and(is_new)
        };
        if near.into_iter().any(is_letter_new) {
            return true;
        }
        let others = |inks: &[(&Show, Rect)], all: &Near<usize>| -> HashSet<usize> {
            let near = inks.iter().flat_map(|(_, ink)| {
                let ink = ink.grown(-ROOM);
                all.to(ink).map(|(_, other)| *other).collect::<Vec<_>>()
            });
            near.filter(|other| *other != at).collect()
        };
        let after = others(&line.after, &self.after);
        !after.is_empty() && !after.is_subset(&others(&line.before, &self.before))
    }
}

fn new_ink<'a>(page: &'a PageContent, letters: &[&Added], fonts: &Fonts) -> Vec<(&'a Show, Rect)> {
    let ink = |new: &&Added| {
        let show = &page.shows[new.looks as usize];
        Some((
            show,
            ink::around(page, show, &new.glyph, (new.at, new.scale), fonts)?,
        ))
    };
    letters.iter().filter_map(ink).collect()
}

/// A distance on the page as it is seen, along a line and down from it.
fn in_line(page: &PageContent, to_line: Matrix, by: Point) -> Point {
    let from_view = place::reverse(page.to_view);
    let to_line = |point: Point| to_line.apply(from_view.apply(point));
    to_line(by) - to_line(Point::default())
}

/// The copies under the letters of a line that have another color: they keep it, or they would vanish
/// under the letters.
fn shadows(page: &PageContent, line: &Line) -> HashSet<u32> {
    let paint = |letter: u32| page.show(&page.letters[letter as usize]).paint();
    let is_as_letters = |copy: u32| {
        let mut letters = line.letters.iter().filter(|one| !one.is_copy);
        letters.any(|one| page.is_same_paint(paint(one.letter), paint(copy)))
    };
    let copies = line.letters.iter().filter(|one| one.is_copy);
    let copies = copies.map(|one| one.letter);
    copies.filter(|&copy| !is_as_letters(copy)).collect()
}

/// A letter of the changed line, before its move and its scale.
struct Placed {
    glyph: Glyph,
    /// In [`pdfapp_page::Letters::styles`].
    style: u32,
    at: Point,
    /// The letter of the line, in [`LineLetters::line`], in whose place it is, or the one before it.
    among: u32,
}

/// Those of the changed line, and how long it is if its text is another one.
fn new_letters(
    letters: &LineLetters,
    change: &LineChange,
    index: usize,
    fonts: &Fonts,
) -> Result<(Vec<Placed>, Option<f64>), PdfError> {
    let Some(text) = &change.text else {
        let written = (0..).zip(letters.letters.line().iter().zip(&letters.line));
        let own = written.filter_map(|(among, (written, letter))| {
            Some(Placed {
                glyph: Glyph::Own((*letter)?),
                style: written.style,
                at: written.at,
                among,
            })
        });
        return Ok((own.collect(), None));
    };
    // They would go from left to right, the wrong way.
    let mut turned: Vec<char> = text.chars().filter(|&c| is_right_to_left(c)).collect();
    turned.dedup();
    if !turned.is_empty() {
        return Err(wrong_way(&turned, index + 1));
    }
    let new = letters.letters.rewrite(text, fonts);
    if !new.missing.is_empty() {
        return Err(missing_characters(&new.missing, index + 1));
    }
    let among = among(&new, text, letters.line.len());
    let glyphs = new.letters.iter().zip(among).filter_map(|(one, among)| {
        let style = one.style as usize;
        // White without a letter needs nothing: the next letter is where it must be.
        let glyph = match one.source {
            Source::Kept(kept) => Glyph::Own(letters.line[kept as usize]?),
            Source::Same(same) => Glyph::Same(letters.styles[style].codes[same as usize]?),
            Source::Similar(glyph) => {
                let font = letters.letters.styles()[style].similar;
                Glyph::Similar(font, glyph, text[one.text.clone()].to_owned())
            }
        };
        Some(Placed {
            glyph,
            style: one.style,
            at: one.at,
            among,
        })
    });
    Ok((glyphs.collect(), Some(new.width)))
}

/// For each letter of a new text, the one of the line in whose place it is: letters between two that stay
/// take the places of those that were between them, one by one. The others go with the word that they are
/// in.
fn among(new: &Rewritten, text: &str, count: usize) -> Vec<u32> {
    let kept = |one: &PlacedLetter| match one.source {
        Source::Kept(kept) => Some(kept),
        _ => None,
    };
    let last = (count as u32).saturating_sub(1);
    // From each letter on, the first that stays.
    let mut next = vec![last + 1; new.letters.len()];
    let mut coming = last + 1;
    for (index, one) in new.letters.iter().enumerate().rev() {
        coming = kept(one).unwrap_or(coming);
        next[index] = coming;
    }
    let mut free = 0;
    let places = new.letters.iter().zip(next).map(|(one, next)| {
        if let Some(kept) = kept(one) {
            free = kept + 1;
            return kept;
        }
        let starts_a_word = !text[..one.text.start].ends_with(|c: char| !c.is_whitespace());
        let place = if free < next || starts_a_word {
            free
        } else {
            free.saturating_sub(1)
        };
        free = (free + 1).min(next);
        place.min(last)
    });
    places.collect()
}
