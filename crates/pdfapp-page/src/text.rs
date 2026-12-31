//! Laying out the text of a box: which glyphs, where the lines wrap, where the caret goes.
//!
//! Measures here are in the box, whose top left corner is (0, 0) before it is turned. Places in the
//! text are indexes of bytes, as everywhere in Rust.

use std::collections::HashSet;
use std::ops::Range;

use harfrust::{Buffer, BufferFlags, Direction, GlyphId, ShapeOptions, ShaperFont, shape};
use unicode_normalization::char::is_combining_mark;
use unicode_segmentation::UnicodeSegmentation;

use crate::fonts::{Face, FontId, Fonts, SCRIPTS};
use crate::geometry::Point;
use crate::object::{Align, TextBox};

/// A glyph with the origin of its shape at `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub glyph: u16,
    pub at: Point,
    /// The part of the text it stands for, to copy and search. When several glyphs are needed for
    /// it, as for a letter with an accent the font does not have together, the first one has it all
    /// and the others an empty range.
    pub text: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    /// At least one, also without text: the caret needs a place.
    pub lines: Vec<LayoutLine>,
    /// Of the widest line, without the spaces at its end.
    pub width: f64,
    pub height: f64,
    /// The characters that cannot be written, each once, in the order found. There is nothing in
    /// their place: whoever shows or saves the text must say it.
    pub missing: Vec<char>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutLine {
    /// Its part of the text, with the spaces at its end and without the character that ends it.
    pub text: Range<usize>,
    pub top: f64,
    pub baseline: f64,
    /// Where the lowest letters end.
    pub bottom: f64,
    /// Where its first glyph starts.
    pub left: f64,
    /// Without the spaces at its end, which can go out of the box.
    pub width: f64,
    /// Empty in a line of the original page: see [`crate::Rewritten`].
    pub glyphs: Vec<PlacedGlyph>,
    /// Where the letters of a composition that the font does not have go: see [`StandIn`]. Empty in
    /// every text that is not being composed.
    pub stand_ins: Vec<StandIn>,
    /// The places where the caret can stop, from the start of the line to its end.
    stops: Vec<(usize, f64)>,
}

/// Letters that an input method is composing and that the fonts do not have, as while writing in
/// Japanese. They cannot be saved, but whoever writes must see them until they are confirmed: the
/// app draws them in one go with a font of the system. The room is made here, so that nothing else
/// is under them and the caret goes on.
#[derive(Clone, Debug, PartialEq)]
pub struct StandIn {
    /// The part of the text, all on one line.
    pub text: Range<usize>,
    /// Where they start, on the baseline.
    pub at: Point,
    /// The room there is. If the font of the system needs more, make them narrower.
    pub width: f64,
}

/// A place between two characters. Where a line wraps, the end of it and the start of the next one
/// are the same place in the text but not on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextPosition {
    pub index: usize,
    pub at_line_end: bool,
}

/// A vertical line in the box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub line: usize,
    pub x: f64,
    pub top: f64,
    pub bottom: f64,
}

/// What is never split: a character with its accents. Measures in font units.
struct Cluster {
    text: Range<usize>,
    glyphs: Range<usize>,
    advance: i64,
    /// The advance without the kerning with what follows: letters are kerned with spaces too, and
    /// a space typed after a word must not change how wide the word is.
    alone: i64,
    is_space: bool,
    is_tab: bool,
    /// Has room for letters that the font does not have.
    is_stand_in: bool,
}

struct Glyph {
    glyph: u16,
    x: i64,
    y: i64,
}

/// A paragraph after shaping, before it is divided in lines.
#[derive(Default)]
struct Shaped {
    clusters: Vec<Cluster>,
    glyphs: Vec<Glyph>,
    missing: Vec<char>,
    /// The distance between the places where tabs stop.
    tab: i64,
}

/// Characters, each once, in the order found.
#[derive(Default)]
struct Missing {
    order: Vec<char>,
    known: HashSet<char>,
}

impl Missing {
    fn add(&mut self, more: Vec<char>) {
        for c in more {
            if self.known.insert(c) {
                self.order.push(c);
            }
        }
    }
}

impl Fonts {
    /// Divides the text in lines at most this wide. With an infinite width only at the ends of
    /// line in the text.
    pub fn layout(&self, text: &TextBox, width: f64) -> TextLayout {
        self.layout_composing(text, width, 0..0)
    }

