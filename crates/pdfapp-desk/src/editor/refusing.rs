//! What cannot be done with what was already on the pages, and what will not come out as one expects: in
//! words, for the person.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pdfapp_core::Query;
use pdfapp_page::{Action, Change, PageKey, Piece, PieceId, Surprise, To, Warning, WhyNot};

use super::Editor;
use super::commands::Command;
use super::sets::{Edited, Edits, SetId};
use super::state::State;
use super::work::{Lost, Work};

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
        Surprise::NoteStays => "app.editor.foreseen.note-stays",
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

impl Foreseen {
    /// Nothing is changed of this page: what is so again later is told again.
    pub fn forget(&mut self, page: u32) {
        self.known.remove(&page);
        self.told.retain(|(piece, _)| piece.page.0 != page);
    }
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
            Command::Cut if piece.may(Action::Delete) => {
                return self.tell(self.text("app.editor.cannot-cut-large", &[]));
            }
            Command::Delete | Command::Cut => Action::Delete,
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
        let is_cut = piece.line().is_some_and(|line| line.is_cut);
        let cut = is_cut.then(|| self.text("app.editor.cut-line", &[]));
        refused.into_iter().chain(cut).chain(warnings).collect()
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
        let visible = self.view.visible();
        let is_time = |page: &u32| {
            let set = self.sets.wished(*page);
            let known = self.foreseen.known.get(page);
            set != SetId::ORIGINAL
                && (set == self.sets.shown(*page) || !visible.contains(page))
                && !self.is_holding_on(PageKey(*page))
                && known.is_none_or(|(other, _)| *other != set)
        };
        // Those out of sight too: it has to be told before saving.
        let edited = self.state.edited_pages().map(|page| page.0);
        let page = visible.clone().chain(edited).find(is_time)?;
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
        if matches!(found, Some(Err(Lost::Refused))) && self.is_refused(PageKey(page), set) {
            return;
        }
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

    /// A page was drawn with these changes: the engine can make all of them.
    pub(super) fn is_sound(&mut self, page: PageKey, set: SetId) {
        if set == SetId::ORIGINAL || self.judged.sound.insert(page.0, set) == Some(set) {
            return;
        }
        let had_doubts = self.judged.has_doubts();
        for edited in self.sets.edits(page.0, set).values() {
            self.judged.judge(&edited.change, Verdict::Sound);
        }
        if had_doubts {
            // The next of those in doubt can be tried.
            self.plan_again();
        }
    }

    /// The engine does not make a page with these changes. It does not say which of them it is about: when more
    /// than one could be, they are tried one at a time. False when none can be.
    pub(super) fn is_refused(&mut self, page: PageKey, set: SetId) -> bool {
        let edits = self.sets.edits(page.0, set);
        let of = |wanted: fn(Option<Verdict>) -> bool| {
            let all = edits.values().map(|edited| &edited.change);
            let found = all.filter(|change| wanted(self.judged.verdict(change.piece, &change.to)));
            found.cloned().collect::<Vec<Change>>()
        };
        if !of(|verdict| verdict == Some(Verdict::Refused)).is_empty() {
            // It is known why.
            self.plan_again();
            return true;
        }
        let suspects = of(|verdict| verdict != Some(Verdict::Sound));
        let verdict = match suspects.len() {
            0 => return false,
            1 => Verdict::Refused,
            _ => Verdict::Doubt,
        };
        for change in &suspects {
            self.judged.judge(change, verdict);
        }
        self.tell_refused();
        self.plan_again();
        self.forget_old_small();
        self.changed();
        true
    }

    /// Of what is on the pages now. Once for each change.
    pub(super) fn tell_refused(&mut self) {
        if !self.judged.has_refused() {
            return;
        }
        let mut is_new = false;
        for edited in self.state.all_edits() {
            is_new |= self.judged.is_news(&edited.change);
        }
        if is_new {
            self.tell(self.text("app.editor.change-refused", &[]));
        }
    }

    /// It is known already that the engine does not make this change.
    pub(super) fn is_known_refused(&self, piece: PieceId, to: &To) -> bool {
        self.judged.verdict(piece, to) == Some(Verdict::Refused)
    }

