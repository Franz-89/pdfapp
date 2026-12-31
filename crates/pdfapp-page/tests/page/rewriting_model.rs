//! Random texts, changes and numbers for a line of the original page: what must always hold, and
//! nothing that ends the program.

use std::sync::Arc;

use pdfapp_page::*;
use unicode_segmentation::UnicodeSegmentation;

use crate::object;
use crate::pieces::{CHANGES, id, line};
use crate::rewriting::{letter, style, with_text};

/// Always the same numbers: a failure can be tried again.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    fn number(&mut self) -> f64 {
        const STRANGE: [f64; 12] = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE,
            0.0,
            -0.0,
            1.0,
            -1e6,
            1e6,
            1e-300,
            1e18,
        ];
        match self.below(12) {
            0 => self.one(&STRANGE),
            1 => f64::from_bits(self.next()),
            _ => (self.next() % 2_000_000) as f64 / 1000.0 - 500.0,
        }
    }

    fn point(&mut self) -> Point {
        Point::new(self.number(), self.number())
    }

    fn quad(&mut self) -> Quad {
        if self.below(3) == 0 {
            Quad([(); 4].map(|()| self.point()))
        } else {
            self.placement().corners()
        }
    }

    fn placement(&mut self) -> Placement {
        Placement {
            center: self.point(),
            size: Size::new(self.number().abs(), self.number().abs()),
            angle: self.number(),
        }
    }

    /// Words, spaces, accents, letters that only another font has, and that none has.
    fn text(&mut self, pieces: usize) -> String {
        const PIECES: [&str; 20] = [
            "a", "b", "fi", "f", "i", "é", "e", "e\u{301}", "\u{301}", " ", " ", "ab", "1", ".",
            "€", "Ж", "日", "🇮🇹", "🇮", "\u{200d}",
        ];
        (0..self.below(pieces + 1))
            .map(|_| self.one(&PIECES))
            .collect()
    }
}

/// Lines with ligatures, accents written alone, letters that say nothing and two sizes.
fn letters(chance: &mut Chance) -> Letters {
    let mut first = style("abfie 1.é", 10.0);
    first.letters.push(letter("fi", 0.8));
    first.letters.push(letter("\u{301}", 0.0));
    first.letters.push(letter("", 0.3));
    let mut second = first.clone();
    second.shape = Matrix::IDENTITY.after(20.0, 20.0, Point::default());
    second.spacing = 1.0;
    let mut x = 0.0;
    let line = (0..chance.below(16)).map(|_| {
        let written = Written {
            style: chance.below(2) as u32,
            letter: chance.below(first.letters.len()) as u32,
            at: Point::new(x, chance.one(&[0.0, 0.0, -3.0])),
        };
        x += chance.one(&[5.0, 5.0, 8.0, 0.0, -1.0]);
        written
    });
    let line = line.collect();
    Letters::new(vec![first, second], line).unwrap()
}

fn check(letters: &Letters, text: &str, rewritten: &Rewritten) {
    let (mut covered, mut last): (usize, Option<(usize, f64)>) = (0, None);
    let mut lacking = String::new();
    for placed in &rewritten.letters {
        assert!(placed.at.is_finite());
        assert!(placed.text.start >= covered || placed.text.is_empty());
        if !placed.text.is_empty() {
            lacking.push_str(&text[covered..placed.text.start]);
            covered = placed.text.end;
        }
        let says = &text[placed.text.clone()];
        let style = &letters.styles()[placed.style as usize];
        match placed.source {
            Source::Kept(index) => {
                let index = index as usize;
                let was = letters.line()[index];
                assert_eq!(was.style, placed.style);
                assert_eq!(style.letters[was.letter as usize].text, says);
                assert_eq!(was.at.y, placed.at.y);
                if let Some((before, x)) = last {
                    assert!(before < index, "they keep their order");
                    if before + 1 == index {
                        let distance = was.at.x - letters.line()[before].at.x;
                        assert!((placed.at.x - x - distance).abs() < 1e-9);
                    }
                }
                last = Some((index, placed.at.x));
            }
            Source::Same(index) => {
                let composed = |text: &str| text.replace("e\u{301}", "é");
                let own = &style.letters[index as usize].text;
                assert_eq!(composed(own), composed(says));
                last = None;
            }
            Source::Similar(_) => last = None,
        }
    }
    lacking.push_str(&text[covered..]);
    // What has no letter is told, except what is never seen.
    for c in lacking.chars().filter(|&c| c != '\u{200d}') {
        assert!(
            rewritten.missing.contains(&c) || c == '\u{301}',
            "{c:?} in {text:?}"
        );
    }
}

