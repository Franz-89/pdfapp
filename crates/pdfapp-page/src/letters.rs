//! Writing in a line that is already on a page, with the letters of its own font.
//!
//! The engine gives the [`Letters`] of a line: how it is written now, and what its fonts can still
//! write. [`Letters::rewrite`] says which letters a new text has and where they go. The app draws them
//! and the engine writes the same ones, so what is seen is what is saved.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::changes::LineChange;
use crate::draw::{Draw, plain};
use crate::edits::{Invalid, MAX_CONTENT, MAX_LENGTH, MAX_LINE_TEXT, MAX_POINTS, MAX_THICKNESS};
use crate::edits::{Problem, at_most, between, not_empty};
use crate::fonts::{FontId, Fonts};
use crate::geometry::{Matrix, Path, Point, Segment};
use crate::object::Color;
use crate::pieces::{LineBox, Piece};
use crate::text::{Alone, LayoutLine, StandIn, TextLayout, goes_left};

/// What can be written in a line of the original page, and how it is written now.
///
/// Its measures are those of the line before any change: from its start on the baseline, along the
/// direction in which it is read, with y going down.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedLetters")]
pub struct Letters {
    styles: Vec<Style>,
    line: Vec<Written>,
    /// What the line says, and where each of its letters starts in it.
    #[serde(skip)]
    text: String,
    #[serde(skip)]
    places: Vec<usize>,
}

#[derive(Deserialize)]
struct SavedLetters {
    styles: Vec<Style>,
    line: Vec<Written>,
}

impl TryFrom<SavedLetters> for Letters {
    type Error = Invalid;

    fn try_from(saved: SavedLetters) -> Result<Letters, Invalid> {
        Letters::new(saved.styles, saved.line)
    }
}

/// A font as a line uses it, with one size and one color.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Style {
    /// Those in the line, and the others that the font of the file can write. When two say the same,
    /// the first is the one to type.
    pub letters: Vec<Letter>,
    /// From the shape of a letter, where the size of the font is 1, to the line. It does not move.
    pub shape: Matrix,
    /// What the line adds after each letter.
    pub spacing: f64,
    pub color: Color,
    /// The included font that looks most like this one, for the characters that it does not have.
    pub similar: FontId,
}

/// A letter of a font of the file.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Letter {
    /// The characters it stands for: more than one for a ligature, none when the file does not say.
    pub text: String,
    /// Where the size of the font is 1, from its origin on the baseline and with y going down. Empty
    /// for a space. `None` when the font has no outlines: similar letters are seen while writing.
    pub outline: Option<Path>,
    /// How far it moves the next one, where the size of the font is 1.
    pub width: f64,
}

/// A letter of the line as it is. A gap that a person reads as a space is one too, also when the file
/// has no letter for it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// In [`Letters::styles`].
    pub style: u32,
    /// In [`Style::letters`].
    pub letter: u32,
    pub at: Point,
}

/// A line with a text, letter by letter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewritten {
    pub letters: Vec<PlacedLetter>,
    /// Where the next letter would go.
    pub width: f64,
    /// The characters that no font has, each once, in the order found. There is nothing in their
    /// place: whoever shows or saves the text must say it.
    pub missing: Vec<char>,
    /// Room for what an input method is composing and no font has. Always empty for a text that is
    /// not being composed.
    stand_ins: Vec<StandIn>,
    /// The places where the caret can stop.
    stops: Vec<(usize, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLetter {
    pub source: Source,
    /// In [`Letters::styles`]: its size, its color.
    pub style: u32,
    /// The part of the text it stands for. When a character needs several glyphs the first one has it
    /// all, and the others an empty range.
    pub text: Range<usize>,
    /// Measured as [`Letters`] is, also for a line that has changed size.
    pub at: Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A letter that was there, by its place in [`Letters::line`]. When the one before it is kept
    /// too, they are as far from each other as they were.
    Kept(u32),
    /// Another letter of the same font, by its place in [`Style::letters`].
    Same(u32),
    /// A glyph of [`Style::similar`].
    Similar(u16),
}

/// Without what they say: the words of a document must not reach a log.
impl fmt::Debug for Letters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (line, styles) = (self.line.len(), self.styles.len());
        write!(f, "Letters({line} in the line, {styles} styles)")
    }
}

/// What a new line is made of, before knowing where its letters go.
enum Item<'a> {
    /// The place in [`Letters::line`].
    Kept(usize, Range<usize>),
    /// A character with its accents.
    Typed(&'a str, Range<usize>),
}

