//! Text, caret, selection, composition and undo of a box being written in. No system in here.

use std::ops::Range;

use pdfapp_page::{Point, Rect, TextLayout, TextPosition};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Up,
    Down,
    TextStart,
    TextEnd,
}

/// Where the word movement to the right stops: at the end of the word on Mac and GTK, at the start
/// of the next one on Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WordStop {
    #[default]
    End,
    NextStart,
}

#[derive(Clone, Debug, PartialEq)]
struct State {
    text: String,
    anchor: usize,
    head: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typing,
    Deleting,
    Other,
}

#[derive(Clone, Debug)]
pub struct Typing {
    text: String,
    anchor: usize,
    head: TextPosition,
    /// The composition of an input method, part of the text and not confirmed yet.
    marked: Option<Range<usize>>,
    /// The text before the composition, to undo it as a whole.
    before_marked: Option<State>,
    /// Kept while going up and down.
    wanted_x: Option<f64>,
    undo: Vec<State>,
    redo: Vec<State>,
    last: Kind,
    word_stop: WordStop,
}

fn at(index: usize) -> TextPosition {
    TextPosition {
        index,
        at_line_end: false,
    }
}

/// Only plain text, with ends of line all alike, whatever was pasted.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}', '\u{85}'], "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

/// The parts a screen reader goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Line,
    Paragraph,
    All,
}

impl Typing {
    /// Where each part starts, and the end of the text.
    pub fn boundaries(&self, unit: Unit, layout: &TextLayout) -> Vec<usize> {
        let text = &self.text;
        let mut all: Vec<usize> = match unit {
            Unit::Character => text.grapheme_indices(true).map(|(at, _)| at).collect(),
            // A word with the spaces after it, as Windows wants.
            Unit::Word => text
                .split_word_bound_indices()
                .filter(|(at, word)| *at == 0 || !word.trim().is_empty())
                .map(|(at, _)| at)
                .collect(),
            Unit::Line => layout.lines.iter().map(|line| line.text.start).collect(),
            Unit::Paragraph => std::iter::once(0)
                .chain(text.match_indices('\n').map(|(at, _)| at + 1))
                .collect(),
            Unit::All => vec![0],
        };
        if all.last() != Some(&text.len()) {
            all.push(text.len());
        }
        all
    }

