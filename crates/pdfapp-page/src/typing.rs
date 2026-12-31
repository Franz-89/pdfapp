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

use crate::draw::{Draw, draw_line, draw_text};
use crate::edits::MAX_TEXT;
use crate::fonts::Fonts;
use crate::geometry::{Point, Rect};
use crate::object::{Placement, TextBox};
use crate::text::{Caret, Line, StandIn, TextLayout, TextPosition};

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

/// A composition taken away from the text for a moment.
struct Lifted {
    text: String,
    /// Where it started, and the selection, in the text that had it.
    from: usize,
    anchor: usize,
    head: TextPosition,
    step: Step,
}

impl Lifted {
    /// Where a part of the text beside the composition is without it.
    fn without(&self, range: Range<usize>) -> Range<usize> {
        if range.start < self.from + self.text.len() {
            return range;
        }
        let moved = |index: usize| index - self.text.len() + self.step.removed.len();
        moved(range.start)..moved(range.end)
    }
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
    /// The composition of an input method: it is in the text, but not confirmed yet. The steps of
    /// undo know only the text without it: see [`Typing::lift`].
    marked: Option<Range<usize>>,
    /// What the composition has changed until now, to undo it all at once.
    composing: Option<Step>,
    /// A command has confirmed a composition, and the input method does not know it yet.
    is_unfinished: bool,
    /// An input method has taken back a part of a word, to write it in another way.
    is_rewriting: bool,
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

/// How a system counts the places in a text: the Mac and Windows in units of UTF-16, the
/// accessibility of GTK in characters of Unicode. Rust, and the rest of GTK, count bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counted {
    Utf16,
    Characters,
}

impl Counted {
    fn size(self, c: char) -> usize {
        match self {
            Counted::Utf16 => c.len_utf16(),
            Counted::Characters => 1,
        }
    }

    /// From places in bytes to those of the system.
    pub fn from_bytes(self, text: &str, range: Range<usize>) -> Range<usize> {
        let range = bounded(text, range);
        let length = |of: Range<usize>| text[of].chars().map(|c| self.size(c)).sum::<usize>();
        let start = length(0..range.start);
        start..start + length(range)
    }

    /// From places of the system to bytes. In the middle of a character is where it starts, and
    /// after the text is its end: so must the Mac make `None` of `NSNotFound` before.
    pub fn to_bytes(self, text: &str, range: Range<usize>) -> Range<usize> {
        let (mut start, mut end) = (None, None);
        let mut seen = 0;
        for (at, c) in text.char_indices() {
            let after = seen + self.size(c);
            if start.is_none() && after > range.start {
                start = Some(at);
            }
            if after > range.end {
                end = Some(at);
                break;
            }
            seen = after;
        }
        let end = end.unwrap_or(text.len());
        start.unwrap_or(end).min(end)..end
    }
}