impl Letters {
    /// The text of the line is what its letters say, one after the other: it must be that of
    /// [`crate::Line::text`]. Refuses numbers that make no sense and more than a line can have.
    pub fn new(styles: Vec<Style>, line: Vec<Written>) -> Result<Letters, Invalid> {
        not_empty("styles", styles.is_empty())?;
        let letters = styles.iter().flat_map(|style| &style.letters);
        at_most("styles", styles.len(), MAX_LINE_TEXT)?;
        at_most("letters", letters.clone().count(), MAX_POINTS)?;
        at_most("line", line.len(), MAX_LINE_TEXT)?;
        let outlines = letters.clone().filter_map(|letter| letter.outline.as_ref());
        let pieces = outlines.map(|path| path.segments.len()).sum();
        at_most("letters.outline", pieces, MAX_CONTENT)?;
        styles.iter().try_for_each(Style::validate)?;

        let mut text = String::new();
        let mut places = Vec::with_capacity(line.len());
        for written in &line {
            between("line.at.x", written.at.x, -MAX_LENGTH, MAX_LENGTH)?;
            between("line.at.y", written.at.y, -MAX_LENGTH, MAX_LENGTH)?;
            let style = styles.get(written.style as usize);
            let letter = style.and_then(|style| style.letters.get(written.letter as usize));
            not_empty("line.letter", letter.is_none())?;
            places.push(text.len());
            text.push_str(letter.map_or("", |letter| &letter.text));
            at_most("line.text", text.len(), MAX_LINE_TEXT)?;
        }
        Ok(Letters {
            styles,
            line,
            text,
            places,
        })
    }

    pub fn styles(&self) -> &[Style] {
        &self.styles
    }

    /// The line as it is on the original page.
    pub fn line(&self) -> &[Written] {
        &self.line
    }

    /// What the line says.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether all the letters of the line can be drawn as they are. When not, the engine draws the line
    /// to be dragged: see [`Piece::bitmap_to_page`].
    pub fn has_outlines(&self) -> bool {
        self.line
            .iter()
            .all(|written| self.letter(written).outline.is_some())
    }

    fn letter(&self, written: &Written) -> &Letter {
        &self.styles[written.style as usize].letters[written.letter as usize]
    }

    /// The part of the text that a letter of the line stands for.
    fn place(&self, index: usize) -> Range<usize> {
        let end = self.places.get(index + 1).copied();
        self.places[index]..end.unwrap_or(self.text.len())
    }

    /// The letters of the line with another text. Those of the words that stay are the ones that were
    /// there, at the distances they had; the others look like what they replace, or else like the letter
    /// before them. What that look does not have is taken from another look of the line, so whether a
    /// character can be written does not depend on where it is. New ones that go from right to left are always
    /// missing. The same text always gives the same letters.
    pub fn rewrite(&self, text: &str, fonts: &Fonts) -> Rewritten {
        self.rewrite_composing(text, &(0..0), fonts)
    }

