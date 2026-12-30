//! A job from start to end: divides it among the workers, puts the results in place, reports.

use std::collections::VecDeque;
use std::fs;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use tempfile::TempDir;

use crate::APP_NAME;
use crate::catalog::{Grouping, ToolSpec};
use crate::error::{ErrorCode, PdfError};
use crate::job::{FileOutcome, InputFile, JobEvent, JobSpec};
use crate::naming::{self, Suffix};
use crate::notice::Notice;
use crate::options::Options;
use crate::protocol::{ProducedFile, Request, Response, RunRequest};
use crate::sandbox::Sandbox;
use crate::stamp::Stamp;
use crate::texts::Lang;

use super::pool::{CancelToken, Lane, Lease, Pool};
use super::worker::Limit;
use super::{lock, unexpected};

/// A job in progress. Dropping it does not stop the job.
pub struct JobHandle {
    shared: Arc<Shared>,
}

/// What the handle and the job both see.
struct Shared {
    units: Vec<CancelToken>,
    finished: Mutex<bool>,
    changed: Condvar,
}

impl JobHandle {
    /// Stops the job as soon as possible and returns at once. Finished results stay. The job
    /// is over, and its temporary files are gone, when `Finished` arrives.
    pub fn cancel(&self) {
        for unit in &self.shared.units {
            unit.cancel();
        }
    }

