//! The pointer: what it presses, what it drags, and how that ends. Until the pointer is released
//! nothing of the document changes: giving up a drag is forgetting it.

use std::sync::Arc;
use std::time::Duration;

use pdfapp_page::{
    Content, Guide, Handle, Hit, ImageRef, Object, ObjectId, PageHit, PageKey, PieceId, Placement,
    Point, Quad, Rect, Shape, ShapeKind, Size, Spot, To, Turning, align, bounds_of, hit,
    keep_on_page, move_objects, piece_handles, resize, resize_objects, resize_picture, rotate,
    rotate_objects, scale_line,
};

use super::drawing::Drawing;
use super::hand::Phase;
use super::state::Again;
use super::work::{Moment, Work};
use super::{Editor, KEPT_ON_PAGE, Merge, Modifiers, Tool, centered, fonts, is_text, lines};

/// Where the pointer is, in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub at: Point,
    pub held: Modifiers,
    /// 1 for a press, 2 for the second of a double click, and so on, as the system counts them. It
    /// only matters for a press.
    pub clicks: u32,
}

impl Pointer {
    pub fn new(x: f64, y: f64) -> Pointer {
        Pointer {
            at: Point::new(x, y),
            held: Modifiers::default(),
            clicks: 1,
        }
    }
}

/// How the pointer looks, to say what a press would do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    Arrow,
    /// Over something that can be moved.
    Move,
    /// Over a text being written, and where one can be written.
    Text,
    /// To draw something.
    Cross,
    /// Over a handle: the two arrows at this angle, in degrees, clockwise from the horizontal.
    Resize(f64),
    Rotate,
}

/// How near the pointer has to be to take something, in units of the window.
const REACH: f64 = 6.0;
/// A smaller movement than this is a hand that is not still.
const STILL: f64 = 3.0;
/// How near things have to be to be aligned, in units of the window.
const ALIGNED: f64 = 5.0;

/// The band along the edges of the window where what is dragged makes the pages scroll, in units.
const EDGE: f64 = 24.0;
/// Units in a second for each unit past the start of the band.
const SPEED: f64 = 15.0;
const FASTEST: f64 = 2400.0;

/// A highlight made before the words of its page were known, as it was then.
pub(super) struct Early {
    number: u64,
    made: Arc<Object>,
    from: Point,
    to: Point,
    /// How near to the words it had to start.
    reach: f64,
}

/// A click where there was nothing that was added, on a page whose pieces were not known yet.
#[derive(Clone, Copy)]
pub(super) struct EarlyClick {
    pub page: PageKey,
    pub at: Point,
    pub clicks: u32,
    /// Nothing comes of it if the person has done something else since.
    pub since: Moment,
}

/// How long a highlight waits for the words after it was made.
const PATIENCE: Duration = Duration::from_secs(3);

impl Early {
    pub fn page(&self) -> u32 {
        self.made.page.0
    }
}

/// The height of a highlight that follows no words and was drawn with a straight stroke, in points:
/// about a line of text.
pub(super) const BAND: f64 = 16.0;
/// Something thinner than this was not drawn so on purpose: no hand goes perfectly straight.
const STRAIGHT: f64 = 4.0;

/// What is going on between a press of the pointer and its release.
pub(super) enum Action {
    None,
    /// It is not known yet whether it is a click or a drag.
    Press {
        at: Point,
        page: PageKey,
        on: On,
    },
    Move {
        from: Point,
        /// As they were, and the box around them.
        start: Vec<Arc<Object>>,
        bounds: Rect,
        others: Vec<Rect>,
        by: Point,
        guides: Vec<Guide>,
    },
    Resize {
        handle: Handle,
        /// From the pointer to the handle.
        grip: Point,
        start: Vec<Arc<Object>>,
        others: Vec<Rect>,
        now: Vec<Arc<Object>>,
        guides: Vec<Guide>,
    },
    Turn {
        start: Vec<Arc<Object>>,
        now: Vec<Arc<Object>>,
    },
    /// Something of the original page is moved, made larger or turned.
    Piece(Box<Held>),
    /// A rectangle that selects.
    Sweep {
        page: PageKey,
        from: Point,
        to: Point,
        before: Vec<ObjectId>,
    },
    /// Something is being made between two points.
    Create {
        page: PageKey,
        from: Point,
        to: Point,
        is_drag: bool,
        now: Option<Arc<Object>>,
    },
    Draw(Box<Drawing>),
    /// Selecting in the text being written.
    InText,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum On {
    Handle(Handle),
    Object {
        id: ObjectId,
        /// It was the only one selected already.
        was_only: bool,
        /// A click without a movement takes it away from those selected.
        leaves: bool,
        /// It is under this one, which a click without a movement selects instead.
        under: Option<ObjectId>,
    },
    /// Of the original page, with one of its handles or not.
    Piece(PieceId, Option<Handle>),
    Nothing,
}

/// A drag of something of the original page. How it is now is in its [`super::hand::Hand`].
pub(super) struct Held {
    pub piece: PieceId,
    handle: Option<Handle>,
    /// Where the pointer was, on the page, and from there to the handle.
    from: Point,
    grip: Point,
    /// As it was.
    start: To,
    spot: Spot,
    others: Vec<Rect>,
    pub guides: Vec<Guide>,
}

impl Action {
    pub fn is_going_on(&self) -> bool {
        !matches!(self, Action::None)
    }
}

/// The number of an object that is not one yet.
pub(super) const UNBORN: ObjectId = ObjectId(u64::MAX);

impl Editor {
    /// In points of the page.
    pub(super) fn reach(&self) -> f64 {
        REACH / self.view.scale()
    }

    // ----------------------------------------------------------------------------- the pointer

