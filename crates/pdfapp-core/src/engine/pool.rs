//! A limited number of worker processes, started when they are needed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::PdfError;
use crate::protocol::{Request, Response};
use crate::query::Query;

use super::lock;
use super::worker::{Broken, Limit, Process, Worker};

/// Workers kept ready when nothing is happening. Each takes some memory.
const KEPT_IDLE: usize = 4;

/// How many workers look at pages: draw areas and layers, and read lines of text. Each keeps
/// documents, pages and pictures, so their memory adds up; more would not be quicker for the one
/// screen there is.
const VIEWERS: usize = 2;

/// How long a worker has to answer a request that was dropped. One that is still drawing then
/// is ended: what it draws is not wanted, and others wait for its place.
const GRACE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// Someone is looking at the screen: before every job.
    Interactive,
    Job,
}

pub struct Pool {
    program: PathBuf,
    limit: usize,
    state: Mutex<State>,
    changed: Condvar,
    view_idle: Duration,
    view_memory: u64,
}

/// What a lease is for: a file, and a page of it for the requests about one page.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub file: &'a Path,
    pub page: Option<u32>,
}

impl<'a> View<'a> {
    pub fn of(file: &'a Path) -> View<'a> {
        View { file, page: None }
    }
}

#[derive(Default)]
struct State {
    /// The one used last is at the end.
    idle: Vec<Worker>,
    busy: usize,
    interactive_waiting: usize,
    next_view: u64,
    /// The pages that requests wait to see, in the order in which they came.
    waiting: Vec<(u64, PathBuf, u32)>,
    /// Whether a thread is waiting to end the workers that stopped looking.
    reaping: bool,
    /// The files that busy workers are drawing, by lease.
    views: HashMap<u64, Drawn>,
}

struct Drawn {
    file: PathBuf,
    page: Option<u32>,
    /// Asked to let the file go: the worker ends as soon as it has answered.
    released: bool,
}

impl State {
    /// Whether the request with this ticket may be served now: its page is not being drawn, a
    /// viewer is free, and no later one could go instead. What was asked last is on the screen
    /// now.
    fn turn_of(&self, ticket: u64) -> bool {
        let viewing = || self.views.values().filter(|drawn| drawn.page.is_some());
        let could = |file: &Path, page: u32| {
            viewing().all(|drawn| drawn.file != file || drawn.page != Some(page))
        };
        let mine = self
            .waiting
            .iter()
            .rfind(|(_, file, page)| could(file, *page));
        viewing().count() < VIEWERS && mine.is_some_and(|(newest, ..)| *newest == ticket)
    }
}

impl Pool {
    pub fn new(program: PathBuf, limit: usize) -> Pool {
        Pool {
            view_idle: Duration::MAX,
            view_memory: u64::MAX,
            program,
            limit: limit.max(1),
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// How long a worker that looks at pages stays unasked, and what it may take of memory.
    pub fn viewers_within(mut self, idle: Duration, memory: u64) -> Pool {
        self.view_idle = idle;
        self.view_memory = memory;
        self
    }

    /// How many workers jobs can use. One is always left for previews, if there are two.
    pub fn job_limit(&self) -> usize {
        self.limit.saturating_sub(1).max(1)
    }

    /// Waits for a worker. `None` means that `cancel` was cancelled, or `query` dropped,
    /// first. A page that a worker is drawing waits for that worker: another one would only
    /// draw it a second time.
    pub fn lease(
        self: &Arc<Self>,
        lane: Lane,
        view: Option<View>,
        cancel: Option<&CancelToken>,
        query: Option<&Query>,
    ) -> Result<Option<Lease>, PdfError> {
        let mut state = lock(&self.state);
        // A request about one page: the few workers that look at pages serve these.
        let page = view.and_then(|view| Some((view.file, view.page?)));
        let ticket = page.map(|(file, page)| {
            state.next_view += 1;
            let ticket = state.next_view;
            state.waiting.push((ticket, file.to_owned(), page));
            ticket
        });
        // Counted while it waits for a place, not for its page or for a viewer.
        let mut waiting = false;
        let cancelled = loop {
            if cancel.is_some_and(CancelToken::is_cancelled)
                || query.is_some_and(Query::is_cancelled)
            {
                break true;
            }
            let room = state.busy < self.limit;
            let free = match (lane, ticket) {
                (Lane::Interactive, None) => room,
                (Lane::Interactive, Some(ticket)) => room && state.turn_of(ticket),
                (Lane::Job, _) => state.busy < self.job_limit() && state.interactive_waiting == 0,
            };
            if free {
                break false;
            }
            let wants_place = lane == Lane::Interactive && !room;
            if wants_place != waiting {
                waiting = wants_place;
                if waiting {
                    state.interactive_waiting += 1;
                } else {
                    state.interactive_waiting -= 1;
                }
            }
            // Whoever drops a query does not wake anybody, so it is looked at now and then.
            state = match query {
                Some(_) => {
                    self.changed
                        .wait_timeout(state, Duration::from_millis(10))
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0
                }
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
            };
        };
        if let Some(ticket) = ticket {
            state.waiting.retain(|(other, ..)| *other != ticket);
        }
        if waiting {
            state.interactive_waiting -= 1;
        }
        // Another may have its turn now.
        self.changed.notify_all();
        if cancelled {
            return Ok(None);
        }
        state.busy += 1;
        let id = view.map(|view| {
            state.next_view += 1;
            let id = state.next_view;
            let drawn = Drawn {
                file: view.file.to_owned(),
                page: view.page,
                released: false,
            };
            state.views.insert(id, drawn);
            id
        });
        let viewer = page.is_some();
        let mut dead = Vec::new();
        let ready = loop {
            // Among the workers of its kind, the one that has the page, else one that has the
            // file, else the last used. A new viewer is made of another idle worker.
            let of_kind = |worker: &Worker| worker.viewer == viewer;
            let index = view
                .and_then(|view| {
                    let has = |worker: &Worker| {
                        of_kind(worker) && worker.holds_page(view.file, view.page)
                    };
                    let has_file =
                        |worker: &Worker| of_kind(worker) && worker.holds_under(view.file);
                    state
                        .idle
                        .iter()
                        .rposition(has)
                        .or_else(|| state.idle.iter().rposition(has_file))
                })
                .or_else(|| state.idle.iter().rposition(of_kind))
                .or_else(|| state.idle.len().checked_sub(1).filter(|_| viewer));
            let Some(index) = index else { break None };
            let worker = state.idle.remove(index);
            if worker.is_alive() {
                break Some(worker);
            }
            dead.push(worker);
        };
        drop(state);
        drop(dead);

        // From here on the place is taken, and dropping the lease gives it back.
        let mut lease = Lease {
            pool: self.clone(),
            worker: ready,
            view: id,
            broken: false,
            handed_over: false,
        };
        if lease.worker.is_none() {
            lease.worker = Some(Worker::spawn(&self.program)?);
        }
        if let Some(worker) = &mut lease.worker {
            worker.viewer = viewer;
        }
        Ok(Some(lease))
    }

    /// Ends the viewers that have not been asked anything for a while, from a thread that lives
    /// as long as there are viewers.
    fn reap(pool: Weak<Pool>) {
        loop {
            let Some(idle) = pool.upgrade().map(|pool| pool.view_idle) else {
                return;
            };
            thread::sleep((idle / 4).min(Duration::from_secs(1)));
            let Some(pool) = pool.upgrade() else { return };
            let mut state = lock(&pool.state);
            let old = |worker: &mut Worker| worker.viewer && worker.idle_since.elapsed() >= idle;
            let ended: Vec<Worker> = state.idle.extract_if(.., old).collect();
            let more = state.idle.iter().any(|worker| worker.viewer);
            state.reaping = more;
            drop(state);
            drop(ended);
            if !more {
                return;
            }
        }
    }

    /// Closes the file, or every file in the folder, wherever a worker keeps it open.
    pub fn release(&self, path: &Path) {
        let mut state = lock(&self.state);
        for view in state.views.values_mut() {
            view.released |= view.file.starts_with(path);
        }
        let holds = |worker: &mut Worker| worker.holds_under(path);
        let released: Vec<Worker> = state.idle.extract_if(.., holds).collect();
        drop(state);
        // Waits for the processes to end, so the files are closed when this returns.
        drop(released);
    }

    /// How many requests about a page wait for their turn.
    pub fn waiting(&self) -> usize {
        lock(&self.state).waiting.len()
    }

    /// Makes whoever waits for a worker look at its cancel token again.
    fn wake(&self) {
        // Taking the lock closes the gap between checking the token and starting to wait.
        drop(lock(&self.state));
        self.changed.notify_all();
    }
}

/// A worker reserved for one user. It goes back to the pool when dropped.
pub struct Lease {
    pool: Arc<Pool>,
    worker: Option<Worker>,
    view: Option<u64>,
    broken: bool,
    /// The worker and the place are with a thread that waits for an answer.
    handed_over: bool,
}

impl Lease {
    /// Asks the worker something, starting over with a new worker next time if it breaks.
    pub fn ask(
        &mut self,
        request: &Request,
        limit: Limit,
        query: Option<&Query>,
        on_progress: impl FnMut(u32, u32),
    ) -> Result<(Response, Vec<u8>), PdfError> {
        let worker = self.worker.as_mut().expect("a lease has a worker");
        match request {
            Request::Render { input, .. } => worker.hold(&input.path, None),
            Request::RenderArea { input, area, .. } => worker.hold(&input.path, Some(area.page)),
            Request::PageLayers { input, page }
            | Request::TextLines { input, page }
            | Request::Pieces { input, page }
            | Request::Foresee { input, page, .. } => worker.hold(&input.path, Some(*page)),
            Request::Letters { input, piece } | Request::PictureOf { input, piece, .. } => {
                worker.hold(&input.path, Some(piece.page.0));
            }
            Request::Run(_) => worker.hold_nothing(),
            // Do not change what is open for drawing.
            Request::Inspect { .. }
            | Request::BoxesAbove { .. }
            | Request::Picture { .. }
            | Request::Cancel => {}
        }
        match worker.ask(request, limit, query, on_progress) {
            Ok((Response::Failed(error), _)) => Err(error),
            Ok(answer) => Ok(answer),
            Err(Broken(error)) => {
                self.broken = true;
                Err(error)
            }
        }
    }

    /// Like [`Lease::ask`], but a cancellation kills the worker. `None` when cancelled.
    pub fn ask_unless(
        &mut self,
        cancel: &CancelToken,
        request: &Request,
        limit: Limit,
        on_progress: impl FnMut(u32, u32),
    ) -> Option<Result<(Response, Vec<u8>), PdfError>> {
        let process = self
            .worker
            .as_ref()
            .expect("a lease has a worker")
            .process();
        let id = cancel.register(process)?;
        let answer = self.ask(request, limit, None, on_progress);
        if cancel.unregister(id) {
            Some(answer)
        } else {
            // The answer may have arrived just before the kill.
            self.broken = true;
            None
        }
    }
}

impl Lease {
    /// Waits for the answer to a dropped request, then gives the worker back.
    fn collect(mut self) {
        let worker = self.worker.as_mut().expect("it was taken with one");
        let answered = worker.collect(GRACE);
        worker.owed = false;
        self.broken = !answered;
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.handed_over {
            return;
        }
        // A dropped request is still to be answered: the worker stays taken until then.
        if !self.broken && self.worker.as_ref().is_some_and(|worker| worker.owed) {
            let later = Lease {
                pool: self.pool.clone(),
                worker: self.worker.take(),
                view: self.view.take(),
                broken: false,
                handed_over: false,
            };
            self.handed_over = true;
            thread::spawn(move || later.collect());
            return;
        }
        let mut worker = self.worker.take();
        // The system does not always get back what a process has freed: only its end does.
        let large = !self.broken
            && worker
                .as_mut()
                .is_some_and(|worker| worker.viewer && worker.memory() > self.pool.view_memory);
        if self.broken || large {
            // Ends the process before giving the place back, so there are never too many.
            drop(worker.take());
        }
        let mut state = lock(&self.pool.state);
        let is_released = |state: &State| {
            let view = self.view.and_then(|view| state.views.get(&view));
            view.is_some_and(|view| view.released)
        };
        if worker.is_some() && is_released(&state) {
            drop(state);
            drop(worker.take());
            state = lock(&self.pool.state);
        }
        // Its place and its worker are given back together: whoever found the place free and not
        // the worker would start another one, and the two would stay.
        if let Some(view) = self.view {
            state.views.remove(&view);
        }
        state.busy -= 1;
        if let Some(mut worker) = worker {
            worker.idle_since = Instant::now();
            if worker.viewer && !state.reaping {
                state.reaping = true;
                let pool = Arc::downgrade(&self.pool);
                thread::spawn(move || Pool::reap(pool));
            }
            state.idle.push(worker);
        }
        let mut surplus = Vec::new();
        while state.busy == 0 && state.idle.len() > KEPT_IDLE {
            let at = state.idle.iter().position(|worker| !worker.viewer);
            surplus.push(state.idle.remove(at.unwrap_or(0)));
        }
        drop(state);
        self.pool.changed.notify_all();
        drop(surplus);
    }
}

/// Stops a piece of work: kills the workers busy with it and wakes the threads waiting for one.
pub struct CancelToken {
    pool: Arc<Pool>,
    state: Mutex<CancelState>,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    next_id: u64,
    running: HashMap<u64, Process>,
}

impl CancelToken {
    pub fn new(pool: Arc<Pool>) -> CancelToken {
        CancelToken {
            pool,
            state: Mutex::default(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        lock(&self.state).cancelled
    }

    pub fn cancel(&self) {
        let running = {
            let mut state = lock(&self.state);
            state.cancelled = true;
            std::mem::take(&mut state.running)
        };
        for process in running.values() {
            process.kill();
        }
        self.pool.wake();
    }

    /// Returns `None` when already cancelled.
    fn register(&self, process: Process) -> Option<u64> {
        let mut state = lock(&self.state);
        if state.cancelled {
            return None;
        }
        state.next_id += 1;
        let id = state.next_id;
        state.running.insert(id, process);
        Some(id)
    }

    /// Returns false when cancelled in the meantime.
    fn unregister(&self, id: u64) -> bool {
        let mut state = lock(&self.state);
        state.running.remove(&id);
        !state.cancelled
    }
}