    /// Like [`Fonts::layout`], with room for the letters that the font does not have in a part of the
    /// text: see [`StandIn`]. Those are not in [`TextLayout::missing`].
    pub(crate) fn layout_composing(
        &self,
        text: &TextBox,
        width: f64,
        composed: Range<usize>,
    ) -> TextLayout {
        let face = self.face(text.font_id());
        let scale = text.size / face.units_per_em;
        // A hundredth of a unit is far less than anything visible, and forgives the rounding of a
        // box as wide as its text.
        let limit = width / scale + 0.01;

        let mut lines = Vec::new();
        let mut missing = Missing::default();
        let mut buffer = Some(Buffer::new());
        for paragraph in paragraphs(&text.text) {
            let mut shaped = shape_paragraph(face, &text.text, paragraph.clone(), &mut buffer);
            if !composed.is_empty() {
                shaped.make_room(face, &text.text, &composed);
            }
            divide(&text.text, paragraph, &shaped, limit, scale, &mut lines);
            missing.add(shaped.missing);
        }

        let widest = lines
            .iter()
            .fold(0.0, |widest: f64, line| widest.max(line.width));
        let box_width = if width.is_finite() { width } else { widest };
        let metrics = face.line;
        let advance = metrics.advance * text.size * text.line_spacing;
        for (i, line) in lines.iter_mut().enumerate() {
            let free = box_width - line.width;
            line.left = match text.align {
                Align::Left => 0.0,
                Align::Center => free / 2.0,
                Align::Right => free,
            };
            line.top = i as f64 * advance;
            line.baseline = line.top + metrics.ascent * text.size;
            line.bottom = line.baseline + metrics.descent * text.size;
            let origin = Point::new(line.left, line.baseline);
            for glyph in &mut line.glyphs {
                glyph.at = glyph.at + origin;
            }
            for stand_in in &mut line.stand_ins {
                stand_in.at = stand_in.at + origin;
            }
            for stop in &mut line.stops {
                stop.1 += line.left;
            }
        }
        TextLayout {
            width: widest,
            height: lines.len() as f64 * advance,
            lines,
            missing: missing.order,
        }
    }

    /// The characters of a text that a font cannot write, each once, in the order found: those it
    /// does not have, those of scripts written from right to left, and control characters.
    pub fn missing(&self, font: FontId, text: &str) -> Vec<char> {
        let face = self.face(font);
        let mut buffer = Some(Buffer::new());
        let mut missing = Missing::default();
        for paragraph in paragraphs(text) {
            missing.add(shape_paragraph(face, text, paragraph, &mut buffer).missing);
        }
        missing.order
    }
}

/// One character by itself, where the size of the font is 1.
#[derive(Clone, Debug, Default)]
pub(crate) struct Alone {
    pub glyphs: Vec<(u16, Point)>,
    pub width: f64,
    pub missing: Vec<char>,
    /// It has room and nothing to draw in it: see [`StandIn`].
    pub is_stand_in: bool,
}

impl Fonts {
    /// The glyphs of a character with its accents, or of a few of them. With `is_composed` there is
    /// room for it also when the font does not have it.
    pub(crate) fn alone(&self, font: FontId, text: &str, is_composed: bool) -> Alone {
        let face = self.face(font);
        let mut shaped = shape_paragraph(face, text, 0..text.len(), &mut Some(Buffer::new()));
        if is_composed {
            shaped.make_room(face, text, &(0..text.len()));
        }
        let scale = 1.0 / face.units_per_em;
        let mut x = 0;
        let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
        for cluster in &shaped.clusters {
            glyphs.extend(shaped.glyphs[cluster.glyphs.clone()].iter().map(|glyph| {
                let at = Point::new((x + glyph.x) as f64, -glyph.y as f64);
                (glyph.glyph, at * scale)
            }));
            x += cluster.advance;
        }
        Alone {
            glyphs,
            width: x as f64 * scale,
            missing: shaped.missing,
            is_stand_in: shaped.clusters.iter().any(|cluster| cluster.is_stand_in),
        }
    }
}

