//! What a person has in hand of the original page: a line or an image that is being moved, made larger or
//! turned.
//!
//! The page is a picture made by the engine, which takes a moment. So from the press on the page without
//! the piece is asked for, and the piece follows the hand as a [`Look`] of its own. When the hand stops the
//! page is asked for with the piece in its new place, and only when that has come the look goes away, in
//! the same frame. At every moment the piece is seen once: in the page, or as a look. Only while the page
//! without it has not come yet it is seen in its old place too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{Bitmap, Query};
use pdfapp_page::{
    Action, Draw, ImageRef, Letters, LineChange, ObjectId, PageKey, PictureChange, Piece, PieceId,
    PieceKind, Point, Rect, Spot, To,
};

use super::acting::UNBORN;
use super::frame::Mark;
use super::looks::Look;
use super::sets::{Edited, Edits};
use super::tiles::Picture;
use super::work::{Lost, Work};
use super::{Editor, fonts};

pub(super) struct Hand {
    pub piece: PieceId,
    pub phase: Phase,
    /// How it is while it is dragged. `None` when it is as the state says.
    pub to: Option<To>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// It may be only a click, or a line being written in where nothing is different yet: the page is seen
    /// as it is, and is drawn without it meanwhile.
    Pressed,
    Moving,
    /// It is changed with the keys or with a control, and may be changed again at once: until this wait
    /// ends.
    Restless(u64),
    /// It is where it goes, and the page is on its way.
    Settling,
}

impl Hand {
    /// The page is to be seen without it.
    fn is_out(&self) -> bool {
        matches!(self.phase, Phase::Moving | Phase::Restless(_))
    }
}

/// How long after the last key the page is drawn.
const RESTLESS: Duration = Duration::from_millis(150);

/// What the engine gives to draw a piece alone.
enum Figure {
    Waiting(Query),
    /// Its letters have outlines.
    Letters,
    Picture {
        number: ImageRef,
        picture: Arc<Picture>,
        /// The part of the original page that it shows.
        place: Rect,
        /// Pixels in a point.
        scale: f64,
    },
    Lost,
}

/// Those of the last pieces taken.
#[derive(Default)]
pub(super) struct Figures {
    of: HashMap<PieceId, (u64, Figure)>,
    /// Of the lines among them, also when they have no outlines.
    letters: HashMap<PieceId, Arc<Letters>>,
    used: u64,
    numbers: u32,
    /// Counts the waits of [`Phase::Restless`].
    waits: u64,
    /// The last look made: while a piece is only moved it is the same.
    look: RefCell<Option<LastLook>>,
}

struct LastLook {
    piece: PieceId,
    /// Which figure it was made with.
    figure: u64,
    /// How the piece is, without where.
    to: To,
    look: Arc<Look>,
}

/// The images of a document are numbered from 0, and these from the last number down.
const FIRST_NUMBER: u32 = u32::MAX / 2;
const MOST_FIGURES: usize = 8;
/// The longest side of the picture of a piece, in pixels.
const LONGEST: f64 = 2048.0;

impl Figures {
    pub fn picture(&self, image: ImageRef) -> Option<&Arc<Picture>> {
        self.of.values().find_map(|(_, figure)| match figure {
            Figure::Picture {
                number, picture, ..
            } if *number == image => Some(picture),
            _ => None,
        })
    }

    pub fn clear(&mut self) {
        for (_, figure) in self.of.values() {
            if let Figure::Waiting(query) = figure {
                query.cancel();
            }
        }
        // The numbers go on: an app keeps what it made of a picture by its number.
        *self = Figures {
            used: self.used,
            numbers: self.numbers,
            waits: self.waits,
            ..Figures::default()
        };
    }

    fn put(&mut self, piece: PieceId, figure: Figure) {
        self.used += 1;
        self.of.insert(piece, (self.used, figure));
        if self.of.len() > MOST_FIGURES {
            let oldest = self.of.iter().min_by_key(|(_, (used, _))| *used);
            if let Some((&oldest, _)) = oldest {
                self.of.remove(&oldest);
                self.letters.remove(&oldest);
            }
        }
    }
}

