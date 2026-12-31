//! What menus, buttons and keys do.

use std::sync::Arc;

use pdfapp_page::{
    Action, Content, Object, ObjectId, PageKey, Placement, Point, Rect, Size, To, move_objects,
    resize_objects,
};

use super::acting::owned;
use super::existing::{number_of, piece_with};
use super::keys::{Answer, Focus, Key, Meaning, Modifiers, meaning};
use super::{Editor, Event, Fit, Merge, Tool, fonts, is_text};
use crate::history::History;

/// Where the objects selected go among the others of their page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

/// Something to do, from a menu, a button or a key. See [`Editor::can`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Undo,
    Redo,
    /// The clipboard is of the app: [`Editor::run`] answers what it has to do.
    Cut,
    Copy,
    Paste,
    /// All the text, while writing; otherwise all that was added to the page in sight.
    SelectAll,
    /// Gives up what is going on: a drag, then writing, then the tool, then the selection.
    Escape,
    /// The objects selected, or the text selected while writing.
    Delete,
    Duplicate,
    Arrange(Order),
    /// Moves what is selected by so many points of the page.
    Nudge(f64, f64),
    /// Makes what is selected wider and higher by so many points, from its top left corner.
    Grow(f64, f64),
    /// By so many degrees, clockwise.
    Turn(f64),
    /// Selects the next object, in the order in which they are read.
    Next,
    Previous,
    /// Writes in the text selected.
    EditText,
    Bold,
    Italic,
    /// Puts what the tool makes in the middle of what is in sight, without the pointer.
    Insert,
    ZoomIn,
    ZoomOut,
    /// Puts what is on pages that the document no longer has on its last page: see
    /// [`Editor::lost_text`].
    BringBack,
    /// From what was added to the lines and images of the document, and back, for who uses the keyboard.
    OtherKind,
    /// Asks the app for an image, with [`Event::ChooseImages`], to put it in the place of the image of
    /// the document that is selected.
    ReplaceImage,
    /// To this zoom, 1 being 100%.
    Zoom(f64),
    /// Asks the app for a signature in the place of the one there is, with
    /// [`Event::MakeSignature`].
    NewSignature,
    /// Deletes the signature kept. Those on the pages stay.
    ForgetSignature,
    /// 100%.
    ActualSize,
    FitPage,
    FitWidth,
}

/// Where the buttons for more and less zoom stop.
pub(super) const ZOOMS: [f64; 20] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0,
    7.0, 8.0,
];
/// How far a copy is from its original, in points.
pub(super) const COPY_STEP: f64 = 12.0;

impl Editor {
    /// Whether a command would do something now, to enable its button.
    pub fn can(&self, command: Command) -> bool {
        let selects = !self.state.selected.is_empty() && self.writing.is_none();
        let selects_piece = self.state.piece().is_some() && self.writing.is_none();
        match command {
            Command::Undo => self.undo_key().is_some(),
            Command::Redo => self.redo_key().is_some(),
            // Pasting nothing does nothing. Asking the clipboard before is slow on some systems,
            // and on others it warns the person.
            Command::Paste | Command::NewSignature => true,
            Command::ForgetSignature => self.has_signature(),
            Command::BringBack => self.lost() > 0,
            Command::Zoom(zoom) => {
                let (least, most) = self.view.zooms();
                zoom.is_finite() && zoom.clamp(least, most) != self.view.zoom()
            }
            Command::SelectAll => {
                self.writing.is_some() || !self.state.on(self.page_to_select()).is_empty()
            }
            Command::Escape => {
                self.action.is_going_on()
                    || self.writing.is_some()
                    || selects
                    || selects_piece
                    || self.tool != Tool::Select
            }
            Command::Delete if selects_piece => self.may(Action::Delete),
            Command::Nudge(..) if selects_piece => self.may(Action::Move),
            Command::Grow(..) if selects_piece => {
                self.may(Action::Resize) || self.may(Action::Restyle)
            }
            Command::Turn(_) if selects_piece => self.may(Action::Turn),
            Command::ReplaceImage => selects_piece && self.may(Action::Replace),
            Command::Cut if selects_piece => self.may(Action::Delete),
            Command::Copy if selects_piece => true,
            Command::Cut | Command::Copy | Command::Delete => match &self.writing {
                Some(writing) => !writing.typing.selection().is_empty(),
                None => selects,
            },
            Command::Arrange(order) => selects && self.can_arrange(order),
            Command::Duplicate | Command::Nudge(..) | Command::Grow(..) | Command::Turn(_) => {
                selects
            }
            Command::Next | Command::Previous => !self.order_of_focus().is_empty(),
            Command::OtherKind => self.writing.is_none() && self.has_other_kind(),
            Command::EditText if selects_piece => {
                let piece = self.state.piece();
                piece.is_some_and(|piece| self.can_write_in(piece))
            }
            Command::EditText => selects && self.state.only().is_some_and(|only| is_text(only)),
            Command::Bold | Command::Italic => !self.properties().bold.is_absent(),
            Command::Insert => !matches!(self.tool, Tool::Select | Tool::Image | Tool::Ink),
            Command::ZoomIn => self.view.zoom() < self.view.zooms().1,
            Command::ZoomOut => self.view.zoom() > self.view.zooms().0,
            Command::ActualSize | Command::FitPage | Command::FitWidth => true,
        }
    }