impl LayoutLine {
    /// A line of the original page, whose letters are not glyphs of the included fonts: only where the
    /// caret goes and the room for a composition.
    pub(crate) fn of_page(
        text: Range<usize>,
        (baseline, bottom): (f64, f64),
        width: f64,
        stand_ins: Vec<StandIn>,
        stops: Vec<(usize, f64)>,
    ) -> LayoutLine {
        LayoutLine {
            text,
            top: 0.0,
            baseline,
            bottom,
            left: 0.0,
            width,
            glyphs: Vec::new(),
            stand_ins,
            stops,
        }
    }
}

/// As in a terminal.
const TAB_SPACES: f64 = 8.0;

/// What ends a paragraph, by itself or with another one.
pub(crate) fn is_line_end(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// The parts between the ends of line, which all systems and Unicode write in their own way.
fn paragraphs(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let start = next?;
        let rest = &text[start..];
        let end = rest.char_indices().find(|&(_, c)| is_line_end(c));
        Some(match end {
            Some((at, c)) => {
                let length = if rest[at..].starts_with("\r\n") {
                    2
                } else {
                    c.len_utf8()
                };
                next = Some(start + at + length);
                start..start + at
            }
            None => {
                next = None;
                start..text.len()
            }
        })
    })
}

/// Written from right to left. Some of the fonts have the letters of Hebrew, but putting them in
/// the right order next to the others is not done: better to say so than to write them backwards.
fn is_right_to_left(c: char) -> bool {
    matches!(c,
        '\u{590}'..='\u{8ff}'
        | '\u{fb1d}'..='\u{fdff}'
        | '\u{fe70}'..='\u{fefe}'
        | '\u{10800}'..='\u{10fff}'
        | '\u{1e800}'..='\u{1efff}')
}

/// It cannot be written here: see [`is_right_to_left`]. The marks that are not seen change nothing.
pub(crate) fn goes_left(c: char) -> bool {
    is_right_to_left(c) && !is_ignorable(c)
}

/// Characters that are never seen by themselves, such as those that join an emoji.
fn is_ignorable(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Spaces where a line can be divided. Those that are not here hold two words together.
fn is_space(c: char) -> bool {
    matches!(c,
        ' ' | '\t' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200b}' | '\u{205f}'
        | '\u{3000}')
}

/// The script, as an index in [`SCRIPTS`]. `None` for what every script uses.
fn script(c: char) -> Option<usize> {
    match c {
        'a'..='z' | 'A'..='Z' => Some(0),
        '\0'..='\x7f' => None,
        _ if is_combining_mark(c) => None,
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => Some(1),
        '\u{400}'..='\u{52f}' | '\u{1c80}'..='\u{1c8f}' | '\u{a640}'..='\u{a69f}' => Some(2),
        _ if c.is_alphabetic() => Some(0),
        _ => None,
    }
}

fn shape_paragraph(
    face: &Face,
    text: &str,
    paragraph: Range<usize>,
    buffer: &mut Option<Buffer>,
) -> Shaped {
    let mut shaped = Shaped {
        tab: (TAB_SPACES * face.space.1 * face.units_per_em) as i64,
        ..Shaped::default()
    };
    let mut run = paragraph.start..paragraph.start;
    let mut run_script = None;
    let mut refused_until = usize::MAX;
    for (at, c) in text[paragraph.clone()].char_indices() {
        let at = paragraph.start + at;
        let after = at + c.len_utf8();
        let is_refused = goes_left(c);
        // The accent of a letter that is not written is not written either.
        if refused_until == at && (is_combining_mark(c) || is_ignorable(c)) {
            if let Some(letter) = shaped.clusters.last_mut() {
                letter.text.end = after;
            }
            refused_until = after;
            (run, run_script) = (after..after, None);
            continue;
        }
        if c.is_control() || is_refused {
            shape_run(face, text, run, run_script, buffer, &mut shaped);
            (run, run_script) = (after..after, None);
            let is_tab = c == '\t';
            if !is_tab {
                shaped.missing.push(c);
                refused_until = after;
            }
            shaped.add_special(face, at..after, is_tab);
            continue;
        }
        let this = script(c);
        if this.is_some() && run_script.is_some() && this != run_script {
            shape_run(face, text, run, run_script, buffer, &mut shaped);
            run = at..at;
        }
        run_script = this.or(run_script);
        run.end = after;
    }
    shape_run(face, text, run, run_script, buffer, &mut shaped);
    shaped
}