/// How a piece is when nothing is changed of it.
pub(super) fn unchanged(piece: &Piece) -> Option<To> {
    Some(match piece.kind {
        PieceKind::Line(_) => To::Line(LineChange::default()),
        PieceKind::Picture(_) => To::Picture(PictureChange {
            placement: piece.placement()?,
            image: None,
        }),
    })
}

/// The same with its place taken away, and that place.
fn apart(to: &To) -> (To, Point) {
    let mut there = to.clone();
    let by = match &mut there {
        To::Gone => Point::default(),
        To::Line(change) => std::mem::take(&mut change.moved),
        To::Picture(change) => std::mem::take(&mut change.placement.center),
    };
    (there, by)
}

impl Editor {
    /// How a piece is now, also in the middle of a drag.
    pub(super) fn to_now(&self, piece: &Piece) -> Option<To> {
        let hand = self.hands.iter().find(|hand| hand.piece == piece.id);
        if let Some(to) = hand.and_then(|hand| hand.to.clone()) {
            return Some(to);
        }
        let edits = self.state.edits_on(piece.id.page);
        match edits.get(&piece.id) {
            Some(edited) => Some(edited.change.to.clone()),
            None => unchanged(piece),
        }
    }

    /// The width of a line with a new text, when it is so many times larger.
    pub(super) fn width_now(&self, piece: &Piece, to: &To) -> Option<f64> {
        let edits = self.state.edits_on(piece.id.page);
        let edited = edits.get(&piece.id)?;
        match (&edited.change.to, to) {
            (To::Line(before), To::Line(now)) => Some(edited.width? / before.scale * now.scale),
            _ => None,
        }
    }

    /// The person has taken a piece, or changes it.
    pub(super) fn take_in_hand(&mut self, piece: PieceId, phase: Phase) {
        match self.hands.iter_mut().find(|hand| hand.piece == piece) {
            Some(hand) => hand.phase = phase,
            None => self.hands.push(Hand {
                piece,
                phase,
                to: None,
            }),
        }
        self.ask_figure(piece);
        self.plan_again();
    }

    pub(super) fn hand_mut(&mut self, piece: PieceId) -> Option<&mut Hand> {
        self.hands.iter_mut().find(|hand| hand.piece == piece)
    }

    /// What was in hand is where the state says.
    pub(super) fn let_go_of_piece(&mut self, piece: PieceId) {
        if let Some(hand) = self.hand_mut(piece) {
            hand.phase = Phase::Settling;
            hand.to = None;
        }
        self.plan_again();
    }

    /// It was changed with a key, and may be changed again at once.
    pub(super) fn is_restless(&mut self, piece: PieceId) {
        self.figures.waits += 1;
        let wait = self.figures.waits;
        self.take_in_hand(piece, Phase::Restless(wait));
        self.orders.push_back(Work::Rested(wait, RESTLESS));
    }

    pub(crate) fn hand_rested(&mut self, number: u64) {
        let restless = self.hands.iter_mut();
        for hand in restless.filter(|hand| hand.phase == Phase::Restless(number)) {
            hand.phase = Phase::Settling;
        }
        self.plan_again();
    }

    /// The changes with which a page is to be seen: without what is in hand.
    pub(super) fn edits_to_see(&self, page: PageKey) -> Edits {
        self.edits_without(page, Hand::is_out)
    }

    /// Those with which it will be seen as soon as what is pressed moves.
    pub(super) fn edits_ahead(&self, page: PageKey) -> Option<Edits> {
        let is_pressed = |hand: &Hand| hand.phase == Phase::Pressed;
        let mut here = self.hands.iter().filter(|hand| hand.piece.page == page);
        here.any(is_pressed)
            .then(|| self.edits_without(page, |hand| hand.is_out() || is_pressed(hand)))
    }

