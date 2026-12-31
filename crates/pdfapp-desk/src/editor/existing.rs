//! What was already on the pages: the lines of text and the images of the document, how a person takes
//! them, and what is changed of them.

use std::sync::Arc;

use pdfapp_page::{
    Action, Change, Handle, MAX_SCALE, MIN_SCALE, Matrix, Object, ObjectId, PageHit, PageKey,
    Piece, PieceId, Pieces, Point, Selected, Size, Spot, To, hit_page, keep_quad_on_page,
};

use super::acting::EarlyClick;
use super::hand::unchanged;
use super::images::Image;
use super::sets::Edited;
use super::writing::other_color;
use super::{Editor, Event, KEPT_ON_PAGE, Merge, fonts};

/// The numbers of the objects that a person adds begin from 1. Those of the pieces of the document have this
/// too, with their page and their place, so that an app needs only one kind of number.
const OF_A_PIECE: u64 = 1 << 63;

/// The number of a piece, for [`Editor::objects`] and [`Editor::selected`].
pub(super) fn number_of(piece: PieceId) -> ObjectId {
    ObjectId(OF_A_PIECE | u64::from(piece.page.0) << 32 | u64::from(piece.index))
}

pub(super) fn piece_with(number: ObjectId) -> Option<PieceId> {
    let ObjectId(number) = number;
    (number & OF_A_PIECE != 0).then_some(PieceId {
        page: PageKey(((number & !OF_A_PIECE) >> 32) as u32),
        index: number as u32,
    })
}

impl Editor {
    /// Those of a page that are still there, in the order in which they are painted. One that is being
    /// written in is there also without a letter.
    pub(super) fn pieces_to_reach(&self, page: PageKey) -> Vec<&Piece> {
        let pieces = self.pieces_on(page).into_iter();
        let pieces = pieces.flat_map(|pieces| &pieces.pieces);
        let is_there = |piece: &&Piece| {
            let to = self.to_now(piece);
            to.is_some_and(|to| to != To::Gone) || self.is_writing_in(piece.id)
        };
        pieces.filter(is_there).collect()
    }

    /// From what was added to what is in the document, or back: where the person was the last time, or else
    /// the first in sight.
    fn other_kind(&self) -> Option<ObjectId> {
        if self.state.piece().is_some() {
            let last = self.last_object.filter(|id| self.state.find(*id).is_some());
            return last.or_else(|| self.first_object());
        }
        let last = self.last_piece.filter(|id| {
            let piece = self.piece(*id);
            let to = piece.and_then(|piece| self.to_now(piece));
            self.view.visible().contains(&id.page.0) && to.is_some_and(|to| to != To::Gone)
        });
        let first = || Some(self.pieces_to_reach(self.view.current_page()).first()?.id);
        last.or_else(first).map(number_of)
    }

    /// Of the page in sight or after it, or else the first of all.
    fn first_object(&self) -> Option<ObjectId> {
        let order = self.reading_order();
        let page = self.view.current_page();
        let is_after = |id: &&ObjectId| {
            let object = self.state.find(**id);
            object.is_some_and(|object| object.page >= page)
        };
        order.iter().find(is_after).or(order.first()).copied()
    }

    pub(super) fn has_other_kind(&self) -> bool {
        self.other_kind().is_some()
    }

    pub(super) fn go_to_other_kind(&mut self) {
        if let Some(id) = self.other_kind() {
            self.focus(id);
            self.say_selected();
        }
    }

    pub(super) fn pieces_on(&self, page: PageKey) -> Option<&Arc<Pieces>> {
        self.known.pieces.get(page.0)
    }

    pub(super) fn piece(&self, id: PieceId) -> Option<&Piece> {
        self.pieces_on(id.page)?.find(id)
    }

    /// Of all the pieces of a page that are still there.
    fn spots(&self, page: PageKey) -> Vec<Spot> {
        let pieces = self.pieces_on(page).into_iter();
        let pieces = pieces.flat_map(|pieces| &pieces.pieces);
        pieces.filter_map(|piece| self.spot_now(piece)).collect()
    }

    /// The one selected, where it is.
    pub(super) fn selected_spot(&self) -> Option<Spot> {
        self.spot_now(self.piece(self.state.piece()?)?)
    }

    /// What of the original page is at a point of it, where there is nothing that was added.
    pub(super) fn piece_at(&self, page: PageKey, at: Point) -> Option<PageHit> {
        let (none, nothing): (&[Object], _) = (&[], Selected::Objects(&[]));
        let spots = self.spots(page);
        hit_page(none, &spots, page, nothing, at, self.reach(), fonts())
    }

