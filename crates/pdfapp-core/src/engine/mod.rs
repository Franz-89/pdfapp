//! Runs jobs in worker processes.

mod job;
mod pool;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::error::{ErrorCode, PdfError};
use crate::job::{Bitmap, DocInfo, InputFile, JobEvent, JobSpec};
use crate::protocol::{Request, Response};
use crate::sandbox::Sandbox;
use crate::texts::Lang;

pub use job::JobHandle;

use pool::{Lane, Pool};
use worker::Limit;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// The `pdfapp-worker` program.
    pub worker: PathBuf,
    /// The most worker processes at the same time. `None` decides from the processors and the
    /// memory of the computer.
    pub max_workers: Option<usize>,
    /// The language of the names of the results.
    pub lang: Lang,
    /// How long [`Engine::inspect`] and [`Engine::render`] wait for a document that never ends.
    pub query_timeout: Duration,
    /// How long a job waits for one page to be drawn before it gives up on the file: some pages
    /// never end. It counts from one page to the next, so a long document has all the time it
    /// needs, and so has everything else a job does, which can be cancelled.
    pub page_timeout: Duration,
    /// The folders that do not reach the computer: nothing is written there, and a file that is
    /// missing there is told as one that cannot be seen.
    pub sandbox: Sandbox,
}

impl EngineConfig {
    pub fn new(worker: impl Into<PathBuf>) -> EngineConfig {
        EngineConfig {
            worker: worker.into(),
            max_workers: None,
            lang: Lang::system(),
            query_timeout: Duration::from_secs(60),
            // Many times what the largest page takes on a slow computer.
            page_timeout: Duration::from_secs(60),
            sandbox: Sandbox::of_this_program(),
        }
    }

    /// With the worker that is in the same folder as this program, or in that where the app
    /// keeps it when the command line has a folder of its own.
    pub fn beside_this_program() -> Result<EngineConfig, PdfError> {
        let unavailable = |detail: String| PdfError::new(ErrorCode::WorkerUnavailable, detail);
        let program = std::env::current_exe().map_err(|e| unavailable(e.to_string()))?;
        // The program may have been started through a link in another folder.
        let program = program.canonicalize().unwrap_or(program);
        Ok(EngineConfig::new(worker_beside(&program)))
    }
}

/// Where the worker of a program is: beside it, except where an app keeps its command line alone.
/// In a Mac app it cannot be beside the window, whose name differs from its own only in the case.
/// On Windows the installer puts it in `bin`, the only folder it adds to the PATH, so that the
/// other programs and libraries are not exposed.
fn worker_beside(program: &Path) -> PathBuf {
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    let beside = program.with_file_name(&name);
    let folder = program.parent();
    let above = folder.and_then(Path::parent);
    let elsewhere = match (folder, above) {
        (Some(folder), Some(above)) if folder.ends_with("Contents/Helpers") => {
            Some(above.join("MacOS").join(&name))
        }
        (Some(folder), Some(above)) if folder.ends_with("bin") => Some(above.join(&name)),
        _ => None,
    };
    match elsewhere {
        Some(elsewhere) if !beside.is_file() => elsewhere,
        _ => beside,
    }
}

/// Starts workers and gives them things to do. It can be shared among threads.
///
/// Dropping it does not stop the jobs already submitted.
pub struct Engine {
    config: EngineConfig,
    pool: Arc<Pool>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Result<Engine, PdfError> {
        if !config.worker.is_file() {
            return Err(PdfError::new(
                ErrorCode::WorkerUnavailable,
                format!("{} does not exist", config.worker.display()),
            ));
        }
        let limit = config.max_workers.unwrap_or_else(worker_limit);
        Ok(Engine {
            pool: Arc::new(Pool::new(config.worker.clone(), limit)),
            config,
        })
    }

    /// Starts a job and returns at once. A mistake in the request is reported here, before
    /// touching any file; what happens to each file arrives as a [`JobEvent`].
    ///
    /// `on_event` must be quick: the job waits for it.
    pub fn submit(
        &self,
        spec: JobSpec,
        on_event: impl Fn(JobEvent) + Send + Sync + 'static,
    ) -> Result<JobHandle, PdfError> {
        job::start(
            self.pool.clone(),
            self.config.lang,
            self.config.page_timeout,
            self.config.sandbox.clone(),
            spec,
            Box::new(on_event),
        )
    }