fn bounded(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start);
    start..text.floor_char_boundary(range.end).max(start)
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
            is_unfinished: false,
            is_rewriting: false,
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

    /// One of the [`TextLayout::lines`] alone, so that a program makes again only those that change.
    pub fn draw_line(
        &self,
        line: &Line,
        placement: &Placement,
        opacity: f32,
        fonts: &Fonts,
    ) -> Vec<Draw> {
        draw_line(&self.text, line, placement, opacity, fonts)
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
        bounded(self.text(), range)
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
    /// else of the composition, or else of the selection. Also Enter is a text, `"\n"`. Control
    /// characters are left out, and when nothing else is left nothing changes. An empty text with a
    /// `range` deletes that range, for an input method that writes a word again: the caret stays
    /// where it is in the text.
    ///
    /// Gives how many characters were left out because the text is as long as it can be: to be said
    /// to who is writing. Nothing is written while [`Typing::must_finish_input_method`].
    #[must_use = "a part of the text may have been left out"]
    pub fn insert(&mut self, new: &str, range: Option<Range<usize>>) -> usize {
        if self.is_unfinished {
            return 0;
        }
        let clean = plain(new);
        match range {
            None if clean.is_empty() && self.marked.is_none() => 0,
            Some(range) if clean.is_empty() => {
                if new.is_empty() {
                    self.take_away(range);
                }
                0
            }
            range => {
                let range = self.asked_for(range);
                self.write(&clean, range)
            }
        }
    }

    fn write(&mut self, new: &str, range: Option<Range<usize>>) -> usize {
        let selection = (self.anchor, self.head.index);
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.marked = None;
        let composed = self.composing.take();
        let is_composed = composed.is_some();
        let mut step = composed.unwrap_or_else(|| self.step_at(&range, selection));
        let (done, left_out) = self.change_text(range, new);
        if !is_composed && left_out > 0 && left_out == new.chars().count() {
            // Nothing fits, and nothing has changed.
            return left_out;
        }
        step.added = self.text()[done.clone()].to_owned();
        self.put_caret(done.end);
        self.remember_typed(step);
        left_out
    }

    fn step_at(&self, range: &Range<usize>, before: (usize, usize)) -> Step {
        Step {
            at: range.start,
            removed: self.text()[range.clone()].to_owned(),
            ..Step::before(before)
        }
    }

    fn remember_typed(&mut self, step: Step) {
        let is_part_of_word = self.is_rewriting && !step.added.contains([' ', '\n', '\t']);
        self.is_rewriting = false;
        let kind = if is_one_character(&step.added) || is_part_of_word {
            Kind::Typing
        } else {
            Kind::Other
        };
        self.remember(step, kind);
    }

    /// Deletes a part of the text for an input method, also away from the caret. A composition
    /// somewhere else goes on.
    fn take_away(&mut self, range: Range<usize>) {
        let mut range = self.bounded(range);
        if range.is_empty() {
            return;
        }
        let marked = self.marked.clone();
        if marked.is_some_and(|marked| range.start < marked.end && marked.start < range.end) {
            self.confirm();
        }
        let lifted = self.lift();
        if let Some(lifted) = &lifted {
            range = lifted.without(range);
        }
        let step = self.step_at(&range, (self.anchor, self.head.index));
        self.change_text(range.clone(), "");
        let moved = |index: usize| {
            if index >= range.end {
                index - range.len()
            } else {
                index.min(range.start)
            }
        };
        self.anchor = moved(self.anchor);
        self.head.index = moved(self.head.index);
        self.remember(step, Kind::Typing);
        self.is_rewriting = true;
        if let Some(mut lifted) = lifted {
            lifted.step.at = moved(lifted.step.at);
            lifted.step.before = (self.anchor, self.head.index);
            self.lay(lifted);
        }
    }

    /// Takes the composition away from the text, which is then as if it had never started.
    fn lift(&mut self) -> Option<Lifted> {
        let marked = self.marked.take()?;
        let step = self.composing.take()?;
        let lifted = Lifted {
            text: self.text()[marked.clone()].to_owned(),
            anchor: self.anchor,
            head: self.head,
            from: marked.start,
            step,
        };
        self.put_back(marked, &lifted.step.removed);
        (self.anchor, self.head) = (lifted.step.before.0, at(lifted.step.before.1));
        Some(lifted)
    }

    /// Puts it over the text again, where its step says now.
    fn lay(&mut self, lifted: Lifted) {
        let start = lifted.step.at;
        self.put_back(start..start + lifted.step.removed.len(), &lifted.text);
        let moved = |index: usize| (index + start).saturating_sub(lifted.from);
        self.anchor = moved(lifted.anchor);
        self.head = TextPosition {
            index: moved(lifted.head.index),
            ..lifted.head
        };
        self.marked = Some(start..start + lifted.text.len());
        self.composing = Some(lifted.step);
    }

    /// Changes the text to something that it has already been.
    fn put_back(&mut self, range: Range<usize>, with: &str) {
        let range = self.bounded(range);
        self.text.text.replace_range(range, with);
        self.layout.take();
        self.wanted_x = None;
        self.grab = None;
    }

    /// The composition of an input method changed. `selected` is inside `new`, in bytes: usually its
    /// end. See [`Counted::to_bytes`]. It goes where the composition was, or else in the place of
    /// `range`, or of the selection. An empty one takes away the composition there is, and nothing
    /// else.
    ///
    /// Gives how many characters were left out, as [`Typing::insert`] does.
    #[must_use = "a part of the text may have been left out"]
    pub fn compose(
        &mut self,
        new: &str,
        selected: Range<usize>,
        range: Option<Range<usize>>,
    ) -> usize {
        if self.is_unfinished || new.is_empty() && self.marked.is_none() {
            return 0;
        }
        let range = self.asked_for(range);
        // It is the input method itself that has gone elsewhere.
        self.is_unfinished = false;
        let selection = (self.anchor, self.head.index);
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let composed = self.composing.take();
        let mut step = composed.unwrap_or_else(|| self.step_at(&range, selection));
        // Exactly as given: the places the system speaks of are in this text.
        let (done, left_out) = self.change_text(range, new);
        if self.marked.is_none() && left_out > 0 && left_out == new.chars().count() {
            // There is no room even for its start.
            return left_out;
        }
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
        left_out
    }

    /// The composition stays as it is, and becomes a part of the text: when the focus is lost, for
    /// example. Every command here does it first.
    pub fn confirm(&mut self) {
        if let Some(step) = self.end_composition() {
            self.remember_typed(step);
        }
    }

    fn end_composition(&mut self) -> Option<Step> {
        let marked = self.marked.take()?;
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
        self.is_unfinished = true;
        let mut step = self.composing.take()?;
        step.added = clean;
        Some(step)
    }

    /// A command has confirmed a composition that the input method still believes to be going on. To
    /// look at after every call: when it is so, tell the input method to finish, and then call
    /// [`Typing::input_method_finished`]. The documentation of the crate says how on each system.
    ///
    /// Until then [`Typing::insert`] and [`Typing::compose`] do nothing: whatever the input method
    /// answers is about something that is already in the text.
    pub fn must_finish_input_method(&self) -> bool {
        self.is_unfinished
    }

    /// The input method has finished, and what is written from now on is new.
    pub fn input_method_finished(&mut self) {
        self.is_unfinished = false;
    }

    /// Deletes the selection, or else up to where the motion would bring the caret. At the start of
    /// a line, [`Motion::LineStart`] deletes what divides it from the line before, and the same at
    /// the end of it. So do [`Motion::ParagraphStart`] and [`Motion::ParagraphEnd`] at the edges of a
    /// paragraph, where the caret would go one paragraph further: the text fields of the Mac and of GTK
    /// delete only the end of line there.
    pub fn delete(&mut self, motion: Motion, fonts: &Fonts) {
        self.confirm();
        let mut range = self.selection();
        let mut kind = Kind::Other;
        if range.is_empty() {
            let here = self.head.index;
            let to = |motion| self.after(motion, fonts).index;
            let (before, after) = self.text().split_at(here);
            let mut there = match motion {
                Motion::ParagraphStart if before.ends_with('\n') => to(Motion::Left),
                Motion::ParagraphEnd if after.starts_with('\n') => to(Motion::Right),
                _ => to(motion),
            };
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

    /// What is written next is another step of undo.
    fn close_step(&mut self) {
        self.steps.close();
        self.is_rewriting = false;
    }

    fn remember(&mut self, mut step: Step, kind: Kind) {
        step.after = (self.anchor, self.head.index);
        self.steps.add(step, kind);
    }

    /// A composition has changed something: composing again what was there has not.
    fn has_composed(&self) -> bool {
        self.composing
            .as_ref()
            .is_some_and(|step| !step.is_nothing())
    }

    pub fn can_undo(&self) -> bool {
        self.steps.can_undo() || self.has_composed()
    }

    pub fn can_redo(&self) -> bool {
        self.steps.can_redo() && !self.has_composed()
    }

    /// Takes back a word, a deletion, a paste. False when there is nothing left of this writing:
    /// what comes before is in the history of the whole document.
    pub fn undo(&mut self) -> bool {
        // By itself, also when it would be a part of the word before it.
        if let Some(step) = self.end_composition() {
            self.remember(step, Kind::Other);
        }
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
        self.put_back(range, with);
        (self.anchor, self.head) = (anchor, at(head));
    }

    // --- The caret and the selection ----------------------------------------------------------------

    fn put_caret(&mut self, index: usize) {
        (self.anchor, self.head) = (index, at(index));
    }

    /// Selects from `anchor` to `head`, where the caret goes: the same place for only the caret.
    pub fn select(&mut self, anchor: usize, head: usize) {
        self.confirm();
        self.close_step();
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
        self.close_step();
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
                // From the word before: the one with the caret inside must not be cut in two.
                let before = text[..index].unicode_word_indices().next_back();
                let from = before.map_or(0, |(start, _)| start);
                let words = text[from..].unicode_word_indices();
                let mut stops = words.map(|(start, word)| match self.word_stop {
                    WordStop::End => from + start + word.len(),
                    WordStop::NextStart => from + start,
                });
                at(stops.find(|&stop| stop > index).unwrap_or(text.len()))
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
                    Some(line) => layout.position(Point::new(x, line.top)),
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
    /// selection goes up to there: by words after two clicks, as while dragging.
    pub fn press(&mut self, point: Point, clicks: u32, extend: bool, fonts: &Fonts) {
        self.confirm();
        self.close_step();
        self.wanted_x = None;
        let is_going_on = extend && clicks <= 1 && self.grab.is_some();
        if !is_going_on {
            let origin = match clicks {
                0 | 1 if extend => self.anchor..self.anchor,
                _ => self.taken_at(point, clicks, fonts),
            };
            self.grab = Some(Grab { origin, clicks });
        }
        self.drag(point, fonts);
    }

    /// The pointer moved after [`Typing::press`], before it was released: the selection follows it,
    /// by words after two clicks, by paragraphs after three.
    pub fn drag(&mut self, point: Point, fonts: &Fonts) {
        let Some(Grab { origin, clicks }) = self.grab.clone() else {
            return;
        };
        if clicks <= 1 {
            (self.anchor, self.head) = (origin.start, self.layout(fonts).position(point));
            return;
        }
        let there = self.taken_at(point, clicks, fonts);
        if there.start < origin.start {
            (self.anchor, self.head) = (origin.end, at(there.start));
        } else {
            (self.anchor, self.head) = (origin.start, at(there.end.max(origin.end)));
        }
    }

    /// What so many clicks at a point take, on the line that was clicked.
    fn taken_at(&self, point: Point, clicks: u32, fonts: &Fonts) -> Range<usize> {
        let layout = self.layout(fonts);
        let place = layout.position(point).index;
        match clicks {
            0 | 1 => place..place,
            2 => self.word_at(layout.nearest_character(point, self.text())),
            _ => self.paragraph_at(place),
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

    /// Where each part of a kind starts, and the end of the text. An empty line or paragraph at the
    /// end cannot be told from here, because it starts where the text ends: see
    /// [`TextLayout::lines`].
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

    /// A place in the text as the Mac and Windows count it: see [`Counted`].
    pub fn to_utf16(&self, range: Range<usize>) -> Range<usize> {
        Counted::Utf16.from_bytes(self.text(), range)
    }

    /// The reverse of [`Typing::to_utf16`], for what the system says.
    pub fn from_utf16(&self, range: Range<usize>) -> Range<usize> {
        Counted::Utf16.to_bytes(self.text(), range)
    }
}
