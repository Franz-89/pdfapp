//! Writing compared with a slow model of it, which looks at the whole text every time.

use std::ops::Range;

use pdfapp_page::*;
use unicode_segmentation::UnicodeSegmentation;

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        self.one_of(of)
    }

    fn one_of<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }
}

fn plain(text: &str) -> String {
    let mut clean = String::new();
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        if c == '\r' {
            letters.next_if_eq(&'\n');
            clean.push('\n');
        } else if "\u{b}\u{c}\u{85}\u{2028}\u{2029}\n".contains(c) {
            clean.push('\n');
        } else if c == '\t' || !c.is_control() {
            clean.push(c);
        }
    }
    clean
}

/// Where the caret can stop.
fn stops(text: &str) -> Vec<usize> {
    let starts = text.grapheme_indices(true).map(|(at, _)| at);
    starts.chain([text.len()]).collect()
}

/// Where the words start and end.
fn words(text: &str) -> Vec<(usize, usize)> {
    text.split_word_bound_indices()
        .filter(|(_, word)| word.chars().any(char::is_alphanumeric))
        .map(|(at, word)| (at, at + word.len()))
        .collect()
}

fn after(all: Vec<usize>, place: usize, end: usize) -> usize {
    all.into_iter().find(|&at| at > place).unwrap_or(end)
}

fn before(all: Vec<usize>, place: usize) -> usize {
    all.into_iter().rfind(|&at| at < place).unwrap_or(0)
}

/// The text that undo knows, with what an input method is composing over a part of it.
struct Model {
    text: String,
    /// The part, and what is shown in its place.
    composition: Option<(Range<usize>, String)>,
    selection: Range<usize>,
    /// All that the text has been: undo brings back nothing else.
    seen: Vec<String>,
}

impl Model {
    fn shown(&self) -> String {
        let mut shown = self.text.clone();
        if let Some((place, new)) = &self.composition {
            shown.replace_range(place.clone(), new);
        }
        shown
    }

    fn marked(&self) -> Option<Range<usize>> {
        let (place, new) = self.composition.as_ref()?;
        Some(place.start..place.start + new.len())
    }

    /// The composition becomes a part of the text.
    fn confirm(&mut self) {
        if let Some(marked) = self.marked() {
            self.text = self.shown();
            self.composition = None;
            self.selection = marked.end..marked.end;
            self.seen.push(self.text.clone());
        }
    }

    fn write(&mut self, place: Range<usize>, new: &str) {
        self.text.replace_range(place.clone(), new);
        let end = place.start + new.len();
        self.selection = end..end;
    }

    fn insert(&mut self, new: &str, range: Option<Range<usize>>) {
        let clean = plain(new);
        match range {
            Some(range) if new.is_empty() => self.take_away(range),
            Some(_) if clean.is_empty() => {}
            Some(range) if self.marked() != Some(range.clone()) => {
                self.confirm();
                self.write(range, &clean);
            }
            _ => match self.composition.take() {
                Some((place, _)) => self.write(place, &clean),
                None if clean.is_empty() => {}
                None => self.write(self.selection.clone(), &clean),
            },
        }
    }

    fn take_away(&mut self, range: Range<usize>) {
        let is_over = |marked: Range<usize>| range.start < marked.end && marked.start < range.end;
        if range.is_empty() {
            return;
        }
        if self.marked().is_some_and(is_over) {
            self.confirm();
        }
        let moved = |at: usize| match at {
            _ if at >= range.end => at - range.len(),
            _ => at.min(range.start),
        };
        let mut shown = self.shown();
        shown.replace_range(range.clone(), "");
        self.selection = moved(self.selection.start)..moved(self.selection.end);
        // What is left is the new text around the composition, which has not changed.
        if let (Some(marked), Some((place, new))) = (self.marked(), self.composition.take()) {
            let start = moved(marked.start);
            let below = &self.text[place];
            let mut text = shown.clone();
            text.replace_range(start..start + new.len(), below);
            self.composition = Some((start..start + below.len(), new));
            self.text = text;
        } else {
            self.text = shown;
        }
    }

    fn compose(&mut self, new: &str, selected: Range<usize>, range: Option<Range<usize>>) {
        if new.is_empty() && self.composition.is_none() {
            return;
        }
        let place = match range {
            Some(range) if self.marked() != Some(range.clone()) => {
                self.confirm();
                range
            }
            _ => match self.composition.take() {
                Some((place, _)) => place,
                None => self.selection.clone(),
            },
        };
        if new.is_empty() {
            self.write(place, "");
            return;
        }
        let start = place.start;
        self.selection = start + selected.start..start + selected.end;
        self.composition = Some((place, new.to_owned()));
    }
}