#[test]
fn every_text_is_written_whole_and_what_stays_does_not_move() {
    let fonts = Fonts::new();
    let mut chance = Chance(0x11e5);
    for _ in 0..20_000 {
        let letters = letters(&mut chance);
        let old = letters.text().to_owned();
        let same = letters.rewrite(&old, &fonts);
        assert_eq!(same.letters.len(), letters.line().len(), "{old:?}");
        for (placed, written) in same.letters.iter().zip(letters.line()) {
            assert!(matches!(placed.source, Source::Kept(_)));
            assert_eq!(placed.at, written.at);
        }
        // Something else in the place of a part of it, or all another text.
        let text = if chance.below(4) == 0 {
            chance.text(12)
        } else {
            let places: Vec<usize> = (0..=old.len())
                .filter(|&at| old.is_char_boundary(at))
                .collect();
            let (a, b) = (chance.one(&places), chance.one(&places));
            let mut text = old.clone();
            text.replace_range(a.min(b)..a.max(b), &chance.text(3));
            text
        };
        let rewritten = letters.rewrite(&text, &fonts);
        check(&letters, &text, &rewritten);
        assert_eq!(rewritten, letters.rewrite(&text, &fonts));
    }
}

#[test]
fn words_that_are_not_touched_keep_their_letters() {
    let fonts = Fonts::new();
    let mut chance = Chance(0x77);
    let own = style("abcdefgh ", 10.0);
    for _ in 0..3_000 {
        // All different, so that there is only one way to see what changed.
        let mut words: Vec<String> = ["ab", "cd", "ef", "gh", "abc", "def", "fgh"]
            .map(str::to_owned)
            .into();
        let old = words.join(" ");
        let line = old.chars().enumerate().map(|(i, c)| Written {
            style: 0,
            letter: own
                .letters
                .iter()
                .position(|l| l.text == c.to_string())
                .unwrap() as u32,
            at: Point::new(i as f64 * 6.5, 0.0),
        });
        let letters = Letters::new(vec![own.clone()], line.collect()).unwrap();
        let changed = [chance.below(7), chance.below(7)];
        for word in changed {
            words[word] = chance.one(&["hhh", "", "aaaa€"]).to_owned();
        }
        let text = words.join(" ");
        let rewritten = letters.rewrite(&text, &fonts);
        let mut start = 0;
        for (i, word) in words.iter().enumerate() {
            let place = start..start + word.len();
            start = place.end + 1;
            if changed.contains(&i) {
                continue;
            }
            let mut inside = rewritten
                .letters
                .iter()
                .filter(|l| place.contains(&l.text.start) && l.text.end <= place.end);
            assert!(
                inside.all(|l| matches!(l.source, Source::Kept(_))),
                "{old:?} {text:?}"
            );
        }
    }
}

/// The same that a person does in a text box as wide as needed gives the same text in a line.
#[test]
fn writing_in_a_line_is_writing_in_a_text_box() {
    let fonts = Fonts::new();
    let mut chance = Chance(0xb0c5);
    const MOTIONS: [Motion; 8] = [
        Motion::Left,
        Motion::Right,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::TextStart,
        Motion::TextEnd,
    ];
    for _ in 0..400 {
        let letters = Arc::new(letters(&mut chance));
        let piece = with_text(&letters);
        let stop = chance.one(&[WordStop::End, WordStop::NextStart]);
        let mut of_line = Typing::in_line(&piece, letters.clone(), None, stop).unwrap();
        let mut of_box = Typing::new(TextBox::new(letters.text()), f64::INFINITY, stop);
        for _ in 0..60 {
            let (what, text) = (chance.below(9), chance.text(3));
            let (motion, extend) = (chance.one(&MOTIONS), chance.below(2) == 0);
            let (a, b) = (chance.below(30), chance.below(30));
            let selected = chance.below(8)..chance.below(8);
            let range = (chance.below(3) == 0).then_some(a.min(b)..a.max(b));
            let mut answers = Vec::new();
            for typing in [&mut of_line, &mut of_box] {
                let answer = match what {
                    0 | 1 => typing.insert(&text, range.clone()),
                    2 => typing.compose(&text, selected.clone(), range.clone()),
                    3 => {
                        typing.confirm();
                        0
                    }
                    4 => {
                        typing.delete(motion, &fonts);
                        0
                    }
                    5 => usize::from(typing.undo()),
                    6 => usize::from(typing.redo()),
                    7 => {
                        typing.select(a, b);
                        0
                    }
                    _ => {
                        typing.go(motion, extend, &fonts);
                        0
                    }
                };
                typing.input_method_finished();
                answers.push((
                    answer,
                    typing.text().to_owned(),
                    typing.head(),
                    typing.selection(),
                    typing.marked(),
                    typing.can_undo(),
                    typing.can_redo(),
                ));
            }
            assert_eq!(answers[0], answers[1]);
            check_places(&of_line, &piece, &fonts, &mut chance);
        }
    }
}