    /// The same with room for the letters that no font has in a part of the text: see [`StandIn`].
    pub(crate) fn rewrite_composing(
        &self,
        text: &str,
        composed: &Range<usize>,
        fonts: &Fonts,
    ) -> Rewritten {
        let items = self.items(text);
        // The first letter that stays from each item on.
        let mut stays = vec![None; items.len()];
        let mut next = None;
        for (item, stays) in items.iter().zip(&mut stays).rev() {
            if let Item::Kept(index, _) = item {
                next = Some(*index);
            }
            *stays = next;
        }
        let mut done = Rewritten::default();
        let mut known: HashMap<u32, HashMap<&str, u32>> = HashMap::new();
        let mut similar: HashMap<(FontId, &str, bool), Alone> = HashMap::new();
        let mut missing = HashSet::new();
        // Where the next letter goes, and the letter of the line just before it.
        let mut pen = 0.0;
        let mut before: Option<usize> = None;
        let mut is_beside_it = true;
        // How far the letters that stay have been moved.
        let mut shift = 0.0;
        for (number, item) in items.iter().enumerate() {
            match item {
                Item::Kept(index, place) => {
                    let written = &self.line[*index];
                    if !is_beside_it || index.checked_sub(1) != before {
                        shift = pen - written.at.x;
                    }
                    let at = Point::new(written.at.x + shift, written.at.y);
                    let next = self.line.get(index + 1);
                    let is_blank = self.letter(written).text.trim().is_empty();
                    // A space is as wide as it is there: lines are made even with them.
                    pen = match next.filter(|next| is_blank && next.at.x > written.at.x) {
                        Some(next) => next.at.x + shift,
                        None => at.x + self.advance(written.style, self.letter(written).width),
                    };
                    done.stop(text, place, at.x, pen);
                    done.letters.push(PlacedLetter {
                        source: Source::Kept(*index as u32),
                        style: written.style,
                        text: place.clone(),
                        at,
                    });
                    before = Some(*index);
                    is_beside_it = true;
                }
                Item::Typed(character, place) => {
                    let like = self.replaced(before, stays[number]);
                    let like = like.map(|index| self.line[index]);
                    let (number, y) = like.map_or((0, 0.0), |like| (like.style, like.at.y));
                    let start = Point::new(pen, y);
                    let letters_before = done.letters.len();
                    let composed_letter: String = character.nfc().collect();
                    let is_composed = composed.start <= place.start && place.end <= composed.end;
                    // First as the letters beside it. What that look does not have, in either font, is
                    // taken from another look of the line: so whether a character can be written does not
                    // depend on where.
                    let others = (0..self.styles.len() as u32).filter(|other| *other != number);
                    let looks: Vec<u32> = std::iter::once(number).chain(others).collect();
                    // The document can have these letters, but they would go the wrong way.
                    let is_turned = character.contains(goes_left);
                    let mut own = |look: u32| {
                        if is_turned {
                            return None;
                        }
                        let letters = known
                            .entry(look)
                            .or_insert_with(|| self.styles[look as usize].by_text());
                        let found = letters.get(character);
                        let found = found.or_else(|| letters.get(composed_letter.as_str()));
                        found.map(|letter| (look, *letter))
                    };
                    let mut lent = |look: u32, is_composed: bool| {
                        let font = self.styles[look as usize].similar;
                        let alone = similar.entry((font, character, is_composed));
                        let alone =
                            alone.or_insert_with(|| fonts.alone(font, character, is_composed));
                        alone.clone()
                    };
                    let is_whole = |alone: &Alone| alone.missing.is_empty();
                    let mut found = own(number);
                    let mut look = number;
                    let mut alone = Alone::default();
                    if found.is_none() {
                        alone = lent(number, false);
                        if !is_whole(&alone) {
                            found = looks.iter().find_map(|&look| own(look));
                        }
                        if found.is_none() && !is_whole(&alone) {
                            let others = looks.iter().map(|&look| (look, lent(look, false)));
                            match others.into_iter().find(|(_, alone)| is_whole(alone)) {
                                Some((other, whole)) => (look, alone) = (other, whole),
                                None => alone = lent(number, is_composed),
                            }
                        }
                    }
                    let mut add = |source, style, place, at| {
                        done.letters.push(PlacedLetter {
                            source,
                            style,
                            text: place,
                            at,
                        });
                    };
                    if let Some((look, letter)) = found {
                        add(Source::Same(letter), look, place.clone(), start);
                        let letter = &self.styles[look as usize].letters[letter as usize];
                        pen += self.advance(look, letter.width);
                    } else {
                        let shape = self.styles[look as usize].shape;
                        for (i, &(glyph, at)) in alone.glyphs.iter().enumerate() {
                            let end = if i == 0 { place.end } else { place.start };
                            let at = start + shape.apply(at);
                            add(Source::Similar(glyph), look, place.start..end, at);
                        }
                        if !alone.glyphs.is_empty() || alone.is_stand_in {
                            pen += self.advance(look, alone.width);
                        }
                        if alone.is_stand_in {
                            done.make_room(place, start, pen - start.x);
                        }
                        let new = alone.missing.iter().copied();
                        let new = new.filter(|&c| missing.insert(c));
                        done.missing.extend(new);
                    }
                    done.stop(text, place, start.x, pen);
                    // What no font has leaves no gap.
                    is_beside_it &= pen == start.x && done.letters.len() == letters_before;
                }
            }
        }
        done.stops.push((text.len(), pen));
        // The caret goes only forward, whatever the file does.
        let mut last = f64::NEG_INFINITY;
        for (_, x) in &mut done.stops {
            last = last.max(*x);
            *x = last;
        }
        done.width = last;
        done
    }

    fn advance(&self, style: u32, width: f64) -> f64 {
        let style = &self.styles[style as usize];
        style.shape.a * width + style.spacing
    }