    /// What is changed of a page, without what the engine refuses: there a piece is as it was before that.
    pub(super) fn good_edits(&self, page: PageKey) -> Edits {
        if !self.judged.has_refused() {
            return self.state.edits_on(page);
        }
        self.good_edits_at(&self.moments(), self.history.done(), page)
    }

    pub(super) fn good_edit(&self, piece: PieceId) -> Option<Arc<Edited>> {
        let now = self.state.edits_on(piece.page).get(&piece).cloned()?;
        let is_out = |edited: &Edited| self.is_known_refused(piece, &edited.change.to);
        if !is_out(&now) {
            return Some(now);
        }
        last_good(self.history.before(), piece, is_out)
    }

    /// Whether a page with these changes can be asked for with one more: not with one that is refused, and not
    /// with two in doubt.
    pub(super) fn can_try(&self, edits: &Edits, new: &Edited) -> bool {
        let verdict = |change: &Change| self.judged.verdict(change.piece, &change.to);
        let mut others = edits.values().map(|edited| &edited.change);
        match verdict(&new.change) {
            Some(Verdict::Refused) => false,
            Some(Verdict::Doubt) => !others.any(|other| {
                other.piece != new.change.piece && verdict(other) == Some(Verdict::Doubt)
            }),
            _ => true,
        }
    }

    /// The same, and of those in doubt only one, to find out which of them is refused.
    pub(super) fn edits_to_try(&self, page: PageKey) -> Edits {
        if !self.judged.has_doubts() {
            return self.good_edits(page);
        }
        let mut has_one = false;
        let is_out = |edited: &Edited| {
            let verdict = self.judged.verdict(edited.change.piece, &edited.change.to);
            let is_in_doubt = verdict == Some(Verdict::Doubt);
            let is_second = is_in_doubt && has_one;
            has_one |= is_in_doubt;
            verdict == Some(Verdict::Refused) || is_second
        };
        without(&self.moments(), self.history.done(), page, is_out)
    }

    /// How things were at each step, from the first to the last that can be done again.
    fn moments(&self) -> Vec<&State> {
        self.history.moments(&self.state)
    }

    fn good_edits_at(&self, moments: &[&State], at: usize, page: PageKey) -> Edits {
        let is_out = |edited: &Edited| {
            let change = &edited.change;
            self.is_known_refused(change.piece, &change.to)
        };
        without(moments, at, page, is_out)
    }

    /// Nothing that can be seen or saved is different at two moments.
    fn are_alike(&self, moments: &[&State], one: usize, other: usize) -> bool {
        let (first, second) = (moments[one], moments[other]);
        let pages = first.edited_pages().chain(second.edited_pages());
        first.has_same_added(second) && { pages }.all(|page| {
            self.good_edits_at(moments, one, page) == self.good_edits_at(moments, other, page)
        })
    }

    /// How many steps undo goes back, or redo goes on: those that make no difference, because what was done is
    /// refused, are passed over. 0 when there is nothing else.
    pub(super) fn steps(&self, is_undo: bool) -> usize {
        let (done, undone) = (self.history.done(), self.history.undone());
        let most = if is_undo { done } else { undone };
        if !self.judged.has_refused() {
            return most.min(1);
        }
        let moments = self.moments();
        let there = |by: usize| if is_undo { done - by } else { done + by };
        let mut all = 1..=most;
        all.find(|&by| !self.are_alike(&moments, done, there(by)))
            .unwrap_or(0)
    }

    /// What is on the pages is what was saved.
    pub(super) fn is_as_saved(&self) -> bool {
        if self.state.revision == self.saved {
            return true;
        }
        if !self.judged.has_refused() {
            return false;
        }
        let moments = self.moments();
        let saved = moments.iter().position(|one| one.revision == self.saved);
        saved.is_some_and(|saved| self.are_alike(&moments, saved, self.history.done()))
    }
}