    pub(super) fn piece_handle_at(&self, spot: &Spot, at: Point) -> Option<Handle> {
        let (none, spots): (&[Object], _) = (&[], std::slice::from_ref(spot));
        let (page, selected) = (spot.id.page, Selected::Piece(spot.id));
        match hit_page(none, spots, page, selected, at, self.reach(), fonts()) {
            Some(PageHit::Handle(handle)) => Some(handle),
            _ => None,
        }
    }

    pub(super) fn is_on_selected_piece(&self, page: PageKey, at: Point) -> bool {
        let found = self.piece_at(page, at);
        let Some(PageHit::Piece(piece) | PageHit::WholePage(piece)) = found else {
            return false;
        };
        self.state.piece() == Some(piece)
    }

    /// A click where there is nothing that was added. An image as large as the page is taken only with two
    /// clicks, or when it is already selected. Gives what is selected.
    pub(super) fn take_piece(&mut self, click: EarlyClick) -> Option<PieceId> {
        let selected = self.state.piece();
        let piece = match self.piece_at(click.page, click.at)? {
            PageHit::Piece(piece) => piece,
            PageHit::WholePage(piece) if click.clicks >= 2 || selected == Some(piece) => piece,
            _ => return None,
        };
        self.select_piece(piece);
        if selected != Some(piece) {
            self.say_selected();
        }
        Some(piece)
    }

    /// The click is about what the engine will say, if it is not known yet.
    pub(super) fn wait_for_pieces(&mut self, click: EarlyClick, adds: bool) {
        let is_known = self.known.pieces.is_over(click.page.0);
        let is_on_page = {
            let size = self.page_size(click.page);
            (0.0..=size.width).contains(&click.at.x) && (0.0..=size.height).contains(&click.at.y)
        };
        let since = self.moment();
        let waits = !is_known && !adds && is_on_page;
        self.waiting_for_pieces = waits.then_some(EarlyClick { since, ..click });
    }

    pub(super) fn may(&self, action: Action) -> bool {
        let piece = self.state.piece().and_then(|piece| self.piece(piece));
        piece.is_some_and(|piece| piece.may(action))
    }

    /// Changes a piece, in one step of undo. Without a real change there is no step.
    pub(super) fn change_piece(
        &mut self,
        id: PieceId,
        name: &'static str,
        merge: Merge,
        to: To,
    ) -> bool {
        let width = self.piece(id).and_then(|piece| self.width_now(piece, &to));
        self.change_piece_as_wide(id, name, merge, to, width)
    }

    /// The same for a line with another text, which is so wide.
    pub(super) fn change_piece_as_wide(
        &mut self,
        id: PieceId,
        name: &'static str,
        merge: Merge,
        to: To,
        width: Option<f64>,
    ) -> bool {
        let Some(piece) = self.piece(id) else {
            return false;
        };
        let is_as_it_was = unchanged(piece).as_ref() == Some(&to);
        let edited = Edited::new(piece, Change::new(piece, to), width);
        let Some(edited) = edited.filter(|edited| piece.accepts(&edited.change.to)) else {
            return false;
        };
        if self.is_known_refused(id, &edited.change.to) {
            // The person tries again what was refused.
            self.tell(self.text("app.editor.change-refused", &[]));
            self.changed();
            return false;
        }
        let is_gone = edited.now.is_none();
        if !self.has_room_for_edit(&edited) {
            return false;
        }
        self.commit(name, merge, |state| {
            if is_as_it_was {
                state.forget_edit(id);
            } else {
                state.edit(edited);
            }
            if is_gone && state.piece() == Some(id) {
                state.select(id.page, Vec::new());
            }
        })
    }

    /// The same with a key, which may be pressed again at once.
    fn change_with_key(&mut self, id: PieceId, name: &'static str, merge: Merge, to: &To) {
        let size = self.page_size(id.page);
        let on_page = self.piece(id).and_then(|piece| {
            let spot = piece.spot(Some(to), self.width_now(piece, to))?;
            let by = keep_quad_on_page(spot.quad, size, KEPT_ON_PAGE);
            piece.moved(Some(to), by)
        });
        let Some(to) = on_page else { return };
        self.is_restless(id);
        if self.change_piece(id, name, merge, to) {
            self.say_place();
        }
        self.reveal_selected();
    }

    pub(super) fn nudge_piece(&mut self, id: PieceId, by: Point) {
        let piece = self.piece(id);
        let moved = piece.and_then(|piece| piece.moved(Some(&self.to_now(piece)?), by));
        if let Some(to) = moved {
            self.change_with_key(id, "app.editor.did.move", Merge::Nudge, &to);
        }
    }

