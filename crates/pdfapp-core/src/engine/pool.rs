//! A limited number of worker processes, started when they are needed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use crate::error::PdfError;
use crate::protocol::{Request, Response};

use super::lock;
use super::worker::{Broken, Limit, Process, Worker};

/// Workers kept ready when nothing is happening. Each takes some memory.
const KEPT_IDLE: usize = 4;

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
}

#[derive(Default)]
struct State {
    /// The one used last is at the end.
    idle: Vec<Worker>,
    busy: usize,
    interactive_waiting: usize,
    next_view: u64,
    /// The files that busy workers are drawing, by lease.
    views: HashMap<u64, View>,
}

struct View {
    file: PathBuf,
    /// Asked to let the file go: the worker ends as soon as it has answered.
    released: bool,
}

impl Pool {
    pub fn new(program: PathBuf, limit: usize) -> Pool {
        Pool {
            program,
            limit: limit.max(1),
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// How many workers jobs can use. One is always left for previews, if there are two.
    pub fn job_limit(&self) -> usize {
        self.limit.saturating_sub(1).max(1)
    }

    /// Waits for a worker. `None` means that `cancel` was cancelled first.
    pub fn lease(
        self: &Arc<Self>,
        lane: Lane,
        file: Option<&Path>,
        cancel: Option<&CancelToken>,
    ) -> Result<Option<Lease>, PdfError> {
        let mut state = lock(&self.state);
        if lane == Lane::Interactive {
            state.interactive_waiting += 1;
        }
        let cancelled = loop {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                break true;
            }
            let free = match lane {
                Lane::Interactive => state.busy < self.limit,
                Lane::Job => state.busy < self.job_limit() && state.interactive_waiting == 0,
            };
            if free {
                break false;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        };
        if lane == Lane::Interactive {
            state.interactive_waiting -= 1;
            self.changed.notify_all();
        }
        if cancelled {
            return Ok(None);
        }
        state.busy += 1;
        let view = file.map(|file| {
            state.next_view += 1;
            let id = state.next_view;
            let view = View {
                file: file.to_owned(),
                released: false,
            };
            state.views.insert(id, view);
            id
        });
        let mut dead = Vec::new();
        let ready = loop {
            let index = file
                .and_then(|file| {
                    let has_it = |worker: &Worker| worker.last_file.as_deref() == Some(file);
                    state.idle.iter().position(has_it)
                })
                .or(state.idle.len().checked_sub(1));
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
            view,
            broken: false,
        };
        if lease.worker.is_none() {
            lease.worker = Some(Worker::spawn(&self.program)?);
        }
        Ok(Some(lease))
    }

    /// Closes the file, or every file in the folder, wherever a worker keeps it open.
    pub fn release(&self, path: &Path) {
        let mut state = lock(&self.state);
        for view in state.views.values_mut() {
            view.released |= view.file.starts_with(path);
        }
        let holds = |worker: &mut Worker| {
            let file = worker.last_file.as_ref();
            file.is_some_and(|file| file.starts_with(path))
        };
        let released: Vec<Worker> = state.idle.extract_if(.., holds).collect();
        drop(state);
        // Waits for the processes to end, so the files are closed when this returns.
        drop(released);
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
}

impl Lease {
    /// Asks the worker something, starting over with a new worker next time if it breaks.
    pub fn ask(
        &mut self,
        request: &Request,
        limit: Limit,
        on_progress: impl FnMut(u32, u32),
    ) -> Result<(Response, Vec<u8>), PdfError> {
        let worker = self.worker.as_mut().expect("a lease has a worker");
        match request {
            Request::Render { input, .. }
            | Request::RenderArea { input, .. }
            | Request::PageLayers { input, .. }
            | Request::TextLines { input, .. } => worker.last_file = Some(input.path.clone()),
            Request::Run(_) => worker.last_file = None,
            // Does not change what is open for drawing.
            Request::Inspect { .. } => {}
        }
        match worker.ask(request, limit, on_progress) {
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
        let answer = self.ask(request, limit, on_progress);
        if cancel.unregister(id) {
            Some(answer)
        } else {
            // The answer may have arrived just before the kill.
            self.broken = true;
            None
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut worker = self.worker.take();
        let view = self
            .view
            .and_then(|view| lock(&self.pool.state).views.remove(&view));
        if self.broken || view.is_some_and(|view| view.released) {
            // Ends the process before giving the place back, so there are never too many.
            drop(worker.take());
        }
        let mut state = lock(&self.pool.state);
        state.busy -= 1;
        state.idle.extend(worker);
        let surplus = if state.busy == 0 {
            state.idle.len().saturating_sub(KEPT_IDLE)
        } else {
            0
        };
        let surplus: Vec<Worker> = state.idle.drain(..surplus).collect();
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