/// The changes of a page at a moment, where those left out are as at the last moment before it at which they
/// were not.
fn without(
    moments: &[&State],
    at: usize,
    page: PageKey,
    mut is_out: impl FnMut(&Edited) -> bool,
) -> Edits {
    let now = moments[at].edits_on(page);
    let out: Vec<PieceId> = now
        .iter()
        .filter(|(_, edited)| is_out(edited))
        .map(|(piece, _)| *piece)
        .collect();
    if out.is_empty() {
        return now;
    }
    let mut good = now;
    let edits = Arc::make_mut(&mut good);
    for piece in out {
        edits.remove(&piece);
        let before = moments[..at].iter().rev().copied();
        if let Some(edited) = last_good(before, piece, &mut is_out) {
            edits.insert(piece, edited);
        }
    }
    good
}

/// How a piece was the last time that it was not left out. `None` when that is as in the document.
fn last_good<'a>(
    before: impl Iterator<Item = &'a State>,
    piece: PieceId,
    mut is_out: impl FnMut(&Edited) -> bool,
) -> Option<Arc<Edited>> {
    let edits = before.map(|state| state.edits_on(piece.page).get(&piece).cloned());
    let mut good = edits.skip_while(|edited| edited.as_ref().is_some_and(|edited| is_out(edited)));
    good.next().flatten()
}

/// What the engine makes of a change. It does not depend on the others of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// A page was drawn with it.
    Sound,
    /// A page with it and with others was refused: it is to be tried alone.
    Doubt,
    Refused,
}

/// What is known of the changes of each piece. Nothing here is a part of what the person has done: a change that
/// is refused stays in the history, and is left out where the pages are drawn, listed and saved.
#[derive(Default)]
pub(super) struct Judged {
    of: HashMap<PieceId, Vec<Known>>,
    /// The last set of each page known to be sound.
    sound: HashMap<u32, SetId>,
    /// How many are refused, and how many in doubt.
    refused: usize,
    doubts: usize,
}

struct Known {
    to: To,
    verdict: Verdict,
    is_told: bool,
}

/// Of a piece, not to grow for ever. One that is forgotten is only tried again.
const MOST_KNOWN: usize = 64;

impl Judged {
    fn verdict(&self, piece: PieceId, to: &To) -> Option<Verdict> {
        let known = self.of.get(&piece)?.iter().find(|known| known.to == *to);
        known.map(|known| known.verdict)
    }

    fn judge(&mut self, change: &Change, verdict: Verdict) {
        let before = self.verdict(change.piece, &change.to);
        self.put(change, verdict);
        let after = self.verdict(change.piece, &change.to);
        for (counted, count) in [
            (Verdict::Refused, &mut self.refused),
            (Verdict::Doubt, &mut self.doubts),
        ] {
            *count += usize::from(after == Some(counted));
            *count -= usize::from(before == Some(counted));
        }
    }

    fn put(&mut self, change: &Change, verdict: Verdict) {
        let all = self.of.entry(change.piece).or_default();
        let known = all.iter_mut().find(|known| known.to == change.to);
        if let Some(known) = known {
            // One time that it was drawn is enough.
            if known.verdict != Verdict::Sound {
                known.verdict = verdict;
            }
            return;
        }
        all.push(Known {
            to: change.to.clone(),
            verdict,
            is_told: false,
        });
        // What is refused is never forgotten: it would be asked again and again.
        let is_sound = |known: &Known| known.verdict == Verdict::Sound;
        if all.iter().filter(|known| is_sound(known)).count() > MOST_KNOWN
            && let Some(oldest) = all.iter().position(is_sound)
        {
            all.remove(oldest);
        }
    }

    fn has_refused(&self) -> bool {
        self.refused > 0
    }

    fn has_doubts(&self) -> bool {
        self.doubts > 0
    }

    /// It is refused, and nobody has been told. From now on they have.
    fn is_news(&mut self, change: &Change) -> bool {
        let all = self.of.get_mut(&change.piece).into_iter().flatten();
        let mut refused = all.filter(|known| known.verdict == Verdict::Refused);
        let known = refused.find(|known| known.to == change.to);
        known.is_some_and(|known| !std::mem::replace(&mut known.is_told, true))
    }
}

/// A small picture of a page with what is changed of it, for beside the canvas.
pub(super) struct Small {
    pub edits: Edits,
    /// `None` when it could not be drawn: the one before stays.
    pub bitmap: Option<Arc<pdfapp_core::Bitmap>>,
}