    /// The letter of the line that something typed looks like: the first of those it took the place of,
    /// or else the one before it, or else the one after.
    fn replaced(&self, before: Option<usize>, after: Option<usize>) -> Option<usize> {
        let first = before.map_or(0, |index| index + 1);
        let is_replaced = first < after.unwrap_or(self.line.len());
        is_replaced.then_some(first).or(before).or(after)
    }

    /// Which letters of the line stay in a new text, and what is typed between them.
    fn items<'a>(&self, text: &'a str) -> Vec<Item<'a>> {
        // The letters that are whole in what did not change, and where they would go.
        let mut same = Vec::new();
        for part in same_parts(&self.text, text) {
            let end = part.old + part.length;
            let first = self.places.partition_point(|&start| start < part.old);
            let inside = (first..self.line.len()).map(|index| (index, self.place(index)));
            for (index, place) in inside.take_while(|(_, place)| place.end <= end) {
                if !place.is_empty() {
                    let moved = |at: usize| at - part.old + part.new;
                    same.push((index, moved(place.start)..moved(place.end)));
                }
            }
        }
        let mut same = same.into_iter().peekable();
        let mut items = Vec::new();
        // Letters of which the file does not say the meaning go with the one before them.
        let silent = |items: &mut Vec<Item<'a>>, first: usize, at: usize| {
            for index in first..self.line.len() {
                if !self.place(index).is_empty() {
                    break;
                }
                items.push(Item::Kept(index, at..at));
            }
        };
        silent(&mut items, 0, 0);
        let mut done = 0;
        let mut waiting: Vec<(usize, Range<usize>)> = Vec::new();
        for (start, character) in text.grapheme_indices(true) {
            if start < done {
                continue;
            }
            // A character can be made of many letters, and a letter of many characters: only what
            // begins and ends together stays.
            let mut end = start + character.len();
            let mut reached = start;
            while same.next_if(|(_, place)| place.start < reached).is_some() {}
            while reached < end {
                let Some((index, place)) = same.next_if(|(_, place)| place.start == reached) else {
                    break;
                };
                reached = place.end;
                waiting.push((index, place));
                if reached > end {
                    end = end_of_character(text, reached);
                }
            }
            if reached == end {
                for (index, place) in waiting.drain(..) {
                    items.push(Item::Kept(index, place));
                    silent(&mut items, index + 1, end);
                }
                done = end;
            } else {
                waiting.clear();
                done = start + character.len();
                items.push(Item::Typed(character, start..done));
            }
        }
        items
    }

    /// What a line looks like after a change, on the page, until the engine draws it. Nothing for a piece
    /// or a change that make no sense.
    pub fn draw(&self, piece: &Piece, change: &LineChange, fonts: &Fonts) -> Vec<Draw> {
        let Some(line) = piece.line().filter(|_| piece.validate().is_ok()) else {
            return Vec::new();
        };
        if change.validate().is_err() {
            return Vec::new();
        }
        let start = line.start + change.moved;
        let to_page = Matrix {
            e: start.x,
            f: start.y,
            ..Matrix::rotation(line.angle)
        };
        let to_page = to_page.after(change.scale, change.scale, Point::default());
        let text = change.text.as_deref().unwrap_or(&self.text);
        self.draw_letters(&self.rewrite(text, fonts), to_page, change.color, fonts)
    }

    pub(crate) fn draw_letters(
        &self,
        rewritten: &Rewritten,
        to_page: Matrix,
        color: Option<Color>,
        fonts: &Fonts,
    ) -> Vec<Draw> {
        let mut draws = Vec::with_capacity(rewritten.letters.len());
        for placed in &rewritten.letters {
            let style = &self.styles[placed.style as usize];
            let paint = plain(color.unwrap_or(style.color));
            let mut add = |outline: &Path, at: Point| {
                if !outline.is_empty() {
                    let to_page = to_page.after(1.0, 1.0, at).following(style.shape);
                    draws.push(Draw::Fill {
                        path: outline.transformed(to_page),
                        paint,
                    });
                }
            };
            let letter = match placed.source {
                Source::Similar(glyph) => {
                    add(fonts.outline(style.similar, glyph), placed.at);
                    continue;
                }
                Source::Kept(index) => self.letter(&self.line[index as usize]),
                Source::Same(index) => &style.letters[index as usize],
            };
            if let Some(outline) = &letter.outline {
                add(outline, placed.at);
                continue;
            }
            for (glyph, at) in fonts.alone(style.similar, &letter.text, false).glyphs {
                let at = placed.at + style.shape.apply(at);
                add(fonts.outline(style.similar, glyph), at);
            }
        }
        draws
    }
}

