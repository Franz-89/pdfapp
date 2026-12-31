//! What a line says, from its letters in the order in which they are seen.

use std::collections::HashSet;
use std::rc::Rc;

use super::PageContent;
use super::lines::InLine;

/// A letter with what its place in the line says.
pub struct Seen {
    pub letter: u32,
    /// There is white before it, as between two words.
    pub is_apart: bool,
    pub is_copy: bool,
}

/// A piece of the text that is never turned.
struct Unit {
    characters: Rc<str>,
    /// In the list of those seen. `None` for a space that is only white.
    letter: Option<usize>,
}

impl Unit {
    fn is_blank(&self) -> bool {
        self.characters.trim().is_empty()
    }

    fn goes_left(&self) -> bool {
        self.characters.contains(is_right_to_left)
    }

    /// Of a word that is read from the left, or of a number.
    fn goes_right(&self) -> bool {
        !self.goes_left() && self.characters.contains(char::is_alphanumeric)
    }
}

/// Hebrew, Arabic and the writings near them.
pub fn is_right_to_left(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff
    )
}

/// How long the texts of the marks of a page can still be, in its lines: thousands of marks can have the
/// same long one.
pub struct Said(usize);

impl Default for Said {
    fn default() -> Said {
        Said(4 << 20)
    }
}

/// The text of a line, and which part of it is of each letter.
pub fn text(page: &PageContent, seen: &[Seen], said: &mut Said) -> (String, Vec<InLine>) {
    let mut units = units(page, seen, said);
    in_reading_order(&mut units);
    let mut text = String::new();
    let mut ranges = vec![0..0; seen.len()];
    for unit in units {
        let start = text.len() as u32;
        text.push_str(&unit.characters);
        if let Some(letter) = unit.letter {
            ranges[letter] = start..text.len() as u32;
        }
    }
    let letters = seen.iter().zip(ranges).map(|(one, text)| InLine {
        letter: one.letter,
        text,
        is_copy: one.is_copy,
    });
    (text, letters.collect())
}

fn units(page: &PageContent, seen: &[Seen], left: &mut Said) -> Vec<Unit> {
    let characters = |one: &Seen| page.letters[one.letter as usize].characters.clone();
    // The mark that says what a letter means.
    let said_by = |one: &Seen| {
        let mark = page.show(&page.letters[one.letter as usize]).mark?;
        let mark = page.marks[mark as usize].said_by?;
        Some((mark, page.marks[mark as usize].actual_text.clone()?))
    };
    // Only where a letter does not say it itself: a letter is changed more easily than a mark.
    let needed: HashSet<u32> = seen
        .iter()
        .filter(|one| characters(one).is_none())
        .filter_map(|one| Some(said_by(one)?.0))
        .collect();
    let mut units: Vec<Unit> = Vec::new();
    let mut last_mark = None;
    for (index, one) in seen.iter().enumerate().filter(|(_, one)| !one.is_copy) {
        let said = said_by(one).filter(|(mark, _)| needed.contains(mark));
        let mark = said.as_ref().map(|(mark, _)| *mark);
        let is_said_before = mark.is_some() && mark == last_mark;
        last_mark = mark;
        if is_said_before {
            continue;
        }
        let said = said.map(|(_, text)| text).filter(|text| {
            let after = left.0.checked_sub(text.len());
            left.0 = after.unwrap_or(left.0);
            after.is_some()
        });
        let said = said.or_else(|| characters(one));
        let unit = Unit {
            characters: said.unwrap_or_else(|| "\u{fffd}".into()),
            letter: Some(index),
        };
        let is_after_blank = units.last().is_none_or(Unit::is_blank);
        if one.is_apart && !is_after_blank && !unit.is_blank() {
            units.push(Unit {
                characters: " ".into(),
                letter: None,
            });
        }
        units.push(unit);
    }
    units
}

/// The letters come from left to right: the words of Arabic and Hebrew are turned.
fn in_reading_order(units: &mut [Unit]) {
    let count = |is: fn(&Unit) -> bool| units.iter().filter(|unit| is(unit)).count();
    let (left, right) = (count(Unit::goes_left), count(Unit::goes_right));
    if left == 0 {
        return;
    }
    if left >= right {
        units.reverse();
        turn(units, Unit::goes_right, Unit::goes_left);
    } else {
        turn(units, Unit::goes_left, Unit::goes_right);
    }
}

/// Turns the longest pieces that start and end with one kind, without any of the other.
fn turn(units: &mut [Unit], kind: fn(&Unit) -> bool, other: fn(&Unit) -> bool) {
    let mut start = 0;
    while start < units.len() {
        if !kind(&units[start]) {
            start += 1;
            continue;
        }
        let rest = &units[start..];
        let limit = rest.iter().position(other).unwrap_or(rest.len());
        let length = rest[..limit]
            .iter()
            .rposition(kind)
            .map_or(1, |last| last + 1);
        units[start..start + length].reverse();
        start += length;
    }
}