    /// The pointer was pressed: the main button, a finger or a pen.
    pub fn press(&mut self, pointer: Pointer) {
        self.touched();
        self.give_up_action();
        if !pointer.at.is_finite() {
            return;
        }
        self.pointer = Some(pointer);
        self.has_been_inside = self.is_inside(pointer.at);
        self.merge = Merge::Never;
        if self.press_in_text(pointer) {
            self.action = Action::InText;
            return self.changed();
        }
        self.finish_writing();
        let page = self.view.page_near(pointer.at);
        let at = self.view.to_page(page, pointer.at);
        let is_on_page = self.view.place(page).contains(pointer.at);
        self.action = match self.tool {
            Tool::Select | Tool::Image => self.press_on(pointer, page, at),
            _ if !is_on_page => Action::None,
            Tool::Signature => {
                self.place_signature(page, at);
                Action::None
            }
            Tool::Ink => {
                // One pixel of the screen.
                let tolerance = 1.0 / (self.view.scale() * self.view.screen().pixels);
                let (stroke, opacity) = (self.styles.ink, self.styles.ink_opacity);
                Action::Draw(Box::new(Drawing::new(page, at, stroke, opacity, tolerance)))
            }
            tool => {
                let found = hit(self.state.on(page), page, &[], at, self.reach(), fonts());
                match found.and_then(|found| self.text_of(found)) {
                    Some(id) if tool == Tool::Text => {
                        self.tool = Tool::Select;
                        self.write_in(id, Some(pointer));
                        Action::InText
                    }
                    _ => Action::Create {
                        page,
                        from: at,
                        to: at,
                        is_drag: false,
                        now: None,
                    },
                }
            }
        };
        self.changed();
    }

    fn text_of(&self, found: Hit) -> Option<ObjectId> {
        let Hit::Object(id) = found else { return None };
        self.state
            .find(id)
            .filter(|object| is_text(object))
            .map(|object| object.id)
    }

    /// With the tool that selects.
    fn press_on(&mut self, pointer: Pointer, page: PageKey, at: Point) -> Action {
        let reach = self.reach();
        let start = |page, on| Action::Press {
            at: pointer.at,
            page,
            on,
        };
        // The handles of what is selected can be out of its page.
        let selected = self.state.selected.clone();
        if !selected.is_empty() {
            let page = self.state.page;
            let at = self.view.to_page(page, pointer.at);
            let objects = self.state.on(page);
            if let Some(Hit::Handle(handle)) = hit(objects, page, &selected, at, reach, fonts()) {
                return start(page, On::Handle(handle));
            }
        }
        if let Some(spot) = self.selected_spot() {
            let page = spot.id.page;
            let at = self.view.to_page(page, pointer.at);
            if let Some(handle) = self.piece_handle_at(&spot, at) {
                self.press_piece(spot.id);
                return start(page, On::Piece(spot.id, Some(handle)));
            }
        }
        let adds = pointer.held.shift || pointer.held.primary;
        let found = hit(self.state.on(page), page, &[], at, reach, fonts());
        let Some(Hit::Object(id)) = found else {
            let click = EarlyClick {
                page,
                at,
                clicks: pointer.clicks,
                since: self.moment(),
            };
            // With Shift nothing else is selected, but what is can be dragged straight.
            let is_ours = adds && self.is_on_selected_piece(page, at);
            if (!adds || is_ours)
                && let Some(piece) = self.take_piece(click)
            {
                if self.may(pdfapp_page::Action::Move) {
                    self.press_piece(piece);
                }
                return start(page, On::Piece(piece, None));
            }
            if !adds || page != self.state.page {
                self.deselect();
            }
            self.wait_for_pieces(click, adds);
            return start(page, On::Nothing);
        };
        if pointer.clicks >= 2 && !adds && self.text_of(Hit::Object(id)).is_some() {
            self.write_in(
                id,
                Some(Pointer {
                    clicks: 1,
                    ..pointer
                }),
            );
            return Action::InText;
        }
        let is_selected = page == self.state.page && selected.contains(&id);
        if !is_selected && !adds && page == self.state.page {
            // What is selected is moved also when something larger is over it.
            let chosen = self.state.chosen();
            if let Some(Hit::Object(under)) = hit(&chosen, page, &[], at, 0.0, fonts()) {
                let on = On::Object {
                    id: under,
                    was_only: false,
                    leaves: false,
                    under: Some(id),
                };
                return start(page, on);
            }
        }
        let on = On::Object {
            id,
            under: None,
            was_only: is_selected && selected.len() == 1,
            leaves: is_selected && adds,
        };
        if !is_selected {
            let mut all = if adds && page == self.state.page {
                selected
            } else {
                Vec::new()
            };
            all.push(id);
            self.select(page, all);
            self.say_selected();
        }
        start(page, on)
    }

    /// The right button: what is under the point is selected, and nothing else happens.
    pub(super) fn point_at(&mut self, at: Point) {
        if self.is_in_text(at) {
            return;
        }
        self.finish_writing();
        let page = self.view.page_near(at);
        let on_page = self.view.to_page(page, at);
        match hit(
            self.state.on(page),
            page,
            &[],
            on_page,
            self.reach(),
            fonts(),
        ) {
            Some(Hit::Object(id)) => {
                if !(page == self.state.page && self.state.is_selected(id)) {
                    self.select(page, vec![id]);
                    self.say_selected();
                }
            }
            _ => {
                let click = EarlyClick {
                    page,
                    at: on_page,
                    clicks: 1,
                    since: self.moment(),
                };
                if self.take_piece(click).is_none() {
                    self.deselect();
                }
            }
        }
    }

