//! What a person has in hand of the original page: a line or an image that is being moved, made larger or
//! turned.
//!
//! The page is a picture made by the engine, which takes a moment. So from the press on the page without
//! the piece is asked for, and the piece follows the hand as a [`Look`] of its own. When the hand stops the
//! page is asked for with the piece in its new place, and only when that has come the look goes away, in
//! the same frame. At every moment the piece is seen once: in the page, or as a look. Only while the page
//! without it has not come yet it is seen in its old place too, and one that cannot be drawn alone is seen
//! only there: the page is not shown without it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::Bitmap;
use pdfapp_page::{
    Action, Draw, Letters, LineChange, PageKey, PictureChange, Piece, PieceId, PieceKind, Point,
    Rect, Spot, To,
};

use super::existing::number_of;
use super::figures::{Outcome, Sharp, Wish};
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

/// Something to draw a piece in hand with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    Yes,
    /// The engine has not said yet.
    NotYet,
    Never,
}

/// The last look made of a piece: while it is only moved it is the same.
#[derive(Default)]
pub(super) struct LastLooks(RefCell<HashMap<PieceId, LastLook>>);

struct LastLook {
    /// Which figure it was made with.
    figure: u64,
    /// How the piece is, without where.
    to: To,
    look: Arc<Look>,
}