impl Style {
    fn validate(&self) -> Result<(), Invalid> {
        let shape: [f64; 6] = self.shape.into();
        for number in shape {
            between("shape", number, -MAX_LENGTH, MAX_LENGTH)?;
        }
        between("shape", self.shape.e, 0.0, 0.0)?;
        between("shape", self.shape.f, 0.0, 0.0)?;
        between("spacing", self.spacing, -MAX_LENGTH, MAX_LENGTH)?;
        for letter in &self.letters {
            at_most("letters.text", letter.text.len(), MAX_LINE_TEXT)?;
            let (min, max) = (-MAX_THICKNESS, MAX_THICKNESS);
            between("letters.width", letter.width, min, max)?;
            let is_near = |p: &Point| (min..=max).contains(&p.x) && (min..=max).contains(&p.y);
            let is_right = letter.outline.iter().flat_map(|path| &path.segments);
            let is_right = is_right.copied().all(|segment| match segment {
                Segment::Move(p) | Segment::Line(p) => is_near(&p),
                Segment::Curve(a, b, p) => [a, b, p].iter().all(is_near),
                Segment::Close => true,
            });
            if !is_right {
                let problem = Problem::NotBetween { min, max };
                return Err(Invalid::new("letters.outline", problem));
            }
        }
        Ok(())
    }

    /// The letters that can be typed, by what they say.
    fn by_text(&self) -> HashMap<&str, u32> {
        let mut all = HashMap::with_capacity(self.letters.len());
        for (index, letter) in (0..).zip(&self.letters) {
            if !letter.text.is_empty() {
                all.entry(letter.text.as_str()).or_insert(index);
            }
        }
        all
    }
}

impl Rewritten {
    /// Lets the caret stop before each character of a letter, which is as wide as from `from` to `to`.
    fn stop(&mut self, text: &str, place: &Range<usize>, from: f64, to: f64) {
        let count = text[place.clone()].graphemes(true).count();
        let characters = text[place.clone()].grapheme_indices(true).enumerate();
        for (i, (start, _)) in characters {
            let index = place.start + start;
            // Not inside a character made of many letters.
            if is_start_of_character(text, index) {
                let part = i as f64 / count as f64;
                self.stops.push((index, from + (to - from) * part));
            }
        }
    }

    fn make_room(&mut self, place: &Range<usize>, at: Point, width: f64) {
        match self.stand_ins.last_mut() {
            // Together, so that letters that change shape beside each other do.
            Some(last) if last.text.end == place.start => {
                last.text.end = place.end;
                last.width += width;
            }
            _ => self.stand_ins.push(StandIn {
                text: place.clone(),
                at,
                width,
            }),
        }
    }

    /// The parts of the text, except spaces, with letters of another font than the line has: to be
    /// shown while writing.
    pub(crate) fn substituted(&self, text: &str) -> Vec<Range<usize>> {
        let mut parts: Vec<Range<usize>> = Vec::new();
        for letter in &self.letters {
            let is_similar = matches!(letter.source, Source::Similar(_));
            if !is_similar || text[letter.text.clone()].trim().is_empty() {
                continue;
            }
            match parts.last_mut() {
                Some(last) if last.end == letter.text.start => last.end = letter.text.end,
                _ => parts.push(letter.text.clone()),
            }
        }
        parts
    }

    /// The same line in the box where it is written, so many times larger.
    pub(crate) fn layout(&self, text: &str, around: &LineBox, scale: f64) -> TextLayout {
        let baseline = around.above * scale;
        let stand_ins = self.stand_ins.iter().map(|stand_in| StandIn {
            text: stand_in.text.clone(),
            at: Point::new(stand_in.at.x * scale, stand_in.at.y * scale + baseline),
            width: stand_in.width * scale,
        });
        let words = text.trim_end().len();
        let end = self.stops.partition_point(|&(index, _)| index < words);
        let width = self.stops.get(end).map_or(0.0, |&(_, x)| x.max(0.0)) * scale;
        let height = (around.above + around.below) * scale;
        TextLayout {
            lines: vec![LayoutLine::of_page(
                0..text.len(),
                (baseline, height),
                width,
                stand_ins.collect(),
                self.stops.iter().map(|&(at, x)| (at, x * scale)).collect(),
            )],
            width,
            height,
            missing: self.missing.clone(),
        }
    }
}