    /// Where a menu opened with the keys goes: beside what it is about.
    pub(super) fn menu_place(&self) -> Point {
        let caret = self.typing().map(|typing| typing.head().index);
        let near = match caret.and_then(|caret| self.text_quads(caret..caret).first().copied()) {
            Some(Quad([_, _, below, _])) => Some(below),
            None => {
                let of_piece = || Rect::around(self.selected_spot()?.quad.0);
                let bounds = self.state.bounds_of_chosen().or_else(of_piece);
                let to_window = self.view.to_window(self.state.page);
                bounds.map(|bounds| to_window.apply(bounds.center()))
            }
        };
        let screen = self.view.screen();
        let middle = Point::new(screen.width / 2.0, screen.height / 2.0);
        let near = near.unwrap_or(middle);
        Point::new(
            near.x.clamp(0.0, screen.width),
            near.y.clamp(0.0, screen.height),
        )
    }

    /// One finger tapped twice at a point of the window. With the tool that selects, where there is
    /// nothing, it is a [`Editor::smart_zoom`], and this says true. Everywhere else two taps mean
    /// something else, such as going inside a text or drawing two quick lines: then nothing is done,
    /// this says false, and the second tap is a press like the others.
    ///
    /// To ask when the second tap comes, before giving it to [`Editor::press`].
    pub fn double_tap(&mut self, at: Point) -> bool {
        let is_free = self.tool == Tool::Select
            && self.writing.is_none()
            && !self.action.is_going_on()
            && at.is_finite();
        if !is_free || self.cursor(at) != Cursor::Arrow {
            return false;
        }
        self.smart_zoom(at);
        true
    }

    /// The pointer moved, pressed or not.
    pub fn moved(&mut self, pointer: Pointer) {
        if !pointer.at.is_finite() || !self.action.is_going_on() {
            return;
        }
        self.pointer = Some(pointer);
        self.has_been_inside |= self.is_inside(pointer.at);
        if let Action::Press { at, page, on } = self.action {
            if (pointer.at - at).length() < STILL {
                return;
            }
            self.action = self.start_drag(at, page, on);
        }
        // Taken out, to look at the rest of the editor meanwhile.
        let mut action = std::mem::replace(&mut self.action, Action::None);
        self.follow(&mut action, pointer);
        self.action = action;
        self.changed();
    }

    /// The pointer moved through all these places since the last time, in order, up to where it is now. A
    /// system can give many movements at once: a line drawn by hand goes through all of them, or a quick
    /// one would lose its shape. For the rest it is the same as [`Editor::moved`] with the last.
    pub fn moved_through(&mut self, pointers: &[Pointer]) {
        let Some((last, before)) = pointers.split_last() else {
            return;
        };
        if matches!(self.action, Action::Draw(_)) {
            let mut action = std::mem::replace(&mut self.action, Action::None);
            if let Action::Draw(drawing) = &mut action {
                for pointer in before.iter().filter(|pointer| pointer.at.is_finite()) {
                    self.draw_to(drawing, pointer.at);
                }
            }
            self.action = action;
        }
        self.moved(*last);
    }

    /// The pointer was released.
    pub fn release(&mut self, pointer: Pointer) {
        self.moved(pointer);
        let action = std::mem::replace(&mut self.action, Action::None);
        self.pointer = None;
        match action {
            Action::None | Action::InText => {}
            Action::Press {
                on: On::Piece(piece, handle),
                ..
            } => {
                self.let_go_of_piece(piece);
                let is_plain = !pointer.held.shift && !pointer.held.primary;
                if handle.is_none() && is_plain {
                    if self.can_write_in(piece) {
                        self.write_in_line(piece, Some(pointer));
                    } else {
                        self.tell_refusal(piece, pdfapp_page::Action::Retype);
                    }
                }
            }
            Action::Press { on, .. } => self.clicked(on, pointer),
            Action::Piece(held) => self.end_drag_of_piece(&held),
            Action::Move { start, by, .. } => self.end_move(&start, by),
            Action::Resize { now, .. } => {
                self.place("app.editor.did.resize", Merge::Never, owned(&now));
            }
            Action::Turn { now, .. } => {
                self.place("app.editor.did.turn", Merge::Never, owned(&now));
            }
            Action::Sweep { .. } => self.say_selected(),
            Action::Create {
                page,
                from,
                to,
                is_drag,
                now,
            } => self.create(page, from, to, is_drag, now),
            Action::Draw(drawing) => self.end_line(&drawing),
        }
        self.changed();
    }

    /// The pointer is somebody else's now, or the window has lost the focus: what was being dragged
    /// goes back to where it was.
    pub fn give_up(&mut self) {
        self.give_up_action();
    }

    /// Returns whether there was something.
    pub(super) fn give_up_action(&mut self) -> bool {
        self.pointer = None;
        match std::mem::replace(&mut self.action, Action::None) {
            Action::None => return false,
            Action::Sweep { page, before, .. } => self.select(page, before),
            Action::Press {
                on: On::Piece(piece, _),
                ..
            } => self.let_go_of_piece(piece),
            Action::Piece(held) => self.let_go_of_piece(held.piece),
            _ => {}
        }
        self.changed();
        true
    }

    /// How much to scroll now, because something is dragged to the edge of the window or out of it: to
    /// call at every frame of the screen while the pointer is pressed, and give to
    /// [`Editor::scroll_by`]. Zero when there is no need. It is for a screen of 60 frames in a second:
    /// for the others see [`Editor::drag_scroll_in`].
    pub fn drag_scroll(&self) -> Point {
        self.drag_scroll_in(1.0 / 60.0)
    }

