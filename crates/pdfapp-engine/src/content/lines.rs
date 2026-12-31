//! Joins the letters of a page into the lines that a person sees. A PDF has no lines: programs
//! write whole ones, words, or a letter at a time, in any order.
//!
//! The distances are those of a trial on some hundred real pages, where about 96 lines in 100 were
//! right. They are parts of the size of the letters.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use pdfapp_page::{Point, Quad, Rect};

use super::obstacles::{Obstacle, obstacles};
use super::reading::{self, Seen};
use super::{Color, Letter, PageContent, Show, shared};

/// Letters farther than this are in two lines, or in two columns.
const GAP: f64 = 1.5;

/// Pieces whose base lines are as near as this are on the same row.
const SAME_ROW: f64 = 0.12;

/// Words are not farther than this, unless the text is spread to fill its line.
const WORD_GAP: f64 = 0.75;

/// How far the letters go above and below their base line.
const ABOVE: f64 = 1.0;
const BELOW: f64 = 0.32;

/// A page of strangers can have a hundred thousand pieces, each to compare with all the others.
/// After as many comparisons they stay as they are: some hundredths of a second.
const MOST_COMPARED: usize = 20_000_000;

#[derive(Clone, Debug)]
pub struct Line {
    /// Its place in the list. It is the same each time the page is read.
    pub id: u32,
    /// On the page as it is seen, in points: from the top left corner of its first letter as who
    /// reads it holds the page, clockwise.
    pub quad: Quad,
    /// Where it starts on the base line of its largest letters, on the page as it is written: its
    /// left end, also when it is read from the right.
    pub start: Point,
    /// Where it goes from there, one unit long.
    pub direction: Point,
    /// As it is read. Spaces are added where the letters are apart.
    pub text: String,
    /// In the order in which they are seen, from the start of the line.
    pub letters: Vec<InLine>,
    /// Letters of its operators of which nothing is seen, because something cuts them, in
    /// [`PageContent::letters`]. They are not in the text: whoever moves or deletes the line must take
    /// them too.
    pub unseen: Vec<u32>,
    /// A part of the line is not seen: some letters, or a piece of one.
    pub is_cut: bool,
    /// Of its largest letters on the page as it is seen, in points.
    pub size: f64,
    /// All its letters are as large.
    pub is_one_size: bool,
    /// `None` when there are more, or when it is one that [`Color`] cannot say.
    pub color: Option<Color>,
    pub is_one_color: bool,
    /// The last of its operators in [`PageContent::painted`]: what comes later is over it.
    pub painted: u32,
    /// What does not let a person change it.
    pub obstacles: Vec<Obstacle>,
}

impl Line {
    /// With the copies, and with those that nobody sees.
    pub fn all_letters(&self) -> impl Iterator<Item = u32> {
        let letters = self.letters.iter().map(|one| one.letter);
        letters.chain(self.unseen.iter().copied())
    }
}

/// A letter in a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InLine {
    /// In [`PageContent::letters`].
    pub letter: u32,
    /// Its characters, as bytes of the text of the line. Empty for a copy of another letter, and
    /// for those whose characters are given together with the ones before.
    pub text: Range<u32>,
    /// Drawn over the same letter, to make it bolder or to put a shadow under it.
    pub is_copy: bool,
}

/// A letter on the axis of its line.
#[derive(Clone, Copy)]
struct Placed {
    index: u32,
    start: f64,
    end: f64,
    /// Of another line that says the same, under this one.
    is_shadow: bool,
}

/// Letters one after the other. First some of one operator, then more and more.
struct Piece {
    /// Of the direction in which it is read, in whole degrees.
    angle: i32,
    direction: Point,
    /// Where its base line is, across the direction. Larger is higher.
    base: f64,
    start: f64,
    end: f64,
    size: f64,
    is_invisible: bool,
    clip: Option<Rect>,
    /// Something cuts it at its start, or at its end: what is beside it is another text.
    is_cut: (bool, bool),
    /// Of some letters only a part is seen.
    is_partial: bool,
    /// Letters of the same operators of which nothing is seen.
    unseen: Vec<u32>,
    /// Made of more than one.
    is_joined: bool,
    letters: Vec<Placed>,
}

