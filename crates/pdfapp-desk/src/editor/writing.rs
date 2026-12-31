//! Writing in a text. The object on the page stays as it was until the end: all that is written
//! is one step of undo outside, and a step for each word inside.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use pdfapp_page::{
    Action, Color, Content, FontId, Line, LineChange, MAX_CONTENT, MAX_LINE_TEXT, MAX_SCALE,
    MIN_SCALE, Motion, Object, ObjectId, PageHit, PageKey, PieceId, Placement, Point, Quad, Rect,
    TextBox, To, Typing,
};
use unicode_segmentation::UnicodeSegmentation;

use super::acting::Pointer;
use super::existing::number_of;
use super::hand::Phase;
use super::looks::Placed;
use super::state::State;
use super::written::Written;
use super::{Answer, Command, Editor, Merge, Tool, fonts};

pub(super) struct Writing {
    pub typing: Typing,
    /// Where it is, and as high as its text. What it says is what it said at the start.
    pub object: Object,
    pub is_new: bool,
    opacity_before: f32,
    /// `None` after a change, until it is looked at.
    written: RefCell<Written>,
    is_seen: Cell<bool>,
    line: Option<InLine>,
}

/// The line of the document that is being written in.
struct InLine {
    piece: PieceId,
    /// How far it has been moved, and how it was when the writing began.
    moved: Point,
    start: To,
}

/// To write in a line of the document as soon as its letters are known.
pub(super) struct EarlyWriting {
    piece: PieceId,
    /// See `Editor::selections`: nothing comes of it if something else is selected.
    since: u64,
    /// What has been done to it meanwhile, in order.
    kept: Vec<Early>,
    /// Its letters were lost once, and were asked for again.
    is_second_time: bool,
}

/// What a person does to a line that cannot be written in yet.
pub(super) enum Early {
    /// With its place on the page: the window may show another part of it when the letters come.
    Press(Pointer, Point),
    Text(String, Option<Range<usize>>),
    /// It does not come from an input method.
    Ours(String),
    Compose(String, Range<usize>, Option<Range<usize>>),
    Confirm,
    Go(Motion, bool),
    DeleteTo(Motion),
    Select(usize, usize),
    Command(Command),
}

impl EarlyWriting {
    fn has_text(&self) -> bool {
        let is_text = |early: &Early| match early {
            Early::Text(text, _) | Early::Ours(text) | Early::Compose(text, ..) => !text.is_empty(),
            _ => false,
        };
        self.kept.iter().any(is_text)
    }

    fn is_composing(&self) -> bool {
        matches!(self.kept.last(), Some(Early::Compose(text, ..)) if !text.is_empty())
    }
}

impl Writing {
    /// What is written, as it is now: a look for each line. Those that have not changed are the same.
    pub fn lines(&self) -> Vec<Placed> {
        let mut written = self.written.borrow_mut();
        if !self.is_seen.replace(true) {
            written.update(&self.typing, &self.object);
        }
        written.placed(&self.object).collect()
    }

    pub fn changed(&mut self) {
        self.is_seen.set(false);
    }

    pub fn is_empty(&self) -> bool {
        self.typing.text().trim().is_empty()
    }

    /// The line of the document that is being written in.
    pub fn line(&self) -> Option<PieceId> {
        self.line.as_ref().map(|line| line.piece)
    }

    /// What became of it until now.
    fn line_now(&self) -> Option<To> {
        self.typing.line_change(self.line.as_ref()?.moved)
    }

    fn is_different(&self) -> bool {
        if let Some(line) = &self.line {
            return self.line_now().as_ref() != Some(&line.start);
        }
        let is_same = matches!(&self.object.content, Content::Text(before) if before == self.typing.text_box());
        !is_same || self.object.opacity != self.opacity_before
    }
}

/// The width of a text box for who only clicks, in points.
const USUAL_WIDTH: f64 = 250.0;
/// Less than this has no room for a word.
const LEAST_WIDTH: f64 = 40.0;

impl Editor {
    /// A text is being written: letters go to [`Editor::type_text`], and the app takes the input
    /// methods of the system.
    ///
    /// For a moment there may be no [`Editor::typing`] yet: it is a line of the document, and its letters are
    /// on their way. What is typed meanwhile is not lost.
    pub fn is_writing(&self) -> bool {
        self.writing.is_some() || self.awaits_letters()
    }

    /// The text being written, its caret and its selection: what a screen reader and an input
    /// method ask about. Places on it are in its box: see [`Editor::text_quads`].
    pub fn typing(&self) -> Option<&Typing> {
        self.writing.as_ref().map(|writing| &writing.typing)
    }