    /// Waits until after `Finished`. Do not call it from the event callback.
    pub fn wait(&self) {
        let mut finished = lock(&self.shared.finished);
        while !*finished {
            finished = self
                .shared
                .changed
                .wait(finished)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    pub fn is_finished(&self) -> bool {
        *lock(&self.shared.finished)
    }
}

type OnEvent = Box<dyn Fn(JobEvent) + Send + Sync>;

pub fn start(
    pool: Arc<Pool>,
    lang: Lang,
    page_timeout: Duration,
    sandbox: Sandbox,
    spec: JobSpec,
    on_event: OnEvent,
) -> Result<JobHandle, PdfError> {
    let tool = spec.tool.spec();
    let options = spec.options.validated(tool)?;
    if spec.inputs.len() < tool.min_files {
        return Err(PdfError::new(
            ErrorCode::TooFewFiles,
            format!("{} files, at least {}", spec.inputs.len(), tool.min_files),
        )
        .arg(tool.min_files));
    }
    if let Some(max) = tool.max_files.filter(|&max| spec.inputs.len() > max) {
        return Err(PdfError::new(
            ErrorCode::TooManyFiles,
            format!("{} files, at most {max}", spec.inputs.len()),
        )
        .arg(max));
    }

    let groups: Vec<Vec<InputFile>> = match tool.grouping {
        Grouping::PerFile => spec.inputs.into_iter().map(|input| vec![input]).collect(),
        Grouping::Together => vec![spec.inputs],
    };
    let count = groups.len();
    let shared = Arc::new(Shared {
        units: groups
            .iter()
            .map(|_| CancelToken::new(pool.clone()))
            .collect(),
        finished: Mutex::new(false),
        changed: Condvar::new(),
    });
    let job = Job {
        lang,
        page_timeout,
        tool,
        options,
        dest: spec.dest,
        sandbox,
        queue: Mutex::new(Queue {
            pieces: (0..count).map(Piece::Whole).collect(),
            unfinished: count,
        }),
        queue_changed: Condvar::new(),
        units: groups.into_iter().map(Unit::new).collect(),
        shared: shared.clone(),
        reporter: Reporter::new(on_event, count),
        pool,
    };
    thread::spawn(move || job.run());
    Ok(JobHandle { shared })
}

/// Progress steps of each unit.
const SCALE: u32 = 1000;

/// Dividing a short document costs more than it saves.
const MIN_PAGES_PER_SPAN: u32 = 4;

struct Job {
    pool: Arc<Pool>,
    lang: Lang,
    page_timeout: Duration,
    tool: &'static ToolSpec,
    options: Options,
    dest: Option<PathBuf>,
    sandbox: Sandbox,
    /// What gives one outcome: a file, or all the files together.
    units: Vec<Unit>,
    queue: Mutex<Queue>,
    queue_changed: Condvar,
    shared: Arc<Shared>,
    reporter: Reporter,
}

struct Queue {
    pieces: VecDeque<Piece>,
    /// Pieces queued or running. A running piece can still add others.
    unfinished: usize,
}

/// What one worker does in one go.
enum Piece {
    Whole(usize),
    /// Some pages of the only file of a unit.
    Span {
        unit: usize,
        index: usize,
        pages: Range<u32>,
    },
}

struct Unit {
    inputs: Vec<InputFile>,
    state: Mutex<UnitState>,
}

#[derive(Default)]
struct UnitState {
    /// How the files were before anything read them, in their order.
    before: Vec<Option<Stamp>>,
    /// Removes itself, with everything inside, when dropped.
    staging: Option<TempDir>,
    /// One per piece, in the order of the pages.
    parts: Vec<Part>,
    unfinished: usize,
    error: Option<PdfError>,
}

#[derive(Default)]
struct Part {
    files: Vec<ProducedFile>,
    notices: Vec<Notice>,
    /// Out of `SCALE`.
    progress: u32,
}

impl Unit {
    fn new(inputs: Vec<InputFile>) -> Unit {
        Unit {
            inputs,
            state: Mutex::new(UnitState {
                parts: vec![Part::default()],
                unfinished: 1,
                ..UnitState::default()
            }),
        }
    }
}

impl UnitState {
    fn average_progress(&self) -> u32 {
        let sum: u64 = self.parts.iter().map(|part| u64::from(part.progress)).sum();
        (sum / self.parts.len().max(1) as u64) as u32
    }
}

/// Why a piece has no result.
enum Stop {
    Cancelled,
    Failed(PdfError),
}

impl From<PdfError> for Stop {
    fn from(error: PdfError) -> Self {
        Stop::Failed(error)
    }
}

impl Job {
    fn run(self) {
        let threads = if self.tool.parallel_pages.is_some() {
            self.pool.job_limit()
        } else {
            self.pool.job_limit().min(self.units.len())
        };
        thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| self.work());
            }
        });
        let mut left_out = false;
        for unit in &self.units {
            let state = std::mem::take(&mut *lock(&unit.state));
            if state.unfinished > 0 {
                left_out = true;
                if let Some(staging) = state.staging {
                    remove_folder(staging);
                }
            }
        }
        self.reporter.finished(left_out);
        *lock(&self.shared.finished) = true;
        self.shared.changed.notify_all();
    }

    fn work(&self) {
        while let Some(piece) = self.next_piece() {
            let (unit, index) = match &piece {
                Piece::Whole(unit) => (*unit, 0),
                Piece::Span { unit, index, .. } => (*unit, *index),
            };
            let result = self.process(&piece);
            self.piece_done(unit, index, result);
            let mut queue = lock(&self.queue);
            queue.unfinished -= 1;
            if queue.unfinished == 0 {
                self.queue_changed.notify_all();
            }
        }
    }

    fn next_piece(&self) -> Option<Piece> {
        let mut queue = lock(&self.queue);
        loop {
            if let Some(piece) = queue.pieces.pop_front() {
                return Some(piece);
            }
            if queue.unfinished == 0 {
                return None;
            }
            queue = self
                .queue_changed
                .wait(queue)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// Returns `None` when the unit was divided: its pieces are in the queue.
    fn process(&self, piece: &Piece) -> Result<Option<Part>, Stop> {
        let (Piece::Whole(unit) | Piece::Span { unit, .. }) = *piece;
        let cancel = &self.shared.units[unit];
        if let Piece::Whole(_) = piece {
            self.check_folders(unit)?;
            lock(&self.units[unit].state).before = self.stamps(unit);
        }
        let mut lease = self
            .pool
            .lease(Lane::Job, None, Some(cancel), None)?
            .ok_or(Stop::Cancelled)?;
        let (index, pages) = match piece {
            Piece::Span { index, pages, .. } => (*index, Some(pages.clone())),
            Piece::Whole(_) => {
                let spans = self.divide(unit, &mut lease)?;
                // Only now: until a worker has been told about the folder, nobody would remove
                // it if the app were killed, and dividing can take long.
                let staging = self.create_staging(unit)?;
                lock(&self.units[unit].state).staging = Some(staging);
                if spans.len() > 1 {
                    self.queue_spans(unit, spans);
                    return Ok(None);
                }
                (0, None)
            }
        };
        self.run_tool(unit, index, pages, &mut lease).map(Some)
    }

    /// Before anything is opened: the files must be seen, and the results must reach the
    /// computer.
    fn check_folders(&self, unit: usize) -> Result<(), PdfError> {
        for (index, input) in self.units[unit].inputs.iter().enumerate() {
            super::check_seen(&self.sandbox, &input.path).map_err(|error| error.at_input(index))?;
        }
        let folder = self.folder(unit);
        if self.sandbox.hides(folder) {
            let detail = format!("{} is a private folder", folder.display());
            return Err(PdfError::new(ErrorCode::DestinationNotVisible, detail));
        }
        Ok(())
    }

    fn stamps(&self, unit: usize) -> Vec<Option<Stamp>> {
        let inputs = self.units[unit].inputs.iter();
        inputs.map(|input| Stamp::of(&input.path)).collect()
    }

    /// Files are read more than once, and by more than one worker: when another program writes
    /// in one meanwhile, pages can be missing without anybody noticing, or an error can be
    /// about something that is not true any more.
    fn check_unchanged(
        &self,
        unit: usize,
        before: &[Option<Stamp>],
        error: Option<PdfError>,
    ) -> Option<PdfError> {
        let now = self.stamps(unit);
        let changed = before.iter().zip(&now).position(|(before, now)| {
            // An error about a file that is gone says so already.
            before != now && (now.is_some() || error.is_none())
        });
        let Some(index) = changed else {
            return error;
        };
        let detail = match error {
            Some(error) => format!("changed while it was read; then {error}"),
            None => "changed while it was read".to_owned(),
        };
        Some(PdfError::new(ErrorCode::FileChanged, detail).at_input(index))
    }

    /// The temporary folder is in the destination, so that putting a file in place is only a
    /// change of name and cannot stop halfway.
    fn create_staging(&self, unit: usize) -> Result<TempDir, PdfError> {
        let mut folder = self.folder(unit);
        if folder.as_os_str().is_empty() {
            folder = Path::new(".");
        }
        tempfile::Builder::new()
            .prefix(&format!(".{APP_NAME}-"))
            .tempdir_in(folder)
            .map_err(|error| PdfError::writing(&error))
    }

    /// Where the results go. Empty for the current folder, as in `Path::parent`.
    fn folder(&self, unit: usize) -> &Path {
        self.dest
            .as_deref()
            .or_else(|| self.units[unit].inputs[0].path.parent())
            .unwrap_or(Path::new(""))
    }

    /// How to share the pages of a long document among the workers, when the tool allows it.
    /// Less than two parts mean that one worker does everything.
    fn divide(&self, unit: usize, lease: &mut Lease) -> Result<Vec<Range<u32>>, Stop> {
        let workers = self.pool.job_limit() as u32;
        let applies = |when| self.options.holds(when);
        if workers < 2 || !self.tool.parallel_pages.is_some_and(applies) {
            return Ok(Vec::new());
        }
        let request = Request::Inspect {
            input: self.units[unit].inputs[0].clone(),
        };
        let count =
            match lease.ask_unless(&self.shared.units[unit], &request, Limit::None, |_, _| {}) {
                None => return Err(Stop::Cancelled),
                Some(Err(error)) => return Err(error.into()),
                Some(Ok((Response::Info(info), _))) => info.page_count(),
                Some(Ok(_)) => return Err(unexpected().into()),
            };
        Ok(divide_pages(count, workers))
    }

    fn queue_spans(&self, unit: usize, spans: Vec<Range<u32>>) {
        let mut state = lock(&self.units[unit].state);
        state.unfinished += spans.len();
        state.parts = spans.iter().map(|_| Part::default()).collect();
        drop(state);
        let mut queue = lock(&self.queue);
        queue.unfinished += spans.len();
        // In front: finish this file before starting another.
        for (index, pages) in spans.into_iter().enumerate().rev() {
            queue.pieces.push_front(Piece::Span { unit, index, pages });
        }
        drop(queue);
        self.queue_changed.notify_all();
    }

    fn run_tool(
        &self,
        unit: usize,
        index: usize,
        pages: Option<Range<u32>>,
        lease: &mut Lease,
    ) -> Result<Part, Stop> {
        let staging = match &lock(&self.units[unit].state).staging {
            Some(staging) => staging.path().to_owned(),
            None => return Err(PdfError::internal("the temporary folder is gone").into()),
        };
        let first_page = pages.as_ref().map_or(0, |pages| pages.start);
        let draws = self
            .tool
            .draws_pages
            .is_some_and(|when| self.options.holds(when));
        let limit = if draws {
            Limit::Step(self.page_timeout)
        } else {
            Limit::None
        };
        let request = Request::Run(RunRequest {
            tool: self.tool.id,
            inputs: self.units[unit].inputs.clone(),
            options: self.options.clone(),
            pages,
            temp_dir: staging,
            temp_prefix: format!("{index}-"),
        });
        // Pages finished by this worker: the next one is that on which it may get stuck.
        let mut drawn = 0;
        let on_progress = |done: u32, total: u32| {
            drawn = done;
            let progress = u64::from(done.min(total)) * u64::from(SCALE) / u64::from(total.max(1));
            let mut state = lock(&self.units[unit].state);
            state.parts[index].progress = progress as u32;
            let average = state.average_progress();
            drop(state);
            self.reporter.progress(unit, average);
        };
        match lease.ask_unless(&self.shared.units[unit], &request, limit, on_progress) {
            None => Err(Stop::Cancelled),
            Some(Err(error)) if draws && error.code == ErrorCode::TimedOut => {
                let page = first_page + drawn + 1;
                Err(PdfError::new(ErrorCode::PageTimedOut, error.detail)
                    .arg(page)
                    .into())
            }
            Some(Err(error)) => Err(error.into()),
            Some(Ok((Response::Done { files, notices }, _))) => Ok(Part {
                files,
                notices,
                progress: SCALE,
            }),
            Some(Ok(_)) => Err(unexpected().into()),
        }
    }

    fn piece_done(&self, unit_index: usize, index: usize, result: Result<Option<Part>, Stop>) {
        let unit = &self.units[unit_index];
        let mut state = lock(&unit.state);
        match result {
            Ok(None) => {}
            Ok(Some(part)) => state.parts[index] = part,
            // Counted as unfinished for ever, unless the unit has failed.
            Err(Stop::Cancelled) => {
                if state.error.is_none() {
                    state.unfinished += 1;
                }
            }
            Err(Stop::Failed(error)) => {
                if state.error.is_none() {
                    state.error = Some(error);
                    drop(state);
                    // The other pieces of this file are now useless.
                    self.shared.units[unit_index].cancel();
                    state = lock(&unit.state);
                }
            }
        }
        state.unfinished -= 1;
        if state.unfinished > 0 {
            return;
        }
        let UnitState {
            before,
            staging,
            parts,
            error,
            ..
        } = std::mem::take(&mut *state);
        drop(state);

        let error = self.check_unchanged(unit_index, &before, error);
        let outcome = self.outcome(unit_index, staging, parts, error);
        self.reporter.progress(unit_index, SCALE);
        self.reporter.file(outcome);
    }

    fn outcome(
        &self,
        unit: usize,
        staging: Option<TempDir>,
        parts: Vec<Part>,
        error: Option<PdfError>,
    ) -> FileOutcome {
        let inputs: Vec<PathBuf> = self.units[unit]
            .inputs
            .iter()
            .map(|input| input.path.clone())
            .collect();
        let mut notices = Vec::new();
        let mut files = Vec::new();
        for part in parts {
            files.extend(part.files);
            for notice in part.notices {
                notice.merge_into(&mut notices);
            }
        }
        let placed = match (error, &staging) {
            (Some(error), _) => Err(error),
            (None, None) => Err(PdfError::internal("the temporary folder is gone")),
            (None, Some(staging)) => self.place(unit, staging.path(), &files),
        };
        if let Some(staging) = staging {
            remove_folder(staging);
        }
        let (outputs, error) = match placed {
            Ok(outputs) => (outputs, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        if error.is_some() {
            notices.clear();
        }
        FileOutcome {
            bytes_before: total_size(&inputs),
            bytes_after: total_size(&outputs),
            inputs,
            outputs,
            error,
            notices,
        }
    }

    /// Moves the results to their final names: all of them, or none.
    fn place(
        &self,
        unit: usize,
        staging: &Path,
        files: &[ProducedFile],
    ) -> Result<Vec<PathBuf>, PdfError> {
        let suffixes: Vec<Suffix> = files.iter().map(|file| file.suffix.clone()).collect();
        let stems = naming::result_stems(
            &self.units[unit].inputs[0].path,
            self.tool.id,
            &suffixes,
            self.lang,
        );
        let mut placed = Vec::new();
        for (file, stem) in files.iter().zip(stems) {
            let result = temp_file(staging, file).and_then(|temp| {
                keep_private(&temp, &self.units[unit].inputs)
                    .map_err(|error| PdfError::writing(&error))?;
                naming::publish(&temp, self.folder(unit), &stem, &file.ext)
                    .map_err(|error| PdfError::writing(&error))
            });
            match result {
                Ok(target) => placed.push(target),
                Err(error) => {
                    for target in &placed {
                        let _ = fs::remove_file(target);
                    }
                    return Err(error);
                }
            }
        }
        Ok(placed)
    }
}

/// Checks what the worker says before moving anything.
fn temp_file(staging: &Path, file: &ProducedFile) -> Result<PathBuf, PdfError> {
    let simple = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
            && !text.starts_with('.')
    };
    let temp = staging.join(&file.temp_name);
    if simple(&file.temp_name)
        && simple(&file.ext)
        // Not `is_file`, which follows links.
        && fs::symlink_metadata(&temp).is_ok_and(|meta| meta.is_file())
    {
        Ok(temp)
    } else {
        Err(PdfError::internal(
            "the worker named a file it did not write",
        ))
    }
}

/// Whoever could not read an original must not read the result. The permissions are those that
/// a new file gets, minus those that some original does not give. The owner can always read and
/// write the new file.
#[cfg(unix)]
fn keep_private(temp: &Path, inputs: &[InputFile]) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    const OWNER: u32 = 0o600;
    let mode = |path: &Path| fs::metadata(path).map(|meta| meta.permissions().mode() & 0o777);
    let new = mode(temp)?;
    let kept = inputs
        .iter()
        // An original that has disappeared in the meantime could have been private.
        .map(|input| mode(&input.path).unwrap_or(OWNER))
        .fold(new, |kept, mode| kept & mode)
        | OWNER;
    if kept != new {
        fs::set_permissions(temp, fs::Permissions::from_mode(kept))?;
    }
    Ok(())
}

/// On Windows a new file takes the permissions of its folder.
#[cfg(not(unix))]
fn keep_private(_temp: &Path, _inputs: &[InputFile]) -> std::io::Result<()> {
    Ok(())
}

/// An antivirus may hold a new file for a moment on Windows.
fn remove_folder(folder: TempDir) {
    let path = folder.keep();
    for attempt in 0..20 {
        match fs::remove_dir_all(&path) {
            Ok(()) => return,
            Err(_) if !path.exists() => return,
            Err(_) => thread::sleep(std::time::Duration::from_millis(5 * attempt)),
        }
    }
}

fn total_size(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .filter_map(|path| fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum()
}

fn divide_pages(count: u32, workers: u32) -> Vec<Range<u32>> {
    let spans = (count / MIN_PAGES_PER_SPAN).clamp(1, workers);
    let at = |index: u32| (u64::from(count) * u64::from(index) / u64::from(spans)) as u32;
    (0..spans).map(|index| at(index)..at(index + 1)).collect()
}

/// Calls back one event at a time.
struct Reporter {
    on_event: OnEvent,
    state: Mutex<Progress>,
}

struct Progress {
    /// Out of `SCALE`.
    units: Vec<u32>,
    done: u32,
}

impl Reporter {
    fn new(on_event: OnEvent, units: usize) -> Reporter {
        Reporter {
            on_event,
            state: Mutex::new(Progress {
                units: vec![0; units],
                done: 0,
            }),
        }
    }

    fn send(&self, event: JobEvent) {
        // A panic of the caller must not leave the job without an end.
        let _ = catch_unwind(AssertUnwindSafe(|| (self.on_event)(event)));
    }

    /// Several workers report at once, so a number can arrive late: it never goes back.
    fn progress(&self, unit: usize, progress: u32) {
        let mut state = lock(&self.state);
        let more = progress.saturating_sub(state.units[unit]);
        if more == 0 {
            return;
        }
        state.units[unit] = progress;
        state.done = state.done.saturating_add(more);
        self.send(JobEvent::Progress {
            done: state.done,
            total: SCALE.saturating_mul(state.units.len() as u32),
        });
    }

    fn file(&self, outcome: FileOutcome) {
        let _guard = lock(&self.state);
        self.send(JobEvent::File(outcome));
    }

    fn finished(&self, cancelled: bool) {
        let _guard = lock(&self.state);
        self.send(JobEvent::Finished { cancelled });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_divided_without_gaps() {
        let bounds = |count, workers| -> Vec<(u32, u32)> {
            let spans = divide_pages(count, workers);
            spans.iter().map(|span| (span.start, span.end)).collect()
        };
        assert_eq!(bounds(3, 8), [(0, 3)]);
        assert_eq!(bounds(0, 8), [(0, 0)]);
        assert_eq!(bounds(9, 8), [(0, 4), (4, 9)]);
        assert_eq!(bounds(100, 3), [(0, 33), (33, 66), (66, 100)]);
    }
}