    /// The same for the time since the last frame, in seconds.
    pub fn drag_scroll_in(&self, seconds: f64) -> Point {
        let Some(pointer) = self.pointer.filter(|_| self.action.is_going_on()) else {
            return Point::default();
        };
        if matches!(self.action, Action::Press { .. }) || !seconds.is_finite() {
            return Point::default();
        }
        let screen = self.view.screen();
        // Inside the edge too, where a window ends with the screen: only when the pointer has been
        // farther from it, or something near an edge would run away as soon as it is taken.
        let band = if self.has_been_inside { EDGE } else { 0.0 };
        let along = |at: f64, end: f64| {
            let band = band.min(end / 4.0);
            let past = (at - band).min(0.0) + (at - (end - band)).max(0.0);
            (past * SPEED).clamp(-FASTEST, FASTEST) * seconds.clamp(0.0, 0.1)
        };
        let by = Point::new(
            along(pointer.at.x, screen.width),
            along(pointer.at.y, screen.height),
        );
        // What is dragged stays on its page: there is nothing to go and see beyond its edges.
        let Some(page) = self.page_of_action() else {
            return by;
        };
        let place = self.view.place(page).grown(EDGE);
        let up_to = |by: f64, start: f64, end: f64, screen: f64| {
            by.clamp(start.min(0.0), (end - screen).max(0.0))
        };
        Point::new(
            up_to(by.x, place.left, place.right, screen.width),
            up_to(by.y, place.top, place.bottom, screen.height),
        )
    }

    /// The page of what is being dragged or made.
    fn page_of_action(&self) -> Option<PageKey> {
        match &self.action {
            Action::None => None,
            Action::Press { page, .. }
            | Action::Sweep { page, .. }
            | Action::Create { page, .. } => Some(*page),
            Action::Draw(drawing) => Some(drawing.page),
            Action::Piece(held) => Some(held.piece.page),
            Action::Move { .. } | Action::Resize { .. } | Action::Turn { .. } => {
                Some(self.state.page)
            }
            Action::InText => self.writing.as_ref().map(|writing| writing.object.page),
        }
    }

    fn sheet_of(&self, page: PageKey) -> Rect {
        let size = self.page_size(page);
        Rect::new(0.0, 0.0, size.width, size.height)
    }

    /// Whether the pointer is away from every edge of the window.
    fn is_inside(&self, at: Point) -> bool {
        let screen = self.view.screen();
        let is_away = |at: f64, end: f64| {
            let band = EDGE.min(end / 4.0);
            at > band && at < end - band
        };
        is_away(at.x, screen.width) && is_away(at.y, screen.height)
    }

    /// The pointer to show at a point of the window.
    pub fn cursor(&self, at: Point) -> Cursor {
        match &self.action {
            Action::Move { .. } => return Cursor::Move,
            Action::Turn { .. } => return Cursor::Rotate,
            Action::InText => return Cursor::Text,
            Action::Create { .. } | Action::Draw(_) => return Cursor::Cross,
            Action::Resize { handle, start, .. } => {
                return self.handle_cursor(*handle, start);
            }
            Action::Piece(held) => {
                let angle = held.spot.placement.angle;
                return held
                    .handle
                    .map_or(Cursor::Move, |handle| cursor_of(handle, angle));
            }
            Action::None | Action::Press { .. } | Action::Sweep { .. } => {}
        }
        if self.is_in_text(at) {
            return Cursor::Text;
        }
        let page = self.view.page_near(at);
        match self.tool {
            Tool::Select | Tool::Image => {}
            _ if !self.view.place(page).contains(at) => return Cursor::Arrow,
            Tool::Text => return Cursor::Text,
            _ => return Cursor::Cross,
        }
        let find = |page: PageKey, selected: &[ObjectId]| {
            let on_page = self.view.to_page(page, at);
            let objects = self.state.on(page);
            hit(objects, page, selected, on_page, self.reach(), fonts())
        };
        let selected = &self.state.selected;
        if !selected.is_empty()
            && let Some(Hit::Handle(handle)) = find(self.state.page, selected)
        {
            return self.handle_cursor(handle, &self.state.chosen());
        }
        if let Some(spot) = self.selected_spot()
            && let Some(handle) = self.piece_handle_at(&spot, self.view.to_page(spot.id.page, at))
        {
            return cursor_of(handle, spot.placement.angle);
        }
        if find(page, &[]).is_some() {
            return Cursor::Move;
        }
        let is_moved = |piece: PieceId| {
            let piece = self.piece(piece);
            piece.is_some_and(|piece| piece.may(pdfapp_page::Action::Move))
        };
        match self.piece_at(page, self.view.to_page(page, at)) {
            Some(PageHit::Piece(piece)) if self.can_write_in(piece) => Cursor::Text,
            Some(PageHit::Piece(piece)) if is_moved(piece) => Cursor::Move,
            Some(PageHit::WholePage(piece))
                if self.state.piece() == Some(piece) && is_moved(piece) =>
            {
                Cursor::Move
            }
            _ => Cursor::Arrow,
        }
    }

    fn handle_cursor(&self, handle: Handle, objects: &[Arc<Object>]) -> Cursor {
        let turned = match objects {
            [object] => object.placement.angle,
            _ => 0.0,
        };
        cursor_of(handle, turned)
    }

    // -------------------------------------------------------------------------------- dragging