    pub(super) fn is_writing_something(&self) -> bool {
        let writing = self.writing.as_ref();
        writing.is_some_and(|writing| {
            writing.is_different() && !(writing.is_new && writing.is_empty())
        }) || self.has_early_text()
    }

    /// Something was typed in a line whose letters are still to come.
    pub(super) fn has_early_text(&self) -> bool {
        let early = self.waiting_for_letters.as_ref();
        let is_waiting = self.awaits_letters() && early.is_some_and(EarlyWriting::has_text);
        is_waiting || !self.left_early.is_empty()
    }

    // ------------------------------------------------------------------------------- the keys

    /// Letters typed, pasted, dictated or confirmed by an input method go where the caret is, or in
    /// the place of what is selected. Those that the fonts do not have are left out, and said.
    pub fn type_text(&mut self, new: &str) {
        self.replace_text(new, None);
    }

    /// The same in the place of a part of the text, in bytes, when the system says which. An empty
    /// text deletes it.
    pub fn replace_text(&mut self, new: &str, range: Option<Range<usize>>) {
        if self.awaits_letters() {
            // As when it is there: see [`Editor::must_finish_input_method`].
            if !self.has_unfinished_input {
                self.keep_early(Early::Text(new.to_owned(), range));
            }
            return;
        }
        if new.is_empty() && range.is_none() && !self.is_composing() {
            return;
        }
        self.touched();
        if self.writing.is_none() || self.must_finish_input_method() {
            return;
        }
        let is_in_line = self.writing.as_ref().is_some_and(|one| one.line.is_some());
        if is_in_line && range.is_none() && matches!(new, "\n" | "\r" | "\r\n") {
            // Enter cannot divide it: it says that it is done.
            if !self.is_composing() {
                self.finish_writing();
            }
            return;
        }
        self.changes_text(|editor| editor.put_text(new, range));
    }

    /// The person does something to the text. A warning is about the last change, so it goes with the next
    /// one, and only then: a system also sends what changes nothing, such as an empty composition after
    /// the letters that it has just confirmed.
    pub(super) fn changes_text<T>(&mut self, work: impl FnOnce(&mut Editor) -> T) -> T {
        let text = |editor: &Editor| {
            let writing = editor.writing.as_ref();
            writing.map(|writing| writing.typing.text().to_owned())
        };
        let (before, warning) = (text(self), self.warning.take());
        let answer = work(self);
        if self.warning.is_none() && text(self) == before {
            self.warning = warning;
        }
        answer
    }

    fn put_text(&mut self, new: &str, range: Option<Range<usize>>) {
        let clean = self.without_missing(new, range.clone());
        if clean.is_empty() && !new.is_empty() && range.is_none() {
            // Nothing of it can be written, but a composition is over.
            self.with_typing(|typing| typing.compose("", 0..0, None));
            return;
        }
        let left_out = self.with_typing(|typing| typing.insert(&clean, range));
        self.tell_left_out(left_out.unwrap_or_default());
    }

    /// Writes something that does not come from an input method, which is still to be told to finish
    /// if it was composing.
    pub(super) fn write_ours(&mut self, text: &str) {
        if self.awaits_letters() {
            return self.keep_early(Early::Ours(text.to_owned()));
        }
        self.confirm();
        let must_finish = self.has_unfinished_input;
        self.input_method_finished();
        self.type_text(text);
        self.has_unfinished_input = must_finish;
    }

    /// The composition of an input method changed: see [`Typing::compose`]. What the fonts do not
    /// have is seen, as [`Mark::Letters`](super::Mark::Letters), until it is confirmed.
    pub fn compose(&mut self, new: &str, selected: Range<usize>, range: Option<Range<usize>>) {
        if self.awaits_letters() {
            if !self.has_unfinished_input {
                self.keep_early(Early::Compose(new.to_owned(), selected, range));
            }
            return;
        }
        if new.is_empty() && !self.is_composing() {
            // Some systems say so after every word.
            return;
        }
        self.touched();
        if self.must_finish_input_method() {
            return;
        }
        self.changes_text(|editor| {
            let left_out = editor.with_typing(|typing| typing.compose(new, selected, range));
            editor.tell_left_out(left_out.unwrap_or_default());
        });
    }

    /// The composition stays as it is: before pasting, before a command of a menu, when the focus is
    /// lost, and when the system asks. All the commands do it by themselves.
    pub fn confirm(&mut self) {
        if self.awaits_letters() {
            let early = self.waiting_for_letters.as_ref();
            if early.is_some_and(EarlyWriting::is_composing) {
                self.has_unfinished_input = true;
                self.keep_early(Early::Confirm);
            }
            return;
        }
        let Some(writing) = &self.writing else { return };
        let Some(marked) = writing.typing.marked() else {
            return;
        };
        let composed = writing.typing.text()[marked.clone()].to_owned();
        let clean = self.without_missing(&composed, Some(marked));
        self.with_typing(|typing| {
            if clean != composed {
                let _ = typing.compose(&clean, clean.len()..clean.len(), None);
            }
            typing.confirm();
        });
        self.has_unfinished_input = true;
    }