/// Where things are in a line being written.
fn check_places(typing: &Typing, piece: &Piece, fonts: &Fonts, chance: &mut Chance) {
    let text = typing.text();
    let layout = typing.layout(fonts);
    assert_eq!(layout.lines.len(), 1);
    assert_eq!(layout.lines[0].text, 0..text.len());
    let mut last = f64::NEG_INFINITY;
    for (index, _) in text.grapheme_indices(true) {
        let caret = layout.caret(TextPosition {
            index,
            at_line_end: false,
        });
        assert!(caret.x >= last);
        last = caret.x;
        // A click there puts the caret where it is drawn.
        let found = layout.position(Point::new(caret.x, 1.0));
        assert!(text.is_char_boundary(found.index));
        assert_eq!(layout.caret(found).x, caret.x);
    }
    let missing = typing.missing(fonts);
    for part in typing.substituted(fonts) {
        assert!(!text[part].chars().all(|c| missing.contains(&c)));
    }
    let point = Point::new(chance.number(), chance.number());
    assert!(text.is_char_boundary(layout.position(point).index));
    let _ = typing.rects(typing.selection(), fonts);
    if typing.marked().is_none() {
        let change = Change::new(piece, typing.line_change(Point::default()).unwrap());
        assert_eq!(change.validate(), Ok(()));
        assert!(piece.accepts(&change.to));
    }
}

fn piece(chance: &mut Chance) -> Piece {
    let mut piece = line(
        chance.below(3) as u32,
        chance.point(),
        50.0,
        chance.number(),
    );
    piece.quad = chance.quad();
    if chance.below(2) == 0 {
        piece.kind = PieceKind::Picture(Picture {
            pixels: (chance.below(3) as u32 * 100, 50),
            whole: chance.quad(),
            is_page: chance.below(2) == 0,
            is_shared: false,
            is_shaped: chance.below(2) == 0,
        });
    }
    piece
}

fn change(chance: &mut Chance) -> To {
    match chance.below(5) {
        0 => To::Gone,
        1 | 2 => To::Line(LineChange {
            text: (chance.below(2) == 0).then(|| chance.text(6)),
            moved: chance.point(),
            scale: chance.number().abs() / 100.0,
            color: Some(Color(1, 2, 3)),
        }),
        _ => To::Picture(PictureChange {
            placement: chance.placement(),
            image: (chance.below(2) == 0).then_some(ImageRef(0)),
        }),
    }
}

