//! What must stay on one thread, for a language that can hold it anywhere.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread::{self, ThreadId};

thread_local! {
    /// What was made on this thread, by number.
    static HERE: RefCell<HashMap<u64, Rc<dyn Any>>> = RefCell::default();
}

/// What was let go on another thread: it goes away the next time its own is here.
static LEFT: Mutex<Vec<(ThreadId, u64)>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);

fn left() -> MutexGuard<'static, Vec<(ThreadId, u64)>> {
    LEFT.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A handle to a value that never leaves the thread that made it. The handle can go anywhere,
/// but using it on another thread is a mistake, and panics at once: in Swift, the app stops
/// there.
pub(crate) struct Stay<T> {
    number: u64,
    home: ThreadId,
    kind: PhantomData<fn() -> T>,
}

impl<T: 'static> Stay<T> {
    pub fn new(value: T) -> Stay<T> {
        sweep();
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let value: Rc<dyn Any> = Rc::new(RefCell::new(value));
        HERE.with_borrow_mut(|here| here.insert(number, value));
        Stay {
            number,
            home: thread::current().id(),
            kind: PhantomData,
        }
    }

    pub fn with<R>(&self, act: impl FnOnce(&mut T) -> R) -> R {
        assert!(
            thread::current().id() == self.home,
            "used away from the thread it was made on"
        );
        sweep();
        let value = HERE.with_borrow(|here| here.get(&self.number).cloned());
        let value = value.expect("a value stays as long as its handle");
        let value: &RefCell<T> = value.downcast_ref().expect("a number is never used again");
        let mut value = value
            .try_borrow_mut()
            .expect("used again from inside one of its own calls");
        act(&mut value)
    }
}

impl<T> Drop for Stay<T> {
    fn drop(&mut self) {
        if thread::current().id() == self.home {
            take(self.number);
        } else {
            left().push((self.home, self.number));
        }
    }
}

/// The value goes away after the list is let go: its end may take the list again.
fn take(number: u64) {
    // When the thread is ending its values are going too.
    let value = HERE.try_with(|here| here.borrow_mut().remove(&number));
    drop(value);
}

fn sweep() {
    let this = thread::current().id();
    let mut gone = Vec::new();
    left().retain(|&(home, number)| {
        let is_ours = home == this;
        if is_ours {
            gone.push(number);
        }
        !is_ours
    });
    gone.into_iter().for_each(take);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_used_only_where_it_was_made() {
        let stay = Stay::new(1);
        stay.with(|value| *value += 1);
        let elsewhere = thread::scope(|scope| scope.spawn(|| stay.with(|value| *value)).join());
        assert!(elsewhere.is_err());
        assert_eq!(stay.with(|value| *value), 2, "nothing is broken by it");
    }

    #[test]
    fn it_is_not_used_from_inside_itself() {
        let stay = Stay::new(1);
        let again = std::panic::AssertUnwindSafe(|| stay.with(|_| stay.with(|value| *value)));
        assert!(std::panic::catch_unwind(again).is_err());
    }

    #[test]
    fn let_go_elsewhere_it_ends_on_its_own_thread() {
        struct Tells(Rc<RefCell<Vec<ThreadId>>>);
        impl Drop for Tells {
            fn drop(&mut self) {
                self.0.borrow_mut().push(thread::current().id());
            }
        }
        let ends = Rc::new(RefCell::new(Vec::new()));
        let this = thread::current().id();
        let one = Stay::new(Tells(ends.clone()));
        thread::spawn(move || drop(one)).join().unwrap();
        assert!(ends.borrow().is_empty());
        let other = Stay::new(Tells(ends.clone()));
        assert_eq!(*ends.borrow(), [this]);
        drop(other);
        assert_eq!(*ends.borrow(), [this, this]);
    }
}
