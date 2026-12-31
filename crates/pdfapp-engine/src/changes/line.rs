//! Changes lines of text: where they are, what they say, their size, their color, whether they are
//! there.
//!
//! The operators that show a line are written again: the letters that stay keep their codes, those
//! that leave become the distance that they took, and those in a new place are shown after, each
//! reached from the one before. What follows on the page starts from where it did.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pdfapp_core::PdfError;
use pdfapp_page::{Color, FontId, Fonts, LineChange, Matrix, Point, Rect, Source, Surprise, To};

use super::letters::{self, LineLetters};
use super::out::Untold;
use super::picture::is_only_about;
use super::show::{self, ShowChange};
use super::{Out, ink, marks};
use crate::content::font::Code;
use crate::content::lines::Line;
use crate::content::{At, PageContent, Show};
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
}

/// Every line of a page that changes, with its place in the list of changes. Once for each page: two
/// lines can share an operator.
pub fn change(
    page: &PageContent,
    changes: &[(usize, &Line, &To)],
    out: &mut Out,
) -> Result<(), PdfError> {
    let mut plan = Plan::default();
    for (index, line, to) in changes {
        match to {
            To::Gone => plan.remove_line(page, line),
            To::Line(change) => {
                let places = Places::of(page, line, change, *index, out.shared.fonts)?;
                plan.change(page, line, places);
            }
            To::Picture(_) => return Err(super::refused(*index, "a line is not an image")),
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
        } else {
            for (host, new) in to.shown.into_iter().chain(to.unseen) {
                let host = self.shows.entry(host).or_default();
                if let Glyph::Own(letter) = new.glyph {
                    let before = page.letters[letter as usize].start;
                    if new.scale == 1.0 && (new.at - before).length() < STILL {
                        host.colors.extend(new.color.map(|color| (letter, color)));
                        continue;
                    }
                    host.gone.insert(letter);
                }
                host.added.push(new);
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
}

impl Places {
    /// `index` is that of the change in its list.
    fn of(
        page: &PageContent,
        line: &Line,
        change: &LineChange,
        index: usize,
        fonts: &Fonts,
    ) -> Result<Places, PdfError> {
        let shadows = shadows(page, line);
        let color = |glyph: &Glyph| match glyph {
            Glyph::Own(letter) if shadows.contains(letter) => None,
            _ => change.color,
        };
        let is_still = change.moved == Point::default() && change.scale == 1.0;
        let mut places = Places {
            shown: Vec::new(),
            unseen: Vec::new(),
            says_other: change.text.as_ref().is_some_and(|text| *text != line.text),
            is_hidden: false,
            is_lifted: false,
        };
        let own = |letter: u32, at: Point| {
            let glyph = Glyph::Own(letter);
            let color = color(&glyph);
            let scale = change.scale;
            let new = Added {
                glyph,
                at,
                scale,
                color,
            };
            (page.letters[letter as usize].show, new)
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
        // A new letter is shown by the operator of the last one with its looks.
        let mut hosts: HashMap<u32, u32> = HashMap::new();
        for new in new_letters(&letters, change, index, fonts)? {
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
        places.is_hidden = is_hidden(page, line, &places.shown, fonts);
        places.is_lifted = places.is_hidden && can_lift(page, &places.shown);
        Ok(places)
    }
}

/// What will not come out as a person expects.
pub fn foresee(
    page: &PageContent,
    line: &Line,
    to: &To,
    index: usize,
    fonts: &Fonts,
) -> Result<Vec<Surprise>, PdfError> {
    let To::Line(change) = to else {
        return Ok(Vec::new());
    };
    let places = Places::of(page, line, change, index, fonts)?;
    let before = own_ink(page, line, fonts);
    let after = new_ink(page, &places.shown, fonts);
    let off = |inks: &[(&Show, Rect)]| {
        let beyond = inks.iter().map(|(_, ink)| ink::beyond(*ink, page.sides));
        beyond.fold(0.0, f64::max)
    };
    let is_mixed = line.letters.iter().any(|one| {
        let state = &page.show(&page.letters[one.letter as usize]).state;
        let alpha = if state.fills() {
            state.fill_alpha
        } else {
            state.stroke_alpha
        };
        alpha != 1.0 || state.is_blended || state.is_masked
    });
    let found = [
        (places.is_hidden && !places.is_lifted, Surprise::Cut),
        (off(&after) > off(&before) + ROOM, Surprise::OffPage),
        (
            is_over_neighbor(page, line, &before, &after, fonts),
            Surprise::OverNeighbor,
        ),
        (places.is_lifted, Surprise::OnTop),
        (change.color.is_some() && is_mixed, Surprise::OtherColor),
    ];
    let found = found.into_iter().filter(|(is, _)| *is);
    Ok(found.map(|(_, what)| what).collect())
}

/// Whether a line touches letters or images that it did not touch.
fn is_over_neighbor(
    page: &PageContent,
    line: &Line,
    before: &[(&Show, Rect)],
    after: &[(&Show, Rect)],
    fonts: &Fonts,
) -> bool {
    let own: HashSet<u32> = line.all_letters().collect();
    let Some(all) = after.iter().map(|(_, ink)| *ink).reduce(Rect::and) else {
        return false;
    };
    let is_new = |other: Rect| {
        // Letters that only brush each other are nothing to tell.
        let other = other.grown(-ROOM);
        let touches = |inks: &[(&Show, Rect)]| inks.iter().any(|(_, ink)| ink::meet(*ink, other));
        ink::meet(all, other) && touches(after) && !touches(before)
    };
    let images = page.images.iter().filter(|image| !image.is_hidden);
    if images.filter_map(|image| image.around()).any(is_new) {
        return true;
    }
    (0..).zip(&page.letters).any(|(index, letter)| {
        let show = page.show(letter);
        // Finding its shape takes longer than seeing that it is far.
        let size = show.size() * 2.0;
        let near = Rect::around([letter.start, letter.end]);
        let is_near = near.is_some_and(|near| ink::meet(near.grown(size), all));
        is_near && !own.contains(&index) && !show.is_hidden && {
            let place = (letter.start, 1.0);
            let ink = ink::around(page, show, &Glyph::Own(index), place, fonts);
            ink.is_some_and(is_new)
        }
    })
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
fn is_hidden(page: &PageContent, line: &Line, letters: &[(u32, Added)], fonts: &Fonts) -> bool {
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
    let mut covers = page.covers(first).into_iter();
    covers.any(|cover| touches(cover, &after) && !touches(cover, &before))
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

fn new_letters(
    letters: &LineLetters,
    change: &LineChange,
    index: usize,
    fonts: &Fonts,
) -> Result<Vec<Placed>, PdfError> {
    let Some(text) = &change.text else {
        let written = letters.letters.line().iter().zip(&letters.line);
        let own = written.filter_map(|(written, letter)| {
            Some(Placed {
                glyph: Glyph::Own((*letter)?),
                style: written.style,
                at: written.at,
            })
        });
        return Ok(own.collect());
    };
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
    Ok(glyphs.collect())
}
