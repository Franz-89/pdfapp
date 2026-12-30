//! What goes with a request for a part of a page, so that it can be given up.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::stamp::Stamp;

/// Kept by whoever asks, to drop a request that nobody wants any more, and to say which state of
/// the file it is about. One may go with several requests: dropping it drops them all.
#[derive(Clone, Debug, Default)]
pub struct Query {
    cancelled: Arc<AtomicBool>,
    pub(crate) expected: Option<Stamp>,
    pub(crate) limit: Option<Duration>,
}

impl Query {
    pub fn new() -> Query {
        Query::default()
    }

    /// The answer must be about the file in this state: otherwise the request fails with
    /// `file-changed`, so that pieces of two versions are never put together.
    pub fn expecting(mut self, stamp: Stamp) -> Query {
        self.expected = Some(stamp);
        self
    }

    /// Fails with `timed-out` when the answer takes longer than this, from when a worker begins. The
    /// limit of the engine, which is for work that nobody is looking at, still holds.
    pub fn within(mut self, limit: Duration) -> Query {
        self.limit = Some(limit);
        self
    }

    /// A request that waits is never sent; one that draws stops before its next drawing.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}