    /// An input method still believes that it is composing something that is already in the text, or
    /// that was given up. To look at **after every call**: when it is so, tell it to finish, and
    /// then call [`Editor::input_method_finished`]. What it answers meanwhile is dropped. For how to
    /// tell it on each system see the documentation of `pdfapp_page`, "A command during a
    /// composition".
    pub fn must_finish_input_method(&self) -> bool {
        self.has_unfinished_input
    }

    pub fn input_method_finished(&mut self) {
        self.has_unfinished_input = false;
        if let Some(writing) = &mut self.writing {
            writing.typing.input_method_finished();
        }
    }

    /// Moves the caret. With `extend`, as with Shift, the selection goes with it.
    pub fn go(&mut self, motion: Motion, extend: bool) {
        if self.awaits_letters() {
            return self.keep_early(Early::Go(motion, extend));
        }
        self.confirm();
        self.with_typing(|typing| typing.go(motion, extend, fonts()));
    }

    /// Deletes what is selected, or up to where the motion would bring the caret.
    pub fn delete_to(&mut self, motion: Motion) {
        if self.awaits_letters() {
            return self.keep_early(Early::DeleteTo(motion));
        }
        self.confirm();
        self.changes_text(|editor| {
            editor.with_typing(|typing| typing.delete(motion, fonts()));
        });
    }

    /// Selects a part of the text, in bytes, with the caret at `head`.
    pub fn select_text(&mut self, anchor: usize, head: usize) {
        if self.awaits_letters() {
            return self.keep_early(Early::Select(anchor, head));
        }
        self.confirm();
        self.with_typing(|typing| typing.select(anchor, head));
    }

    // -------------------------------------------------------------------------- where things are

    /// Where a part of the text being written is in the window, one shape for each line: for the
    /// window with the letters to choose from, and for a screen reader. An empty part is where the
    /// caret would be.
    pub fn text_quads(&self, range: Range<usize>) -> Vec<Quad> {
        let Some(writing) = &self.writing else {
            return Vec::new();
        };
        let rects = writing.typing.rects(range, fonts()).into_iter();
        rects
            .map(|rect| self.box_to_window(&writing.object, rect))
            .collect()
    }

    /// The place in the text, in bytes, nearest to a point of the window.
    pub fn text_at(&self, at: Point) -> Option<usize> {
        let writing = self.writing.as_ref()?;
        let in_box = self.in_box(&writing.object, at);
        Some(writing.typing.layout(fonts()).position(in_box).index)
    }

    pub(super) fn box_to_window(&self, object: &Object, rect: Rect) -> Quad {
        let to_page = object.placement.to_page();
        let to_window = self.view.to_window(object.page);
        let corners = Quad::from(rect).0;
        Quad(corners.map(|corner| to_window.apply(to_page.apply(corner))))
    }

    fn in_box(&self, object: &Object, at: Point) -> Point {
        let on_page = self.view.to_page(object.page, at);
        object.placement.to_box(on_page)
    }

    pub(super) fn is_in_text(&self, at: Point) -> bool {
        self.writing.as_ref().is_some_and(|writing| {
            let at = self.in_box(&writing.object, at);
            let size = writing.object.placement.size;
            let near = 4.0 / self.view.scale();
            let whole = Rect::new(0.0, 0.0, size.width, size.height);
            whole.grown(near).contains(at)
        })
    }

    // --------------------------------------------------------------------------------- the pointer

    /// Returns false when the press is not on the text being written.
    pub(super) fn press_in_text(&mut self, pointer: Pointer) -> bool {
        if self.awaits_letters() {
            let page = self.view.page_near(pointer.at);
            let at = self.view.to_page(page, pointer.at);
            let found = self.piece_at(page, at);
            let line = self.waiting_for_letters.as_ref().map(|early| early.piece);
            let is_on_it = matches!(found, Some(PageHit::Piece(piece)) if Some(piece) == line);
            if is_on_it {
                self.keep_early(Early::Press(pointer, at));
            }
            return is_on_it;
        }
        if !self.is_in_text(pointer.at) {
            return false;
        }
        self.confirm();
        self.press_text(pointer);
        true
    }

    fn press_text(&mut self, pointer: Pointer) {
        let Some(writing) = &self.writing else { return };
        let at = self.in_box(&writing.object, pointer.at);
        let (clicks, extend) = (pointer.clicks, pointer.held.shift);
        self.typing_does(|typing| typing.press(at, clicks, extend, fonts()));
    }

