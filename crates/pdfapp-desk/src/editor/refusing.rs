//! What cannot be done with what was already on the pages, and what will not come out as one expects: in
//! words, for the person.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pdfapp_core::Query;
use pdfapp_page::{Action, PageKey, Piece, PieceId, Surprise, Warning, WhyNot};

use super::commands::Command;
use super::sets::{Edits, SetId};
use super::work::{Lost, Work};
use super::{Editor, Merge};

/// In the order in which they are told.
const OF_A_LINE: [Action; 5] = [
    Action::Retype,
    Action::Move,
    Action::Restyle,
    Action::Recolor,
    Action::Delete,
];
const OF_AN_IMAGE: [Action; 5] = [
    Action::Move,
    Action::Resize,
    Action::Turn,
    Action::Replace,
    Action::Delete,
];

fn actions(piece: &Piece) -> [Action; 5] {
    if piece.line().is_some() {
        OF_A_LINE
    } else {
        OF_AN_IMAGE
    }
}

fn why(why: WhyNot) -> &'static str {
    match why {
        WhyNot::InvisibleText => "app.editor.why.invisible-text",
        WhyNot::TextIsCrop => "app.editor.why.text-is-crop",
        WhyNot::UnknownFont => "app.editor.why.unknown-font",
        WhyNot::DrawnAgain => "app.editor.why.drawn-again",
        WhyNot::VerticalText => "app.editor.why.vertical-text",
        WhyNot::RightToLeft => "app.editor.why.right-to-left",
        WhyNot::EastAsian => "app.editor.why.east-asian",
        WhyNot::UnknownLetters => "app.editor.why.unknown-letters",
        WhyNot::ColoredLetters => "app.editor.why.colored-letters",
        WhyNot::TooLong => "app.editor.why.too-long",
        WhyNot::SharedMask => "app.editor.why.shared-mask",
    }
}

fn cannot(action: Action, is_line: bool) -> &'static str {
    match action {
        Action::Retype => "app.editor.cannot.retype",
        Action::Restyle => "app.editor.cannot.restyle",
        Action::Recolor => "app.editor.cannot.recolor",
        Action::Move if is_line => "app.editor.cannot.move-line",
        Action::Move => "app.editor.cannot.move",
        Action::Resize => "app.editor.cannot.resize",
        Action::Turn => "app.editor.cannot.turn",
        Action::Replace => "app.editor.cannot.replace",
        Action::Delete if is_line => "app.editor.cannot.delete-line",
        Action::Delete => "app.editor.cannot.delete",
    }
}

fn can(action: Action) -> &'static str {
    match action {
        Action::Retype => "app.editor.can.retype",
        Action::Restyle | Action::Resize => "app.editor.can.size",
        Action::Recolor => "app.editor.can.recolor",
        Action::Move => "app.editor.can.move",
        Action::Turn => "app.editor.can.turn",
        Action::Replace => "app.editor.can.replace",
        Action::Delete => "app.editor.can.delete",
    }
}

fn foreseen(what: Surprise) -> &'static str {
    match what {
        Surprise::Cut => "app.editor.foreseen.cut",
        Surprise::OverNeighbor => "app.editor.foreseen.over-neighbor",
        Surprise::OffPage => "app.editor.foreseen.off-page",
        Surprise::OnTop => "app.editor.foreseen.on-top",
        Surprise::OtherColor => "app.editor.foreseen.other-color",
        Surprise::StaysElsewhere => "app.editor.foreseen.stays-elsewhere",
    }
}

/// What the engine foresees of the pages as they are changed.
#[derive(Default)]
pub(super) struct Foreseen {
    known: HashMap<u32, (SetId, Vec<Warning>)>,
    asked: Option<(u32, SetId, Query)>,
    told: HashSet<(PieceId, Surprise)>,
}

impl Editor {
    /// Why something cannot be done with a piece, and what can be done instead.
    pub(super) fn refusal_text(&self, piece: &Piece, action: Action) -> Option<String> {
        let reason = self.text(why(piece.why_not(action)?), &[]);
        let sentence = self.text(cannot(action, piece.line().is_some()), &[&reason]);
        let others = actions(piece).into_iter().filter(|other| piece.may(*other));
        let others: Vec<String> = others.map(|other| self.text(can(other), &[])).collect();
        let rest = if others.is_empty() {
            self.text("app.editor.you-can-nothing", &[])
        } else {
            self.text("app.editor.you-can", &[&others.join(", ")])
        };
        Some(format!("{sentence} {rest}"))
    }

    pub(super) fn tell_refusal(&mut self, id: PieceId, action: Action) {
        let piece = self.piece(id);
        if let Some(words) = piece.and_then(|piece| self.refusal_text(piece, action)) {
            self.tell(words);
            self.changed();
        }
    }

    /// A command that would do something, if it could be done with the piece selected.
    pub(super) fn tell_refused_command(&mut self, command: Command) {
        let Some(piece) = self.state.piece().and_then(|piece| self.piece(piece)) else {
            return;
        };
        let action = match command {
            Command::EditText => Action::Retype,
            Command::Delete => Action::Delete,
            Command::Nudge(..) => Action::Move,
            Command::Grow(..) if piece.line().is_some() => Action::Restyle,
            Command::Grow(..) => Action::Resize,
            Command::Turn(_) => Action::Turn,
            Command::ReplaceImage => Action::Replace,
            _ => return,
        };
        self.tell_refusal(piece.id, action);
    }