impl Piece {
    /// Only those of one kind can be in a line. The words that a program recognised in a scan are not
    /// a part of those that a person sees beside them.
    fn kind(&self) -> (i32, bool) {
        (self.angle, self.is_invisible)
    }

    /// Whether one is cut on the side of the other, and not by what cuts both, as a text that is too
    /// long for its cell in a table: they are two texts.
    fn is_severed_from(&self, other: &Piece) -> bool {
        let is_before = self.start <= other.start;
        let (first, second) = if is_before {
            (self, other)
        } else {
            (other, self)
        };
        (first.is_cut.1 || second.is_cut.0) && first.clip != second.clip
    }

    /// How far apart two pieces can be and be a line, as a part of their size.
    fn reach(&self, other: &Piece) -> f64 {
        let boxes = self.clip.zip(other.clip);
        // Words can have each a box of its own, and so have the cells of a table, which are farther.
        if boxes.is_some_and(|(a, b)| shared(a, b).is_none()) {
            0.5
        } else {
            GAP
        }
    }

    fn join(&mut self, other: Piece) {
        if other.start < self.start {
            self.is_cut.0 = other.is_cut.0;
        }
        if other.end >= self.end {
            (self.is_cut.1, self.clip) = (other.is_cut.1, other.clip);
        }
        self.unseen.extend(other.unseen);
        self.is_partial |= other.is_partial;
        self.start = self.start.min(other.start);
        self.end = self.end.max(other.end);
        self.is_joined = true;
        self.letters.extend(other.letters);
    }
}

struct Row {
    base: f64,
    size: f64,
    pieces: Vec<Piece>,
    /// The white between them that is wider than between two words, from the start.
    gaps: Vec<(f64, f64)>,
}

/// The lines of a page, in the order in which they are seen: from the top, level ones first.
pub fn of(page: &PageContent) -> Vec<Line> {
    let (mut unseen, seen): (Vec<Piece>, Vec<Piece>) = pieces(page)
        .into_iter()
        .partition(|piece| piece.letters.is_empty());
    let (mut ink, mut blank): (Vec<Piece>, Vec<Piece>) = seen.into_iter().partition(|piece| {
        let mut letters = piece.letters.iter();
        letters.any(|one| !is_blank(&page.letters[one.index as usize]))
    });
    let kinds: BTreeSet<(i32, bool)> = ink.iter().map(Piece::kind).collect();
    let mut left = MOST_COMPARED;
    let mut lines = Vec::new();
    for kind in kinds {
        let of_angle = |piece: &mut Piece| piece.kind() == kind;
        let mut chains = chains(rows(ink.extract_if(.., of_angle).collect()));
        chains = with_small(chains, &mut left);
        // Spaces never start a line.
        for piece in blank.extract_if(.., of_angle) {
            let near = |chain: &&mut Piece| {
                (piece.base - chain.base).abs() < SAME_ROW * chain.size
                    && piece.start < chain.end + GAP * chain.size
                    && piece.end > chain.start - 0.5 * chain.size
            };
            left = left.saturating_sub(chains.len());
            if left > 0
                && let Some(chain) = chains.iter_mut().find(near)
            {
                chain.letters.extend(piece.letters);
            }
        }
        let mut chains = close(chains, &mut left);
        with_unseen(
            &mut chains,
            unseen.extract_if(.., of_angle).collect(),
            &mut left,
        );
        lines.extend(chains);
    }
    lines.sort_by_cached_key(|line| seen_place(page, line));
    let mut said = reading::Said::default();
    let lines = with_shadows(page, lines).into_iter().zip(0..);
    lines
        .map(|(piece, id)| line(page, piece, id, &mut said))
        .collect()
}