impl Shaped {
    /// A tab, whose width depends on where it is, or a character that is not shown.
    fn add_special(&mut self, face: &Face, text: Range<usize>, is_tab: bool) {
        let start = self.glyphs.len();
        if is_tab {
            self.glyphs.push(Glyph {
                glyph: face.space.0,
                x: 0,
                y: 0,
            });
        }
        self.clusters.push(Cluster {
            text,
            glyphs: start..self.glyphs.len(),
            advance: 0,
            alone: 0,
            is_space: is_tab,
            is_tab,
            is_stand_in: false,
        });
    }

    /// Gives a width to the letters of a composition that have no glyph.
    fn make_room(&mut self, face: &Face, text: &str, composed: &Range<usize>) {
        let mut found = HashSet::new();
        let first = self
            .clusters
            .partition_point(|cluster| cluster.text.start < composed.start);
        let mut clusters = self.clusters[first..].iter_mut().peekable();
        for (start, whole) in text[composed.clone()].grapheme_indices(true) {
            let end = composed.start + start + whole.len();
            // One picture is drawn for an emoji made of many, and one square for a Korean syllable
            // made of its letters: as wide as the widest of them.
            let mut room = whole.chars().map(room_of).fold(0.0, f64::max);
            let is_seen = room > 0.0;
            while let Some(cluster) = clusters.next_if(|cluster| cluster.text.end <= end) {
                if !is_seen || !cluster.glyphs.is_empty() {
                    continue;
                }
                cluster.advance = (std::mem::take(&mut room) * face.units_per_em) as i64;
                cluster.alone = cluster.advance;
                cluster.is_stand_in = true;
                found.extend(text[cluster.text.clone()].chars());
            }
        }
        // What is missing elsewhere too is still said.
        if !found.is_empty() {
            let outside = [&text[..composed.start], &text[composed.end..]];
            self.missing
                .retain(|c| !found.contains(c) || outside.iter().any(|part| part.contains(*c)));
        }
    }
}

/// How wide a letter that the fonts do not have is, more or less, where the size of the font is 1.
/// Chinese, Japanese and Korean letters are exactly as wide as the font is tall.
fn room_of(c: char) -> f64 {
    match c {
        _ if is_ignorable(c) || is_combining_mark(c) || c.is_control() => 0.0,
        '\u{1100}'..='\u{115f}'
        | '\u{2e80}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe6f}'
        | '\u{ff00}'..='\u{ff60}'
        | '\u{ffe0}'..='\u{ffe6}'
        | '\u{1f000}'..='\u{1faff}'
        | '\u{20000}'..='\u{3fffd}' => 1.0,
        _ => 0.6,
    }
}