fn is_start_of_character(text: &str, index: usize) -> bool {
    let mut cursor = GraphemeCursor::new(index, text.len(), true);
    cursor.is_boundary(text, 0) == Ok(true)
}

/// The end of the character that a place is in, or the place itself between two.
fn end_of_character(text: &str, index: usize) -> usize {
    if is_start_of_character(text, index) {
        return index;
    }
    let mut cursor = GraphemeCursor::new(index, text.len(), true);
    let next = cursor.next_boundary(text, 0);
    next.ok().flatten().unwrap_or(text.len())
}

/// A part that two texts have in common: where it starts in each, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Same {
    old: usize,
    new: usize,
    length: usize,
}

/// What is the same in two texts, in order: whole words first, so that two corrections do not touch what
/// is between them, and then the start and the end of the words that changed.
fn same_parts(old: &str, new: &str) -> Vec<Same> {
    if old == new {
        return vec![Same {
            old: 0,
            new: 0,
            length: old.len(),
        }];
    }
    let words = |text| -> Vec<(usize, &str)> {
        UnicodeSegmentation::split_word_bound_indices(text).collect()
    };
    let (one, other) = (words(old), words(new));
    let is_same = |(a, b): &(&(usize, &str), &(usize, &str))| a.1 == b.1;
    let before = one.iter().zip(&other).take_while(is_same).count();
    let rest = one[before..].iter().rev().zip(other[before..].iter().rev());
    let after = rest.take_while(is_same).count();
    let middle = (
        &one[before..one.len() - after],
        &other[before..other.len() - after],
    );

    let mut pairs: Vec<(usize, usize)> = (0..before).map(|i| (i, i)).collect();
    let in_middle = longest_in_common(middle.0, middle.1).into_iter();
    pairs.extend(in_middle.map(|(a, b)| (a + before, b + before)));
    pairs.extend((1..=after).rev().map(|i| (one.len() - i, other.len() - i)));

    let mut parts: Vec<Same> = Vec::new();
    let mut add = |part: Same| match parts.last_mut() {
        _ if part.length == 0 => {}
        Some(last) if last.old + last.length == part.old && last.new + last.length == part.new => {
            last.length += part.length;
        }
        _ => parts.push(part),
    };
    let (mut from_old, mut from_new) = (0, 0);
    let ends = pairs.iter().map(|&(a, b)| (one[a], other[b].0));
    for ((to_old, word), to_new) in ends.chain([((old.len(), ""), new.len())]) {
        let (a, b) = (&old[from_old..to_old], &new[from_new..to_new]);
        let letters = a.chars().zip(b.chars()).take_while(|(a, b)| a == b);
        let start: usize = letters.map(|(c, _)| c.len_utf8()).sum();
        let (rest_a, rest_b) = (&a[start..], &b[start..]);
        let letters = rest_a.chars().rev().zip(rest_b.chars().rev());
        let end = letters.take_while(|(a, b)| a == b);
        let end: usize = end.map(|(c, _)| c.len_utf8()).sum();
        for (old, new, length) in [
            (from_old, from_new, start),
            (to_old - end, to_new - end, end),
            (to_old, to_new, word.len()),
        ] {
            add(Same { old, new, length });
        }
        (from_old, from_new) = (to_old + word.len(), to_new + word.len());
    }
    parts
}

/// The words, in order, that two lists have in common, as many letters of them as possible. None when
/// there are too many to look at while a person writes.
fn longest_in_common(one: &[(usize, &str)], other: &[(usize, &str)]) -> Vec<(usize, usize)> {
    const MOST: usize = 250_000;
    let columns = other.len() + 1;
    if one.is_empty() || other.is_empty() || (one.len() + 1).saturating_mul(columns) > MOST {
        return Vec::new();
    }
    // How many letters are in common from each place on.
    let mut best = vec![0_u32; (one.len() + 1) * columns];
    for i in (0..one.len()).rev() {
        for j in (0..other.len()).rev() {
            let skipped = best[(i + 1) * columns + j].max(best[i * columns + j + 1]);
            best[i * columns + j] = if one[i].1 == other[j].1 {
                skipped.max(best[(i + 1) * columns + j + 1] + one[i].1.len() as u32)
            } else {
                skipped
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < one.len() && j < other.len() {
        let here = best[i * columns + j];
        let together = best[(i + 1) * columns + j + 1] + one[i].1.len() as u32;
        if one[i].1 == other[j].1 && here == together {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if here == best[(i + 1) * columns + j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}