/// What the engine says comes from a file that anybody can have made.
#[test]
fn strange_pieces_and_changes_do_nothing_or_something_that_can_be_done() {
    let fonts = Fonts::new();
    let mut chance = Chance(0xbad);
    let all_letters = letters(&mut chance);
    let mut sound = 0;
    const HANDLES: [Handle; 5] = [
        Handle::TopLeft,
        Handle::BottomRight,
        Handle::Left,
        Handle::Rotate,
        Handle::End,
    ];
    for _ in 0..30_000 {
        let piece = piece(&mut chance);
        let to = change(&mut chance);
        let is_right = Change::new(&piece, to.clone()).validate().is_ok();
        let spot = piece.spot(Some(&to), Some(chance.number()));
        if let Some(spot) = &spot {
            sound += 1;
            assert_eq!(piece.validate(), Ok(()));
            assert!(is_right || matches!(&piece.kind, PieceKind::Picture(p) if p.pixels.0 == 0));
            let there = object(1, Rect::default(), Content::Image(ImageRef(0)));
            let there = Object {
                placement: spot.placement,
                ..there
            };
            assert_eq!(there.validate(), Ok(()), "{piece:?} {to:?}");
            assert!(spot.quad.0.iter().all(|p| p.is_finite()));
            assert!(piece.to_page(&to).is_some());
        }
        let _ = piece.accepts(&to);
        let _ = piece.bitmap_to_page(&to, Rect::new(0.0, 0.0, chance.number(), 1.0));
        if piece.validate().is_ok() && (is_right || spot.is_some()) {
            let moved = piece.moved(Some(&to), chance.point());
            assert_eq!(moved.is_none(), spot.is_none());
            if let Some(moved) = moved {
                assert!(piece.spot(Some(&moved), None).is_some());
            }
        }
        let now = match &to {
            To::Picture(change) => Some(change),
            _ => None,
        };
        let pixels = (chance.below(3) as u32, chance.next() as u32);
        if let Some(new) = piece.new_picture(now, ImageRef(1), pixels) {
            assert!(piece.spot(Some(&To::Picture(new)), None).is_some());
            assert_eq!(new.draw().len(), 1);
        }
        if let To::Line(change) = &to {
            for draw in all_letters.draw(&piece, change, &fonts) {
                assert!(matches!(draw, Draw::Fill { path, .. } if path.bounds().is_some()));
            }
        }

        let (at, reach) = (chance.point(), chance.number());
        let spots: Vec<Spot> = spot.into_iter().chain(piece.spot(None, None)).collect();
        let selected = Selected::Piece(id(chance.below(3) as u32));
        let (none, page): (&[Object], _) = (&[], PageKey(0));
        let _ = hit_page(none, &spots, page, selected, at, reach, &fonts);
        for spot in &spots {
            let _ = piece_handles(spot, reach);
            let scale = scale_line(spot, at);
            assert!((MIN_SCALE..=MAX_SCALE).contains(&scale));
            let after = resize_picture(&spot.placement, chance.one(&HANDLES), at, reach > 0.0);
            let size = after.size;
            assert!(size.width >= MIN_LENGTH && size.height >= MIN_LENGTH);
            assert!(after.center.is_finite());
            let page = Size::new(chance.number(), chance.number());
            assert!(keep_quad_on_page(spot.quad, page, reach).is_finite());
        }
    }
    assert!(sound > 3_000, "{sound}");
}

#[test]
fn broken_changes_are_an_error() {
    let mut chance = Chance(0x15);
    let mut read = 0;
    for _ in 0..5_000 {
        let mut bytes = CHANGES.as_bytes().to_vec();
        for _ in 0..1 + chance.below(2) {
            let at = chance.below(bytes.len());
            match chance.below(3) {
                0 => bytes[at] = chance.one(b"0123456789.-e{}[],:\"x"),
                1 => bytes.truncate(at.max(1)),
                _ => {
                    bytes.remove(at);
                }
            }
        }
        if let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(file) = EditFile::from_json(text)
        {
            read += 1;
            assert_eq!(file.edits.validate(), Ok(()));
            assert_eq!(EditFile::from_json(&file.to_json()), Ok(file));
        }
    }
    assert!(read > 100, "{read}");
}

#[test]
fn a_very_long_line_is_written_in_a_moment() {
    let own = style("ab ", 10.0);
    let old = "ab ".repeat(MAX_LINE_TEXT / 3);
    let line = old.bytes().enumerate().map(|(i, c)| Written {
        style: 0,
        letter: b"ab ".iter().position(|&l| l == c).unwrap() as u32,
        at: Point::new(i as f64 * 5.0, 0.0),
    });
    let letters = Letters::new(vec![own], line.collect()).unwrap();
    let fonts = Fonts::new();
    let start = std::time::Instant::now();
    for text in [
        old.replace('a', "b"),
        "Ж".repeat(MAX_LINE_TEXT / 2),
        "🇮".repeat(MAX_LINE_TEXT / 4),
    ] {
        check(&letters, &text, &letters.rewrite(&text, &fonts));
    }
    // Far more than it takes, also without optimizations on a busy machine.
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}