    fn edits_without(&self, page: PageKey, is_out: impl Fn(&Hand) -> bool) -> Edits {
        let mut edits = self.state.edits_on(page);
        let out = self.hands.iter().filter(|hand| is_out(hand));
        for hand in out.filter(|hand| hand.piece.page == page) {
            let piece = self.piece(hand.piece);
            // One that cannot be deleted cannot be taken away either: it stays under its look.
            let piece = piece.filter(|piece| piece.may(Action::Delete));
            let gone = piece.and_then(|piece| {
                let change = pdfapp_page::Change::new(piece, To::Gone);
                Edited::new(piece, change, None)
            });
            if let Some(gone) = gone {
                Arc::make_mut(&mut edits).insert(hand.piece, Arc::new(gone));
            }
        }
        edits
    }

    pub(super) fn is_holding_on(&self, page: PageKey) -> bool {
        let mut hands = self.hands.iter();
        hands.any(|hand| hand.piece.page == page && hand.is_out())
    }

    /// Those that the page shows where they are need no look any more.
    pub(super) fn put_down_what_is_seen(&mut self) {
        let mut hands = std::mem::take(&mut self.hands);
        hands.retain(|hand| hand.phase != Phase::Settling || !self.is_seen_in_page(hand.piece));
        self.hands = hands;
    }

    /// Whether the page, as it is shown now, has the piece as it is now.
    pub(super) fn is_seen_in_page(&self, id: PieceId) -> bool {
        let Some(piece) = self.piece(id) else {
            return true;
        };
        let set = self.sets.shown(id.page.0);
        let seen = match self.sets.edit_of(set, id) {
            Some(edited) => Some(edited.change.to.clone()),
            None => unchanged(piece),
        };
        seen == self.to_now(piece)
    }

    /// The page is shown without this piece, or never will be.
    pub(super) fn is_out_of_page(&self, id: PieceId) -> bool {
        let page = id.page.0;
        let edited = self.sets.edit_of(self.sets.shown(page), id);
        edited.is_some_and(|edited| edited.now.is_none()) || self.tiles.has_failed(page)
    }

    /// The pieces that the page does not show as they are now.
    pub(super) fn add_hands(&self, page: PageKey, marks: &mut Vec<Mark>) {
        let hands = self.hands.iter().filter(|hand| hand.piece.page == page);
        for (number, hand) in (1..).zip(hands) {
            // What is being written is painted with its caret.
            if self.is_seen_in_page(hand.piece) || self.is_writing_in(hand.piece) {
                continue;
            }
            let Some((look, by)) = self.look_in_hand(hand.piece) else {
                continue;
            };
            marks.push(Mark::Object {
                id: ObjectId(UNBORN.0 - number),
                look,
                by,
            });
        }
    }

    fn look_in_hand(&self, id: PieceId) -> Option<(Arc<Look>, Point)> {
        let piece = self.piece(id)?;
        let (to, by) = apart(&self.to_now(piece)?);
        let (made, figure) = match self.figures.of.get(&id) {
            Some((made, figure)) => (*made, Some(figure)),
            None => (0, None),
        };
        let mut last = self.figures.look.borrow_mut();
        if let Some(last) = &*last
            && (last.piece, last.figure) == (id, made)
            && last.to == to
        {
            return Some((last.look.clone(), by));
        }
        let draws = match (&to, figure) {
            (To::Picture(change), _) if change.image.is_some() => change.draw(),
            // The picture of a line shows the text that it had.
            (To::Line(change), figure)
                if change.text.is_some() || matches!(figure, Some(Figure::Letters)) =>
            {
                self.letters(id)?.draw(piece, change, fonts())
            }
            (_, Some(Figure::Picture { number, place, .. })) => vec![Draw::Image {
                image: *number,
                to_page: piece.bitmap_to_page(&to, *place)?,
                opacity: 1.0,
            }],
            _ => return None,
        };
        let look = Look::new(draws, fonts());
        *last = Some(LastLook {
            piece: id,
            figure: made,
            to,
            look: look.clone(),
        });
        Some((look, by))
    }

    // ------------------------------------------------------------------------------- the figures

    /// How sharp the picture of a piece is to be at this zoom.
    fn scale_for(&self, place: Rect) -> f64 {
        let size = place.size();
        let sharp = self.view.scale() * self.view.screen().pixels;
        sharp.min(LONGEST / size.width.max(size.height))
    }