/// Where a line is as the page is seen: its angle, how far down it is, how far along. Whole numbers, so
/// that what is on one row stays together.
fn seen_place(page: &PageContent, line: &Piece) -> (i64, i64, i64) {
    let origin = page.to_view.apply(Point::default());
    let along = page.to_view.apply(line.direction) - origin;
    let along = along * (1.0 / along.length());
    let down = Point::new(-along.y, along.x);
    let across = Point::new(-line.direction.y, line.direction.x);
    let start = line.direction * line.start + across * line.base;
    let start = page.to_view.apply(start);
    let angle = -along.y.atan2(along.x).to_degrees().round();
    let whole = |points: f64, parts: f64| (points * parts).round() as i64;
    (
        (angle as i64).rem_euclid(360),
        whole(start.dot(down), 1.0),
        whole(start.dot(along), 1000.0),
    )
}

/// How much is seen of a letter, after all that cuts it and the edge of the page.
#[derive(Clone, Copy, PartialEq)]
enum Sight {
    Whole,
    /// With whether its start and its end are out.
    Part(bool, bool),
    Nothing,
}

fn sight(page: &PageContent, show: &Show, letter: &Letter) -> Sight {
    /// Of a box a little larger than the letter, which nobody misses.
    const WHOLE: f64 = 0.75;
    const NOTHING: f64 = 0.02;
    let sides = match show.state.clip {
        Some(clip) => match shared(clip, page.sides) {
            Some(sides) => sides,
            None => return Sight::Nothing,
        },
        None => page.sides,
    };
    let to_page = show.to_page();
    let up = Point::new(to_page.c, to_page.d) * (show.state.size * show.em);
    let across = Point::new(to_page.a, to_page.b) * show.state.size;
    // A vertical letter has its line in the middle.
    let (over, under) = if page.font(show).is_vertical {
        (across * 0.5, across * -0.5)
    } else {
        (up * 0.8, up * -0.2)
    };
    let corners = [letter.start, letter.end].map(|end| [end + over, end + under]);
    let Some(around) = Rect::around(corners.into_iter().flatten()) else {
        return Sight::Nothing;
    };
    let is_out = |end: Point| {
        let middle = end + (over + under) * 0.5;
        middle.x < sides.left
            || middle.x > sides.right
            || middle.y < sides.top
            || middle.y > sides.bottom
    };
    let (starts_out, ends_out) = (is_out(letter.start), is_out(letter.end));
    let area = |rect: Rect| (rect.right - rect.left) * (rect.bottom - rect.top);
    let whole = area(around);
    // Some letters have no width, as the accents of other ones.
    let part = if whole > 0.0 {
        shared(around, sides).map_or(0.0, area) / whole
    } else {
        f64::from(u8::from(!starts_out))
    };
    if part <= NOTHING {
        Sight::Nothing
    } else if part < WHOLE {
        Sight::Part(starts_out, ends_out)
    } else {
        Sight::Whole
    }
}

fn is_blank(letter: &Letter) -> bool {
    let characters = letter.characters.as_deref();
    characters.is_some_and(|characters| characters.trim().is_empty())
}