/// Turns characters of one script in glyphs.
fn shape_run(
    face: &Face,
    text: &str,
    run: Range<usize>,
    script: Option<usize>,
    kept: &mut Option<Buffer>,
    shaped: &mut Shaped,
) {
    if run.is_empty() {
        return;
    }
    let script = script.unwrap_or(0);
    let mut buffer = kept.take().unwrap_or_default();
    buffer.clear();
    buffer.push_str(&text[run.clone()]);
    buffer.set_direction(Direction::LeftToRight);
    buffer.set_script(Some(SCRIPTS[script]));
    buffer.set_flags(
        BufferFlags::BEGINNING_OF_TEXT
            | BufferFlags::END_OF_TEXT
            | BufferFlags::REMOVE_DEFAULT_IGNORABLES,
    );
    let options = ShapeOptions::new().plan(Some(face.plan(script)));
    let done = shape(&ShaperFont::new(&face.font), &mut buffer, options);
    debug_assert!(done.is_ok(), "{done:?}");

    let (infos, positions) = (buffer.glyph_infos(), buffer.glyph_positions());
    if infos.is_empty() {
        // Only characters that are never seen: they are still a part of the text.
        shaped.clusters.push(Cluster {
            text: run.clone(),
            glyphs: 0..0,
            advance: 0,
            alone: 0,
            is_space: true,
            is_tab: false,
            is_stand_in: false,
        });
    }
    let metrics = face.font.glyph_metrics();
    let mut i = 0;
    while i < infos.len() {
        let cluster = infos[i].cluster;
        let count = infos[i..]
            .iter()
            .take_while(|info| info.cluster == cluster)
            .count();
        let next = infos.get(i + count).map(|info| info.cluster as usize);
        // What comes before the first cluster has no glyph: it goes with the first one.
        let start = if i == 0 { 0 } else { cluster as usize };
        let place = run.start + start..run.start + next.unwrap_or(run.len());
        let characters = &text[place.clone()];

        let first_glyph = shaped.glyphs.len();
        let mut advance = 0;
        // An accent alone, without its letter, would say something else.
        let has_letter = infos[i].glyph_id != 0;
        for (info, position) in infos[i..i + count].iter().zip(&positions[i..]) {
            if info.glyph_id != 0 && has_letter {
                shaped.glyphs.push(Glyph {
                    glyph: info.glyph_id as u16,
                    x: advance + i64::from(position.x_offset),
                    y: i64::from(position.y_offset),
                });
                advance += i64::from(position.x_advance);
            }
        }
        if infos[i..i + count].iter().any(|info| info.glyph_id == 0) {
            let charmap = face.font.charmap();
            let lacking = characters
                .chars()
                .filter(|&c| !is_ignorable(c) && charmap.map_unicode(c).is_none());
            let before = shaped.missing.len();
            shaped.missing.extend(lacking);
            if shaped.missing.len() == before {
                shaped.missing.extend(characters.chars().next());
            }
        }
        let kerning = if has_letter {
            let letter = GlyphId::new(infos[i].glyph_id);
            i64::from(positions[i].x_advance) - metrics.h_advance(letter) as i64
        } else {
            0
        };
        shaped.clusters.push(Cluster {
            is_space: characters.chars().all(|c| is_space(c) || is_ignorable(c)),
            is_tab: false,
            is_stand_in: false,
            text: place,
            glyphs: first_glyph..shaped.glyphs.len(),
            advance,
            alone: advance - kerning,
        });
        i += count;
    }
    *kept = Some(buffer);
}

/// Whether a line can end between two characters. Languages with other rules are not in the fonts.
fn can_divide(before: &str, after: char) -> bool {
    let mut back = before.chars().rev();
    let Some(last) = back.next() else {
        return false;
    };
    if is_space(last) {
        return !is_space(after);
    }
    let is_dash = matches!(last, '-' | '\u{2010}' | '\u{2013}' | '\u{2014}');
    // Not in "-5", "--option" or "2024-12".
    is_dash && after.is_alphabetic() && back.next().is_some_and(char::is_alphanumeric)
}

fn divide(
    text: &str,
    paragraph: Range<usize>,
    shaped: &Shaped,
    limit: f64,
    scale: f64,
    lines: &mut Vec<LayoutLine>,
) {
    let clusters = &shaped.clusters;
    let advance = |cluster: &Cluster, x: i64| {
        if cluster.is_tab {
            shaped.tab - x.rem_euclid(shaped.tab)
        } else {
            cluster.advance
        }
    };
    let mut line = |of: Range<usize>, place: Range<usize>| {
        let mut x = 0;
        let mut width = 0;
        let mut glyphs = Vec::new();
        let mut stand_ins: Vec<StandIn> = Vec::new();
        let mut stops = Vec::with_capacity(of.len() + 1);
        for cluster in &clusters[of.clone()] {
            stops.push((cluster.text.start, x as f64 * scale));
            for (i, glyph) in shaped.glyphs[cluster.glyphs.clone()].iter().enumerate() {
                let end = if i == 0 {
                    cluster.text.end
                } else {
                    cluster.text.start
                };
                glyphs.push(PlacedGlyph {
                    glyph: glyph.glyph,
                    at: Point::new((x + glyph.x) as f64, -glyph.y as f64) * scale,
                    text: cluster.text.start..end,
                });
            }
            if cluster.is_stand_in {
                let room = cluster.advance as f64 * scale;
                match stand_ins.last_mut() {
                    // Together, so that letters that change shape beside each other do.
                    Some(last) if last.text.end == cluster.text.start => {
                        last.text.end = cluster.text.end;
                        last.width += room;
                    }
                    _ => stand_ins.push(StandIn {
                        text: cluster.text.clone(),
                        at: Point::new(x as f64 * scale, 0.0),
                        width: room,
                    }),
                }
            }
            if !cluster.is_space {
                width = x + cluster.alone;
            }
            x += advance(cluster, x);
        }
        // After a letter that ends the line, where it ends: there is nothing to be kerned with.
        let ends_with_letter = clusters[of].last().is_some_and(|last| !last.is_space);
        let end = if ends_with_letter { width } else { x };
        stops.push((place.end, end as f64 * scale));
        lines.push(LayoutLine {
            text: place,
            top: 0.0,
            baseline: 0.0,
            bottom: 0.0,
            left: 0.0,
            width: width as f64 * scale,
            glyphs,
            stand_ins,
            stops,
        });
    };

    let (mut start, mut i, mut x) = (0, 0, 0);
    let mut last_place = None;
    while i < clusters.len() {
        let cluster = &clusters[i];
        if !cluster.is_space && i > start && (x + cluster.alone) as f64 > limit {
            // A word longer than the box is divided where the box ends.
            let end = last_place.take().unwrap_or(i);
            line(
                start..end,
                clusters[start].text.start..clusters[end].text.start,
            );
            (start, i, x) = (end, end, 0);
            continue;
        }
        x += advance(cluster, x);
        i += 1;
        if let Some(next) = clusters.get(i)
            && let Some(c) = text[next.text.clone()].chars().next()
            && can_divide(&text[paragraph.start..next.text.start], c)
        {
            last_place = Some(i);
        }
    }
    let first = clusters
        .get(start)
        .map_or(paragraph.start, |c| c.text.start);
    line(start..clusters.len(), first..paragraph.end);
}

