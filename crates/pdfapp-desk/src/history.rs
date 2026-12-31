//! Undo and redo as a list of what things were before each change.

/// Each step has the name of what was done, the key of a text.
#[derive(Debug)]
pub(crate) struct History<T> {
    back: Vec<(&'static str, T)>,
    forward: Vec<(&'static str, T)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        History {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl<T> History<T> {
    /// Something has been done: `before` is how things were.
    pub fn did(&mut self, name: &'static str, before: T) {
        self.forward.clear();
        self.back.push((name, before));
    }

    /// What was before the last change, which is forgotten as if it had never been done.
    pub fn give_up(&mut self) -> Option<T> {
        self.back.pop().map(|(_, before)| before)
    }

    /// Only so many steps can be taken back: the oldest are forgotten.
    pub fn forget_beyond(&mut self, most: usize) {
        let extra = self.back.len().saturating_sub(most);
        self.back.drain(..extra);
    }

    /// What to go back to. `current` is kept for redo.
    pub fn undo(&mut self, current: T) -> Option<T> {
        Self::step(&mut self.back, &mut self.forward, current)
    }

    pub fn redo(&mut self, current: T) -> Option<T> {
        Self::step(&mut self.forward, &mut self.back, current)
    }

    fn step(
        from: &mut Vec<(&'static str, T)>,
        to: &mut Vec<(&'static str, T)>,
        current: T,
    ) -> Option<T> {
        let (name, state) = from.pop()?;
        to.push((name, current));
        Some(state)
    }

    pub fn undo_name(&self) -> Option<&'static str> {
        self.name_after(true, 1)
    }

    pub fn redo_name(&self) -> Option<&'static str> {
        self.name_after(false, 1)
    }

    /// The name of the last of so many steps back, or on. `None` after none.
    pub fn name_after(&self, is_undo: bool, steps: usize) -> Option<&'static str> {
        let all = if is_undo { &self.back } else { &self.forward };
        let at = all.len().checked_sub(steps)?;
        all.get(at).map(|(name, _)| *name)
    }

    /// How many steps can be taken back.
    pub fn done(&self) -> usize {
        self.back.len()
    }

    /// How things were before each step that was done, from the last one.
    pub fn before(&self) -> impl Iterator<Item = &T> {
        self.back.iter().rev().map(|(_, state)| state)
    }

    /// How things were at each step, from the first to the last that can be done again. The current one is after
    /// those [`done`](Self::done).
    pub fn moments<'a>(&'a self, current: &'a T) -> Vec<&'a T> {
        let back = self.back.iter().map(|(_, state)| state);
        let forward = self.forward.iter().rev().map(|(_, state)| state);
        back.chain([current]).chain(forward).collect()
    }

    pub fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }

    /// How many steps can be done again.
    pub fn undone(&self) -> usize {
        self.forward.len()
    }

    /// What [`undo`](Self::undo) would go back to.
    pub fn undo_state(&self) -> Option<&T> {
        self.back.last().map(|(_, state)| state)
    }

    pub fn redo_state(&self) -> Option<&T> {
        self.forward.last().map(|(_, state)| state)
    }

    /// For something found out later that is true of all of them.
    pub fn states_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let all = self.back.iter_mut().chain(&mut self.forward);
        all.map(|(_, state)| state)
    }

    /// Everything that could come back.
    pub fn states(&self) -> impl Iterator<Item = &T> {
        self.back
            .iter()
            .chain(&self.forward)
            .map(|(_, state)| state)
    }
}