/// The letters of each operator, cut where they are apart.
fn pieces(page: &PageContent) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for show in &page.shows {
        let (size, to_page) = (show.size(), show.to_page());
        let is_seen = size > 0.0 && show.state.stretch != 0.0;
        if show.is_hidden || !is_seen {
            continue;
        }
        let along = if page.font(show).is_vertical {
            Point::new(-to_page.c, -to_page.d) * show.state.size.signum()
        } else {
            let turned = (show.state.size * show.state.stretch).signum();
            Point::new(to_page.a, to_page.b) * turned
        };
        if along.length() == 0.0 {
            continue;
        }
        let direction = along * (1.0 / along.length());
        let angle = direction.y.atan2(direction.x).to_degrees().round() as i32;
        let angle = angle.rem_euclid(360);
        let mut current: Option<Piece> = None;
        let (mut unseen, mut is_partial) = (Vec::new(), false);
        for index in show.letters.clone() {
            let letter = &page.letters[index as usize];
            let is_cut = match sight(page, show, letter) {
                Sight::Whole => (false, false),
                Sight::Part(start, end) => {
                    is_partial = true;
                    (start, end)
                }
                Sight::Nothing => {
                    unseen.push(index);
                    if let Some(piece) = &mut current {
                        piece.is_cut.1 = true;
                    }
                    continue;
                }
            };
            let placed = Placed {
                index,
                start: letter.start.dot(direction),
                end: letter.end.dot(direction),
                is_shadow: false,
            };
            if let Some(piece) = &mut current {
                let gap = (placed.start - piece.end) / size;
                if -1.0 < gap && gap < GAP {
                    piece.end = piece.end.max(placed.end);
                    piece.is_cut.1 = is_cut.1;
                    piece.is_partial |= std::mem::take(&mut is_partial);
                    piece.letters.push(placed);
                    piece.unseen.append(&mut unseen);
                    continue;
                }
            }
            let across = Point::new(-direction.y, direction.x);
            pieces.extend(current.replace(Piece {
                angle,
                direction,
                base: letter.start.dot(across),
                start: placed.start,
                end: placed.end,
                size,
                is_invisible: show.is_invisible(),
                clip: show.state.clip,
                is_cut: (is_cut.0 || !unseen.is_empty(), is_cut.1),
                is_partial: std::mem::take(&mut is_partial),
                unseen: std::mem::take(&mut unseen),
                is_joined: false,
                letters: vec![placed],
            }));
        }
        if let Some(piece) = &mut current {
            piece.unseen.append(&mut unseen);
        } else if let [first, .., last] | [first @ last] = unseen[..] {
            // Nothing of it is seen: it can be the rest of a line that is cut.
            let (first, last) = (&page.letters[first as usize], &page.letters[last as usize]);
            let across = Point::new(-direction.y, direction.x);
            current = Some(Piece {
                angle,
                direction,
                base: first.start.dot(across),
                start: first.start.dot(direction),
                end: last.end.dot(direction),
                size,
                is_invisible: show.is_invisible(),
                clip: show.state.clip,
                is_cut: (true, true),
                is_partial: false,
                unseen,
                is_joined: false,
                letters: Vec::new(),
            });
        }
        pieces.extend(current);
    }
    pieces
}

/// From the top, each with its pieces from the start.
fn rows(mut pieces: Vec<Piece>) -> Vec<Row> {
    pieces.sort_by(|a, b| {
        let by_height = b.base.total_cmp(&a.base);
        by_height.then(a.start.total_cmp(&b.start))
    });
    let mut rows: Vec<Row> = Vec::new();
    for piece in pieces {
        // Not only the last: small letters are often a little higher than the large ones beside.
        let mut last = rows.iter_mut().rev().take(6);
        let row =
            last.find(|row| (row.base - piece.base).abs() < SAME_ROW * row.size.min(piece.size));
        match row {
            Some(row) => row.pieces.push(piece),
            None => rows.push(Row {
                base: piece.base,
                size: piece.size,
                pieces: vec![piece],
                gaps: Vec::new(),
            }),
        }
    }
    for row in &mut rows {
        row.pieces.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut last_end: Option<f64> = None;
        for piece in &row.pieces {
            let end = last_end.unwrap_or(piece.start);
            if piece.start - end > WORD_GAP * row.size.min(piece.size) {
                row.gaps.push((end, piece.start));
            }
            last_end = Some(last_end.map_or(piece.end, |end| end.max(piece.end)));
        }
    }
    rows
}