    pub fn new(text: &str, word_stop: WordStop) -> Typing {
        Typing {
            text: text.to_owned(),
            anchor: text.len(),
            head: at(text.len()),
            marked: None,
            before_marked: None,
            wanted_x: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: Kind::Other,
            word_stop,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn head(&self) -> TextPosition {
        self.head
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head.index)..self.anchor.max(self.head.index)
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    fn state(&self) -> State {
        State {
            text: self.text.clone(),
            anchor: self.anchor,
            head: self.head.index,
        }
    }

    fn remember(&mut self, state: State, kind: Kind) {
        if kind == Kind::Other || kind != self.last || self.undo.is_empty() {
            self.undo.push(state);
        }
        self.redo.clear();
        self.last = kind;
    }

    fn put(&mut self, range: Range<usize>, new: &str) -> Range<usize> {
        self.text.replace_range(range.clone(), new);
        self.wanted_x = None;
        range.start..range.start + new.len()
    }

    /// Writes in the place of `range`, or of the composition, or of the selection.
    pub fn insert(&mut self, new: &str, range: Option<Range<usize>>) {
        let new = plain(new);
        let before = self.before_marked.take();
        let composed = before.is_some();
        let state = before.unwrap_or_else(|| self.state());
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.marked = None;
        // A word for each step, as in the controls of the systems.
        let kind = if composed || new.chars().count() != 1 || !range.is_empty() {
            Kind::Other
        } else {
            Kind::Typing
        };
        let after_space = self.text[..range.start].ends_with([' ', '\n']);
        if kind == Kind::Typing && after_space && !new.starts_with(' ') {
            self.last = Kind::Other;
        }
        self.remember(state, kind);
        let done = self.put(range, &new);
        self.select(done.end..done.end);
    }

    /// The composition changed. `selected` is inside `new`.
    pub fn set_marked(&mut self, new: &str, selected: Range<usize>, range: Option<Range<usize>>) {
        if self.before_marked.is_none() {
            self.before_marked = Some(self.state());
        }
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let done = self.put(range, new);
        self.anchor = done.start + selected.start;
        self.head = at(done.start + selected.end);
        self.marked = (!done.is_empty()).then_some(done);
        if self.marked.is_none() {
            self.before_marked = None;
        }
    }

    /// Keeps the composition as it is.
    pub fn unmark(&mut self) {
        if let Some(marked) = self.marked.take() {
            let state = self.before_marked.take().unwrap_or_else(|| self.state());
            self.remember(state, Kind::Other);
            self.select(marked.end..marked.end);
        }
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = range.start;
        self.head = at(range.end);
        self.wanted_x = None;
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    pub fn undo(&mut self) -> bool {
        let Some(state) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.state());
        self.restore(state);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(state) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.state());
        self.restore(state);
        true
    }

    fn restore(&mut self, state: State) {
        self.text = state.text;
        self.select(state.anchor..state.head);
        self.marked = None;
        self.before_marked = None;
        self.last = Kind::Other;
    }

    /// What there is from a place to where the motion ends.
    fn after(&self, motion: Motion, layout: &TextLayout) -> TextPosition {
        let index = self.head.index;
        let line = || &layout.lines[layout.caret(self.head).line];
        match motion {
            Motion::Left => at(self.grapheme_before(index)),
            Motion::Right => at(self.grapheme_after(index)),
            Motion::WordLeft => at(self.text[..index]
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(start, _)| start)),
            Motion::WordRight => {
                let mut words = self.text[index..].unicode_word_indices();
                let end = self.text.len();
                at(match self.word_stop {
                    WordStop::End => words.next().map_or(end, |(s, w)| index + s + w.len()),
                    WordStop::NextStart => {
                        words.find(|&(s, _)| s > 0).map_or(end, |(s, _)| index + s)
                    }
                })
            }
            Motion::LineStart => at(line().text.start),
            Motion::LineEnd => {
                let number = layout.caret(self.head).line;
                let end = line().text.end;
                TextPosition {
                    index: end,
                    at_line_end: layout
                        .lines
                        .get(number + 1)
                        .is_some_and(|next| next.text.start == end),
                }
            }
            Motion::Up | Motion::Down => {
                let caret = layout.caret(self.head);
                let x = self.wanted_x.unwrap_or(caret.x);
                let other = if motion == Motion::Up {
                    caret.line.checked_sub(1)
                } else {
                    Some(caret.line + 1).filter(|&line| line < layout.lines.len())
                };
                match other {
                    Some(line) => layout.position(Point::new(x, layout.lines[line].baseline)),
                    None if motion == Motion::Up => at(0),
                    None => at(self.text.len()),
                }
            }
            Motion::TextStart => at(0),
            Motion::TextEnd => at(self.text.len()),
        }
    }

    /// Moves the caret; with `extend` the selection goes with it.
    pub fn go(&mut self, motion: Motion, extend: bool, layout: &TextLayout) {
        self.last = Kind::Other;
        let selection = self.selection();
        if !extend && !selection.is_empty() && matches!(motion, Motion::Left | Motion::Right) {
            let to = if motion == Motion::Left {
                selection.start
            } else {
                selection.end
            };
            return self.select(to..to);
        }
        let wanted = matches!(motion, Motion::Up | Motion::Down)
            .then(|| self.wanted_x.unwrap_or(layout.caret(self.head).x));
        self.head = self.after(motion, layout);
        self.wanted_x = wanted;
        if !extend {
            self.anchor = self.head.index;
        }
    }

    /// Deletes the selection, or up to where the motion ends.
    pub fn delete(&mut self, motion: Motion, layout: &TextLayout) {
        let mut range = self.selection();
        if range.is_empty() {
            let to = self.after(motion, layout).index;
            range = to.min(self.head.index)..to.max(self.head.index);
        }
        if range.is_empty() {
            return;
        }
        let state = self.state();
        self.remember(state, Kind::Deleting);
        let done = self.put(range, "");
        self.select(done.end..done.end);
    }