    pub(super) fn drag_in_text(&mut self, pointer: Pointer) {
        let Some(writing) = &self.writing else { return };
        let at = self.in_box(&writing.object, pointer.at);
        // The pages scroll by themselves then: see [`Editor::drag_scroll`].
        self.typing_does(|typing| typing.drag(at, fonts()));
    }

    // ------------------------------------------------------------------------------ start and end

    /// Goes on writing in a text, with the caret where the pointer is or at the end.
    pub(super) fn write_in(&mut self, id: ObjectId, pointer: Option<Pointer>) {
        self.finish_writing();
        let Some(object) = self.state.find(id).cloned() else {
            return;
        };
        self.select(object.page, vec![id]);
        self.start_writing((*object).clone(), false);
        if let Some(pointer) = pointer {
            self.press_text(pointer);
        }
    }

    /// A new text, with its top left corner here.
    pub(super) fn write_new(&mut self, page: PageKey, start: Point, width: Option<f64>) {
        self.finish_writing();
        let size = self.page_size(page);
        let width = width.unwrap_or_else(|| {
            let left = size.width - start.x - size.width.min(600.0) * 0.03;
            left.min(USUAL_WIDTH)
        });
        let width = width.max(LEAST_WIDTH.min(size.width / 2.0)).min(size.width);
        let start = Point::new(
            start.x.clamp(0.0, size.width - width),
            start.y.clamp(0.0, size.height),
        );
        let text = self.styles.text.clone();
        let object = Object {
            id: self.new_id(),
            page,
            placement: Placement::new(Rect::new(
                start.x,
                start.y,
                start.x + width,
                start.y + text.size,
            )),
            opacity: self.styles.text_opacity,
            content: Content::Text(text),
        };
        self.deselect();
        self.start_writing(object, true);
        self.tool = Tool::Select;
    }

    fn start_writing(&mut self, object: Object, is_new: bool) {
        let Content::Text(text) = &object.content else {
            return;
        };
        let before = self.state.find(object.id);
        let before = before.map_or(0, |object| object.content.amount());
        let taken = self.amount_without(None).saturating_sub(before);
        let width = object.placement.size.width;
        let typing = Typing::new(text.clone(), width, self.system.word_stop())
            .limited_to(MAX_CONTENT.saturating_sub(taken));
        self.writing = Some(Writing {
            typing,
            opacity_before: object.opacity,
            object,
            is_new,
            written: RefCell::default(),
            is_seen: Cell::new(false),
            line: None,
        });
        self.say(self.text("app.editor.said.writing", &[]));
        self.with_typing(|_| ());
    }

    // ------------------------------------------------------------- in a line of the document

    pub(super) fn can_write_in(&self, piece: PieceId) -> bool {
        let piece = self.piece(piece);
        piece.is_some_and(|piece| piece.may(Action::Retype))
    }

    pub(super) fn is_writing_in(&self, piece: PieceId) -> bool {
        self.writing.as_ref().and_then(Writing::line) == Some(piece)
    }

    /// Writes in a line of the document, with the caret where the pointer is or at the end. Its letters may
    /// have to come first.
    pub(super) fn write_in_line(&mut self, id: PieceId, pointer: Option<Pointer>) {
        self.finish_writing();
        self.select_piece(id);
        self.take_in_hand(id, Phase::Pressed);
        // Who comes back to it goes on.
        let left = self.lines_left_early().position(|left| left == id);
        let mut kept = left.map_or(Vec::new(), |left| self.left_early.remove(left).kept);
        kept.extend(pointer.map(|pointer| {
            let at = self.view.to_page(id.page, pointer.at);
            Early::Press(pointer, at)
        }));
        self.waiting_for_letters = Some(EarlyWriting {
            piece: id,
            since: self.selections,
            kept,
            is_second_time: false,
        });
        self.write_if_waiting(id);
    }

    /// A line is about to be written in, and its letters are not there yet.
    pub(super) fn awaits_letters(&self) -> bool {
        let early = self.waiting_for_letters.as_ref();
        early.is_some_and(|early| early.since == self.selections)
    }

    /// What is done to a line that is not there yet is done to it when it is, and never to the line as a
    /// whole.
    fn keep_early(&mut self, new: Early) {
        if let Some(early) = &mut self.waiting_for_letters {
            early.kept.push(new);
            // Nothing is seen of it yet, but there is something to save.
            self.changed();
        }
    }