    /// Does it, if it can be done now.
    pub fn run(&mut self, command: Command) -> Answer {
        self.touched();
        if let Some(answer) = self.keep_command(command) {
            return answer;
        }
        if command == Command::Paste {
            self.pasting = Some(self.moment());
        }
        match command {
            Command::Cut | Command::Copy | Command::Paste => {
                self.give_up_action();
                self.confirm();
                if command != Command::Paste {
                    self.forget_copy();
                }
                match command {
                    _ if !self.can(command) => {
                        self.tell_refused_command(command);
                        Answer::Ignored
                    }
                    Command::Cut => Answer::Cut,
                    Command::Copy => Answer::Copy,
                    _ => Answer::Paste,
                }
            }
            _ if self.does(command) => Answer::Done,
            _ => {
                self.tell_refused_command(command);
                Answer::Ignored
            }
        }
    }

    fn does(&mut self, command: Command) -> bool {
        if !matches!(command, Command::Escape) {
            // A menu or a key in the middle of a drag.
            self.give_up_action();
        }
        self.confirm();
        match command {
            Command::Undo => return self.undo(),
            Command::Redo => return self.redo(),
            Command::Escape => return self.escape(),
            Command::Next => return self.focus_next(1),
            Command::Previous => return self.focus_next(-1),
            _ if !self.can(command) => return false,
            Command::SelectAll => self.select_all(),
            Command::ZoomIn => {
                // A hair more, for a zoom that is on a step but for the rounding.
                let now = self.view.zoom() * 1.001;
                let next = ZOOMS.into_iter().find(|&zoom| zoom > now);
                self.zoom_here(next.unwrap_or(f64::MAX));
            }
            Command::ZoomOut => {
                let now = self.view.zoom() / 1.001;
                let next = ZOOMS.into_iter().rfind(|&zoom| zoom < now);
                self.zoom_here(next.unwrap_or(0.0));
            }
            Command::Zoom(zoom) => self.zoom_here(zoom),
            Command::NewSignature => self.events.add(Event::MakeSignature),
            Command::ForgetSignature => self.forget_signature(),
            Command::BringBack => self.bring_back(),
            Command::ActualSize => self.zoom_here(1.0),
            Command::FitPage => {
                self.fit(Fit::Page);
                self.reveal_caret();
            }
            Command::FitWidth => {
                self.fit(Fit::Width);
                self.reveal_caret();
            }
            Command::Delete => self.delete(),
            Command::Duplicate => self.duplicate(),
            Command::Arrange(order) => self.arrange(order),
            Command::Nudge(x, y) => match self.state.piece() {
                Some(piece) => self.nudge_piece(piece, Point::new(x, y)),
                None => self.nudge(Point::new(x, y)),
            },
            Command::Grow(x, y) => match self.state.piece() {
                Some(piece) => self.grow_piece(piece, x, y),
                None => self.grow(x, y),
            },
            Command::Turn(degrees) => match self.state.piece() {
                Some(piece) => self.turn_piece(piece, degrees),
                None => self.turn(degrees),
            },
            Command::ReplaceImage => self.ask_to_replace(),
            Command::OtherKind => self.go_to_other_kind(),
            Command::EditText => {
                if let Some(piece) = self.state.piece() {
                    self.press_piece(piece);
                    self.write_in_line(piece, None);
                } else if let Some(id) = self.state.selected.first().copied() {
                    self.write_in(id, None);
                }
            }
            Command::Bold => {
                let is_bold = self.properties().bold.same() == Some(true);
                self.change(super::Change::Bold(!is_bold));
            }
            Command::Italic => {
                let is_italic = self.properties().italic.same() == Some(true);
                self.change(super::Change::Italic(!is_italic));
            }
            Command::Insert => self.insert_in_the_middle(),
            Command::Cut | Command::Copy | Command::Paste => return false,
        }
        true
    }