impl TextLayout {
    /// Where the caret is drawn. An index inside a character counts as the start of it, one after
    /// the text as its end.
    pub fn caret(&self, at: TextPosition) -> Caret {
        let next = self
            .lines
            .partition_point(|line| line.text.start <= at.index);
        let mut line = next.saturating_sub(1);
        if at.at_line_end && line > 0 && self.lines[line - 1].text.end == at.index {
            line -= 1;
        }
        let found = &self.lines[line];
        let stop = found.stops.partition_point(|&(index, _)| index <= at.index);
        Caret {
            line,
            x: found.stops[stop.saturating_sub(1)].1,
            top: found.top,
            bottom: found.bottom,
        }
    }

    /// The place between two characters nearest to a point of the box, also when it is out of the
    /// text.
    pub fn position(&self, at: Point) -> TextPosition {
        let below = self.lines.partition_point(|line| line.top <= at.y);
        let number = below.saturating_sub(1);
        let line = &self.lines[number];
        let after = line.stops.partition_point(|&(_, x)| x <= at.x);
        let index = match (line.stops.get(after.wrapping_sub(1)), line.stops.get(after)) {
            (Some(left), Some(right)) if at.x - left.1 > right.1 - at.x => right.0,
            (Some(left), _) => left.0,
            (None, Some(right)) => right.0,
            (None, None) => line.text.start,
        };
        let next = self.lines.get(number + 1);
        TextPosition {
            index,
            at_line_end: next.is_some_and(|next| next.text.start == index),
        }
    }

    /// The place of the text that a double click is about: on the line where the caret would go, the
    /// character under the point, or the nearest one that is not a space.
    pub(crate) fn nearest_character(&self, at: Point, text: &str) -> usize {
        let below = self.lines.partition_point(|line| line.top <= at.y);
        let line = &self.lines[below.saturating_sub(1)];
        let after = line.stops.partition_point(|&(_, x)| x <= at.x);
        if after == 0 || after < line.stops.len() {
            return line.stops[after.saturating_sub(1)].0;
        }
        let words = text[line.text.clone()].trim_end_matches(is_space);
        let last = words.char_indices().next_back();
        line.text.start + last.map_or(0, |(start, _)| start)
    }

    /// The character under a point of the box, with its accents.
    pub fn character(&self, at: Point) -> Option<Range<usize>> {
        let line = self
            .lines
            .iter()
            .find(|line| line.top <= at.y && at.y < line.bottom)?;
        let pair = line
            .stops
            .windows(2)
            .find(|pair| pair[0].1 <= at.x && at.x < pair[1].1)?;
        Some(pair[0].0..pair[1].0)
    }
}