    /// The same for a command. `None` when it is not about what is being written.
    pub(super) fn keep_command(&mut self, command: Command) -> Option<Answer> {
        if !self.awaits_letters() {
            return None;
        }
        match command {
            Command::Paste
            | Command::NewSignature
            | Command::ForgetSignature
            | Command::BringBack
            | Command::ZoomIn
            | Command::ZoomOut
            | Command::Zoom(_)
            | Command::ActualSize
            | Command::FitPage
            | Command::FitWidth => return None,
            // Nothing is selected of it.
            Command::Cut | Command::Copy => return Some(Answer::Ignored),
            Command::EditText => {}
            _ => self.keep_early(Early::Command(command)),
        }
        Some(Answer::Done)
    }

    /// The person has gone on with something else before the line could be written in. What was typed in it is
    /// written when its letters come.
    pub(super) fn stop_waiting_for_letters(&mut self) {
        if let Some(early) = self.waiting_for_letters.take() {
            self.let_go_of_piece(early.piece);
            self.has_unfinished_input |= early.is_composing();
            if early.has_text() {
                self.left_early.push(early);
            }
        }
    }

    /// The lines that were left before their letters came, whose letters are still needed.
    pub(super) fn lines_left_early(&self) -> impl Iterator<Item = PieceId> {
        self.left_early.iter().map(|early| early.piece)
    }

    /// Writes what was typed in the lines that were left, if it can be: not in the middle of a drag, which may
    /// be of the same line.
    pub(super) fn write_what_was_left(&mut self) {
        if self.left_early.is_empty() || self.action.is_going_on() {
            return;
        }
        let next = |editor: &Editor| {
            let is_known = |id| editor.letters(id).is_some() || editor.has_no_letters(id);
            editor.lines_left_early().position(is_known)
        };
        while let Some(place) = next(self) {
            let early = self.left_early.remove(place);
            self.write_aside(early);
        }
    }

    /// The worker has died with the letters of a line. The person has typed something in it, and will not click
    /// it again for that: they are asked for once more.
    pub(super) fn tries_again_for_text(&mut self, id: PieceId) -> bool {
        let waiting = self.waiting_for_letters.iter_mut();
        let mut all = waiting.chain(&mut self.left_early);
        let of_line = |early: &&mut EarlyWriting| early.piece == id && early.has_text();
        let early = all.find(of_line);
        early.is_some_and(|early| !std::mem::replace(&mut early.is_second_time, true))
    }

    fn tell_text_lost(&mut self) {
        self.lost_texts += 1;
        self.tell(self.text("app.editor.typed-too-early", &[]));
    }

    /// What was typed for a line can no longer be written in it.
    pub(super) fn give_up_what_was_left(&mut self) {
        if !self.left_early.is_empty() {
            self.left_early.clear();
            self.tell_text_lost();
        }
    }

    /// Writes in a line without the person seeing it done: what they are writing, what is selected and what is in
    /// sight stay as they are. One step of undo, as always.
    fn write_aside(&mut self, early: EarlyWriting) {
        let Some(writing) = self.writing_in(early.piece) else {
            return self.tell_text_lost();
        };
        let theirs = (
            self.writing.replace(writing),
            self.waiting_for_letters.take(),
            self.warning.take(),
            std::mem::take(&mut self.has_unfinished_input),
        );
        let touches = self.touches;
        self.is_writing_aside = true;
        self.typing_does(|_| ());
        for kept in early.kept {
            let typing = self.typing();
            let is_of_text = match &kept {
                Early::Command(Command::Undo) => typing.is_some_and(Typing::can_undo),
                Early::Command(command) => matches!(
                    command,
                    Command::Redo | Command::SelectAll | Command::Delete | Command::Escape
                ),
                _ => true,
            };
            if is_of_text {
                self.do_early(kept);
            }
            if self.writing.is_none() {
                break;
            }
        }
        let missing = self.warning.take();
        self.finish_writing();
        if let Some(missing) = missing {
            self.tell(missing);
        }
        self.is_writing_aside = false;
        self.touches = touches;
        (
            self.writing,
            self.waiting_for_letters,
            self.warning,
            self.has_unfinished_input,
        ) = theirs;
        self.changed();
    }

    /// A line that is about to be written in, with its letters. `None` when it cannot be.
    fn writing_in(&self, id: PieceId) -> Option<Writing> {
        let piece = self.piece(id)?;
        let start = self.to_now(piece)?;
        let To::Line(change) = &start else {
            return None;
        };
        let letters = self.letters(id)?.clone();
        let stop = self.system.word_stop();
        let typing = Typing::in_line(piece, letters, Some(change), stop)?;
        let was = typing.letters().map_or(0, |letters| letters.text().len());
        let taken = self.amount_without(Some(id)) + was;
        let room = MAX_CONTENT.saturating_sub(taken).min(MAX_LINE_TEXT);
        Some(Writing {
            object: Object {
                id: number_of(id),
                page: id.page,
                placement: Placement::new(Rect::default()),
                opacity: 1.0,
                content: Content::Text(typing.text_box().clone()),
            },
            typing: typing.limited_to(room),
            opacity_before: 1.0,
            is_new: false,
            written: RefCell::default(),
            is_seen: Cell::new(false),
            line: Some(InLine {
                piece: id,
                moved: change.moved,
                start,
            }),
        })
    }

