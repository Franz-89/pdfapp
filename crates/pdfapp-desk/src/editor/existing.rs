//! What was already on the pages: the lines of text and the images of the document, how a person takes
//! them, and what is changed of them.

use std::sync::Arc;

use pdfapp_page::{
    Action, Change, Object, PageHit, PageKey, Piece, PieceId, PieceKind, Pieces, Point, Selected,
    Spot, To, hit_page,
};

use super::acting::EarlyClick;
use super::sets::Edited;
use super::{Editor, Merge, fonts};

impl Editor {
    pub(super) fn pieces_on(&self, page: PageKey) -> Option<&Arc<Pieces>> {
        self.known.pieces.get(page.0)
    }

    pub(super) fn piece(&self, id: PieceId) -> Option<&Piece> {
        self.pieces_on(id.page)?.find(id)
    }

    /// Where a piece is now.
    fn spot(&self, piece: &Piece) -> Option<Spot> {
        let edits = self.state.edits_on(piece.id.page);
        let edited = edits.get(&piece.id);
        let width = edited.and_then(|edited| edited.width);
        piece.spot(edited.map(|edited| &edited.change.to), width)
    }

    /// Of all the pieces of a page that are still there.
    fn spots(&self, page: PageKey) -> Vec<Spot> {
        let pieces = self.pieces_on(page).into_iter();
        let pieces = pieces.flat_map(|pieces| &pieces.pieces);
        pieces.filter_map(|piece| self.spot(piece)).collect()
    }

    /// The one selected, where it is.
    pub(super) fn selected_spot(&self) -> Option<Spot> {
        self.spot(self.piece(self.state.piece()?)?)
    }

    /// What of the original page is at a point of it, where there is nothing that was added.
    pub(super) fn piece_at(&self, page: PageKey, at: Point) -> Option<PageHit> {
        let (none, nothing): (&[Object], _) = (&[], Selected::Objects(&[]));
        let spots = self.spots(page);
        hit_page(none, &spots, page, nothing, at, self.reach(), fonts())
    }

    /// A click where there is nothing that was added. An image as large as the page is taken only with two
    /// clicks. Tells whether something is selected.
    pub(super) fn take_piece(&mut self, click: EarlyClick) -> bool {
        let piece = match self.piece_at(click.page, click.at) {
            Some(PageHit::Piece(piece)) => piece,
            Some(PageHit::WholePage(piece)) if click.clicks >= 2 => piece,
            _ => return false,
        };
        let is_new = self.state.piece() != Some(piece);
        self.select_piece(piece);
        if is_new {
            self.say_selected();
        }
        true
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

    /// Changes the piece selected, in one step of undo.
    pub(super) fn change_piece(
        &mut self,
        name: &'static str,
        merge: Merge,
        to: To,
        width: Option<f64>,
    ) -> bool {
        let Some(piece) = self.state.piece().and_then(|piece| self.piece(piece)) else {
            return false;
        };
        let edited = Edited::new(piece, Change::new(piece, to), width);
        let Some(edited) = edited.filter(|edited| piece.accepts(&edited.change.to)) else {
            return false;
        };
        let (id, is_gone) = (piece.id, edited.now.is_none());
        if !self.has_room_for_edit(&edited) {
            return false;
        }
        self.commit(name, merge, |state| {
            state.edit(edited);
            if is_gone {
                state.select(id.page, Vec::new());
            }
        })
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

    pub(super) fn name_of_piece(&self, piece: &Piece) -> String {
        let name = match &piece.kind {
            PieceKind::Line(line) => self.text(
                "app.editor.piece.line",
                &[&super::words::shortened(&line.text)],
            ),
            PieceKind::Picture(_) => self.text("app.editor.piece.picture", &[]),
        };
        let page = (u64::from(piece.id.page.0) + 1).to_string();
        self.text("app.editor.object.on-page", &[&name, &page])
    }
}
