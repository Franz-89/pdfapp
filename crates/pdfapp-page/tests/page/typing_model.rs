//! Writing compared with a slow model of it, which looks at the whole text every time.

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
        of[self.below(of.len())]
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

/// Where a motion ends. Up and down are left out: they depend on the shapes of the letters.
fn target(typing: &Typing, motion: Motion, fonts: &Fonts) -> Option<usize> {
    let text = typing.text();
    let here = typing.head().index;
    let line = &typing.layout(fonts).lines[typing.caret(fonts).line];
    let ends_of_line = || text.match_indices('\n').map(|(at, _)| at);
    Some(match motion {
        Motion::Left => before(stops(text), here),
        Motion::Right => after(stops(text), here, text.len()),
        Motion::WordLeft => before(words(text).into_iter().map(|w| w.0).collect(), here),
        Motion::WordRight => {
            let ends = words(text).into_iter().map(|w| w.1).collect();
            after(ends, here, text.len())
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

#[test]
fn a_slow_model_agrees() {
    let fonts = Fonts::new();
    for seed in 1..=120_u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let width = random.one(&[30.0, 60.0, 120.0, 400.0]);
        let start: String = (0..random.below(12)).map(|_| random.one(&PIECES)).collect();
        let mut typing = Typing::new(TextBox::new(&start), width, WordStop::End);
        let mut text = plain(&start);
        let first = text.clone();
        let mut seen = vec![text.clone()];
        for _ in 0..100 {
            let motion = random.one(&MOTIONS);
            let said = format!("{motion:?} in {text:?} from {:?}", typing.selection());
            match random.below(10) {
                0..3 => {
                    let new = random.one(&PIECES);
                    let place = typing.selection();
                    assert_eq!(typing.insert(new, None), 0);
                    let new = plain(new);
                    if !new.is_empty() {
                        text.replace_range(place.clone(), &new);
                        let end = place.start + new.len();
                        assert_eq!(typing.selection(), end..end);
                    }
                }
                3..6 => {
                    let extend = random.below(3) == 0;
                    let selection = typing.selection();
                    let expected = match motion {
                        Motion::Left if !extend && !selection.is_empty() => Some(selection.start),
                        Motion::Right if !extend && !selection.is_empty() => Some(selection.end),
                        _ => target(&typing, motion, &fonts),
                    };
                    typing.go(motion, extend, &fonts);
                    if let Some(expected) = expected {
                        assert_eq!(typing.head().index, expected, "{said}");
                    }
                }
                6 => {
                    let here = typing.head().index;
                    let mut place = typing.selection();
                    if place.is_empty() {
                        let mut there = target(&typing, motion, &fonts);
                        if there == Some(here) && motion == Motion::LineStart {
                            there = target(&typing, Motion::Left, &fonts);
                        } else if there == Some(here) && motion == Motion::LineEnd {
                            there = target(&typing, Motion::Right, &fonts);
                        }
                        let Some(there) = there else { continue };
                        place = here.min(there)..here.max(there);
                    }
                    typing.delete(motion, &fonts);
                    text.replace_range(place, "");
                }
                7 => {
                    let x = random.below(200) as f64 - 20.0;
                    let y = random.below(150) as f64 - 10.0;
                    typing.press(Point::new(x, y), 1, false, &fonts);
                    assert!(stops(&text).contains(&typing.head().index), "{said}");
                }
                step => {
                    let can = [typing.can_undo(), typing.can_redo()][step - 8];
                    let has = if step == 8 {
                        typing.undo()
                    } else {
                        typing.redo()
                    };
                    assert_eq!(has, can);
                    assert!(seen.iter().any(|text| text == typing.text()), "{said}");
                    typing.text().clone_into(&mut text);
                }
            }
            assert_eq!(typing.text(), text, "{said}");
            seen.push(text.clone());
            assert_eq!(
                *typing.layout(&fonts),
                fonts.layout(typing.text_box(), width)
            );
            let selection = typing.selection();
            let counted = typing.to_utf16(selection.clone());
            assert_eq!(
                counted.start,
                text[..selection.start].encode_utf16().count()
            );
            assert_eq!(typing.from_utf16(counted), selection);
            let rects = typing.rects(selection, &fonts);
            assert!(rects.iter().all(|rect| rect.left <= rect.right), "{said}");
        }
        while typing.undo() {}
        assert_eq!(typing.text(), first);
    }
}