    /// A key was pressed. While writing with an input method give it to the system first, and here
    /// only what the system does not use. Letters go to [`Editor::type_text`]. The Mac says by
    /// itself what the keys of a text do: then use [`Editor::go`] and [`Editor::delete_to`].
    pub fn key(&mut self, key: Key, held: Modifiers) -> Answer {
        self.touched();
        if self.action.is_going_on() && key != Key::Escape {
            // Nothing else while something is dragged.
            return Answer::Done;
        }
        match meaning(self.system, key, held, self.has_keys()) {
            Meaning::Command(command) => return self.run(command),
            Meaning::Go(motion, extend) => self.go(motion, extend),
            Meaning::DeleteTo(motion) => self.delete_to(motion),
            Meaning::Write(text) => {
                self.write_ours(text);
            }
            Meaning::Scroll(part) => self.scroll_by(0.0, part * self.view.screen().height),
            Meaning::ScrollBy(x, y) => self.scroll_by(x, y),
            Meaning::FirstPage => self.go_to(Default::default()),
            Meaning::LastPage => {
                let last = self.view.page_count() as u32 - 1;
                self.go_to(pdfapp_page::PageKey(last));
            }
            Meaning::Ours => {}
            Meaning::Nothing => return Answer::Ignored,
        }
        Answer::Done
    }

    /// [`Editor::key`] for a character of the row of the digits, with the digit of its place: on some
    /// keyboards the row writes digits only with Shift. The place counts only when the character has no
    /// meaning at all, also not one that cannot be done now: + is where 1 is on a Czech keyboard, and at the
    /// largest zoom it must not become a 1.
    pub fn key_at(&mut self, character: char, digit: u8, held: Modifiers) -> Answer {
        let key = Key::Character(character);
        if meaning(self.system, key, held, self.has_keys()) == Meaning::Nothing {
            return self.key(Key::Digit(digit), held);
        }
        self.key(key, held)
    }

    fn has_keys(&self) -> Focus {
        if self.is_writing() {
            Focus::Text
        } else if !self.state.has_selection() {
            Focus::Pages
        } else {
            Focus::Objects
        }
    }

    /// Around what the person is looking at: the caret while they write, or else the middle of the
    /// window. The wheel and the fingers have a place of their own.
    fn zoom_here(&mut self, zoom: f64) {
        let screen = self.view.screen();
        let caret = self.caret_in_window().map(|caret| caret.center());
        let around = caret.map_or(self.middle(), |caret| {
            // It may be out of sight, and is brought back.
            let (x, y) = (
                caret.x.clamp(0.0, screen.width),
                caret.y.clamp(0.0, screen.height),
            );
            Point::new(x, y)
        });
        self.zoom_to(zoom, around);
        self.reveal_caret();
    }

    fn middle(&self) -> Point {
        let screen = self.view.screen();
        Point::new(screen.width / 2.0, screen.height / 2.0)
    }

    // ------------------------------------------------------------------------------ undo and redo

    /// What undo takes back, in words, or `None` when there is nothing. [`Desk::undo_name`] gives the
    /// same while there is a document in the editor.
    ///
    /// [`Desk::undo_name`]: crate::Desk::undo_name
    pub fn undo_name(&self) -> Option<String> {
        self.undo_key().map(|key| self.text(key, &[]))
    }

    pub fn redo_name(&self) -> Option<String> {
        self.redo_key().map(|key| self.text(key, &[]))
    }

