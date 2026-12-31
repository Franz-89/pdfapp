//! What was done while writing, to take it back a word at a time.

use std::collections::VecDeque;

use super::LineLook;
use crate::edits::MAX_TEXT;
use crate::object::TextBox;

/// All that changes at once in a text that is written: its look, without the text.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    Box(TextBox),
    Line(LineLook),
}

/// A change of the text or of its look. Only the part that changed is kept: a text can be long, and
/// the words written in it many.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Step {
    pub at: usize,
    pub removed: String,
    pub added: String,
    /// The selection, from its anchor to its head.
    pub before: (usize, usize),
    pub after: (usize, usize),
    /// Before and after.
    pub look: Option<Box<(Look, Look)>>,
}

impl Step {
    pub fn before(selection: (usize, usize)) -> Step {
        Step {
            before: selection,
            ..Step::default()
        }
    }

    fn weight(&self) -> usize {
        self.removed.len() + self.added.len() + 200
    }

    pub fn is_nothing(&self) -> bool {
        self.removed == self.added && self.look.is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    /// One character, in the middle of writing a word.
    Typing,
    /// One character.
    Deleting,
    Look,
    /// Always a step of its own.
    #[default]
    Other,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Steps {
    done: VecDeque<Step>,
    undone: Vec<Step>,
    /// What the last step can be continued with.
    last: Kind,
    weight: usize,
}

/// In bytes, more or less: the oldest steps are forgotten.
const MOST: usize = 10 * MAX_TEXT;

impl Steps {
    pub fn add(&mut self, step: Step, kind: Kind) {
        if step.is_nothing() {
            return;
        }
        self.undone.clear();
        let last = self.done.back_mut().filter(|_| self.last == kind);
        let continued = last.is_some_and(|last| {
            self.weight -= last.weight();
            let is_joined = join(last, &step, kind);
            self.weight += last.weight();
            is_joined
        });
        if !continued {
            self.weight += step.weight();
            self.done.push_back(step);
        }
        self.last = kind;
        while self.weight > MOST && self.done.len() > 1 {
            let oldest = self.done.pop_front().map_or(0, |step| step.weight());
            self.weight -= oldest;
        }
    }

    /// What comes next is another step, as after a movement of the caret.
    pub fn close(&mut self) {
        self.last = Kind::Other;
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn undo(&mut self) -> Option<Step> {
        self.close();
        let step = self.done.pop_back()?;
        self.weight -= step.weight();
        self.undone.push(step.clone());
        Some(step)
    }

    pub fn redo(&mut self) -> Option<Step> {
        self.close();
        let step = self.undone.pop()?;
        self.weight += step.weight();
        self.done.push_back(step.clone());
        Some(step)
    }
}

/// Makes a step longer with the next one, when a person would call them one.
fn join(last: &mut Step, next: &Step, kind: Kind) -> bool {
    match kind {
        Kind::Typing => {
            let is_space = [' ', '\n', '\t'];
            let is_new_word = last.added.ends_with(is_space)
                && !next.added.is_empty()
                && !next.added.starts_with(is_space);
            // A letter can take the place of the last one, as when its accent is chosen.
            let Some(kept) = next.at.checked_sub(last.at) else {
                return false;
            };
            let follows = last.added.get(kept..) == Some(&next.removed);
            if is_new_word || !follows {
                return false;
            }
            last.added.truncate(kept);
            last.added.push_str(&next.added);
        }
        Kind::Deleting => {
            if next.at + next.removed.len() == last.at {
                last.removed.insert_str(0, &next.removed);
                last.at = next.at;
            } else if next.at == last.at {
                last.removed.push_str(&next.removed);
            } else {
                return false;
            }
        }
        Kind::Look => {
            let (Some(last), Some(next)) = (&mut last.look, &next.look) else {
                return false;
            };
            if !is_one_choice(&last.0, &last.1, &next.1) {
                return false;
            }
            last.1 = next.1.clone();
        }
        Kind::Other => return false,
    }
    last.after = next.after;
    true
}

/// Whether only the colour, or only the size, changed twice.
fn is_one_choice(first: &Look, second: &Look, third: &Look) -> bool {
    let (first, second, third) = match (first, second, third) {
        (Look::Box(first), Look::Box(second), Look::Box(third)) => (first, second, third),
        (Look::Line(first), Look::Line(second), Look::Line(third)) => {
            let is_size = |b: &LineLook| b.color == first.color;
            let is_color = |b: &LineLook| b.scale == first.scale;
            return is_size(second) && is_size(third) || is_color(second) && is_color(third);
        }
        _ => return false,
    };
    let with = |color, size| TextBox {
        color,
        size,
        ..first.clone()
    };
    [second, third]
        .iter()
        .all(|b| **b == with(b.color, first.size))
        || [second, third]
            .iter()
            .all(|b| **b == with(first.color, b.size))
}
