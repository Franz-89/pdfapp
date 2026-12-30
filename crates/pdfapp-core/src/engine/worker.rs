//! One worker process.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{ErrorCode, PdfError};
use crate::protocol::{self, Request, Response};
use crate::query::Query;

use super::lock;

/// The writing end of the worker's standard input.
///
/// On Unix it is a socket, not a pipe: writing to a pipe whose reader has died raises SIGPIPE,
/// which kills a program that does not ignore it, such as a Swift app.
#[cfg(unix)]
type Requests = std::os::unix::net::UnixStream;
#[cfg(not(unix))]
type Requests = std::process::ChildStdin;

type Answer = io::Result<(Response, Vec<u8>)>;

/// How long to wait for a worker.
#[derive(Clone, Copy)]
pub enum Limit {
    /// For ever: whoever waits can cancel.
    None,
    /// For the document to be open, and then again for the answer.
    Answer(Duration),
    /// For each step of the progress, from the first one that the worker reports to the last.
    /// What comes before and after has no limit, because it can take long on a large file.
    Step(Duration),
}

pub struct Worker {
    process: Process,
    requests: Requests,
    /// Filled by a thread, so that waiting for an answer can have a time limit.
    answers: Receiver<Answer>,
    /// Set when it has said that it started.
    ready: Arc<AtomicBool>,
    /// The pages it has drawn last, the last one at the end. They may be still open in the
    /// worker, so they are quicker there.
    holds: Vec<(PathBuf, Option<u32>)>,
    /// Looks at pages: see the pool.
    pub viewer: bool,
    pub idle_since: Instant,
    /// The request was dropped, and its answer not yet taken.
    pub owed: bool,
    /// What the system last said of its memory, and when.
    memory: (u64, Option<Instant>),
    /// None on a system that does not tell.
    system: Option<sysinfo::System>,
}

/// A handle to kill the process from another thread.
#[derive(Clone)]
pub struct Process(Arc<Mutex<Child>>);

impl Process {
    pub fn kill(&self) {
        let _ = lock(&self.0).kill();
    }
}

impl Worker {
    pub fn spawn(program: &Path) -> Result<Worker, PdfError> {
        let (child, requests, output) = spawn(program).map_err(|error| {
            PdfError::new(
                ErrorCode::WorkerUnavailable,
                format!("{}: {error}", program.display()),
            )
        })?;
        let (sender, answers) = mpsc::channel();
        let ready = Arc::new(AtomicBool::new(false));
        let greeted = ready.clone();
        thread::spawn(move || read_answers(output, &sender, &greeted));
        Ok(Worker {
            process: Process(Arc::new(Mutex::new(child))),
            requests,
            answers,
            ready,
            holds: Vec::new(),
            viewer: false,
            idle_since: Instant::now(),
            owed: false,
            memory: (0, None),
            system: sysinfo::System::new().ok(),
        })
    }

    /// Notes a page that it is about to draw.
    pub fn hold(&mut self, file: &Path, page: Option<u32>) {
        /// About as many as a worker keeps open.
        const HELD: usize = 8;
        self.holds
            .retain(|(held, its)| !(held == file && *its == page));
        if self.holds.len() >= HELD {
            self.holds.remove(0);
        }
        self.holds.push((file.to_owned(), page));
    }

    pub fn hold_nothing(&mut self) {
        self.holds.clear();
    }

    pub fn holds_page(&self, file: &Path, page: Option<u32>) -> bool {
        self.holds
            .iter()
            .any(|(held, its)| held == file && *its == page)
    }

    /// Whether it may have open this file, or a file in this folder.
    pub fn holds_under(&self, path: &Path) -> bool {
        self.holds.iter().any(|(held, _)| held.starts_with(path))
    }

    pub fn process(&self) -> Process {
        self.process.clone()
    }

    /// False when the process has died while it was idle.
    pub fn is_alive(&self) -> bool {
        matches!(lock(&self.process.0).try_wait(), Ok(None))
    }

    /// Sends a request and waits for its answer. After any error made here, and not by the
    /// worker, the worker cannot be used again. When `query` is dropped, the worker is told and
    /// nothing is waited for: [`Response::Cancelled`] comes back at once, and the answer is
    /// [`Worker::owed`].
    pub fn ask(
        &mut self,
        request: &Request,
        limit: Limit,
        query: Option<&Query>,
        mut on_progress: impl FnMut(u32, u32),
    ) -> Result<(Response, Vec<u8>), Broken> {
        protocol::write_frame(&mut self.requests, request, &[]).map_err(|_| self.crashed())?;
        let mut wait = match limit {
            Limit::Answer(limit) => Some(limit),
            Limit::None | Limit::Step(_) => None,
        };
        let mut since = Instant::now();
        loop {
            if query.is_some_and(Query::is_cancelled) {
                // If it is gone, whoever takes the answer finds out.
                let _ = protocol::write_frame(&mut self.requests, &Request::Cancel, &[]);
                self.owed = true;
                return Ok((Response::Cancelled, Vec::new()));
            }
            let left = wait.map(|limit| limit.saturating_sub(since.elapsed()));
            // A query is looked at now and then.
            let slice = query.map(|_| Duration::from_millis(5));
            let answer = match left.into_iter().chain(slice).min() {
                None => self.answers.recv().map_err(|_| self.crashed())?,
                Some(now) => match self.answers.recv_timeout(now) {
                    Ok(answer) => answer,
                    Err(RecvTimeoutError::Disconnected) => return Err(self.crashed()),
                    Err(RecvTimeoutError::Timeout) if left.is_none_or(|left| left > now) => {
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        return Err(Broken(PdfError::new(
                            ErrorCode::TimedOut,
                            format!("nothing from the worker in {:?}", wait.unwrap_or(now)),
                        )));
                    }
                },
            };
            match answer {
                Ok((Response::Progress { done, total }, _)) => {
                    if let Limit::Step(step) = limit {
                        wait = (done < total).then_some(step);
                    }
                    since = Instant::now();
                    on_progress(done, total);
                }
                Ok((Response::Opened, _)) => {
                    since = Instant::now();
                    if let Some(query) = query {
                        query.begin();
                    }
                }
                Ok(answer) => return Ok(answer),
                Err(error) => {
                    return Err(Broken(PdfError::internal(format!(
                        "the worker does not make sense: {error}"
                    ))));
                }
            }
        }
    }