    /// The letters of a line have come, or never will.
    pub(super) fn write_if_waiting(&mut self, id: PieceId) {
        if !self.awaits_letters() {
            return self.stop_waiting_for_letters();
        }
        if self.letters(id).is_none() && !self.has_no_letters(id) {
            return;
        }
        let Some(early) = self.waiting_for_letters.take_if(|early| early.piece == id) else {
            return;
        };
        let Some(writing) = self.writing_in(id) else {
            self.let_go_of_piece(id);
            // An input method goes on by itself with what it was composing.
            self.has_unfinished_input |= early.is_composing();
            if early.has_text() {
                return self.tell_text_lost();
            }
            return self.tell(self.text("app.editor.cannot-write-here", &[]));
        };
        self.take_in_hand(id, Phase::Pressed);
        self.writing = Some(writing);
        self.say(self.text("app.editor.said.writing", &[]));
        // Its box is known only now.
        self.typing_does(|_| ());
        if !matches!(early.kept.first(), Some(Early::Press(..))) {
            self.reveal_caret();
        }
        // What the input method is still to be told is about what follows.
        let is_unfinished = std::mem::take(&mut self.has_unfinished_input);
        for kept in early.kept {
            self.do_early(kept);
            if !self.is_writing_in(id) {
                // It ended the writing, and what follows was not for anything else.
                break;
            }
        }
        self.has_unfinished_input |= is_unfinished;
    }

    fn do_early(&mut self, early: Early) {
        match early {
            Early::Press(pointer, at) => {
                let page = self.writing.as_ref().map(|writing| writing.object.page);
                let at = page.map_or(pointer.at, |page| self.view.to_window(page).apply(at));
                self.press_text(Pointer { at, ..pointer });
                if !matches!(self.action, super::acting::Action::InText) {
                    // The button has been released.
                    self.typing_does(|typing| {
                        let head = typing.head().index;
                        typing.select(typing.selection().start, head);
                    });
                }
            }
            Early::Text(text, range) => self.replace_text(&text, range),
            Early::Ours(text) => self.write_ours(&text),
            Early::Compose(text, selected, range) => self.compose(&text, selected, range),
            Early::Confirm => {
                // The input method was told then, and may have finished already.
                let is_unfinished = self.has_unfinished_input;
                self.confirm();
                self.input_method_finished();
                self.has_unfinished_input = is_unfinished;
            }
            Early::Go(motion, extend) => self.go(motion, extend),
            Early::DeleteTo(motion) => self.delete_to(motion),
            Early::Select(anchor, head) => self.select_text(anchor, head),
            Early::Command(command) => {
                self.run(command);
            }
        }
    }

    /// Its box and what is seen in its place follow what is written.
    fn follow_line(&mut self) {
        let Some(writing) = &self.writing else { return };
        let Some(line) = &writing.line else { return };
        let (id, moved) = (line.piece, line.moved);
        let there = LineChange {
            moved,
            scale: writing.typing.line_look().unwrap_or_default().scale,
            ..LineChange::default()
        };
        let width = writing.typing.layout(fonts()).width;
        let piece = self.piece(id);
        let spot = piece.and_then(|piece| piece.spot(Some(&To::Line(there)), Some(width)));
        let (now, is_different) = (writing.line_now(), writing.is_different());
        if let (Some(writing), Some(spot)) = (&mut self.writing, spot) {
            writing.object.placement = spot.placement;
            writing.changed();
        }
        if let Some(hand) = self.hand_mut(id) {
            let is_first = is_different && hand.phase == Phase::Pressed;
            hand.to = now;
            if is_first {
                hand.phase = Phase::Moving;
                self.plan_again();
            }
        }
    }

    /// The end of the writing in a line.
    fn finish_line(&mut self, writing: &Writing, line: &InLine) {
        self.let_go_of_piece(line.piece);
        let Some(to) = writing.line_now().filter(|_| writing.is_different()) else {
            return;
        };
        let is_other = matches!(&to, To::Line(change) if change.text.is_some());
        let width = is_other.then(|| writing.typing.layout(fonts()).width);
        let name = match &to {
            To::Gone => "app.editor.did.delete",
            _ => "app.editor.did.write",
        };
        self.change_piece_as_wide(line.piece, name, Merge::Never, to, width);
    }

