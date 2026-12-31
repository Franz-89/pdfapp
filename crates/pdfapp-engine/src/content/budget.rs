//! What reading a page may take. Whatever loops, copies or keeps something because the file says so
//! spends from here, so that no way of writing a small file makes a large work.

use std::cell::Cell;
use std::rc::Rc;

/// Some seconds at most. A step is about a byte looked at.
const WORK: usize = 512 << 20;

/// In bytes, about.
const MEMORY: usize = 384 << 20;

/// More than on any page that a person edits: as many as when the text is selected.
const LETTERS: usize = 200_000;

/// The steps that an object of the file takes.
const OBJECT: usize = 100;

/// Of one page. All the clones are the same one. Once something is refused, everything is: the page
/// is not read whole.
#[derive(Clone)]
pub struct Budget(Rc<Left>);

struct Left {
    work: Cell<usize>,
    memory: Cell<usize>,
    letters: Cell<usize>,
    is_spent: Cell<bool>,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget(Rc::new(Left {
            work: Cell::new(WORK),
            memory: Cell::new(MEMORY),
            letters: Cell::new(LETTERS),
            is_spent: Cell::new(false),
        }))
    }
}

impl Budget {
    fn take(&self, left: &Cell<usize>, much: usize) -> bool {
        let after = left.get().checked_sub(much).filter(|_| !self.is_spent());
        left.set(after.unwrap_or(0));
        self.0.is_spent.set(after.is_none());
        after.is_some()
    }

    #[must_use]
    pub fn work(&self, steps: usize) -> bool {
        self.take(&self.0.work, steps)
    }

    /// Looking at some objects of the file.
    #[must_use]
    pub fn objects(&self, count: usize) -> bool {
        self.work(count.saturating_mul(OBJECT))
    }

    /// Keeping some bytes until the page is read.
    #[must_use]
    pub fn keep(&self, bytes: usize) -> bool {
        self.take(&self.0.memory, bytes)
    }

    /// Keeping something as long as a page may have millions of.
    #[must_use]
    pub fn keep_one<T>(&self) -> bool {
        self.keep(size_of::<T>())
    }

    #[must_use]
    pub fn letter(&self) -> bool {
        self.take(&self.0.letters, 1)
    }

    /// The bytes that are kept until now.
    pub fn kept(&self) -> usize {
        MEMORY - self.0.memory.get()
    }

    pub fn work_left(&self) -> usize {
        self.0.work.get()
    }

    pub fn is_spent(&self) -> bool {
        self.0.is_spent.get()
    }
}