    fn ask_figure(&mut self, id: PieceId) {
        let Some(piece) = self.piece(id) else { return };
        let is_line = piece.line().is_some();
        let Some(place) = piece.drawn_place() else {
            return;
        };
        let scale = self.scale_for(place);
        let is_there = match self.figures.of.get(&id) {
            Some((_, Figure::Waiting(_) | Figure::Letters)) => true,
            Some((_, Figure::Picture { scale: before, .. })) => *before >= scale * 0.99,
            Some((_, Figure::Lost)) | None => false,
        };
        if is_there {
            return;
        }
        // Of the others that are still on their way nothing is needed any more.
        for (_, figure) in self.figures.of.values() {
            if let Figure::Waiting(query) = figure {
                query.cancel();
            }
        }
        if is_line {
            let query = Query::new();
            self.figures.put(id, Figure::Waiting(query.clone()));
            self.orders.push_back(Work::Letters(id, query));
        } else {
            self.ask_picture_of(id);
        }
    }

    fn ask_picture_of(&mut self, id: PieceId) {
        let place = self.piece(id).and_then(Piece::drawn_place);
        let Some(place) = place else { return };
        let scale = self.scale_for(place);
        let query = Query::new();
        if !matches!(self.figures.of.get(&id), Some((_, Figure::Picture { .. }))) {
            // Until a sharper one comes the one there is does.
            self.figures.put(id, Figure::Waiting(query.clone()));
        }
        self.orders.push_back(Work::PictureOf(id, scale, query));
    }

    pub(crate) fn letters_found(&mut self, id: PieceId, letters: Option<Result<Letters, Lost>>) {
        match letters {
            Some(Ok(letters)) if self.is_of(id, &letters) => {
                let has_outlines = letters.has_outlines();
                self.figures.letters.insert(id, Arc::new(letters));
                if has_outlines {
                    self.figures.put(id, Figure::Letters);
                } else {
                    self.ask_picture_of(id);
                }
            }
            Some(_) => {
                self.ask_picture_of(id);
                self.cannot_write_yet(id);
            }
            None => self.forget_waiting(id),
        }
        self.write_if_waiting(id);
        self.changed();
    }

    pub(super) fn letters(&self, id: PieceId) -> Option<&Arc<Letters>> {
        self.figures.letters.get(&id)
    }

    fn is_of(&self, id: PieceId, letters: &Letters) -> bool {
        let line = self.piece(id).and_then(Piece::line);
        line.is_some_and(|line| line.text == letters.text())
    }

    pub(crate) fn picture_found(
        &mut self,
        id: PieceId,
        scale: f64,
        picture: Option<Result<Bitmap, Lost>>,
    ) {
        let place = self.piece(id).and_then(Piece::drawn_place);
        match (picture, place) {
            (Some(Ok(bitmap)), Some(place)) => {
                self.figures.numbers = (self.figures.numbers + 1) % FIRST_NUMBER;
                let number = ImageRef(u32::MAX - self.figures.numbers);
                let picture = Picture::new(bitmap);
                let figure = Figure::Picture {
                    number,
                    picture,
                    place,
                    scale,
                };
                self.figures.put(id, figure);
            }
            (Some(_), _) => {
                if matches!(self.figures.of.get(&id), Some((_, Figure::Waiting(_)))) {
                    self.figures.put(id, Figure::Lost);
                }
            }
            (None, _) => self.forget_waiting(id),
        }
        self.changed();
    }

    /// It was given up: it is asked for again when it is needed.
    fn forget_waiting(&mut self, id: PieceId) {
        if matches!(self.figures.of.get(&id), Some((_, Figure::Waiting(_)))) {
            self.figures.of.remove(&id);
        }
        // Another piece was taken meanwhile, and then this one again.
        let mut hands = self.hands.iter();
        if hands.any(|hand| hand.piece == id && hand.phase != Phase::Settling) {
            self.ask_figure(id);
        }
    }

    /// Where the one selected is now.
    pub(super) fn spot_now(&self, piece: &Piece) -> Option<Spot> {
        let to = self.to_now(piece)?;
        piece.spot(Some(&to), self.width_now(piece, &to))
    }
}