    /// Wider or higher by so many points: the other side follows, and for a line all its letters.
    pub(super) fn grow_piece(&mut self, id: PieceId, wider: f64, higher: f64) {
        const LEAST: f64 = 1.0;
        let piece = self.piece(id);
        let found = piece.and_then(|piece| Some((self.spot_now(piece)?, self.to_now(piece)?)));
        let Some((spot, mut to)) = found else { return };
        let size = spot.placement.size;
        let (length, by) = if wider == 0.0 {
            (size.height, higher)
        } else {
            (size.width, wider)
        };
        let scale = (length + by).max(LEAST.min(length)) / length;
        match &mut to {
            To::Line(change) => {
                change.scale = (change.scale * scale).clamp(MIN_SCALE, MAX_SCALE);
            }
            To::Picture(change) => {
                // The top left corner stays, as with what was added.
                let placement = &mut change.placement;
                let grown = Size::new(size.width * scale, size.height * scale);
                let half = Point::new(grown.width - size.width, grown.height - size.height) * 0.5;
                placement.center = placement.center + Matrix::rotation(placement.angle).apply(half);
                placement.size = grown;
            }
            To::Gone => return,
        }
        self.change_with_key(id, "app.editor.did.resize", Merge::Grow, &to);
    }

    /// Its size, in points, or its color. One step of undo while it is being chosen.
    pub(super) fn restyle_piece(&mut self, id: PieceId, change: super::Change) {
        let piece = self.piece(id);
        let found = piece.and_then(|piece| Some((piece.line()?.size, self.to_now(piece)?)));
        let Some((size, To::Line(mut line))) = found else {
            return;
        };
        match change {
            super::Change::TextSize(to) if self.may(Action::Restyle) && size > 0.0 => {
                line.scale = (to / size).clamp(MIN_SCALE, MAX_SCALE);
            }
            super::Change::Color(color) if self.may(Action::Recolor) => {
                line.color = other_color(self.piece(id).and_then(Piece::line), color);
            }
            _ => return,
        }
        let merge = Merge::Style(change.kind());
        self.change_with_key(id, "app.editor.did.style", merge, &To::Line(line));
    }

    pub(super) fn turn_piece(&mut self, id: PieceId, degrees: f64) {
        let to = self.piece(id).and_then(|piece| self.to_now(piece));
        if let Some(To::Picture(mut change)) = to {
            let angle = change.placement.angle + degrees;
            change.placement.angle = angle.rem_euclid(360.0) % 360.0;
            self.change_with_key(id, "app.editor.did.turn", Merge::Turn, &To::Picture(change));
        }
    }

    /// Asks the app for an image to put in the place of the one selected.
    pub(super) fn ask_to_replace(&mut self) {
        if let Some(piece) = self.state.piece() {
            self.replacing = Some((piece, self.moment()));
            self.events.add(Event::ChooseImages);
        }
    }

    pub(super) fn put_in_place_of(&mut self, id: PieceId, image: Arc<Image>) {
        // Only its proportions count.
        let side = |length: f64| (length * 100.0).round().clamp(1.0, f64::from(u32::MAX)) as u32;
        let pixels = (side(image.size.width), side(image.size.height));
        let image = self.keep_image(image);
        let Some(piece) = self.piece(id) else { return };
        // Not as it is in the middle of a drag, which is not a change yet.
        let now = match self.to_settled(piece) {
            Some(To::Picture(change)) => Some(change),
            _ => None,
        };
        let new = piece.new_picture(now.as_ref(), image, pixels);
        let name = self.name_of_piece(piece);
        self.replace_in_hand(id, image, pixels);
        if let Some(new) = new
            && self.change_piece(id, "app.editor.did.replace", Merge::Never, To::Picture(new))
        {
            self.say(self.text("app.editor.said.replaced", &[&name]));
        }
    }

    /// Changes about something that is no longer in the document, because it was changed on the disk, are
    /// given up. Those of a page whose pieces are not known yet wait for them.
    pub(super) fn forget_unfit_edits(&mut self) {
        let (known, pages) = (&self.known.pieces, self.view.page_count());
        let is_unfit = |edited: &Edited| {
            let change = &edited.change;
            let page = change.piece.page.0;
            let is_there = |pieces: &Arc<Pieces>| {
                let piece = pieces.find(change.piece);
                piece.is_some_and(|piece| change.is_about(piece))
            };
            page as usize >= pages || known.get(page).is_some_and(|pieces| !is_there(pieces))
        };
        let forgotten = self.state.forget_edits(is_unfit);
        if forgotten > 0 {
            self.revisions += 1;
            self.state.revision = self.revisions;
            self.tell(self.text("app.editor.changes-lost", &[]));
            self.plan_again();
            self.changed();
        }
        // Nothing is selected that is not there.
        if let Some(piece) = self.state.piece()
            && self.pieces_on(piece.page).is_some()
            && self.piece(piece).is_none()
        {
            self.deselect();
        }
    }
}