/// Joins the pieces of each row that are near, but not over the white between two columns.
fn chains(rows: Vec<Row>) -> Vec<Piece> {
    let shapes: Vec<(f64, Vec<(f64, f64)>)> = rows
        .iter()
        .map(|row| (row.base, row.gaps.clone()))
        .collect();
    let mut chains = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        let mut current: Option<Piece> = None;
        for piece in row.pieces {
            if let Some(chain) = &mut current {
                let gap = piece.start - chain.end;
                let larger = piece.size.max(chain.size);
                let smaller = piece.size.min(chain.size);
                let is_near = gap < chain.reach(&piece) * larger.min(1.6 * smaller)
                    && !chain.is_severed_from(&piece);
                let white = (chain.end, piece.start);
                if is_near && !(gap > WORD_GAP * larger && is_gutter(&shapes, index, white, larger))
                {
                    chain.join(piece);
                    chain.size = larger;
                    continue;
                }
            }
            let base = row.base;
            chains.extend(current.replace(Piece { base, ..piece }));
        }
        chains.extend(current);
    }
    chains
}

/// Whether two other rows nearby are white in the same place: a word gap does not repeat.
fn is_gutter(
    rows: &[(f64, Vec<(f64, f64)>)],
    index: usize,
    (start, end): (f64, f64),
    size: f64,
) -> bool {
    /// More rows than this are not so near.
    const NEAR: usize = 40;
    let base = rows[index].0;
    let is_white = |(row, gaps): &&(f64, Vec<(f64, f64)>)| {
        let after = gaps.partition_point(|gap| gap.1 <= start);
        let mut gaps = gaps[after..].iter().take_while(|gap| gap.0 < end);
        (row - base).abs() < 4.5 * size
            && gaps.any(|gap| gap.1.min(end) - gap.0.max(start) > 0.5 * size)
    };
    let before = rows[..index].iter().rev().take(NEAR).filter(is_white);
    let after = rows[index + 1..].iter().take(NEAR).filter(is_white);
    before.chain(after).take(2).count() == 2
}

/// Puts what is raised or lowered in the line that it touches.
fn with_small(mut chains: Vec<Piece>, left: &mut usize) -> Vec<Piece> {
    chains.sort_by(|a, b| b.size.total_cmp(&a.size));
    let mut lines: Vec<Piece> = Vec::new();
    for chain in chains {
        *left = left.saturating_sub(lines.len());
        let touches = |line: &&mut Piece| {
            let size = line.size;
            let up = (chain.base - line.base) / size;
            chain.size < 0.85 * size
                && (-0.45..0.75).contains(&up)
                && chain.start < line.end + 0.35 * size
                && chain.end > line.start - 0.35 * size
                && chain.end - chain.start < 6.0 * size
                && !chain.is_severed_from(line)
        };
        let line = (*left > 0)
            .then(|| lines.iter_mut().find(touches))
            .flatten();
        match line {
            Some(line) => line.join(chain),
            None => lines.push(chain),
        }
    }
    lines
}

/// Joins what was apart only because something raised is between.
fn close(mut chains: Vec<Piece>, left: &mut usize) -> Vec<Piece> {
    chains.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut index = 0;
    while index < chains.len() {
        *left = left.saturating_sub(chains.len() - index);
        if *left == 0 {
            break;
        }
        let line = &chains[index];
        let follows = |next: &Piece| {
            let gap = (next.start - line.end) / line.size.max(next.size);
            (line.base - next.base).abs() < SAME_ROW * line.size.min(next.size)
                && (-0.1..0.6).contains(&gap)
                && !line.is_severed_from(next)
        };
        let next = chains[index + 1..].iter().position(follows);
        match next.filter(|_| line.is_joined) {
            Some(next) => {
                let next = chains.remove(index + 1 + next);
                chains[index].join(next);
            }
            None => index += 1,
        }
    }
    chains
}