    /// Reads what kind of document it is. An image, by its name, is a document with one page.
    /// Blocks: do not call it from the thread that draws.
    pub fn inspect(&self, file: &InputFile) -> Result<DocInfo, PdfError> {
        let request = Request::Inspect {
            input: file.clone(),
        };
        match self.query(file, &request)? {
            (Response::Info(info), _) => Ok(info),
            _ => Err(unexpected()),
        }
    }

    /// Draws a page, 0-based, with the longest side of `max_px` pixels. Blocks: do not call it
    /// from the thread that draws.
    pub fn render(&self, file: &InputFile, page: u32, max_px: u32) -> Result<Bitmap, PdfError> {
        let request = Request::Render {
            input: file.clone(),
            page,
            max_px,
        };
        match self.query(file, &request)? {
            (Response::Bitmap { width, height }, rgba)
                if rgba.len() as u64 == u64::from(width) * u64::from(height) * 4 =>
            {
                Ok(Bitmap {
                    width,
                    height,
                    rgba,
                })
            }
            _ => Err(unexpected()),
        }
    }

    /// Closes a file that was drawn, or every file in a folder. The path must be written like
    /// the one given to [`Engine::render`].
    ///
    /// After drawing, the file stays open for a few seconds, because the next page is often of
    /// the same document. Call this when the person closes it, or to let them eject its disk.
    /// Drawings still in progress finish, and close the file then.
    pub fn release(&self, path: &Path) {
        self.pool.release(path);
    }

    fn query(&self, file: &InputFile, request: &Request) -> Result<(Response, Vec<u8>), PdfError> {
        check_seen(&self.config.sandbox, &file.path)?;
        let mut lease = self
            .pool
            .lease(Lane::Interactive, Some(&file.path), None)?
            .ok_or_else(|| PdfError::internal("a query was cancelled"))?;
        lease.ask(request, Limit::Answer(self.config.query_timeout), |_, _| {})
    }
}

/// Fails for a file that is not there because the sandbox does not see its folder.
fn check_seen(sandbox: &Sandbox, path: &Path) -> Result<(), PdfError> {
    if !path.exists() && sandbox.hides(path) {
        let detail = format!("{} is in a private folder", path.display());
        return Err(PdfError::new(ErrorCode::FileNotVisible, detail));
    }
    Ok(())
}

fn unexpected() -> PdfError {
    PdfError::internal("the worker answered another question")
}

/// One worker per processor, minus one for everything else, and fewer when there is little
/// free memory.
fn worker_limit() -> usize {
    /// What a worker can need with a large scanned document.
    const MEMORY_PER_WORKER: u64 = 512 << 20;

    let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
    let free = sysinfo::System::new().map_or(0, |mut system| {
        system.refresh_memory();
        system.available_memory()
    });
    let by_memory = match free {
        // Unknown.
        0 => usize::MAX,
        free => (free / MEMORY_PER_WORKER) as usize,
    };
    (processors - 1).min(by_memory).max(1)
}

/// A thread that panicked must not stop the others: every state behind these locks is valid
/// between one statement and the next.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_a_bin_folder_uses_the_worker_above_it() {
        let folder = tempfile::tempdir().unwrap();
        let bin = folder.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let worker = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
        let program = bin.join("cli");
        assert_eq!(worker_beside(&program), folder.path().join(&worker));
        std::fs::write(bin.join(&worker), []).unwrap();
        assert_eq!(worker_beside(&program), bin.join(&worker));
        let other = folder.path().join("cli");
        assert_eq!(worker_beside(&other), folder.path().join(&worker));
    }

    #[test]
    fn the_worker_of_the_command_line_inside_a_mac_app_is_that_of_the_app() {
        let worker = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
        let of = |program: &str| worker_beside(Path::new(program));
        assert_eq!(
            of("/x/a.app/Contents/Helpers/cli"),
            Path::new("/x/a.app/Contents/MacOS").join(&worker)
        );
        assert_eq!(
            of("/x/a.app/Contents/MacOS/app"),
            Path::new("/x/a.app/Contents/MacOS").join(&worker)
        );
        assert_eq!(of("/x/Helpers/cli"), Path::new("/x/Helpers").join(&worker));
    }
}