    fn start_drag(&mut self, at: Point, page: PageKey, on: On) -> Action {
        let from = self.view.to_page(page, at);
        if let On::Piece(piece, handle) = on {
            return self.start_drag_of_piece(piece, handle, from);
        }
        let start = self.state.chosen();
        let others = || {
            let on_page = self.state.on(page).iter();
            let still = on_page.filter(|object| !self.state.is_selected(object.id));
            still.map(|object| object.bounds()).collect::<Vec<Rect>>()
        };
        let bounds = bounds_of(start.iter().map(|object| &**object)).unwrap_or_default();
        match on {
            On::Handle(Handle::Rotate) => Action::Turn {
                now: start.clone(),
                start,
            },
            On::Handle(handle) => {
                let reach = self.reach();
                let handles = match &start[..] {
                    [object] => pdfapp_page::handles(object, reach),
                    _ => pdfapp_page::handles_around(bounds, reach),
                };
                let mut handles = handles.into_iter();
                let place = handles.find_map(|(other, place)| (other == handle).then_some(place));
                Action::Resize {
                    handle,
                    grip: place.map_or(Point::default(), |place| place - from),
                    others: others(),
                    now: start.clone(),
                    start,
                    guides: Vec::new(),
                }
            }
            On::Object { .. } if !start.is_empty() => Action::Move {
                from,
                bounds,
                others: others(),
                start,
                by: Point::default(),
                guides: Vec::new(),
            },
            _ => Action::Sweep {
                page,
                from,
                to: from,
                before: if page == self.state.page {
                    self.state.selected.clone()
                } else {
                    Vec::new()
                },
            },
        }
    }

    fn follow(&mut self, action: &mut Action, pointer: Pointer) {
        let held = pointer.held;
        let near = ALIGNED / self.view.scale();
        match action {
            Action::None | Action::Press { .. } => {}
            Action::InText => self.drag_in_text(pointer),
            Action::Piece(held) => self.follow_piece(held, pointer),
            Action::Move {
                from,
                bounds,
                others,
                by,
                guides,
                ..
            } => {
                let page = self.state.page;
                let wanted = self.view.to_page(page, pointer.at) - *from;
                let size = self.page_size(page);
                (*by, *guides) = moved_by(wanted, held, *bounds, size, others, near);
            }
            Action::Resize {
                handle,
                grip,
                start,
                others,
                now,
                guides,
            } => {
                let page = self.state.page;
                // What is already out of the page is not pulled in.
                let sheet = self.sheet_of(page);
                let all = bounds_of(start.iter().map(|object| &**object));
                let room = all.map_or(sheet, |bounds| sheet.and(bounds));
                let mut to = nearest_in(room, self.view.to_page(page, pointer.at) + *grip);
                guides.clear();
                let is_upright = start.iter().all(|object| object.placement.angle == 0.0);
                let is_alone = start.len() == 1;
                let keeps = keeps_shape(&start[0]) != held.shift;
                if !held.primary && is_upright && is_alone && !keeps {
                    let at = Rect::new(to.x, to.y, to.x, to.y);
                    let aligned = align(at, self.page_size(page), others, near);
                    to = to + aligned.by;
                    *guides = along_handle(*handle, aligned.guides);
                }
                *now = match &start[..] {
                    [object] => {
                        let mut changed = (**object).clone();
                        changed.placement = resize(object, *handle, to, keeps);
                        changed.fit_text(fonts());
                        vec![Arc::new(changed)]
                    }
                    many => shared(resize_objects(&owned(many), *handle, to)),
                };
            }
            Action::Turn { start, now } => {
                let to = self.view.to_page(self.state.page, pointer.at);
                let turning = turning(held);
                *now = match &start[..] {
                    [object] => {
                        let mut changed = (**object).clone();
                        changed.placement = rotate(&object.placement, to, turning);
                        vec![Arc::new(changed)]
                    }
                    many => shared(rotate_objects(&owned(many), to, turning)),
                };
            }
            Action::Sweep {
                page,
                from,
                to,
                before,
            } => {
                *to = self.view.to_page(*page, pointer.at);
                let swept = Rect::around([*from, *to]).unwrap_or_default();
                let on_page = self.state.on(*page).iter();
                let taken = on_page.filter(|object| {
                    let bounds = object.bounds();
                    bounds.left < swept.right
                        && swept.left < bounds.right
                        && bounds.top < swept.bottom
                        && swept.top < bounds.bottom
                });
                let mut ids = before.clone();
                for object in taken {
                    if !ids.contains(&object.id) {
                        ids.push(object.id);
                    }
                }
                self.select(*page, ids);
            }
            Action::Create {
                page,
                from,
                to,
                is_drag,
                now,
            } => {
                *to = nearest_in(self.sheet_of(*page), self.view.to_page(*page, pointer.at));
                *is_drag |= (*to - *from).length() * self.view.scale() >= STILL;
                *now = is_drag
                    .then(|| self.made_between(*page, *from, *to, held))
                    .flatten()
                    .map(Arc::new);
            }
            Action::Draw(drawing) => {
                self.draw_to(drawing, pointer.at);
                drawing.update();
            }
        }
    }

    // ----------------------------------------------------------- what was already on the page

    /// The image in hand is another one from now on, also when it is let go.
    pub(super) fn replace_in_hand(&mut self, id: PieceId, image: ImageRef, pixels: (u32, u32)) {
        let Some(piece) = self.piece(id).cloned() else {
            return;
        };
        let new = |to: &mut To| {
            if let To::Picture(change) = to
                && let Some(new) = piece.new_picture(Some(change), image, pixels)
            {
                *change = new;
            }
        };
        if let Some(to) = self.hand_mut(id).and_then(|hand| hand.to.as_mut()) {
            new(to);
        }
        if let Action::Piece(held) = &mut self.action
            && held.piece == id
        {
            new(&mut held.start);
            if let Some(spot) = piece.spot(Some(&held.start), None) {
                held.spot = spot;
            }
        }
    }