/// Tells each line that is cut which letters go on from it, though nobody sees them.
fn with_unseen(lines: &mut [Piece], mut unseen: Vec<Piece>, left: &mut usize) {
    // Where each line gets to, with those.
    let mut ends: Vec<(f64, f64)> = lines.iter().map(|line| (line.start, line.end)).collect();
    unseen.sort_by(|a, b| a.start.total_cmp(&b.start));
    for is_after in [true, false] {
        let mut rest = Vec::new();
        for piece in unseen {
            *left = left.saturating_sub(lines.len());
            let goes_on = |(line, end): (&Piece, &(f64, f64))| {
                let gap = if is_after {
                    piece.start - end.1
                } else {
                    end.0 - piece.end
                };
                let is_cut = if is_after {
                    line.is_cut.1
                } else {
                    line.is_cut.0
                };
                is_cut
                    && line.clip == piece.clip
                    && (line.base - piece.base).abs() < SAME_ROW * line.size
                    && (-line.size..GAP * line.size).contains(&gap)
            };
            let found = lines.iter().zip(&ends).position(goes_on);
            match found.filter(|_| *left > 0) {
                Some(index) => {
                    ends[index].0 = ends[index].0.min(piece.start);
                    ends[index].1 = ends[index].1.max(piece.end);
                    lines[index].unseen.extend(piece.unseen);
                }
                None => rest.push(piece),
            }
        }
        // The other way from the nearest too.
        rest.reverse();
        unseen = rest;
    }
}

/// Puts each shadow in the line that it is under: another line that says the same almost in the
/// same place. Whatever happens to one happens to both.
fn with_shadows(page: &PageContent, mut lines: Vec<Piece>) -> Vec<Piece> {
    /// A shadow is one of the next lines.
    const NEAR: usize = 8;
    let characters = |piece: &Piece| {
        let mut letters = piece.letters.clone();
        letters.sort_by(|a, b| a.start.total_cmp(&b.start));
        let letters = letters.iter();
        let characters = letters.map(|one| page.letters[one.index as usize].characters.clone());
        characters.collect::<Vec<_>>()
    };
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        let near = 0.35 * line.size;
        let is_same = |next: &Piece| {
            next.angle == line.angle
                && (next.base - line.base).abs() < near
                && (next.start - line.start).abs() < near
                && next.letters.len() == line.letters.len()
                && characters(next) == characters(line)
        };
        let next = lines[index + 1..].iter().take(NEAR).position(is_same);
        let Some(next) = next else {
            index += 1;
            continue;
        };
        let mut under = lines.remove(index + 1 + next);
        // What is painted last is seen whole, unless nobody sees it, as the words that a program recognised.
        let last = |piece: &Piece| {
            let index = piece.letters.iter().map(|one| one.index).max();
            (!piece.is_invisible, index)
        };
        if last(&under) > last(&lines[index]) {
            std::mem::swap(&mut under, &mut lines[index]);
        }
        for letter in &mut under.letters {
            letter.is_shadow = true;
        }
        lines[index].letters.extend(under.letters);
        lines[index].unseen.extend(under.unseen);
    }
    lines
}

fn line(page: &PageContent, mut piece: Piece, id: u32, said: &mut reading::Said) -> Line {
    piece.letters.sort_by(|a, b| a.start.total_cmp(&b.start));
    let (text, letters) = reading::text(page, &seen(page, &piece.letters), said);
    let has_copies = letters.iter().any(|one| one.is_copy);
    let shows: BTreeSet<u32> = piece
        .letters
        .iter()
        .filter(|one| !one.is_shadow)
        .map(|one| &page.letters[one.index as usize])
        .filter(|letter| !is_blank(letter))
        .map(|letter| letter.show)
        .collect();
    let shows: Vec<&Show> = shows
        .iter()
        .map(|&show| &page.shows[show as usize])
        .collect();
    let paint = shows[0].paint();
    let is_one_color = shows
        .iter()
        .all(|show| page.is_same_paint(paint, show.paint()));
    let is_as_large = |show: &&Show| (show.size() - piece.size).abs() < 0.01 * piece.size;
    let scale = page.to_view.a.hypot(page.to_view.b);
    let across = Point::new(-piece.direction.y, piece.direction.x);
    let largest = shows
        .iter()
        .find(|show| is_as_large(show))
        .unwrap_or(&shows[0]);
    let base = page.letters(largest)[0].start.dot(across);
    Line {
        id,
        quad: quad(page, &piece),
        start: piece.direction * piece.start + across * base,
        direction: piece.direction,
        obstacles: obstacles(page, &text, &letters, has_copies),
        text,
        letters,
        is_cut: piece.is_partial || !piece.unseen.is_empty(),
        unseen: piece.unseen,
        size: piece.size * scale,
        is_one_size: shows.iter().all(is_as_large),
        color: paint.color.filter(|_| is_one_color),
        is_one_color,
        painted: shows.iter().map(|show| show.painted).max().unwrap_or(0),
    }
}

