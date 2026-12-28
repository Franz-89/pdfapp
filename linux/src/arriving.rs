//! Files given to the window that the desk cannot have yet: their real place is being asked to
//! the portal, or a job is going on. They reach the desk in the order in which they were given.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;

use pdfapp_desk::Stage;

struct Arrival {
    number: u64,
    paths: Vec<PathBuf>,
    /// Among the files, or at the end.
    position: Option<usize>,
    /// Where they really are is known.
    is_ready: bool,
    /// They wait for the person to leave the results.
    is_held: bool,
}

#[derive(Default)]
pub struct Arrivals {
    waiting: RefCell<VecDeque<Arrival>>,
    last: Cell<u64>,
}

impl Arrivals {
    /// Gives a number to say later where the files are, if that is not known yet.
    pub fn push(&self, paths: Vec<PathBuf>, position: Option<usize>, is_ready: bool) -> u64 {
        self.last.set(self.last.get() + 1);
        self.waiting.borrow_mut().push_back(Arrival {
            number: self.last.get(),
            paths,
            position,
            is_ready,
            is_held: false,
        });
        self.last.get()
    }

    /// Says where the files are. Those given up meanwhile are no longer here.
    pub fn found(&self, number: u64, paths: Vec<PathBuf>) {
        let mut waiting = self.waiting.borrow_mut();
        if let Some(arrival) = waiting.iter_mut().find(|one| one.number == number) {
            arrival.paths = paths;
            arrival.is_ready = true;
        }
    }

    /// Nothing is added during a job, nor after it until its results have been left. True when
    /// this is news for some files.
    pub fn hold(&self) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        let is_news = waiting.iter().any(|one| !one.is_held);
        waiting.iter_mut().for_each(|one| one.is_held = true);
        is_news
    }

    /// They need not wait for the results any more.
    pub fn release(&self) {
        let mut waiting = self.waiting.borrow_mut();
        waiting.iter_mut().for_each(|one| one.is_held = false);
    }

    /// The next files for the desk, if it can have them now.
    pub fn next(&self, stage: Stage) -> Option<(Vec<PathBuf>, Option<usize>)> {
        let mut waiting = self.waiting.borrow_mut();
        let can_come = |one: &mut Arrival| one.is_ready && !one.is_held && stage != Stage::Running;
        let next = waiting.pop_front_if(can_come)?;
        Some((next.paths, next.position))
    }

    /// Some files are about to be on the desk.
    pub fn is_expecting(&self) -> bool {
        self.waiting.borrow().iter().any(|one| !one.is_held)
    }

    /// Gives up those that are about to be on the desk.
    pub fn give_up(&self) {
        self.waiting.borrow_mut().retain(|one| one.is_held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(arrivals: &Arrivals, stage: Stage) -> Option<PathBuf> {
        arrivals.next(stage).map(|(paths, _)| paths[0].clone())
    }

    #[test]
    fn quick_files_do_not_overtake_slow_ones() {
        let arrivals = Arrivals::default();
        let slow = arrivals.push(vec!["portal".into()], None, false);
        arrivals.push(vec!["b".into()], None, true);
        assert_eq!(next(&arrivals, Stage::Tools), None);
        arrivals.found(slow, vec!["a".into()]);
        assert_eq!(next(&arrivals, Stage::Tools), Some("a".into()));
        assert_eq!(next(&arrivals, Stage::Tools), Some("b".into()));
        assert!(!arrivals.is_expecting());
    }

    #[test]
    fn a_job_holds_them_until_the_results_are_left() {
        let arrivals = Arrivals::default();
        arrivals.push(vec!["a".into()], None, true);
        assert_eq!(next(&arrivals, Stage::Running), None);
        assert!(arrivals.hold());
        assert!(!arrivals.hold(), "it is told once");
        assert_eq!(next(&arrivals, Stage::Results), None);
        assert!(!arrivals.is_expecting());
        arrivals.give_up();
        arrivals.release();
        assert_eq!(next(&arrivals, Stage::Options), Some("a".into()));
    }

    #[test]
    fn those_given_up_do_not_come_back() {
        let arrivals = Arrivals::default();
        let slow = arrivals.push(vec!["portal".into()], None, false);
        assert!(arrivals.is_expecting());
        arrivals.give_up();
        arrivals.found(slow, vec!["a".into()]);
        assert_eq!(next(&arrivals, Stage::Tools), None);
    }
}