/// The longest side of the picture of a piece, in pixels.
const LONGEST: f64 = 2048.0;
/// When more than these are in hand at once, on a page that cannot be drawn, their pictures are smaller.
const MANY: usize = 8;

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
        self.to_settled(piece)
    }

    /// How the state says that it is.
    pub(super) fn to_settled(&self, piece: &Piece) -> Option<To> {
        match self.good_edit(piece.id) {
            Some(edited) => Some(edited.change.to.clone()),
            None => unchanged(piece),
        }
    }

    /// The width of a line with a new text, when it is so many times larger.
    pub(super) fn width_now(&self, piece: &Piece, to: &To) -> Option<f64> {
        let edited = self.good_edit(piece.id)?;
        match (&edited.change.to, to) {
            (To::Line(before), To::Line(now)) => Some(edited.width? / before.scale * now.scale),
            _ => None,
        }
    }

    /// The person takes a piece, also one that was lost before.
    pub(super) fn press_piece(&mut self, piece: PieceId) {
        self.figures.taken_again(piece);
        self.take_in_hand(piece, Phase::Pressed);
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
        self.ask_figures();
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
        self.waits += 1;
        let wait = self.waits;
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

    /// The changes with which a page is to be seen: without what is in hand, if there is something to draw
    /// that with.
    pub(super) fn edits_to_see(&self, page: PageKey) -> Edits {
        let is_drawn = |hand: &Hand| self.is_drawn_alone(hand.piece) == Drawn::Yes;
        self.edits_without(page, |hand| hand.is_out() && is_drawn(hand))
    }

    /// Those with which it will be seen as soon as what is pressed moves, and what is not there yet has come.
    pub(super) fn edits_ahead(&self, page: PageKey) -> Option<Edits> {
        let drawn = |hand: &Hand| self.is_drawn_alone(hand.piece);
        let is_soon = |hand: &Hand| match hand.phase {
            Phase::Pressed => drawn(hand) != Drawn::Never,
            _ => hand.is_out() && drawn(hand) == Drawn::NotYet,
        };
        let is_out = |hand: &Hand| hand.is_out() && drawn(hand) == Drawn::Yes;
        let mut here = self.hands.iter().filter(|hand| hand.piece.page == page);
        here.any(is_soon)
            .then(|| self.edits_without(page, |hand| is_out(hand) || is_soon(hand)))
    }

    fn edits_without(&self, page: PageKey, is_out: impl Fn(&Hand) -> bool) -> Edits {
        let mut edits = self.edits_to_try(page);
        let out = self.hands.iter().filter(|hand| hand.piece.page == page);
        for hand in out.filter(|hand| is_out(hand)) {
            let piece = self.piece(hand.piece);
            // One that cannot be deleted cannot be taken away either: it stays under its look.
            let piece = piece.filter(|piece| piece.may(Action::Delete));
            let gone = piece.and_then(|piece| {
                let change = pdfapp_page::Change::new(piece, To::Gone);
                let gone = Edited::new(piece, change, None)?;
                // The engine may not make the page without it.
                self.can_try(&edits, &gone).then_some(gone)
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

    fn is_drawn_alone(&self, piece: PieceId) -> Drawn {
        let now = self.piece(piece).and_then(|piece| self.to_now(piece));
        // What is being written is painted with its caret.
        let is_written = self.is_writing_in(piece) || now == Some(To::Gone);
        if is_written || self.look_in_hand(piece).is_some() {
            Drawn::Yes
        } else if self.figures.is_waiting(piece) {
            Drawn::NotYet
        } else {
            Drawn::Never
        }
    }

    /// Those that the page shows where they are need no look any more.
    pub(super) fn put_down_what_is_seen(&mut self) {
        let mut hands = std::mem::take(&mut self.hands);
        hands.retain(|hand| hand.phase != Phase::Settling || !self.is_seen_in_page(hand.piece));
        self.hands = hands;
        self.ask_figures();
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
        for hand in hands {
            // What is being written is painted with its caret.
            if self.is_seen_in_page(hand.piece) || self.is_writing_in(hand.piece) {
                continue;
            }
            let Some((look, by)) = self.look_in_hand(hand.piece) else {
                continue;
            };
            marks.push(Mark::Object {
                id: number_of(hand.piece),
                look,
                by,
            });
        }
    }

    fn look_in_hand(&self, id: PieceId) -> Option<(Arc<Look>, Point)> {
        let piece = self.piece(id)?;
        let (to, by) = apart(&self.to_now(piece)?);
        let made = self.figures.version(id);
        let mut looks = self.last_looks.0.borrow_mut();
        if let Some(last) = looks.get(&id)
            && last.figure == made
            && last.to == to
        {
            return Some((last.look.clone(), by));
        }
        let (letters, alone) = (self.figures.letters(id), self.figures.alone(id));
        let has_new_text = matches!(&to, To::Line(change) if change.text.is_some());
        let letters = letters.filter(|letters| has_new_text || letters.has_outlines());
        let draws = match (&to, letters, alone) {
            (To::Picture(change), ..) if change.image.is_some() => change.draw(),
            (To::Line(change), Some(letters), _) => letters.draw(piece, change, fonts()),
            // A picture shows the text that it had.
            _ if has_new_text => return None,
            (_, _, Some(alone)) => vec![Draw::Image {
                image: alone.number,
                to_page: piece.bitmap_to_page(&to, alone.place)?,
                opacity: 1.0,
            }],
            _ => return None,
        };
        let look = Look::new(draws, fonts());
        let last = LastLook {
            figure: made,
            to,
            look: look.clone(),
        };
        looks.insert(id, last);
        Some((look, by))
    }

    // ------------------------------------------------------------------------------- the figures

    /// How sharp the picture of a piece is to be at this zoom.
    fn sharp_for(&self, place: Rect) -> Sharp {
        let size = place.size();
        let sharp = self.view.scale() * self.view.screen().pixels;
        let share = MANY as f64 / self.hands.len().max(MANY) as f64;
        Sharp::new(sharp.min(LONGEST * share.sqrt() / size.width.max(size.height)))
    }

    /// What is still to be known to draw a piece alone.
    fn wish_for(&self, id: PieceId) -> Option<Wish> {
        let piece = self.piece(id)?;
        if piece.line().is_some() {
            if !self.figures.has_answered(id, Wish::Letters) {
                return Some(Wish::Letters);
            }
            let letters = self.figures.letters(id);
            if letters.is_some_and(|letters| letters.has_outlines()) {
                return None;
            }
        }
        Some(Wish::Picture(self.sharp_for(piece.drawn_place()?)))
    }

    /// Asks for what is needed to draw what is in hand, and gives up what is not needed any more.
    fn ask_figures(&mut self) {
        let hands: Vec<PieceId> = self.hands.iter().map(|hand| hand.piece).collect();
        let left: Vec<PieceId> = self.lines_left_early().collect();
        self.figures
            .keep(|piece| hands.contains(&piece) || left.contains(&piece));
        let mut looks = self.last_looks.0.borrow_mut();
        looks.retain(|piece, _| hands.contains(piece));
        drop(looks);
        let of_left = left.into_iter().map(|id| (id, Some(Wish::Letters)));
        let of_hands = hands.into_iter().map(|id| (id, self.wish_for(id)));
        let wishes: Vec<(PieceId, Option<Wish>)> = of_hands.chain(of_left).collect();
        for (id, wish) in wishes {
            let Some(wish) = wish else {
                continue;
            };
            if let Some(query) = self.figures.ask(id, wish) {
                self.orders.push_back(Work::Figure(id, wish, query));
            }
        }
    }

    pub(crate) fn letters_found(&mut self, id: PieceId, letters: Option<Result<Letters, Lost>>) {
        let outcome = Outcome::of(&letters);
        if self.figures.is_answered(id, Wish::Letters, outcome) {
            if let Some(Ok(letters)) = letters
                && self.is_of(id, &letters)
            {
                self.figures.put_letters(id, letters);
            } else if outcome == Outcome::Died && self.tries_again_for_text(id) {
                self.figures.taken_again(id);
            }
        }
        self.figure_has_come();
        self.write_if_waiting(id);
    }

    pub(super) fn letters(&self, id: PieceId) -> Option<&Arc<Letters>> {
        self.figures.letters(id)
    }

    /// The engine cannot say how this line is written.
    pub(super) fn has_no_letters(&self, id: PieceId) -> bool {
        self.figures.has_answered(id, Wish::Letters) && self.letters(id).is_none()
    }

    fn is_of(&self, id: PieceId, letters: &Letters) -> bool {
        let line = self.piece(id).and_then(Piece::line);
        line.is_some_and(|line| line.text == letters.text())
    }

    pub(crate) fn picture_found(
        &mut self,
        id: PieceId,
        sharp: Sharp,
        picture: Option<Result<Bitmap, Lost>>,
    ) {
        let place = self.piece(id).and_then(Piece::drawn_place);
        let wish = Wish::Picture(sharp);
        let outcome = Outcome::of(&picture);
        if self.figures.is_answered(id, wish, outcome)
            && let (Some(Ok(bitmap)), Some(place)) = (picture, place)
        {
            let picture = Picture::new(bitmap);
            self.figures.put_picture(id, picture, place, sharp);
        }
        self.figure_has_come();
    }

    /// The page can be seen without the piece now, or never will be.
    fn figure_has_come(&mut self) {
        self.ask_figures();
        self.plan_again();
        self.changed();
    }

    /// Where the one selected is now.
    pub(super) fn spot_now(&self, piece: &Piece) -> Option<Spot> {
        let to = self.to_now(piece)?;
        piece.spot(Some(&to), self.width_now(piece, &to))
    }
}