/// What the place of each letter says. They come from the start of the line.
fn seen(page: &PageContent, letters: &[Placed]) -> Vec<Seen> {
    let (shadows, letters): (Vec<Placed>, Vec<Placed>) =
        letters.iter().partition(|one| one.is_shadow);
    /// As many as the times that a letter is drawn to make it bold.
    const COPIES: usize = 4;
    let mut last_end: Option<f64> = None;
    let mut seen = Vec::with_capacity(letters.len());
    for (index, one) in letters.iter().enumerate() {
        let letter = &page.letters[one.index as usize];
        let size = page.show(letter).size();
        let is_same = |before: &Placed| {
            let other = &page.letters[before.index as usize];
            let near = (0.08 * size).max(0.5 * (one.end - one.start));
            other.show != letter.show
                && one.start - before.start < near
                && other.characters == letter.characters
                && (letter.characters.is_some() || other.code == letter.code)
        };
        let mut before = letters[..index].iter().rev().take(COPIES);
        seen.push(Seen {
            letter: one.index,
            is_apart: last_end.is_some_and(|end| one.start - end > 0.17 * size),
            is_copy: !is_blank(letter) && before.any(is_same),
        });
        last_end = Some(last_end.map_or(one.end, |end| end.max(one.end)));
    }
    // Two words that are partly in the same place can have a letter in common by chance.
    let mut copied: HashMap<u32, (usize, usize)> = HashMap::new();
    let show = |one: &Seen| page.letters[one.letter as usize].show;
    for one in &seen {
        if !is_blank(&page.letters[one.letter as usize]) {
            let (copies, all) = copied.entry(show(one)).or_default();
            *copies += usize::from(one.is_copy);
            *all += 1;
        }
    }
    for one in &mut seen {
        one.is_copy &= copied
            .get(&show(one))
            .is_some_and(|(copies, all)| copies * 2 > *all);
    }
    seen.extend(shadows.iter().map(|one| Seen {
        letter: one.index,
        is_apart: false,
        is_copy: true,
    }));
    seen
}

fn quad(page: &PageContent, piece: &Piece) -> Quad {
    let direction = piece.direction;
    let across = Point::new(-direction.y, direction.x);
    let (mut top, mut bottom) = (f64::NEG_INFINITY, f64::INFINITY);
    for one in &piece.letters {
        let letter = &page.letters[one.index as usize];
        let show = page.show(letter);
        let (size, base) = (show.size(), letter.start.dot(across));
        // A vertical letter has its line in the middle.
        let (above, below) = if page.font(show).is_vertical {
            (0.5, 0.5)
        } else {
            (ABOVE, BELOW)
        };
        top = top.max(base + above * size);
        bottom = bottom.min(base - below * size);
    }
    let corner = |along: f64, up: f64| page.to_view.apply(direction * along + across * up);
    Quad([
        corner(piece.start, top),
        corner(piece.end, top),
        corner(piece.end, bottom),
        corner(piece.start, bottom),
    ])
}