    /// The size or the color of the line being written in.
    pub(super) fn restyle_line(&mut self, id: PieceId, change: super::Change) {
        self.confirm();
        let Some(piece) = self.piece(id) else { return };
        let size = piece.line().map_or(0.0, |line| line.size);
        let (can_scale, can_color) = (piece.may(Action::Restyle), piece.may(Action::Recolor));
        let line = piece.line().cloned();
        let color_of = |color| other_color(line.as_ref(), color);
        self.with_typing(|typing| {
            typing.restyle_line(|look| match change {
                super::Change::TextSize(to) if can_scale && size > 0.0 => {
                    look.scale = (to / size).clamp(MIN_SCALE, MAX_SCALE);
                }
                super::Change::Color(color) if can_color => look.color = color_of(color),
                _ => {}
            })
        });
    }

    /// Some of the letters of the line being written in are of another font than the line has.
    pub(super) fn has_similar_letters(&self) -> bool {
        let writing = self.writing.as_ref();
        writing.is_some_and(|writing| !writing.typing.substituted(fonts()).is_empty())
    }

    /// What was written becomes a part of the page. A text with nothing in it goes away. Returns
    /// whether something was being written.
    pub(super) fn finish_writing(&mut self) -> bool {
        self.stop_waiting_for_letters();
        self.confirm();
        let Some(writing) = self.writing.take() else {
            return false;
        };
        self.warning = None;
        self.changed();
        if let Some(line) = &writing.line {
            self.finish_line(&writing, line);
            return true;
        }
        let (page, id) = (writing.object.page, writing.object.id);
        let is_different = writing.is_different();
        if writing.is_empty() {
            if !writing.is_new {
                self.commit("app.editor.did.delete", Merge::Never, |state| {
                    state.remove(page, &[id]);
                });
            }
            return true;
        }
        let mut object = writing.object;
        object.content = Content::Text(writing.typing.text_box().clone());
        if writing.is_new {
            // Its number is kept: a screen reader may already know it.
            let object = self.kept_on_page(page, vec![object]).remove(0);
            self.commit("app.editor.did.write", Merge::Never, |state| {
                state.add(object);
                state.select(page, vec![id]);
            });
        } else if is_different {
            self.replace("app.editor.did.write", Merge::Never, vec![object]);
        }
        true
    }

    /// Something happens to the text being written, and the caret stays in sight.
    pub(super) fn with_typing<T>(&mut self, work: impl FnOnce(&mut Typing) -> T) -> Option<T> {
        let answer = self.typing_does(work)?;
        if !self.is_writing_aside {
            self.reveal_caret();
            self.go_on_cutting();
        }
        Some(answer)
    }

    /// Something happens to the text being written, and its box follows it.
    fn typing_does<T>(&mut self, work: impl FnOnce(&mut Typing) -> T) -> Option<T> {
        let writing = self.writing.as_mut()?;
        let answer = work(&mut writing.typing);
        let height = writing.typing.layout(fonts()).height;
        writing.object.fit_height(height);
        writing.changed();
        self.has_unfinished_input |= writing.typing.must_finish_input_method();
        self.follow_line();
        self.changed();
        Some(answer)
    }

    /// The page of the text being written, and where the caret is on it.
    fn caret_on_page(&self) -> Option<(PageKey, Rect)> {
        let writing = self.writing.as_ref()?;
        let caret = writing.typing.caret(fonts());
        let place = Rect::new(caret.x, caret.top, caret.x, caret.bottom);
        let to_page = writing.object.placement.to_page();
        let corners = Quad::from(place).0.map(|corner| to_page.apply(corner));
        Some((writing.object.page, Rect::around(corners)?))
    }

    pub(super) fn caret_in_window(&self) -> Option<Rect> {
        let (page, place) = self.caret_on_page()?;
        let to_window = self.view.to_window(page);
        Rect::around(Quad::from(place).0.map(|corner| to_window.apply(corner)))
    }

    pub(super) fn reveal_caret(&mut self) {
        if let Some((page, place)) = self.caret_on_page() {
            self.reveal(page, place);
        }
    }

    // ------------------------------------------------------------------------------ what is lacking

    /// The text without the characters that the font being written with does not have, which are said. It goes
    /// where the caret is, or in the place of this part.
    fn without_missing(&mut self, new: &str, range: Option<Range<usize>>) -> String {
        let Some(writing) = &self.writing else {
            return new.to_owned();
        };
        // A line of the document has letters that the included fonts may not have, and which of them it lends
        // is known only with the new ones in their place.
        let typing = &writing.typing;
        let found = match typing.letters() {
            Some(letters) => {
                let range = range.or_else(|| typing.marked());
                let range = range.unwrap_or_else(|| typing.selection());
                let text = typing.text();
                let start = text.floor_char_boundary(range.start);
                let end = text.floor_char_boundary(range.end).max(start);
                let whole = [&text[..start], new, &text[end..]].concat();
                let found = without(new, letters.rewrite(&whole, fonts()).missing);
                found.map(|(clean, missing)| {
                    // An accent may be lacking only on the letter before it.
                    let is_all = clean == new;
                    (if is_all { String::new() } else { clean }, missing)
                })
            }
            None => clean(new, writing.typing.text_box().font_id()),
        };
        let Some((clean, missing)) = found else {
            return new.to_owned();
        };
        let words = self.missing_text(&missing);
        self.say(words.clone());
        self.warning = Some(words);
        clean
    }