/// Where a motion ends. Up and down are left out: they depend on the shapes of the letters.
fn target(typing: &Typing, motion: Motion, stop: WordStop, fonts: &Fonts) -> Option<usize> {
    let text = typing.text();
    let here = typing.head().index;
    let line = &typing.layout(fonts).lines[typing.caret(fonts).line];
    let ends_of_line = || text.match_indices('\n').map(|(at, _)| at);
    Some(match motion {
        Motion::Left => before(stops(text), here),
        Motion::Right => after(stops(text), here, text.len()),
        Motion::WordLeft => before(words(text).into_iter().map(|w| w.0).collect(), here),
        Motion::WordRight => {
            let place = |word: (usize, usize)| match stop {
                WordStop::End => word.1,
                WordStop::NextStart => word.0,
            };
            let places = words(text).into_iter().map(place).collect();
            after(places, here, text.len())
        }
        Motion::LineStart => line.text.start,
        Motion::LineEnd => line.text.end,
        Motion::TextStart => 0,
        Motion::TextEnd => text.len(),
        Motion::ParagraphStart => before(ends_of_line().map(|at| at + 1).collect(), here),
        Motion::ParagraphEnd => after(ends_of_line().collect(), here, text.len()),
        Motion::Up | Motion::Down => return None,
    })
}

const MOTIONS: [Motion; 12] = [
    Motion::Left,
    Motion::Right,
    Motion::WordLeft,
    Motion::WordRight,
    Motion::LineStart,
    Motion::LineEnd,
    Motion::Up,
    Motion::Down,
    Motion::ParagraphStart,
    Motion::ParagraphEnd,
    Motion::TextStart,
    Motion::TextEnd,
];

const PIECES: [&str; 36] = [
    "a",
    "b",
    " ",
    " ",
    "è",
    "e\u{301}",
    "x\u{303}",
    "\u{301}",
    "\n",
    "\r\n",
    "\r",
    "\t",
    "\u{2028}",
    "l'uomo",
    "dell’arte ",
    "uno due",
    "👩‍👧",
    "🇮🇹",
    "🇮🇹🇫🇷",
    "🇮",
    "👍🏽",
    "日本",
    "עברית",
    ".",
    ", ",
    "mario.rossi@example.com",
    "3,14",
    "-",
    "ffi",
    "€ ",
    "\u{a0}",
    "Жук",
    "αβ",
    "한국",
    "",
    "parolalunghissimasenzaspazi",
];

/// What an input method composes, and where the caret is in it.
const COMPOSED: [(&str, Range<usize>); 7] = [
    ("´", 2..2),
    ("に", 0..3),
    ("にほん", 3..6),
    ("ni'hao", 6..6),
    ("a", 0..0),
    ("e\u{301}x", 4..4),
    ("", 0..0),
];

/// Two places of a text, between characters of Unicode, as a system gives them.
fn some_range(random: &mut Random, text: &str) -> Range<usize> {
    let mut place = || text.floor_char_boundary(random.below(text.len() + 1));
    let (one, other) = (place(), place());
    one.min(other)..one.max(other)
}

/// `PDFAPP_STRESS=6000` plays as many sessions.
#[test]
fn a_slow_model_agrees() {
    let sessions = std::env::var("PDFAPP_STRESS").ok();
    let sessions = sessions.and_then(|count| count.parse().ok()).unwrap_or(150);
    let fonts = Fonts::new();
    for seed in 1..=sessions {
        play(seed, &fonts);
    }
}