    fn start_drag_of_piece(&mut self, id: PieceId, handle: Option<Handle>, from: Point) -> Action {
        // A piece that cannot be moved is only selected.
        let can_go = handle.is_some() || self.may(pdfapp_page::Action::Move);
        let found = self.piece(id).filter(|_| can_go);
        let found = found.and_then(|piece| Some((self.spot_now(piece)?, self.to_now(piece)?)));
        let Some((spot, start)) = found else {
            self.tell_refusal(id, pdfapp_page::Action::Move);
            return Action::None;
        };
        let handles = piece_handles(&spot, self.reach());
        let place = handles
            .into_iter()
            .find_map(|(other, place)| (Some(other) == handle).then_some(place));
        let others = self.state.on(id.page).iter().map(|object| object.bounds());
        let held = Held {
            piece: id,
            handle,
            from,
            grip: place.map_or(Point::default(), |place| place - from),
            others: others.collect(),
            start,
            spot,
            guides: Vec::new(),
        };
        self.take_in_hand(id, Phase::Moving);
        Action::Piece(Box::new(held))
    }

    fn follow_piece(&mut self, drag: &mut Held, pointer: Pointer) {
        let (page, held) = (drag.piece.page, pointer.held);
        let at = self.view.to_page(page, pointer.at);
        let near = ALIGNED / self.view.scale();
        let bounds = Rect::around(drag.spot.quad.0).unwrap_or_default();
        let size = self.page_size(page);
        // What is already out of the page is not pulled in.
        let mut to = nearest_in(self.sheet_of(page).and(bounds), at + drag.grip);
        drag.guides.clear();
        let mut now = drag.start.clone();
        match (drag.handle, &mut now) {
            (None, _) => {
                let wanted = at - drag.from;
                let (by, guides) = moved_by(wanted, held, bounds, size, &drag.others, near);
                drag.guides = guides;
                let piece = self.piece(drag.piece);
                let Some(moved) = piece.and_then(|piece| piece.moved(Some(&drag.start), by)) else {
                    return;
                };
                now = moved;
            }
            (Some(Handle::Rotate), To::Picture(change)) => {
                change.placement = rotate(&change.placement, at, turning(held));
            }
            (Some(handle), To::Picture(change)) => {
                let keeps = !held.shift;
                if !held.primary && !keeps && change.placement.angle == 0.0 {
                    let point = Rect::new(to.x, to.y, to.x, to.y);
                    let aligned = align(point, size, &drag.others, near);
                    to = to + aligned.by;
                    drag.guides = along_handle(handle, aligned.guides);
                }
                change.placement = resize_picture(&change.placement, handle, to, keeps);
            }
            (Some(_), To::Line(change)) => change.scale = scale_line(&drag.spot, to),
            (Some(_), To::Gone) => return,
        }
        if let Some(hand) = self.hand_mut(drag.piece) {
            hand.to = Some(now);
        }
    }

    fn end_drag_of_piece(&mut self, drag: &Held) {
        let to = self.hand_mut(drag.piece).and_then(|hand| hand.to.take());
        self.let_go_of_piece(drag.piece);
        let name = match drag.handle {
            None => "app.editor.did.move",
            Some(Handle::Rotate) => "app.editor.did.turn",
            Some(_) => "app.editor.did.resize",
        };
        if let Some(to) = to
            && self.change_piece(drag.piece, name, Merge::Never, to)
        {
            self.say_place();
        }
    }

    fn clicked(&mut self, on: On, pointer: Pointer) {
        let On::Object {
            id,
            was_only,
            leaves,
            under,
        } = on
        else {
            return;
        };
        if let Some(over) = under {
            self.select(self.state.page, vec![over]);
            self.say_selected();
        } else if leaves {
            let mut rest = self.state.selected.clone();
            rest.retain(|other| *other != id);
            self.select(self.state.page, rest);
            self.say_selected();
        } else if was_only && self.text_of(Hit::Object(id)).is_some() {
            // The second click on a text: to write in it.
            self.write_in(id, Some(pointer));
        } else if !pointer.held.shift && !pointer.held.primary {
            self.select(self.state.page, vec![id]);
        }
    }

    fn end_move(&mut self, start: &[Arc<Object>], by: Point) {
        let moved = move_objects(&owned(start), by);
        self.place("app.editor.did.move", Merge::Never, moved);
    }

    /// The objects moved, if they need it, so that a part of each can be taken again.
    pub(super) fn kept_on_page(&self, page: PageKey, objects: Vec<Object>) -> Vec<Object> {
        let size = self.page_size(page);
        let whole = Rect::new(0.0, 0.0, size.width, size.height);
        let is_inside = |object: &Object| whole.and(object.bounds()) == whole;
        if objects.iter().all(is_inside) {
            return objects;
        }
        let by = keep_on_page(&objects, size, KEPT_ON_PAGE, fonts());
        move_objects(&objects, by)
    }

    /// Puts changed objects in the places of those with their numbers, with a part of each still on
    /// the page.
    pub(super) fn replace(&mut self, name: &'static str, merge: Merge, now: Vec<Object>) -> bool {
        // Another colour moves nothing.
        let stays = |object: &Object| {
            let before = self.state.find(object.id);
            before.is_some_and(|before| before.placement == object.placement)
        };
        let now = match now.iter().all(stays) {
            true => now,
            false => self.kept_on_page(self.state.page, now),
        };
        self.commit(name, merge, |state| state.replace(now))
    }

    /// The same for a movement, a new size or a turn, which is said.
    pub(super) fn place(&mut self, name: &'static str, merge: Merge, now: Vec<Object>) {
        if self.replace(name, merge, now) {
            self.say_place();
        }
    }

    // --------------------------------------------------------------------------- making things