    /// The bytes of memory that the process takes. Asked of the system at most now and then:
    /// some systems take milliseconds to tell.
    pub fn memory(&mut self) -> u64 {
        const AGAIN: Duration = Duration::from_millis(50);
        if self.memory.1.is_none_or(|asked| asked.elapsed() >= AGAIN) {
            let pid = sysinfo::Pid::from_u32(lock(&self.process.0).id());
            let memory = self.system.as_mut().and_then(|system| {
                system.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::Some(&[pid]),
                    true,
                    sysinfo::ProcessRefreshKind::nothing().with_memory(),
                );
                system.process(pid).map(sysinfo::Process::memory)
            });
            self.memory = (memory.unwrap_or(0), Some(Instant::now()));
        }
        self.memory.0
    }

    /// Takes and throws away the answer to a dropped request. False when there is none within
    /// `limit`.
    pub fn collect(&mut self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.answers.recv_timeout(left) {
                Ok(Ok((Response::Opened | Response::Progress { .. }, _))) => {}
                answer => return matches!(answer, Ok(Ok(_))),
            }
        }
    }

    fn crashed(&self) -> Broken {
        let mut child = lock(&self.process.0);
        // It has closed its output, so it is about to end: a moment of patience gives the true
        // reason instead of our kill.
        for _ in 0..40 {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = child.kill();
        let how = match child.wait() {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        drop(child);
        // Everything it wrote has been read once the other side is closed.
        while self.answers.recv().is_ok() {}
        if self.ready.load(Ordering::Relaxed) {
            Broken(PdfError::new(ErrorCode::WorkerCrashed, how))
        } else {
            // A system too old for it, a missing library: no file is to blame.
            Broken(PdfError::new(ErrorCode::WorkerUnavailable, how))
        }
    }
}

/// The worker is not usable any more, and why.
pub struct Broken(pub PdfError);

impl Drop for Worker {
    fn drop(&mut self) {
        let mut child = lock(&self.process.0);
        let _ = child.kill();
        // Until it is gone, Windows does not let us delete the files it had open.
        let _ = child.wait();
    }
}

fn read_answers(mut output: ChildStdout, sender: &mpsc::Sender<Answer>, ready: &AtomicBool) {
    loop {
        let answer = match protocol::read_frame(&mut output) {
            Ok(None) => return,
            // Cut in the middle of a frame: the worker died while it was answering.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return,
            Ok(Some((Response::Ready, _))) => {
                ready.store(true, Ordering::Relaxed);
                continue;
            }
            Ok(Some(answer)) => Ok(answer),
            Err(error) => Err(error),
        };
        let stop = answer.is_err();
        if sender.send(answer).is_err() || stop {
            return;
        }
    }
}

/// Set to any value to see what the workers print, while developing.
const STDERR_VARIABLE: &str = "PDFAPP_WORKER_STDERR";

fn spawn(program: &Path) -> io::Result<(Child, Requests, ChildStdout)> {
    // On macOS a socket exists for a moment before it is marked as not inheritable. If two
    // workers started in that moment, each could keep the other's input open.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = lock(&ONE_AT_A_TIME);

    let mut command = Command::new(program);
    command.stdout(Stdio::piped());
    command.stderr(if std::env::var_os(STDERR_VARIABLE).is_some() {
        Stdio::inherit()
    } else {
        Stdio::null()
    });

    #[cfg(unix)]
    let (mut child, requests) = {
        use std::os::unix::process::CommandExt;
        let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
        command.stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
        // Ctrl+C in a terminal reaches the whole group. Only the app must react to it: it
        // stops the workers and cleans up.
        command.process_group(0);
        (command.spawn()?, ours)
    };
    #[cfg(not(unix))]
    let (mut child, requests) = {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window behind the app, and no Ctrl+C from the terminal.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.stdin(Stdio::piped());
        let mut child = command.spawn()?;
        let requests = child.stdin.take().expect("the input is piped");
        (child, requests)
    };

    let output = child.stdout.take().expect("the output is piped");
    Ok((child, requests, output))
}