fn play(seed: u64, fonts: &Fonts) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let width = random.one(&[30.0, 60.0, 120.0, 400.0]);
    let stop = random.one(&[WordStop::End, WordStop::NextStart]);
    let start: String = (0..random.below(12)).map(|_| random.one(&PIECES)).collect();
    let mut typing = Typing::new(TextBox::new(&start), width, stop);
    let text = plain(&start);
    let mut model = Model {
        selection: text.len()..text.len(),
        composition: None,
        seen: vec![text.clone()],
        text,
    };
    let first = model.text.clone();
    for _ in 0..100 {
        let motion = random.one(&MOTIONS);
        let was_composing = model.composition.is_some();
        let said = format!(
            "{seed}: {motion:?} in {:?} with {:?} composed, from {:?}",
            typing.text(),
            typing.marked(),
            typing.selection()
        );
        // What the system asks, which can end a composition by itself, or what the person does.
        let what = random.below(16);
        match what {
            0..3 => {
                let new = random.one(&PIECES);
                assert_eq!(typing.insert(new, None), 0);
                model.insert(new, None);
            }
            3 => {
                let new = random.one(&PIECES);
                let range = some_range(&mut random, typing.text());
                assert_eq!(typing.insert(new, Some(range.clone())), 0);
                model.insert(new, Some(range));
            }
            4 => {
                let range = some_range(&mut random, typing.text());
                assert_eq!(typing.insert("", Some(range.clone())), 0);
                model.insert("", Some(range));
            }
            5..8 => {
                let (new, selected) = random.one_of(&COMPOSED);
                let range = (random.below(4) == 0).then(|| some_range(&mut random, typing.text()));
                assert_eq!(typing.compose(new, selected.clone(), range.clone()), 0);
                model.compose(new, selected, range);
            }
            8..11 => {
                let extend = random.below(3) == 0;
                model.confirm();
                typing.confirm();
                let selection = typing.selection();
                let expected = match motion {
                    Motion::Left if !extend && !selection.is_empty() => Some(selection.start),
                    Motion::Right if !extend && !selection.is_empty() => Some(selection.end),
                    _ => target(&typing, motion, stop, fonts),
                };
                typing.go(motion, extend, fonts);
                if let Some(expected) = expected {
                    assert_eq!(typing.head().index, expected, "{said}");
                }
                model.selection = typing.selection();
            }
            11 => {
                model.confirm();
                typing.confirm();
                let here = typing.head().index;
                let mut place = typing.selection();
                if place.is_empty() {
                    let mut there = target(&typing, motion, stop, fonts);
                    // At the edge of a paragraph only the end of line goes, not a paragraph more.
                    let (before, after) = model.text.split_at(here);
                    if motion == Motion::ParagraphStart && before.ends_with('\n') {
                        there = Some(here - 1);
                    } else if motion == Motion::ParagraphEnd && after.starts_with('\n') {
                        there = Some(here + 1);
                    } else if there == Some(here) && motion == Motion::LineStart {
                        there = target(&typing, Motion::Left, stop, fonts);
                    } else if there == Some(here) && motion == Motion::LineEnd {
                        there = target(&typing, Motion::Right, stop, fonts);
                    }
                    let Some(there) = there else {
                        typing.input_method_finished();
                        model.seen.push(model.text.clone());
                        continue;
                    };
                    place = here.min(there)..here.max(there);
                }
                typing.delete(motion, fonts);
                if !place.is_empty() {
                    model.write(place, "");
                }
            }
            12 => {
                model.confirm();
                let x = random.below(200) as f64 - 20.0;
                let y = random.below(150) as f64 - 10.0;
                let clicks = 1 + random.below(3) as u32;
                typing.press(Point::new(x, y), clicks, false, fonts);
                // By the rules of Unicode a word can end inside a flag that has an accent.
                let is_stop = stops(&model.text).contains(&typing.head().index);
                assert!(is_stop || clicks == 2, "{said}");
                model.selection = typing.selection();
            }
            _ => {
                let is_undo = what < 15;
                let can = if is_undo {
                    typing.can_undo()
                } else {
                    // Confirming it is something new.
                    typing.can_redo()
                };
                let has = if is_undo {
                    typing.undo()
                } else {
                    typing.redo()
                };
                assert_eq!(has, can, "{said}");
                model.confirm();
                if has {
                    let text = typing.text();
                    assert!(model.seen.iter().any(|old| old == text), "{said}: {text:?}");
                    text.clone_into(&mut model.text);
                    model.selection = typing.selection();
                }
            }
        }
        assert_eq!(typing.text(), model.shown(), "{said}");
        assert_eq!(typing.marked(), model.marked(), "{said}");
        assert_eq!(typing.selection(), model.selection, "{said}");
        // The input method did not end its composition: whatever it answers is dropped.
        if typing.must_finish_input_method() {
            assert!(was_composing && model.composition.is_none(), "{said}");
            for _ in 0..random.below(3) {
                let range = (random.below(3) == 0).then(|| some_range(&mut random, typing.text()));
                let _ = match random.below(2) {
                    0 => typing.insert(random.one(&PIECES), range),
                    _ => typing.compose("にほ", 3..3, range),
                };
            }
            assert_eq!(typing.text(), model.text, "{said}");
            assert_eq!(typing.selection(), model.selection, "{said}");
            typing.input_method_finished();
        }
        model.seen.push(model.text.clone());
        let text = typing.text();
        if model.composition.is_none() {
            let new = fonts.layout(typing.text_box(), width);
            assert_eq!(*typing.layout(fonts), new);
        }
        let selection = typing.selection();
        let counted = typing.to_utf16(selection.clone());
        assert_eq!(
            counted.start,
            text[..selection.start].encode_utf16().count()
        );
        assert_eq!(typing.from_utf16(counted), selection);
        let rects = typing.rects(selection, fonts);
        assert!(rects.iter().all(|rect| rect.left <= rect.right), "{said}");
    }
    typing.confirm();
    while typing.redo() {}
    let last = typing.text().to_owned();
    while typing.undo() {}
    assert_eq!(typing.text(), first, "{seed}");
    while typing.redo() {}
    assert_eq!(typing.text(), last, "{seed}");
}