    /// What a drag between two points makes with the tool of now.
    fn made_between(
        &self,
        page: PageKey,
        from: Point,
        to: Point,
        held: Modifiers,
    ) -> Option<Object> {
        if self.tool == Tool::Highlight {
            return self.highlight_between(page, from, to, self.reach());
        }
        let kind = match self.tool {
            Tool::Rectangle => ShapeKind::Rectangle,
            Tool::Ellipse => ShapeKind::Ellipse,
            Tool::Line => ShapeKind::Line,
            Tool::Arrow => ShapeKind::Arrow,
            _ => return None,
        };
        let along = to - from;
        let placement = if kind.is_line() {
            let placement = Placement::between(from, to);
            if held.shift {
                // By steps, as when its end is dragged later.
                let start = Placement::between(from, from + Point::new(1.0, 0.0));
                let line = self.shape(page, kind, start);
                resize(&line, Handle::End, to, true)
            } else {
                placement
            }
        } else {
            let to = if held.shift {
                let side = along.x.abs().max(along.y.abs());
                from + Point::new(side.copysign(along.x), side.copysign(along.y))
            } else {
                to
            };
            Placement::new(Rect::around([from, to])?)
        };
        Some(self.shape(page, kind, placement)).filter(|object| object.validate().is_ok())
    }

    fn shape(&self, page: PageKey, kind: ShapeKind, placement: Placement) -> Object {
        self.styles.shape(
            kind,
            Object {
                id: UNBORN,
                page,
                placement,
                opacity: 1.0,
                content: pdfapp_page::Content::Shape(Shape {
                    kind,
                    stroke: None,
                    fill: None,
                }),
            },
        )
    }

    /// Over the lines of the page when it starts on them, or else a rectangle: also while the words
    /// are not known yet.
    fn highlight_between(
        &self,
        page: PageKey,
        from: Point,
        to: Point,
        reach: f64,
    ) -> Option<Object> {
        let text = self.known.texts.get(page.0);
        let on_text = text.filter(|text| lines::starts_on_text(text, from, reach));
        match on_text {
            Some(text) => self.highlight(page, &lines::between(text, from, to)),
            None => self.highlight(page, &[self.band(page, from, to).into()]),
        }
    }

    pub(super) fn highlight(&self, page: PageKey, places: &[Quad]) -> Option<Object> {
        let mut made = Object::highlight(UNBORN, page, places, self.styles.highlight).ok()?;
        made.opacity = self.styles.highlight_opacity;
        Some(made)
    }

    /// What is between two points, as it was drawn. Only a stroke that is nearly straight, which
    /// would leave nothing to see, becomes as high as a line of text.
    fn band(&self, page: PageKey, from: Point, to: Point) -> Rect {
        let size = self.page_size(page);
        let along = |one: f64, other: f64, whole: f64| {
            let (start, end) = (one.min(other), one.max(other));
            if end - start >= STRAIGHT {
                return (start, end);
            }
            let high = BAND.min(whole);
            // On the page, when it is at its edge.
            let start = (f64::midpoint(start, end) - high / 2.0).clamp(0.0, whole - high);
            (start, start + high)
        };
        let (left, right) = along(from.x, to.x, size.width);
        let (top, bottom) = along(from.y, to.y, size.height);
        Rect::new(left, top, right, bottom)
    }

    /// It has waited long enough for its words, and stays as it is seen: nothing on a page changes by
    /// itself when the person is already doing something else.
    pub(crate) fn let_go(&mut self, number: u64) {
        self.waiting_for_words.retain(|one| one.number != number);
    }

    /// The same for those that the person has touched, before anything is made of what is seen: a
    /// drag, a copy, another colour. To touch something is to select it first, or to take it away
    /// and bring it back.
    pub(super) fn let_go_of_touched(&mut self) {
        let state = &self.state;
        self.waiting_for_words.retain(|one| {
            let there = state.on(one.made.page).iter();
            let mut same = there.filter(|object| object.id == one.made.id);
            same.any(|object| *object == one.made) && !state.is_selected(one.made.id)
        });
    }

    /// The words of a page have come: the highlights made before them follow them now, as if they
    /// had been there. It is not another thing done, so it is in no step of its own, and undo and
    /// redo find them as they are now.
    pub(super) fn follow_words(&mut self, page: PageKey) {
        let waiting = std::mem::take(&mut self.waiting_for_words);
        let (here, others) = waiting.into_iter().partition(|one| one.made.page == page);
        self.waiting_for_words = others;
        for one in here {
            if let Some(now) = self.highlight_between(page, one.from, one.to, one.reach) {
                self.shape_again(&one.made, &now);
            }
        }
    }

    /// Gives a highlight that nobody has touched another shape, in all the steps that have it.
    fn shape_again(&mut self, before: &Object, now: &Object) {
        // Of the colour that it had, and not that of the next ones.
        let mut changed = before.clone();
        changed.placement = now.placement;
        if let (Content::Highlight(old), Content::Highlight(new)) =
            (&mut changed.content, &now.content)
        {
            old.quads.clone_from(&new.quads);
        }
        let change = |object: &Object| (object == before).then(|| changed.clone());
        let mut again = Again::default();
        let mut is_changed = self
            .state
            .change_everywhere(before.page, &change, &mut again);
        for state in self.history.states_mut() {
            is_changed |= state.change_everywhere(before.page, &change, &mut again);
        }
        if is_changed {
            self.look_after();
            self.tell_covered();
        }
    }

    fn create(
        &mut self,
        page: PageKey,
        from: Point,
        to: Point,
        is_drag: bool,
        now: Option<Arc<Object>>,
    ) {
        if self.tool == Tool::Text {
            let width = is_drag.then_some((to.x - from.x).abs());
            let start = if is_drag {
                Point::new(from.x.min(to.x), from.y.min(to.y))
            } else {
                // The first line has the pointer in its middle.
                from - Point::new(0.0, self.styles.text.size * 0.575)
            };
            return self.write_new(page, start, width);
        }
        let made = match now {
            Some(made) => Some((*made).clone()),
            None if is_drag => None,
            None => self.made_at(page, from),
        };
        let Some(made) = made else { return };
        let is_early = self.tool == Tool::Highlight && self.known.texts.get(page.0).is_none();
        let count = self.state.on(page).len();
        self.add_made(page, made);
        if let Some(made) = self.state.on(page).get(count).filter(|_| is_early) {
            self.early += 1;
            self.orders.push_back(Work::LetGo(self.early, PATIENCE));
            self.waiting_for_words.push(Early {
                number: self.early,
                made: made.clone(),
                from,
                to,
                reach: self.reach(),
            });
        }
    }