    /// What to say beside the piece selected, for as long as it is so.
    pub(super) fn notes_of_piece(&self) -> Vec<String> {
        let Some(piece) = self.state.piece().and_then(|piece| self.piece(piece)) else {
            return Vec::new();
        };
        let mut refused = actions(piece).into_iter();
        let refused = refused.find_map(|action| self.refusal_text(piece, action));
        let warnings = self.warnings_on(piece.id.page);
        let warnings = warnings.iter().filter(|warning| warning.piece == piece.id);
        let warnings = warnings.map(|warning| self.text(foreseen(warning.what), &[]));
        refused.into_iter().chain(warnings).collect()
    }

    // ------------------------------------------------------------------------- what is foreseen

    /// Of a page as it is now.
    fn warnings_on(&self, page: PageKey) -> &[Warning] {
        match self.foreseen.known.get(&page.0) {
            Some((set, warnings)) if *set == self.sets.wished(page.0) => warnings,
            _ => &[],
        }
    }

    /// When a page is seen as it is now, and the hand is still.
    pub(super) fn ask_what_is_foreseen(&mut self) -> Option<Work> {
        let is_time = |page: &u32| {
            let set = self.sets.wished(*page);
            let known = self.foreseen.known.get(page);
            set != SetId::ORIGINAL
                && set == self.sets.shown(*page)
                && !self.is_holding_on(PageKey(*page))
                && known.is_none_or(|(other, _)| *other != set)
        };
        let page = self.view.visible().find(is_time)?;
        let set = self.sets.wished(page);
        if let Some((_, _, query)) = self.foreseen.asked.as_ref() {
            // One at a time, and the last wish wins.
            let is_same = self
                .foreseen
                .asked
                .as_ref()
                .map(|(page, set, _)| (*page, *set));
            if is_same != Some((page, set)) {
                query.cancel();
            }
            return None;
        }
        let query = Query::new();
        self.foreseen.asked = Some((page, set, query.clone()));
        Some(Work::Foresee(
            page,
            set,
            self.sets.changes(page, set),
            query,
        ))
    }

    pub(crate) fn foreseen_on(
        &mut self,
        page: u32,
        set: SetId,
        found: Option<Result<Vec<Warning>, Lost>>,
    ) {
        self.foreseen.asked = None;
        // When it is lost there is nothing to say.
        let Some(warnings) = found.map(Result::unwrap_or_default) else {
            return;
        };
        let is_of_page = |warning: &Warning| warning.piece.page.0 == page;
        let warnings: Vec<Warning> = warnings.into_iter().filter(is_of_page).collect();
        if set == self.sets.wished(page) {
            let mut new: Vec<Surprise> = Vec::new();
            for warning in &warnings {
                let is_new = !self.foreseen.told.contains(&(warning.piece, warning.what));
                if is_new && !new.contains(&warning.what) {
                    new.push(warning.what);
                }
            }
            // What is no longer so is told again when it is so again.
            self.foreseen.told.retain(|(piece, _)| piece.page.0 != page);
            let told = warnings.iter().map(|warning| (warning.piece, warning.what));
            self.foreseen.told.extend(told);
            if !new.is_empty() {
                let words: Vec<String> = new
                    .iter()
                    .map(|what| self.text(foreseen(*what), &[]))
                    .collect();
                self.tell(words.join(" "));
            }
            self.changed();
        }
        self.foreseen.known.insert(page, (set, warnings));
    }

    // ----------------------------------------------------------------- what the engine refuses

    /// The engine says that a page cannot be made so: the step that asked for it is undone, and told.
    pub(super) fn take_back_refused(&mut self, page: PageKey) {
        let good: Edits = self.sound_edits.get(&page).cloned().unwrap_or_default();
        let now = self.state.edits_on(page);
        if now == good {
            return;
        }
        let was_last = self.history.last();
        if was_last.is_some_and(|before| before.edits_on(page) == good) {
            if let Some(before) = self.history.give_up() {
                self.state = before;
            }
            self.merge = Merge::Never;
            self.look_after();
        } else {
            // Something else was done since: only this is put back.
            self.commit("app.editor.did.put-back", Merge::Never, |state| {
                state.set_edits(page, good);
            });
        }
        for hand in &mut self.hands {
            if hand.piece.page == page {
                hand.to = None;
            }
        }
        self.tell(self.text("app.editor.change-refused", &[]));
        self.changed();
    }

    /// The page has been drawn as it is now: it can be made so.
    pub(super) fn is_sound(&mut self, page: PageKey) {
        if !self.is_holding_on(page) {
            self.sound_edits.insert(page, self.state.edits_on(page));
        }
    }
}

/// A small picture of a page with what is changed of it, for beside the canvas.
pub(super) struct Small {
    pub edits: Edits,
    /// `None` when it could not be drawn: the one before stays.
    pub bitmap: Option<Arc<pdfapp_core::Bitmap>>,
}
