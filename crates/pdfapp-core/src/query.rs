//! What goes with a request for a part of a page, so that it can be given up.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::stamp::Stamp;

/// Kept by whoever asks, to drop a request that nobody wants any more, and to say which state of
/// the file it is about. One may go with several requests: dropping it drops them all.
#[derive(Clone, Debug, Default)]
pub struct Query {
    cancelled: Arc<AtomicBool>,
    pub(crate) expected: Option<Stamp>,
    /// When the worker had the document open.
    begun: Arc<OnceLock<Instant>>,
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

    /// How long the page itself has been worked on. `None` while the request waits for a worker, the
    /// worker starts or the document is being opened: a file can be slow to open, on a slow disk or
    /// when it is damaged, with nothing wrong in its pages.
    pub fn working_for(&self) -> Option<Duration> {
        self.begun.get().map(Instant::elapsed)
    }

    /// The document is open. For whoever answers.
    pub fn begin(&self) {
        let _ = self.begun.set(Instant::now());
    }

    /// A request that waits is never sent; one that draws stops before its next drawing.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}
