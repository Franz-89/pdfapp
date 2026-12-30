//! Writing in a text box: the caret, the selection, the composition of an input method and undo,
//! the same on every system.
//!
//! The system only gives keys and text, and asks where things are. Places in the text are indexes of
//! bytes, as everywhere in Rust: an index inside a character counts as its start, one after the
//! text as its end, so an app can pass on whatever its system says. Measures are in the box, as in
//! [`TextLayout`].

use std::cell::OnceCell;
use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::draw::{Draw, draw_text};
use crate::edits::MAX_TEXT;
use crate::fonts::Fonts;
use crate::geometry::{Point, Rect};
use crate::object::{Placement, TextBox};
use crate::text::{Caret, StandIn, TextLayout, TextPosition};

mod undo;

use undo::{Kind, Step, Steps};

/// Where a key brings the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// Of the line as it is seen, wherever it wraps.
    LineStart,
    LineEnd,
    Up,
    Down,
    /// From the start of a paragraph, the start of the one before.
    ParagraphStart,
    /// From the end of a paragraph, the end of the next one.
    ParagraphEnd,
    TextStart,
    TextEnd,
}

/// Where the movement by words to the right stops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WordStop {
    /// At the end of the word, as on the Mac and in GTK.
    #[default]
    End,
    /// At the start of the next one, as on Windows.
    NextStart,
}

/// The parts of a text that a screen reader goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// With its accents.
    Character,
    /// With the spaces after it.
    Word,
    /// As it is seen.
    Line,
    /// Without the character that ends it.
    Paragraph,
    All,
}

/// What the pointer selected when it was pressed, and keeps selected while it is dragged.
#[derive(Clone, Debug, PartialEq)]
struct Grab {
    origin: Range<usize>,
    clicks: u32,
}

/// A text box being written in.
///
/// It lays out the text once after each change, when something that needs it is asked.
#[derive(Clone, Debug)]
pub struct Typing {
    text: TextBox,
    width: f64,
    most: usize,
    word_stop: WordStop,
    /// The other end of the selection, which does not move with it.
    anchor: usize,
    head: TextPosition,
    /// The composition of an input method: it is in the text, but not confirmed yet.
    marked: Option<Range<usize>>,
    /// What the composition has changed until now, to undo it all at once.
    composing: Option<Step>,
    /// Where the caret would like to be while it goes up and down through shorter lines.
    wanted_x: Option<f64>,
    grab: Option<Grab>,
    steps: Steps,
    layout: OnceCell<TextLayout>,
}

fn at(index: usize) -> TextPosition {
    TextPosition {
        index,
        at_line_end: false,
    }
}

/// Only letters, spaces and tabs, with the ends of line all alike, whatever was pasted.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(
            ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'],
            "\n",
        )
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

/// Whether a step of undo can hold it together with what was typed before: a letter with its
/// accents, or a space.
fn is_one_character(text: &str) -> bool {
    text.graphemes(true).nth(1).is_none() && !text.is_empty()
}

impl Typing {
    /// Starts writing in a box of this width, with the caret at the end of its text. The ends of
    /// line of the text become all alike.
    pub fn new(mut text: TextBox, width: f64, word_stop: WordStop) -> Typing {
        text.text = plain(&text.text);
        let end = text.text.len();
        Typing {
            text,
            width,
            most: MAX_TEXT,
            word_stop,
            anchor: end,
            head: at(end),
            marked: None,
            composing: None,
            wanted_x: None,
            grab: None,
            steps: Steps::default(),
            layout: OnceCell::new(),
        }
    }

    /// The text stops at so many bytes, when a list has no room for [`MAX_TEXT`].
    pub fn limited_to(mut self, bytes: usize) -> Typing {
        self.most = bytes.min(MAX_TEXT);
        self
    }

    pub fn text(&self) -> &str {
        &self.text.text
    }

    /// The text with its font, size and colour: the content of the object. A composition is in it.
    pub fn text_box(&self) -> &TextBox {
        &self.text
    }