    pub(crate) fn undo_key(&self) -> Option<&'static str> {
        let writing = self.writing.as_ref();
        let inside = writing.filter(|writing| writing.is_new || writing.typing.can_undo());
        inside
            .map(|_| "app.editor.did.write")
            .or_else(|| self.history.name_after(true, self.steps(true)))
    }

    pub(crate) fn redo_key(&self) -> Option<&'static str> {
        match &self.writing {
            Some(writing) => writing.typing.can_redo().then_some("app.editor.did.write"),
            None if self.has_dropped() => Some("app.editor.did.write"),
            None => self.history.name_after(false, self.steps(false)),
        }
    }

    fn has_dropped(&self) -> bool {
        let undone = self.history.undone();
        self.dropped.as_ref().is_some_and(|(at, _)| *at == undone)
    }

    fn undo(&mut self) -> bool {
        let done = self.changes_text(|editor| editor.with_typing(|typing| typing.undo()));
        if let Some(is_done) = done {
            // Inside the text first. After its first word, what was done before it.
            if is_done {
                return true;
            }
            let was_new = self.writing.as_ref().is_some_and(|writing| writing.is_new);
            if was_new && let Some(writing) = self.writing.take_if(|one| one.typing.can_redo()) {
                // The words are not lost: redo brings them back.
                self.dropped = Some((self.history.undone(), writing));
                self.warning = None;
                self.changed();
                return true;
            }
            self.finish_writing();
            if was_new {
                return true;
            }
        }
        self.step(History::undo, "app.editor.said.undone")
    }

    fn redo(&mut self) -> bool {
        let done = self.changes_text(|editor| editor.with_typing(|typing| typing.redo()));
        if let Some(is_done) = done {
            return is_done;
        }
        let undone = self.history.undone();
        if let Some((_, writing)) = self.dropped.take_if(|(at, _)| *at == undone) {
            self.deselect();
            self.writing = Some(writing);
            self.with_typing(|typing| typing.redo());
            return true;
        }
        self.step(History::redo, "app.editor.said.redone")
    }

    fn step(
        &mut self,
        step: fn(&mut History<super::State>, super::State) -> Option<super::State>,
        said: &'static str,
    ) -> bool {
        let is_undo = said == "app.editor.said.undone";
        let steps = self.steps(is_undo);
        let name = self.history.name_after(is_undo, steps);
        let mut state = self.state.clone();
        for _ in 0..steps {
            let Some(next) = step(&mut self.history, state.clone()) else {
                break;
            };
            state = next;
        }
        if steps == 0 {
            return false;
        }
        let lost = self.lost();
        let before = std::mem::replace(&mut self.state, state);
        self.merge = Merge::Never;
        self.leave_lost_page();
        self.let_go_of_touched();
        self.look_after();
        self.forget_unfit_edits();
        // It is not news: only what is hidden from now on is.
        self.told_covered = self.covered().into_iter().collect();
        if self.lost() > lost {
            self.tell_lost();
        }
        self.tell_refused();
        // Where it acts, whatever is selected.
        if let Some((page, place)) = self.state.difference(&before)
            && self.is_there(page)
        {
            self.reveal(page, place);
        }
        let what = self.text(name.unwrap_or_default(), &[]);
        self.say(self.text(said, &[&what]));
        true
    }

    // --------------------------------------------------------------------------------- selecting

    fn escape(&mut self) -> bool {
        if self.give_up_action() {
            return true;
        }
        if self.finish_writing() {
            return true;
        }
        if self.tool != Tool::Select {
            self.choose_tool(Tool::Select);
            return true;
        }
        let was_selected = self.state.has_selection();
        self.deselect();
        was_selected
    }

    fn select_all(&mut self) {
        if self.with_typing(|typing| typing.select_all()).is_some() {
            return;
        }
        let page = self.page_to_select();
        let all = self.state.on(page).iter().map(|object| object.id).collect();
        self.tool = Tool::Select;
        self.select(page, all);
        self.say_selected();
    }

    /// The page of what is selected, or the one in sight.
    fn page_to_select(&self) -> PageKey {
        if self.state.selected.is_empty() {
            self.view.current_page()
        } else {
            self.state.page
        }
    }

    /// Selects one object, as a screen reader does. Returns false when it is not there.
    pub fn focus(&mut self, id: ObjectId) -> bool {
        self.finish_writing();
        if let Some(piece) = piece_with(id) {
            if self.piece(piece).is_none() {
                return false;
            }
            self.tool = Tool::Select;
            self.select_piece(piece);
            self.reveal_selected();
            return true;
        }
        let Some(object) = self.state.find(id) else {
            return false;
        };
        let page = object.page;
        self.tool = Tool::Select;
        self.select(page, vec![id]);
        self.reveal_selected();
        true
    }

    /// What was added, and then what is in the document on the page of what is selected, or in sight.
    fn order_of_focus(&self) -> Vec<ObjectId> {
        let selected = self.state.piece().map(|piece| piece.page);
        let page = selected.unwrap_or_else(|| self.view.current_page());
        let pieces = self.pieces_to_reach(page).into_iter();
        let mut order = self.reading_order();
        order.extend(pieces.map(|piece| number_of(piece.id)));
        order
    }

    /// Returns false after the last one: the focus goes on in the window. What is selected stays so,
    /// for the panel to be about it, and is still there when the focus comes back.
    fn focus_next(&mut self, by: isize) -> bool {
        self.finish_writing();
        let order = self.order_of_focus();
        let place = |id: &ObjectId| order.iter().position(|other| other == id);
        let selected = self.state.selected_numbers();
        let now = if by > 0 {
            selected.iter().filter_map(place).max()
        } else {
            selected.iter().filter_map(place).min()
        };
        let next = match now {
            Some(now) => now.checked_add_signed(by),
            None if by > 0 => {
                // From the page in sight.
                let page = self.view.current_page();
                let is_after = |id: &ObjectId| {
                    let object = self.state.find(*id);
                    // Those of the document come after all that was added.
                    object.is_none_or(|object| object.page >= page)
                };
                order.iter().position(is_after)
            }
            None => order.len().checked_sub(1),
        };
        match next.and_then(|next| order.get(next)).copied() {
            Some(id) => {
                self.focus(id);
                self.say_selected();
                true
            }
            None => false,
        }
    }

    // ------------------------------------------------------------------------------- the objects

    fn delete(&mut self) {
        if self.writing.is_some() {
            return self.delete_to(pdfapp_page::Motion::Left);
        }
        let words = self.name_of_selected();
        if let Some(piece) = self.state.piece() {
            if self.change_piece(piece, "app.editor.did.delete", Merge::Never, To::Gone) {
                self.say(self.text("app.editor.said.deleted", &[&words]));
            }
            return;
        }
        let (page, ids) = (self.state.page, self.state.selected.clone());
        self.commit("app.editor.did.delete", Merge::Never, |state| {
            state.remove(page, &ids);
        });
        self.say(self.text("app.editor.said.deleted", &[&words]));
    }

    fn duplicate(&mut self) {
        let copies = owned(&self.state.chosen());
        let copies = move_objects(&copies, Point::new(COPY_STEP, COPY_STEP));
        if self.put("app.editor.did.duplicate", self.state.page, copies) {
            self.say_added();
        }
    }

    /// Whether some that is not selected is on the side where the selected ones would go.
    fn can_arrange(&self, order: Order) -> bool {
        let objects = self.state.on(self.state.page).iter();
        let mut chosen = objects.map(|object| self.state.selected.contains(&object.id));
        let is_up = matches!(order, Order::Front | Order::Forward);
        // From below: after the first of these there is one of the others.
        chosen.any(|is_chosen| is_chosen == is_up) && chosen.any(|is_chosen| is_chosen != is_up)
    }

    fn arrange(&mut self, order: Order) {
        let selected = self.state.selected.clone();
        let is_chosen = |object: &Arc<Object>| selected.contains(&object.id);
        self.commit("app.editor.did.arrange", Merge::Never, |state| {
            let page = state.page;
            state.arrange(page, |objects| match order {
                Order::Front => objects.sort_by_key(is_chosen),
                Order::Back => objects.sort_by_key(|object| !is_chosen(object)),
                // Each goes over the next one that is not selected.
                Order::Forward => {
                    for at in (1..objects.len()).rev() {
                        if is_chosen(&objects[at - 1]) && !is_chosen(&objects[at]) {
                            objects.swap(at - 1, at);
                        }
                    }
                }
                Order::Backward => {
                    for at in 1..objects.len() {
                        if is_chosen(&objects[at]) && !is_chosen(&objects[at - 1]) {
                            objects.swap(at - 1, at);
                        }
                    }
                }
            });
        });
    }

    fn nudge(&mut self, by: Point) {
        let moved = move_objects(&owned(&self.state.chosen()), by);
        self.place("app.editor.did.move", Merge::Nudge, moved);
        self.reveal_selected();
    }

    fn grow(&mut self, wider: f64, higher: f64) {
        const LEAST: f64 = 1.0;
        let chosen = self.state.chosen();
        let grown = |length: f64, by: f64| (length + by).max(LEAST.min(length));
        let now = match &chosen[..] {
            [object] => {
                let mut object = (**object).clone();
                let Placement {
                    center,
                    size,
                    angle,
                } = object.placement;
                let is_line =
                    matches!(&object.content, Content::Shape(shape) if shape.kind.is_line());
                let keeps = matches!(object.content, Content::Image(_) | Content::Signature(_));
                let mut to = Size::new(grown(size.width, wider), size.height);
                if !is_line {
                    to.height = grown(size.height, higher);
                }
                if keeps {
                    let scale = if wider == 0.0 {
                        to.height / size.height
                    } else {
                        to.width / size.width
                    };
                    to = Size::new(size.width * scale, size.height * scale);
                }
                let half = Point::new(to.width - size.width, to.height - size.height) * 0.5;
                object.placement = Placement {
                    center: center + pdfapp_page::Matrix::rotation(angle).apply(half),
                    size: to,
                    angle,
                };
                object.fit_text(fonts());
                vec![object]
            }
            many => {
                let Some(bounds) = self.state.bounds_of_chosen() else {
                    return;
                };
                let size = bounds.size();
                let by = if wider == 0.0 {
                    higher / size.height.max(LEAST)
                } else {
                    wider / size.width.max(LEAST)
                };
                let corner = Rect::new(
                    bounds.left,
                    bounds.top,
                    bounds.left + size.width * (1.0 + by),
                    bounds.top + size.height * (1.0 + by),
                );
                let to = Point::new(corner.right, corner.bottom);
                resize_objects(&owned(many), pdfapp_page::Handle::BottomRight, to)
            }
        };
        if now.iter().any(|object| object.validate().is_err()) {
            return;
        }
        self.place("app.editor.did.resize", Merge::Grow, now);
    }

    fn turn(&mut self, degrees: f64) {
        let Some(center) = self.state.bounds_of_chosen().map(Rect::center) else {
            return;
        };
        let turn = pdfapp_page::Matrix::rotation(degrees);
        let mut now = owned(&self.state.chosen());
        let is_alone = now.len() == 1;
        for object in &mut now {
            let placement = &mut object.placement;
            if !is_alone {
                placement.center = center + turn.apply(placement.center - center);
            }
            placement.angle = (placement.angle + degrees).rem_euclid(360.0) % 360.0;
        }
        self.place("app.editor.did.turn", Merge::Turn, now);
    }

    fn bring_back(&mut self) {
        let last = PageKey(self.view.page_count() as u32 - 1);
        let lost = self.state.pages().filter(|&page| !self.is_there(page));
        let pages: Vec<PageKey> = lost.collect();
        let objects = pages.iter().flat_map(|&page| owned(self.state.on(page)));
        let on_last = objects.map(|object| Object {
            page: last,
            ..object
        });
        let moved = self.kept_on_page(last, on_last.collect());
        let ids: Vec<ObjectId> = moved.iter().map(|object| object.id).collect();
        self.commit("app.editor.did.move", Merge::Never, |state| {
            for page in pages {
                let there: Vec<ObjectId> = state.on(page).iter().map(|one| one.id).collect();
                state.remove(page, &there);
            }
            for object in moved {
                state.add(object);
            }
            state.select(last, ids);
        });
        self.reveal_selected();
        self.say_place();
    }

    fn insert_in_the_middle(&mut self) {
        let page = self.view.current_page();
        let at = self.middle_in_sight(page);
        match self.tool {
            Tool::Text => {
                let width = self.page_size(page).width.min(250.0);
                let start = at - Point::new(width / 2.0, 0.0);
                self.write_new(page, start, Some(width));
            }
            Tool::Signature => self.place_signature(page, at),
            Tool::Highlight => {
                let size = self.page_size(page);
                let half = Point::new(
                    60.0_f64.min(size.width / 3.0),
                    (super::acting::BAND / 2.0).min(size.height / 3.0),
                );
                let place = Rect::around([at - half, at + half]).unwrap_or_default();
                if let Some(made) = self.highlight(page, &[place.into()]) {
                    self.add_made(page, made);
                }
            }
            _ => {
                if let Some(made) = self.made_at(page, at) {
                    self.add_made(page, made);
                }
            }
        }
    }

    /// The middle of the part of a page that is in sight.
    pub(super) fn middle_in_sight(&self, page: pdfapp_page::PageKey) -> Point {
        let place = self.view.place(page);
        let screen = self.view.screen();
        let along = |start: f64, end: f64, screen: f64| {
            let (start, end) = (start.max(0.0), end.min(screen));
            if start < end {
                (start + end) / 2.0
            } else {
                start
            }
        };
        let middle = Point::new(
            along(place.left, place.right, screen.width),
            along(place.top, place.bottom, screen.height),
        );
        self.view.to_page(page, middle)
    }

    pub(super) fn place_signature(&mut self, page: pdfapp_page::PageKey, at: Point) {
        let Some(signature) = self.signature.clone() else {
            self.events.add(Event::MakeSignature);
            return;
        };
        self.add_clip(&signature, page, Some(at), "app.editor.did.sign");
        self.tool = Tool::Select;
    }
}