    /// A press of the mouse: once puts the caret, twice takes a word, three times a paragraph.
    pub fn press(&mut self, at: Point, clicks: u32, extend: bool, layout: &TextLayout) {
        self.last = Kind::Other;
        let position = layout.position(at);
        self.wanted_x = None;
        match clicks {
            2 => {
                let on = layout.character(at).map_or(position.index, |c| c.start);
                self.select(self.word_at(on));
            }
            3.. => self.select(self.paragraph_at(position.index)),
            _ => {
                self.head = position;
                if !extend {
                    self.anchor = position.index;
                }
            }
        }
    }

    pub fn word_at(&self, index: usize) -> Range<usize> {
        self.text
            .split_word_bound_indices()
            .map(|(start, word)| start..start + word.len())
            .find(|word| word.contains(&index))
            .unwrap_or(self.text.len()..self.text.len())
    }

    pub fn paragraph_at(&self, index: usize) -> Range<usize> {
        let start = self.text[..index].rfind('\n').map_or(0, |at| at + 1);
        let end = self.text[index..]
            .find('\n')
            .map_or(self.text.len(), |at| index + at);
        start..end
    }

    fn grapheme_before(&self, index: usize) -> usize {
        GraphemeCursor::new(index, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    fn grapheme_after(&self, index: usize) -> usize {
        GraphemeCursor::new(index, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len())
    }

    /// The rectangles of a part of the text, in the box, one for each line: the selection, the line
    /// under a composition, and where a screen reader puts its frame.
    pub fn rects(&self, range: Range<usize>, layout: &TextLayout) -> Vec<Rect> {
        let mut rects = Vec::new();
        for line in &layout.lines {
            let start = range.start.max(line.text.start);
            let end = range.end.min(line.text.end);
            if start < end || (range.is_empty() && line.text.contains(&range.start)) {
                let x = |index, at_line_end| layout.caret(TextPosition { index, at_line_end }).x;
                rects.push(Rect::new(
                    x(start, false),
                    line.top,
                    x(end, end == line.text.end),
                    line.bottom,
                ));
            }
        }
        rects
    }

    pub fn utf16(&self, index: usize) -> usize {
        self.text[..index].encode_utf16().count()
    }

    /// Never inside a character: an index in the middle of one is the start of it.
    pub fn from_utf16(&self, index: usize) -> usize {
        let mut seen = 0;
        for (at, c) in self.text.char_indices() {
            if seen + c.len_utf16() > index {
                return at;
            }
            seen += c.len_utf16();
        }
        self.text.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_page::{Fonts, TextBox};

    fn lay(typing: &Typing, width: f64) -> TextLayout {
        let text: TextBox =
            serde_json::from_value(serde_json::json!({"text": typing.text()})).unwrap();
        Fonts::new().layout(&text, width)
    }

    #[test]
    fn composition_is_one_step_of_undo() {
        let mut t = Typing::new("a", WordStop::End);
        t.set_marked("´", 0..2, None);
        t.set_marked("é", 0..2, None);
        t.insert("é", None);
        assert_eq!(t.text(), "aé");
        assert!(t.undo());
        assert_eq!(t.text(), "a");
    }

    #[test]
    fn words_and_lines() {
        let mut t = Typing::new("uno due, tre quattro", WordStop::End);
        let l = lay(&t, 50.0);
        assert!(l.lines.len() > 1);
        t.go(Motion::WordLeft, false, &l);
        assert_eq!(t.head().index, 13);
        t.go(Motion::TextStart, false, &l);
        t.go(Motion::WordRight, true, &l);
        assert_eq!(t.selection(), 0..3);
        t.go(Motion::TextStart, false, &l);
        t.go(Motion::LineEnd, false, &l);
        assert!(t.head().at_line_end);
        assert_eq!(l.caret(t.head()).line, 0);
        t.go(Motion::Down, false, &l);
        assert_eq!(l.caret(t.head()).line, 1);
    }

    #[test]
    fn accents_are_one_with_their_letter() {
        let mut t = Typing::new("ne\u{303}", WordStop::End);
        let l = lay(&t, 100.0);
        t.delete(Motion::Left, &l);
        assert_eq!(t.text(), "n");
    }
}