    /// As large as is usual, for who only clicks and for the keyboard.
    pub(super) fn made_at(&self, page: PageKey, at: Point) -> Option<Object> {
        let page_size = self.page_size(page);
        let part = |usual: f64, of: f64| usual.min(of * 0.8);
        let size = Size::new(part(120.0, page_size.width), part(80.0, page_size.height));
        let half = Point::new(size.width / 2.0, 0.0);
        let kind = match self.tool {
            Tool::Rectangle => ShapeKind::Rectangle,
            Tool::Ellipse => ShapeKind::Ellipse,
            Tool::Line => ShapeKind::Line,
            Tool::Arrow => ShapeKind::Arrow,
            _ => return None,
        };
        let placement = if kind.is_line() {
            Placement::between(at - half, at + half)
        } else {
            centered(at, size)
        };
        Some(self.shape(page, kind, placement))
    }

    pub(super) fn add_made(&mut self, page: PageKey, made: Object) {
        if self.put("app.editor.did.add", page, vec![made]) {
            self.say_added();
        }
        if self.tool.stays() {
            self.deselect();
        }
        self.tool_is_done();
    }

    fn draw_to(&self, drawing: &mut Drawing, at: Point) {
        // A line can leave its page, and is cut by it: far from there it would only be larger.
        let around = self.sheet_of(drawing.page).grown(drawing.width() + EDGE);
        drawing.push(nearest_in(around, self.view.to_page(drawing.page, at)));
    }

    fn end_line(&mut self, drawing: &Drawing) {
        let Some(drawn) = drawing.object() else {
            return;
        };
        // Where it was drawn, also when little of it is on the page: the pen went down there.
        if self.put_as("app.editor.did.add", drawing.page, vec![drawn], true, false) {
            self.say_added();
        }
        self.deselect();
    }
}

fn nearest_in(place: Rect, at: Point) -> Point {
    let x = at.x.clamp(place.left, place.right);
    Point::new(x, at.y.clamp(place.top, place.bottom))
}

/// Whether the sides change together when a corner is dragged, without Shift.
fn keeps_shape(object: &Object) -> bool {
    matches!(object.content, Content::Image(_) | Content::Signature(_))
}

/// The guides across what the handle changes.
fn along_handle(handle: Handle, mut guides: Vec<Guide>) -> Vec<Guide> {
    guides.retain(|guide| {
        let is_vertical = guide.from.x == guide.to.x;
        match handle {
            Handle::Left | Handle::Right => is_vertical,
            Handle::Top | Handle::Bottom => !is_vertical,
            _ => true,
        }
    });
    guides
}

/// The arrows of a handle of something that is turned.
fn cursor_of(handle: Handle, turned: f64) -> Cursor {
    let angle = match handle {
        Handle::Rotate => return Cursor::Rotate,
        Handle::Start | Handle::End => return Cursor::Move,
        Handle::Left | Handle::Right => 0.0,
        Handle::Top | Handle::Bottom => 90.0,
        Handle::TopLeft | Handle::BottomRight => 45.0,
        Handle::TopRight | Handle::BottomLeft => 135.0,
    };
    Cursor::Resize((angle + turned).rem_euclid(180.0))
}

/// How much a box is moved when the pointer has gone so far: aligned with what is near, and with a part of
/// it still on the page.
fn moved_by(
    mut wanted: Point,
    held: Modifiers,
    bounds: Rect,
    page: Size,
    others: &[Rect],
    near: f64,
) -> (Point, Vec<Guide>) {
    if held.shift {
        // Along one side of the page only.
        if wanted.x.abs() > wanted.y.abs() {
            wanted.y = 0.0;
        } else {
            wanted.x = 0.0;
        }
    }
    let mut guides = Vec::new();
    if !held.primary {
        let aligned = align(bounds.moved(wanted), page, others, near);
        let free = |along: f64, by: f64| if held.shift && along == 0.0 { 0.0 } else { by };
        wanted = Point::new(
            wanted.x + free(wanted.x, aligned.by.x),
            wanted.y + free(wanted.y, aligned.by.y),
        );
        guides = aligned.guides;
    }
    let by = wanted + back_on_page(bounds.moved(wanted), page);
    if by != wanted {
        guides.clear();
    }
    (by, guides)
}

fn turning(held: Modifiers) -> Turning {
    match held {
        Modifiers { shift: true, .. } => Turning::Steps,
        Modifiers { primary: true, .. } => Turning::Free,
        _ => Turning::Pulled,
    }
}

/// How much to move a box so that a part of it is on the page.
fn back_on_page(bounds: Rect, page: Size) -> Point {
    let along = |start: f64, end: f64, page: f64| {
        let kept = KEPT_ON_PAGE.min(end - start).min(page / 2.0);
        if end < kept {
            kept - end
        } else if start > page - kept {
            page - kept - start
        } else {
            0.0
        }
    };
    Point::new(
        along(bounds.left, bounds.right, page.width),
        along(bounds.top, bounds.bottom, page.height),
    )
}

pub(super) fn owned(objects: &[Arc<Object>]) -> Vec<Object> {
    objects.iter().map(|object| (**object).clone()).collect()
}

fn shared(objects: Vec<Object>) -> Vec<Arc<Object>> {
    objects.into_iter().map(Arc::new).collect()
}