    /// The end of the selection that moves: where the caret is.
    pub fn head(&self) -> TextPosition {
        self.head
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head.index)..self.anchor.max(self.head.index)
    }

    pub fn selected_text(&self) -> &str {
        &self.text()[self.selection()]
    }

    /// The part being composed, to underline. An input method that underlines the parts of it in
    /// different ways says which they are: ask [`Typing::rects`] of each.
    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn layout(&self, fonts: &Fonts) -> &TextLayout {
        self.layout.get_or_init(|| {
            let composed = self.marked.clone().unwrap_or_default();
            fonts.layout_composing(&self.text, self.width, composed)
        })
    }

    /// The characters that cannot be saved, to say while writing: they are not seen, and nothing is
    /// in their place. Those of a composition are not here until it is confirmed.
    pub fn missing(&self, fonts: &Fonts) -> &[char] {
        &self.layout(fonts).missing
    }

    /// What the app draws with a font of the system, until the composition is confirmed.
    pub fn stand_ins(&self, fonts: &Fonts) -> impl Iterator<Item = &StandIn> {
        self.layout(fonts)
            .lines
            .iter()
            .flat_map(|line| &line.stand_ins)
    }

    /// The text as [`crate::draw()`] would draw its object, without laying it out again.
    pub fn draw(&self, placement: &Placement, opacity: f32, fonts: &Fonts) -> Vec<Draw> {
        draw_text(&self.text, self.layout(fonts), placement, opacity, fonts)
    }

    // --- Changes ---------------------------------------------------------------------------------

    fn change_text(&mut self, range: Range<usize>, with: &str) -> (Range<usize>, usize) {
        let start = range.start;
        let replaced = self.text.replace_within(range, with, self.most);
        self.layout.take();
        self.wanted_x = None;
        self.grab = None;
        (start..replaced.end, replaced.left_out)
    }

    fn bounded(&self, range: Range<usize>) -> Range<usize> {
        let start = self.text().floor_char_boundary(range.start);
        start..self.text().floor_char_boundary(range.end).max(start)
    }

    /// A range that the system gives: one that is not the composition ends it.
    fn asked_for(&mut self, range: Option<Range<usize>>) -> Option<Range<usize>> {
        let range = range?;
        if self.marked != Some(self.bounded(range.clone())) {
            self.confirm();
        }
        Some(self.bounded(range))
    }

    /// Writes what was typed, pasted or confirmed by an input method, in the place of `range`, or
    /// else of the composition, or else of the selection. Also Enter is a text, `"\n"`.
    ///
    /// Gives how many characters were left out because the text is as long as it can be: to be said
    /// to who is writing.
    #[must_use = "a part of the text may have been left out"]
    pub fn insert(&mut self, new: &str, range: Option<Range<usize>>) -> usize {
        let new = plain(new);
        let range = self.asked_for(range);
        let selection = (self.anchor, self.head.index);
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.marked = None;
        let mut step = self.composing.take().unwrap_or_else(|| Step {
            at: range.start,
            removed: self.text()[range.clone()].to_owned(),
            ..Step::before(selection)
        });
        let (done, left_out) = self.change_text(range, &new);
        step.added = self.text()[done.clone()].to_owned();
        self.put_caret(done.end);
        let kind = if is_one_character(&step.added) {
            Kind::Typing
        } else {
            Kind::Other
        };
        self.remember(step, kind);
        left_out
    }

    /// The composition of an input method changed. `selected` is inside `new`: usually its end. It
    /// goes where the composition was, or else in the place of `range`, or of the selection.
    pub fn compose(&mut self, new: &str, selected: Range<usize>, range: Option<Range<usize>>) {
        let range = self.asked_for(range);
        let selection = (self.anchor, self.head.index);
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let mut step = self.composing.take().unwrap_or_else(|| Step {
            at: range.start,
            removed: self.text()[range.clone()].to_owned(),
            ..Step::before(selection)
        });
        // Exactly as given: the places the system speaks of are in this text.
        let (done, _) = self.change_text(range, new);
        step.added = self.text()[done.clone()].to_owned();
        let place = |index: usize| {
            let index = done.start.saturating_add(index).min(done.end);
            self.text().floor_char_boundary(index)
        };
        (self.anchor, self.head) = (place(selected.start), at(place(selected.end)));
        if done.is_empty() {
            self.marked = None;
            self.remember(step, Kind::Other);
        } else {
            self.marked = Some(done);
            self.composing = Some(step);
        }
    }

    /// The composition stays as it is, and becomes a part of the text. Every command here does it
    /// first: when [`Typing::marked`] was something and is nothing any more, tell the input method.
    pub fn confirm(&mut self) {
        let Some(marked) = self.marked.take() else {
            return;
        };
        let typed = self.text()[marked.clone()].to_owned();
        let clean = plain(&typed);
        let end = if clean == typed {
            // It may have letters without a glyph, which had room until now.
            self.layout.take();
            marked.end
        } else {
            self.change_text(marked, &clean).0.end
        };
        self.put_caret(end);
        if let Some(mut step) = self.composing.take() {
            step.added = clean;
            let kind = if is_one_character(&step.added) {
                Kind::Typing
            } else {
                Kind::Other
            };
            self.remember(step, kind);
        }
    }

    /// Deletes the selection, or else up to where the motion would bring the caret. At the start of
    /// a line, [`Motion::LineStart`] deletes what divides it from the line before, and the same at
    /// the end of it.
    pub fn delete(&mut self, motion: Motion, fonts: &Fonts) {
        self.confirm();
        let mut range = self.selection();
        let mut kind = Kind::Other;
        if range.is_empty() {
            let here = self.head.index;
            let to = |motion| self.after(motion, fonts).index;
            let mut there = to(motion);
            if there == here {
                there = match motion {
                    Motion::LineStart => to(Motion::Left),
                    Motion::LineEnd => to(Motion::Right),
                    _ => here,
                };
            }
            range = there.min(here)..there.max(here);
            if matches!(motion, Motion::Left | Motion::Right) {
                kind = Kind::Deleting;
            }
        }
        if range.is_empty() {
            return;
        }
        let step = Step {
            at: range.start,
            removed: self.text()[range.clone()].to_owned(),
            ..Step::before((self.anchor, self.head.index))
        };
        let (done, _) = self.change_text(range, "");
        self.put_caret(done.end);
        self.remember(step, kind);
    }

    /// Changes the font, the size or the colour of the whole text: one step of undo, also for a
    /// colour or a size that changes many times while it is being chosen. Gives false, and changes
    /// nothing, when the new look makes no sense. The text itself cannot be changed here.
    pub fn restyle(&mut self, change: impl FnOnce(&mut TextBox)) -> bool {
        self.confirm();
        let text = std::mem::take(&mut self.text.text);
        let before = self.text.clone();
        change(&mut self.text);
        self.text.text.clear();
        let is_right = self.text.validate().is_ok();
        let after = self.text.clone();
        if !is_right {
            self.text = before.clone();
        }
        self.text.text = text;
        if is_right && after != before {
            self.layout.take();
            self.wanted_x = None;
            let step = Step {
                look: Some(Box::new((before, after))),
                ..Step::before((self.anchor, self.head.index))
            };
            self.remember(step, Kind::Look);
        }
        is_right
    }

    /// The box became wider or narrower. It is not a step of undo: it is not the text that changed.
    pub fn set_width(&mut self, width: f64) {
        if width != self.width {
            self.width = width;
            self.layout.take();
            self.wanted_x = None;
        }
    }

    fn remember(&mut self, mut step: Step, kind: Kind) {
        step.after = (self.anchor, self.head.index);
        self.steps.add(step, kind);
    }

    pub fn can_undo(&self) -> bool {
        self.steps.can_undo() || self.composing.is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.steps.can_redo() && self.composing.is_none()
    }

    /// Takes back a word, a deletion, a paste. False when there is nothing left of this writing:
    /// what comes before is in the history of the whole document.
    pub fn undo(&mut self) -> bool {
        self.confirm();
        let Some(step) = self.steps.undo() else {
            return false;
        };
        let look = step.look.map(|look| look.0);
        let added = step.at..step.at + step.added.len();
        self.restore(look, added, &step.removed, step.before);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.confirm();
        let Some(step) = self.steps.redo() else {
            return false;
        };
        let look = step.look.map(|look| look.1);
        let removed = step.at..step.at + step.removed.len();
        self.restore(look, removed, &step.added, step.after);
        true
    }

    fn restore(
        &mut self,
        look: Option<TextBox>,
        range: Range<usize>,
        with: &str,
        (anchor, head): (usize, usize),
    ) {
        if let Some(look) = look {
            let text = std::mem::take(&mut self.text.text);
            self.text = TextBox { text, ..look };
        }
        self.text.text.replace_range(range, with);
        self.layout.take();
        self.wanted_x = None;
        self.grab = None;
        (self.anchor, self.head) = (anchor, at(head));
    }

    // --- The caret and the selection ----------------------------------------------------------------

    fn put_caret(&mut self, index: usize) {
        (self.anchor, self.head) = (index, at(index));
    }

    /// Selects from `anchor` to `head`, where the caret goes: the same place for only the caret.
    pub fn select(&mut self, anchor: usize, head: usize) {
        self.confirm();
        self.steps.close();
        self.wanted_x = None;
        self.grab = None;
        self.anchor = self.text().floor_char_boundary(anchor);
        self.head = at(self.text().floor_char_boundary(head));
    }

    pub fn select_all(&mut self) {
        self.select(0, self.text().len());
    }

    /// Moves the caret. With `extend`, as with Shift, the selection goes with it.
    pub fn go(&mut self, motion: Motion, extend: bool, fonts: &Fonts) {
        self.confirm();
        self.steps.close();
        self.grab = None;
        let selection = self.selection();
        if !extend && !selection.is_empty() && matches!(motion, Motion::Left | Motion::Right) {
            self.wanted_x = None;
            return self.put_caret(if motion == Motion::Left {
                selection.start
            } else {
                selection.end
            });
        }
        let wanted = matches!(motion, Motion::Up | Motion::Down).then(|| {
            self.wanted_x
                .unwrap_or_else(|| self.layout(fonts).caret(self.head).x)
        });
        self.head = self.after(motion, fonts);
        self.wanted_x = wanted;
        if !extend {
            self.anchor = self.head.index;
        }
    }

    /// Where a motion ends.
    fn after(&self, motion: Motion, fonts: &Fonts) -> TextPosition {
        let text = self.text();
        let index = self.head.index;
        match motion {
            Motion::Left => at(self.character_before(index)),
            Motion::Right => at(self.character_after(index)),
            Motion::WordLeft => at(text[..index]
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(start, _)| start)),
            Motion::WordRight => {
                let mut words = text[index..].unicode_word_indices();
                let found = match self.word_stop {
                    WordStop::End => words.next().map(|(start, word)| start + word.len()),
                    WordStop::NextStart => words.map(|(start, _)| start).find(|&start| start > 0),
                };
                at(found.map_or(text.len(), |after| index + after))
            }
            Motion::LineStart => {
                let layout = self.layout(fonts);
                at(layout.lines[layout.caret(self.head).line].text.start)
            }
            Motion::LineEnd => {
                let layout = self.layout(fonts);
                let number = layout.caret(self.head).line;
                let end = layout.lines[number].text.end;
                let next = layout.lines.get(number + 1);
                TextPosition {
                    index: end,
                    at_line_end: next.is_some_and(|next| next.text.start == end),
                }
            }
            Motion::Up | Motion::Down => {
                let layout = self.layout(fonts);
                let caret = layout.caret(self.head);
                let x = self.wanted_x.unwrap_or(caret.x);
                let other = if motion == Motion::Up {
                    caret.line.checked_sub(1)
                } else {
                    Some(caret.line + 1)
                };
                match other.and_then(|line| layout.lines.get(line)) {
                    Some(line) => layout.position(Point::new(x, line.baseline)),
                    None if motion == Motion::Up => at(0),
                    None => at(text.len()),
                }
            }
            Motion::ParagraphStart => {
                let start = |index: usize| text[..index].rfind('\n').map_or(0, |end| end + 1);
                let here = start(index);
                at(if here == index && index > 0 {
                    start(index - 1)
                } else {
                    here
                })
            }
            Motion::ParagraphEnd => {
                let end = |from: usize| {
                    let found = text[from..].find('\n');
                    found.map_or(text.len(), |after| from + after)
                };
                let here = end(index);
                at(if here == index && index < text.len() {
                    end(index + 1)
                } else {
                    here
                })
            }
            Motion::TextStart => at(0),
            Motion::TextEnd => at(text.len()),
        }
    }

    fn character_before(&self, index: usize) -> usize {
        let mut cursor = GraphemeCursor::new(index, self.text().len(), true);
        let found = cursor.prev_boundary(self.text(), 0);
        found.ok().flatten().unwrap_or(0)
    }

    fn character_after(&self, index: usize) -> usize {
        let mut cursor = GraphemeCursor::new(index, self.text().len(), true);
        let found = cursor.next_boundary(self.text(), 0);
        found.ok().flatten().unwrap_or(self.text().len())
    }

    /// The pointer was pressed at a point of the box, also out of it. The first click puts the
    /// caret, the second takes a word, the third a paragraph. With `extend`, as with Shift, the
    /// selection goes up to there.
    pub fn press(&mut self, point: Point, clicks: u32, extend: bool, fonts: &Fonts) {
        self.confirm();
        self.steps.close();
        self.wanted_x = None;
        let layout = self.layout(fonts);
        let position = layout.position(point);
        let on = layout.character(point).map_or(position.index, |c| c.start);
        let origin = match clicks {
            0 | 1 if extend => self.anchor..self.anchor,
            0 | 1 => position.index..position.index,
            2 => self.word_at(on),
            _ => self.paragraph_at(position.index),
        };
        self.grab = Some(Grab { origin, clicks });
        self.drag(point, fonts);
    }

    /// The pointer moved after [`Typing::press`], before it was released: the selection follows it,
    /// by words after two clicks, by paragraphs after three.
    pub fn drag(&mut self, point: Point, fonts: &Fonts) {
        let Some(Grab { origin, clicks }) = self.grab.clone() else {
            return;
        };
        let layout = self.layout(fonts);
        let position = layout.position(point);
        if clicks <= 1 {
            (self.anchor, self.head) = (origin.start, position);
            return;
        }
        let there = if clicks == 2 {
            let on = layout.character(point).map_or(position.index, |c| c.start);
            self.word_at(on)
        } else {
            self.paragraph_at(position.index)
        };
        if there.start < origin.start {
            (self.anchor, self.head) = (origin.end, at(there.start));
        } else {
            (self.anchor, self.head) = (origin.start, at(there.end.max(origin.end)));
        }
    }

    /// What a double click takes: a word without the spaces after it, or the spaces between two.
    pub fn word_at(&self, index: usize) -> Range<usize> {
        let paragraph = self.paragraph_at(index);
        let words = self.text()[paragraph.clone()].split_word_bound_indices();
        let mut last = paragraph.end..paragraph.end;
        for (start, word) in words {
            let start = paragraph.start + start;
            last = start..start + word.len();
            if last.end > index {
                break;
            }
        }
        last
    }

    /// The text between two ends of line.
    pub fn paragraph_at(&self, index: usize) -> Range<usize> {
        let text = self.text();
        let index = text.floor_char_boundary(index);
        let start = text[..index].rfind('\n').map_or(0, |end| end + 1);
        let end = text[index..].find('\n');
        start..end.map_or(text.len(), |after| index + after)
    }

    // --- For the system --------------------------------------------------------------------------

    /// Where the caret is drawn. Spaces at the end of a line can go out of the box; the caret stays
    /// at its side.
    pub fn caret(&self, fonts: &Fonts) -> Caret {
        self.caret_at(self.head, fonts)
    }

    fn caret_at(&self, position: TextPosition, fonts: &Fonts) -> Caret {
        let layout = self.layout(fonts);
        let caret = layout.caret(position);
        let line = &layout.lines[caret.line];
        Caret {
            x: caret.x.min(self.width.max(line.left + line.width)),
            ..caret
        }
    }

    /// The rectangles of a part of the text, one for each line: the selection, the line under a
    /// composition, what a screen reader reads, and where to put the letters to choose from. An empty
    /// part has one without width, where the caret would be. A line that is selected with its end is
    /// a little wider, so that an empty one is seen too.
    pub fn rects(&self, range: Range<usize>, fonts: &Fonts) -> Vec<Rect> {
        let range = self.bounded(range);
        if range.is_empty() {
            let caret = self.caret_at(at(range.start), fonts);
            return vec![Rect::new(caret.x, caret.top, caret.x, caret.bottom)];
        }
        let layout = self.layout(fonts);
        let first = layout.lines.partition_point(|l| l.text.end < range.start);
        let lines = layout.lines[first..].iter().enumerate();
        lines
            .take_while(|(_, line)| line.text.start < range.end)
            .filter_map(|(i, line)| {
                let start = range.start.max(line.text.start);
                let end = range.end.min(line.text.end);
                let next = layout.lines.get(first + i + 1);
                let is_paragraph_end = next.is_some_and(|next| next.text.start > line.text.end);
                let has_its_end = is_paragraph_end && range.end > line.text.end;
                if start >= end && !has_its_end {
                    return None;
                }
                let x = |index, at_line_end| {
                    self.caret_at(TextPosition { index, at_line_end }, fonts).x
                };
                let mark = if has_its_end {
                    self.text.size / 4.0
                } else {
                    0.0
                };
                let right = x(end, end == line.text.end) + mark;
                Some(Rect::new(x(start, false), line.top, right, line.bottom))
            })
            .collect()
    }

    /// Where each part of a kind starts, and the end of the text.
    pub fn boundaries(&self, part: Part, fonts: &Fonts) -> Vec<usize> {
        let text = self.text();
        let mut all: Vec<usize> = match part {
            Part::Character => text.grapheme_indices(true).map(|(at, _)| at).collect(),
            Part::Word => text
                .split_word_bound_indices()
                .filter(|(at, word)| *at == 0 || !word.trim().is_empty())
                .map(|(at, _)| at)
                .collect(),
            Part::Line => {
                let lines = &self.layout(fonts).lines;
                lines.iter().map(|line| line.text.start).collect()
            }
            Part::Paragraph => std::iter::once(0)
                .chain(text.match_indices('\n').map(|(at, _)| at + 1))
                .collect(),
            Part::All => vec![0],
        };
        if all.last() != Some(&text.len()) {
            all.push(text.len());
        }
        all
    }

    /// A place counted as the Mac and Windows do, in units of UTF-16.
    pub fn to_utf16(&self, range: Range<usize>) -> Range<usize> {
        let range = self.bounded(range);
        let length = |of: Range<usize>| self.text()[of].encode_utf16().count();
        let start = length(0..range.start);
        start..start + length(range)
    }

    /// The reverse of [`Typing::to_utf16`], for what the system says.
    pub fn from_utf16(&self, range: Range<usize>) -> Range<usize> {
        let (mut start, mut end) = (None, None);
        let mut seen = 0;
        for (at, c) in self.text().char_indices() {
            let after = seen + c.len_utf16();
            if start.is_none() && after > range.start {
                start = Some(at);
            }
            if after > range.end {
                end = Some(at);
                break;
            }
            seen = after;
        }
        let end = end.unwrap_or(self.text().len());
        start.unwrap_or(end).min(end)..end
    }
}
