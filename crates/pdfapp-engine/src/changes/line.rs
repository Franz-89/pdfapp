//! Changes lines of text: where they are, what they say, their size, their color, whether they are
//! there.
//!
//! The operators that show a line are written again: the letters that stay keep their codes, those
//! that leave become the distance that they took, and those in a new place are shown after, each
//! reached from the one before. What follows on the page starts from where it did.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pdfapp_core::PdfError;
use pdfapp_page::{Color, FontId, LineChange, Matrix, Point, Source, To};

use super::letters::{self, LineLetters};
use super::show::{self, ShowChange};
use super::{Out, ink, marks};
use crate::content::PageContent;
use crate::content::font::Code;
use crate::content::lines::Line;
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
            To::Line(change) => plan.change(page, line, change, *index, out)?,
            To::Picture(_) => return Err(super::refused(*index, "a line is not an image")),
        }
    }
    for mark in &plan.marks {
        marks::forget_text(page, *mark, out);
    }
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
        let mut mark = page.show(&page.letters[letter as usize]).mark;
        // Those around one that is known are known.
        while let Some(index) = mark.filter(|&index| self.marks.insert(index)) {
            mark = page.marks[index as usize].parent;
        }
    }

    fn remove_line(&mut self, page: &PageContent, line: &Line) {
        for letter in line.all_letters() {
            self.show_of(page, letter).gone.insert(letter);
            self.unsay(page, letter);
        }
    }

    fn change(
        &mut self,
        page: &PageContent,
        line: &Line,
        change: &LineChange,
        index: usize,
        out: &Out,
    ) -> Result<(), PdfError> {
        let color = |letter| {
            change
                .color
                .filter(|_| !shadows(page, line).contains(&letter))
        };
        let is_still = change.moved == Point::default() && change.scale == 1.0;
        if is_still && change.text.is_none() {
            for one in &line.letters {
                if let Some(color) = color(one.letter) {
                    self.show_of(page, one.letter)
                        .colors
                        .insert(one.letter, color);
                }
            }
            return Ok(());
        }
        let letters = letters::of(page, line, false)?;
        let to_line = letters::to_line(page, line);
        let from_line = place::reverse(to_line);
        let moved = in_line(page, to_line, change.moved);
        let shadows = shadows(page, line);
        let mut left: BTreeSet<u32> = line.letters.iter().map(|one| one.letter).collect();
        // A new letter is shown by the operator of the last one with its looks.
        let mut hosts: HashMap<u32, u32> = HashMap::new();
        let mut placed_letters = Vec::new();
        for new in new_letters(&letters, change, index, out)? {
            let at = from_line.apply(new.at * change.scale + moved);
            let host = match new.glyph {
                Glyph::Own(letter) => page.letters[letter as usize].show,
                _ => {
                    let first = letters.styles[new.style as usize].show;
                    *hosts.get(&new.style).unwrap_or(&first)
                }
            };
            hosts.insert(new.style, host);
            let mut color = change.color;
            if let Glyph::Own(letter) = new.glyph {
                left.remove(&letter);
                color = color.filter(|_| !shadows.contains(&letter));
            }
            let added = Added {
                glyph: new.glyph,
                at,
                scale: change.scale,
                color,
            };
            placed_letters.push((host, added));
        }
        if is_cut(page, line, &placed_letters, out) && can_lift(page, &placed_letters) {
            for letter in line.letters.iter().map(|one| one.letter) {
                self.unsay(page, letter);
                left.insert(letter);
            }
            self.lifted.push(placed_letters);
        } else {
            for (host, new) in placed_letters {
                let host = self.shows.entry(host).or_default();
                if let Glyph::Own(letter) = new.glyph {
                    let before = page.letters[letter as usize].start;
                    if change.scale == 1.0 && (new.at - before).length() < STILL {
                        host.colors.extend(new.color.map(|color| (letter, color)));
                        continue;
                    }
                    host.gone.insert(letter);
                }
                host.added.push(new);
            }
        }
        if change.text.as_ref().is_some_and(|text| *text != line.text) {
            for letter in line.all_letters() {
                self.unsay(page, letter);
            }
            // Those that a crop hides were the end of what the line said.
            left.extend(&line.cut);
        }
        for letter in left {
            self.show_of(page, letter).gone.insert(letter);
        }
        Ok(())
    }
}

/// A distance on the page as it is seen, along a line and down from it.
fn in_line(page: &PageContent, to_line: Matrix, by: Point) -> Point {
    let from_view = place::reverse(page.to_view);
    let to_line = |point: Point| to_line.apply(from_view.apply(point));
    to_line(by) - to_line(Point::default())
}

/// Whether a crop, or the box of a form, hides more of a line than it did.
fn is_cut(page: &PageContent, line: &Line, letters: &[(u32, Added)], out: &Out) -> bool {
    // Less than this is not seen.
    const ROOM: f64 = 0.5;
    let beyond = |show: u32, glyph: &Glyph, place: (Point, f64)| {
        let show = &page.shows[show as usize];
        let clip = show.state.clip?;
        Some(ink::beyond(
            ink::around(page, show, glyph, place, out)?,
            clip,
        ))
    };
    let before = line.letters.iter().filter_map(|one| {
        let letter = &page.letters[one.letter as usize];
        beyond(letter.show, &Glyph::Own(one.letter), (letter.start, 1.0))
    });
    let before = before.fold(0.0, f64::max);
    letters.iter().any(|(show, new)| {
        beyond(*show, &new.glyph, (new.at, new.scale)).is_some_and(|now| now > before + ROOM)
    })
}

/// Whether a line looks the same over all the rest of the page. What is seen through something, or
/// mixes with what is under it, does not.
fn can_lift(page: &PageContent, letters: &[(u32, Added)]) -> bool {
    letters.iter().all(|(show, _)| {
        let show = &page.shows[*show as usize];
        let state = &show.state;
        let is_opaque = state.fill_alpha == 1.0 && state.stroke_alpha == 1.0;
        !state.is_masked && !state.is_blended && (is_opaque || show.at.run == 0)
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
    out: &Out,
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
    let new = letters.letters.rewrite(text, out.shared.fonts);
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
