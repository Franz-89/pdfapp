//! Changes lines of text: where they are, what they say, their size, their color, whether they are
//! there.
//!
//! The operators that show a line are written again: the letters that stay keep their codes, those
//! that leave become the distance that they took, and those in a new place are shown after, each
//! reached from the one before. What follows on the page starts from where it did.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pdfapp_core::PdfError;
use pdfapp_page::{Color, FontId, Fonts, LineChange, Matrix, Point, Rect, Source, Surprise, To};

use super::follow::{Moved, NewPlace};
use super::letters::{self, LineLetters};
use super::near::Near;
use super::out::Untold;
use super::picture::is_only_about;
use super::show::{self, ShowChange};
use super::{Out, ink, marks};
use crate::content::font::Code;
use crate::content::lines::Line;
use crate::content::reading::is_right_to_left;
use crate::content::{At, Letter, PageContent, Show, State};
use crate::edits::{missing_characters, place};

/// A letter nearer than this to where it was has not moved, in points.
const STILL: f64 = 1e-4;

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
}

/// Every line of a page that changes, with its place in the list of changes. Once for each page: two
/// lines can share an operator.
pub fn change<'a>(
    page: &PageContent,
    changes: &[(usize, &'a Line, &To)],
    out: &mut Out,
) -> Result<Vec<Moved<'a>>, PdfError> {
    let covers = covers(page);
    let mut plan = Plan::default();
    let mut moved = Vec::with_capacity(changes.len());
    for &(index, line, to) in changes {
        match to {
            To::Gone => {
                plan.remove_line(page, line);
                moved.push(Moved { line, to: None });
            }
            To::Line(change) => {
                let places = Places::of(page, line, change, index, out.shared.fonts, &covers)?;
                let to = Some(places.new_place());
                moved.push(Moved { line, to });
                plan.change(page, line, places);
            }
            To::Picture(_) => return Err(super::refused(index, "a line is not an image")),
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
    Ok(moved)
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
    /// The lines drawn over all the rest, where nothing cuts them: each letter with the show whose
    /// state it has.
    lifted: Vec<Vec<(u32, Added)>>,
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
            out.untold.extend(number.map(|mark| Untold {
                run: at.run,
                mark,
                is_all,
                is_text: true,
            }));
        }
    }

    /// The letters of a new text one after the other in the content too, because that is how programs
    /// read it, copy it and search in it. A letter that has not moved keeps its bytes as long as
    /// nothing new must come before it.
    fn write_in_order(&mut self, page: &PageContent, line: &Line, letters: Vec<(u32, Added)>) {
        let is_still = |new: &Added| match new.glyph {
            Glyph::Own(letter) => {
                let before = page.letters[letter as usize].start;
                new.scale == 1.0 && (new.at - before).length() < STILL
            }
            _ => false,
        };
        // For each letter, the first show that one after it could stay in.
        let mut next = vec![u32::MAX; letters.len() + 1];
        for (index, (show, new)) in letters.iter().enumerate().rev() {
            let own = if is_still(new) { *show } else { u32::MAX };
            next[index] = next[index + 1].min(own);
        }
        let first = line
            .letters
            .iter()
            .map(|one| page.letters[one.letter as usize].show)
            .min();
        let mut host = None;
        // The last letter that has stayed, while nothing new follows it.
        let mut last = None;
        // Where the next new letter goes, among those of a show.
        let mut place = None;
        for ((show, new), next) in letters.into_iter().zip(next.into_iter().skip(1)) {
            let is_later = host.is_none_or(|host| show > host);
            if let Glyph::Own(letter) = new.glyph
                && is_still(&new)
                && (is_later || (host == Some(show) && last.is_some_and(|last| letter > last)))
            {
                let colors = &mut self.shows.entry(show).or_default().colors;
                colors.extend(new.color.map(|color| (letter, color)));
                (host, last) = (Some(show), Some(letter));
                place = Some((show, letter + 1));
                continue;
            }
            // Its own operator, unless letters after it are in one before.
            let own = Some(show).filter(|show| is_later && *show <= next);
            let at = own.or(host).or(first).unwrap_or(show);
            if let Glyph::Own(letter) = new.glyph {
                self.shows.entry(show).or_default().gone.insert(letter);
            }
            // After the letters of the line that stayed there, and before those of another line.
            let before = match place {
                Some((show, before)) if show == at => before,
                _ => {
                    let own = line.letters.iter().map(|one| one.letter);
                    let own = own.filter(|letter| page.letters[*letter as usize].show == at);
                    own.min().unwrap_or(u32::MAX)
                }
            };
            place = Some((at, before));
            self.shows.entry(at).or_default().added.push((before, new));
            (host, last) = (Some(at), None);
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
        for (_, new) in &to.shown {
            if let Glyph::Own(letter) = new.glyph {
                left.remove(&letter);
            }
        }
        if to.is_lifted {
            for one in &line.letters {
                self.unsay(page, one.letter);
            }
            left.extend(line.all_letters());
            self.lifted.push(to.shown);
        } else if to.says_other && can_mix(page, line) {
            self.write_in_order(page, line, to.shown);
        } else {
            for (host, new) in to.shown.into_iter().chain(to.unseen) {
                let host = self.shows.entry(host).or_default();
                let mut before = u32::MAX;
                if let Glyph::Own(letter) = new.glyph {
                    let start = page.letters[letter as usize].start;
                    if new.scale == 1.0 && (new.at - start).length() < STILL {
                        host.colors.extend(new.color.map(|color| (letter, color)));
                        continue;
                    }
                    host.gone.insert(letter);
                    before = letter;
                }
                host.added.push((before, new));
            }
        }
        if to.says_other {
            for letter in line.all_letters() {
                self.unsay(page, letter);
            }
            // Those that nobody sees were a part of what the line said.
            left.extend(&line.unseen);
        }
        for letter in left {
            self.show_of(page, letter).gone.insert(letter);
        }
    }
}

/// Where the letters of a changed line go, each with the show whose operator can show it.
struct Places {
    shown: Vec<(u32, Added)>,
    /// Those that nobody sees go with the line too.
    unseen: Vec<(u32, Added)>,
    says_other: bool,
    /// Where it goes something would hide it, now or later.
    is_hidden: bool,
    /// It is drawn over the rest of the page, where nothing hides it.
    is_lifted: bool,
    /// The two ends of the line, and how many times larger it is.
    start: Point,
    end: Point,
    scale: f64,
}

impl Places {
    /// For what is over the line.
    fn new_place(&self) -> NewPlace {
        let own = self.shown.iter().filter_map(|(_, new)| match new.glyph {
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
        let is_still = change.moved == Point::default() && change.scale == 1.0;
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
        let mut places = Places {
            shown: Vec::new(),
            unseen: Vec::new(),
            says_other: change.text.as_ref().is_some_and(|text| *text != line.text),
            is_hidden: false,
            is_lifted: false,
            start: line.start,
            end: line.start + line.direction * length,
            scale: change.scale,
        };
        let own = |letter: u32, at: Point| {
            let glyph = Glyph::Own(letter);
            let color = color(&glyph);
            let scale = change.scale;
            let looks = page.letters[letter as usize].show;
            let new = Added {
                glyph,
                at,
                scale,
                color,
                looks,
            };
            (looks, new)
        };
        if is_still && change.text.is_none() {
            let letters = line.letters.iter().map(|one| one.letter);
            let still = letters.map(|letter| own(letter, page.letters[letter as usize].start));
            places.shown = still.collect();
            return Ok(places);
        }
        let to_line = letters::to_line(page, line);
        let from_line = place::reverse(to_line);
        let moved = in_line(page, to_line, change.moved);
        let letters = letters::of(page, line, false)?;
        // From the page as it is written to the line as it is seen.
        let unit = page.to_view.a.hypot(page.to_view.b);
        // A new letter is shown by the operator of the last one with its looks.
        let mut hosts: HashMap<u32, u32> = HashMap::new();
        let (new, width) = new_letters(&letters, change, index, fonts)?;
        let to_page = |along: f64| from_line.apply(Point::new(along, 0.0) * change.scale + moved);
        places.start = to_page(0.0);
        places.end = to_page(width.unwrap_or(length * unit));
        for new in new {
            let at = from_line.apply(new.at * change.scale + moved);
            let first = letters.styles[new.style as usize].show;
            let host = *hosts.get(&new.style).unwrap_or(&first);
            let shown = match new.glyph {
                Glyph::Own(letter) => own(letter, at),
                glyph => {
                    let color = color(&glyph);
                    let scale = change.scale;
                    (
                        host,
                        Added {
                            glyph,
                            at,
                            scale,
                            color,
                            looks: host,
                        },
                    )
                }
            };
            hosts.insert(new.style, shown.0);
            places.shown.push(shown);
        }
        if change.text.is_none() {
            let unseen = line.unseen.iter().map(|&letter| {
                let at = to_line.apply(page.letters[letter as usize].start);
                own(letter, from_line.apply(at * change.scale + moved))
            });
            places.unseen = unseen.collect();
        }
        places.is_hidden = is_hidden(page, line, &places.shown, fonts, covers);
        places.is_lifted = places.is_hidden && can_lift(page, &places.shown);
        Ok(places)
    }
}

/// What will not come out as a person expects, for each of the changes of a page made together. `images`
/// are those that change too.
pub fn foresee<'a>(
    page: &PageContent,
    changes: &[(usize, &'a Line, &To)],
    images: &HashSet<u32>,
    fonts: &Fonts,
) -> Result<(Vec<Vec<Surprise>>, Vec<Moved<'a>>), PdfError> {
    let covers = covers(page);
    let mut all = Vec::with_capacity(changes.len());
    for &(index, line, to) in changes {
        let places = match to {
            To::Line(change) => Some(Places::of(page, line, change, index, fonts, &covers)?),
            _ => None,
        };
        let after = places
            .as_ref()
            .map(|places| new_ink(page, &places.shown, fonts));
        all.push(Inked {
            places,
            before: own_ink(page, line, fonts),
            after: after.unwrap_or_default(),
        });
    }
    let touched = changes
        .iter()
        .flat_map(|(_, line, _)| line.all_letters())
        .collect();
    let neighbors = Neighbors::new(page, touched, images, &all, fonts);
    let found = changes.iter().enumerate().map(|(at, (_, line, to))| {
        let one = &all[at];
        let (To::Line(change), Some(places)) = (to, &one.places) else {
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
            (places.is_hidden && !places.is_lifted, Surprise::Cut),
            (off(&one.after) > off(&one.before) + ROOM, Surprise::OffPage),
            (neighbors.are_touched_by(at), Surprise::OverNeighbor),
            (places.is_lifted, Surprise::OnTop),
            (change.color.is_some() && is_mixed, Surprise::OtherColor),
        ];
        let found = found.into_iter().filter(|(is, _)| *is);
        found.map(|(_, what)| what).collect()
    });
    let found = found.collect();
    let moved = changes.iter().zip(&all).map(|((_, line, _), one)| Moved {
        line,
        to: one.places.as_ref().map(Places::new_place),
    });
    Ok((found, moved.collect()))
}

/// A changed line with the boxes of its letters before and after.
struct Inked<'a> {
    /// `None` when it is gone.
    places: Option<Places>,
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

/// What is painted over something else, each with how many of [`PageContent::painted`] it can hide.
fn covers(page: &PageContent) -> Near<u32> {
    page.covers().into_iter().collect()
}

/// Less than this is not seen, in points.
const ROOM: f64 = 0.5;

fn own_ink<'a>(page: &'a PageContent, line: &Line, fonts: &Fonts) -> Vec<(&'a Show, Rect)> {
    let ink = |letter: u32| {
        let (letter, glyph) = (&page.letters[letter as usize], Glyph::Own(letter));
        let show = page.show(letter);
        Some((
            show,
            ink::around(page, show, &glyph, (letter.start, 1.0), fonts)?,
        ))
    };
    line.letters
        .iter()
        .filter_map(|one| ink(one.letter))
        .collect()
}

fn new_ink<'a>(
    page: &'a PageContent,
    letters: &[(u32, Added)],
    fonts: &Fonts,
) -> Vec<(&'a Show, Rect)> {
    let ink = |(show, new): &(u32, Added)| {
        let show = &page.shows[*show as usize];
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

/// Whether a crop, the box of a form, or something painted later hides more of a line than it did.
fn is_hidden(
    page: &PageContent,
    line: &Line,
    letters: &[(u32, Added)],
    fonts: &Fonts,
    covers: &Near<u32>,
) -> bool {
    let before = own_ink(page, line, fonts);
    let after = new_ink(page, letters, fonts);
    let beyond = |(show, ink): &(&Show, Rect)| Some(ink::beyond(*ink, show.state.clip?));
    let known = before.iter().filter_map(beyond).fold(0.0, f64::max);
    if after
        .iter()
        .filter_map(beyond)
        .any(|now| now > known + ROOM)
    {
        return true;
    }
    let first = letters
        .iter()
        .map(|(show, _)| page.shows[*show as usize].painted)
        .min();
    let Some(first) = first else { return false };
    let touches = |cover: Rect, inks: &[(&Show, Rect)]| {
        inks.iter()
            .any(|(_, ink)| ink::meet(cover.grown(-ROOM), *ink))
    };
    after.iter().any(|(_, ink)| {
        let mut near = covers.to(*ink).filter(|(_, over)| *over > first);
        near.any(|(cover, _)| ink::meet(cover.grown(-ROOM), *ink) && !touches(*cover, &before))
    })
}

/// Whether a line looks the same over all the rest of the page. What is seen through something, or
/// mixes with what is under it, does not.
fn can_lift(page: &PageContent, letters: &[(u32, Added)]) -> bool {
    letters.iter().all(|(show, _)| {
        let show = &page.shows[*show as usize];
        let state = &show.state;
        let is_opaque = state.fill_alpha == 1.0 && state.stroke_alpha == 1.0;
        let is_even = state.fill_alpha == state.stroke_alpha || !state.fills() || !state.strokes();
        // In a form a transparency can be that of all the form.
        let is_seen_through = is_even && show.at.run == 0;
        !state.is_masked && !state.is_blended && (is_opaque || is_seen_through)
    })
}

/// Whether the letters of a line can be shown by the operators of each other: not when some mix with what
/// is under them in a way that has no name of ours.
fn can_mix(page: &PageContent, line: &Line) -> bool {
    let shows = line
        .letters
        .iter()
        .map(|one| page.show(&page.letters[one.letter as usize]));
    let states: Vec<_> = shows.map(|show| &show.state).collect();
    let alpha = |state: &State| (state.fill_alpha, state.stroke_alpha);
    let is_plain = states
        .iter()
        .all(|state| !state.is_blended && !state.is_masked);
    let is_even = |state: &State| state.fill_alpha == state.stroke_alpha;
    is_plain && states.iter().all(|state| is_even(state))
        || states.iter().all(|state| {
            let first = states[0];
            alpha(state) == alpha(first)
                && (state.is_blended, state.is_masked) == (first.is_blended, first.is_masked)
        })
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
}

/// Those of the changed line, and how long it is if its text is another one.
fn new_letters(
    letters: &LineLetters,
    change: &LineChange,
    index: usize,
    fonts: &Fonts,
) -> Result<(Vec<Placed>, Option<f64>), PdfError> {
    let Some(text) = &change.text else {
        let written = letters.letters.line().iter().zip(&letters.line);
        let own = written.filter_map(|(written, letter)| {
            Some(Placed {
                glyph: Glyph::Own((*letter)?),
                style: written.style,
                at: written.at,
            })
        });
        return Ok((own.collect(), None));
    };
    // They would go from left to right, the wrong way.
    let mut turned: Vec<char> = text.chars().filter(|&c| is_right_to_left(c)).collect();
    turned.dedup();
    if !turned.is_empty() {
        return Err(missing_characters(&turned, index + 1));
    }
    let new = letters.letters.rewrite(text, fonts);
    if !new.missing.is_empty() {
        return Err(missing_characters(&new.missing, index + 1));
    }
    let glyphs = new.letters.iter().filter_map(|one| {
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
        })
    });
    Ok((glyphs.collect(), Some(new.width)))
}