    fn missing_text(&self, missing: &[char]) -> String {
        let list: Vec<String> = missing.iter().map(char::to_string).collect();
        self.text("app.editor.missing", &[&list.join(" ")])
    }

    /// Before the text being written takes another font: what that one does not have goes away, as a
    /// step of undo of its own. False when nothing would be left: then the font stays.
    pub(super) fn fit_to_font(&mut self, font: FontId) -> bool {
        self.confirm();
        let Some(writing) = &self.writing else {
            return true;
        };
        let text = writing.typing.text();
        let Some((rest, missing)) = clean(text, font) else {
            return true;
        };
        let words = self.missing_text(&missing);
        let is_all = rest.trim().is_empty();
        if !is_all {
            let whole = text.grapheme_indices(true);
            let lacking = whole.filter(|(_, one)| one.contains(|c| missing.contains(&c)));
            let places: Vec<Range<usize>> = lacking.map(|(at, one)| at..at + one.len()).collect();
            self.with_typing(|typing| {
                for place in places.into_iter().rev() {
                    let _ = typing.insert("", Some(place));
                }
            });
        }
        self.say(words.clone());
        self.warning = Some(words);
        !is_all
    }

    /// Every text that is added or changed passes here, whatever it comes from: another font, the
    /// clipboard, a signature kept. Letters that its font does not have could not be saved, and are
    /// left out and told. A text that would be left with nothing stays as it was.
    pub(super) fn leave_out_missing(&mut self, before: &State) {
        let mut missing: Vec<char> = Vec::new();
        let mut changed: Vec<Object> = Vec::new();
        let mut gone: Vec<(PageKey, ObjectId)> = Vec::new();
        for page in self.state.pages() {
            let old: HashMap<ObjectId, &Arc<Object>> = before
                .on(page)
                .iter()
                .map(|object| (object.id, object))
                .collect();
            for object in self.state.on(page) {
                let Content::Text(text) = &object.content else {
                    continue;
                };
                let old = old.get(&object.id).copied();
                let is_known = old.is_some_and(|old| {
                    Arc::ptr_eq(old, object)
                        || matches!(&old.content, Content::Text(old)
                            if old.font_id() == text.font_id() && old.text == text.text)
                });
                if is_known {
                    continue;
                }
                let Some((clean, lacking)) = clean(&text.text, text.font_id()) else {
                    continue;
                };
                missing.extend(
                    lacking
                        .into_iter()
                        .filter(|c| !missing.contains(c))
                        .collect::<Vec<_>>(),
                );
                match old {
                    _ if !clean.trim().is_empty() => {
                        let mut object = (**object).clone();
                        object.content = Content::Text(TextBox {
                            text: clean,
                            ..text.clone()
                        });
                        object.fit_text(fonts());
                        changed.push(object);
                    }
                    Some(old) => changed.push((**old).clone()),
                    None => gone.push((page, object.id)),
                }
            }
        }
        self.state.replace(changed);
        for (page, id) in gone {
            self.state.remove(page, &[id]);
        }
        if !missing.is_empty() {
            self.tell(self.missing_text(&missing));
        }
    }

    fn tell_left_out(&mut self, count: usize) {
        if count > 0 {
            let words = crate::words::counted(self.lang, "app.editor.too-long", count);
            self.say(words.clone());
            self.warning = Some(words);
        }
    }
}

/// A color given to a line. `None` when it is the one that all of it had.
pub(super) fn other_color(line: Option<&Line>, color: Color) -> Option<Color> {
    let had = line
        .filter(|line| line.is_one_color)
        .and_then(|line| line.color);
    (had != Some(color)).then_some(color)
}

/// A text without the whole characters that a font lacks, and what it lacks. `None` when it lacks
/// nothing.
fn clean(text: &str, font: FontId) -> Option<(String, Vec<char>)> {
    without(text, fonts().missing(font, text))
}

/// The same without some characters.
fn without(text: &str, mut missing: Vec<char>) -> Option<(String, Vec<char>)> {
    missing.retain(|c| !c.is_control());
    if missing.is_empty() {
        return None;
    }
    let whole = text.graphemes(true);
    let clean = whole.filter(|one| !one.contains(|c| missing.contains(&c)));
    Some((clean.collect(), missing))
}
