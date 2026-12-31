//! Runs jobs in worker processes.

mod job;
mod pool;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use pdfapp_page::{Change, Letters, PieceId, Pieces, Warning};

use crate::APP_NAME;
use crate::area::{Area, PageBoxes, PageLayers, PageText};
use crate::error::{ErrorCode, PdfError};
use crate::job::{Bitmap, DocInfo, InputFile, JobEvent, JobSpec};
use crate::protocol::{PageChanges, Request, Response};
use crate::query::Query;
use crate::sandbox::Sandbox;
use crate::stamp::Stamp;
use crate::texts::Lang;

pub use job::JobHandle;

use pool::{Lane, Pool, View};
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
    /// How long a worker that drew areas stays when nothing is asked of it: what it used of the
    /// memory is only given back when it ends.
    pub view_idle: Duration,
    /// What such a worker may take of the memory, in bytes: one that takes more is ended once
    /// it has answered, and another does the next page.
    pub view_memory: u64,
    /// The folders that do not reach the computer: nothing is written there, and a file that is
    /// missing there is told as one that cannot be seen.
    pub sandbox: Sandbox,
}

/// Many times what the largest page takes on a slow computer.
fn longest_page() -> Duration {
    // So that a test of an app has not to wait for a minute until a page is given up.
    #[cfg(debug_assertions)]
    if let Ok(Ok(seconds)) = std::env::var("PDFAPP_PAGE_SECONDS").map(|value| value.parse()) {
        return Duration::from_secs(seconds);
    }
    Duration::from_secs(60)
}

impl EngineConfig {
    pub fn new(worker: impl Into<PathBuf>) -> EngineConfig {
        EngineConfig {
            worker: worker.into(),
            max_workers: None,
            lang: Lang::system(),
            query_timeout: Duration::from_secs(60),
            page_timeout: longest_page(),
            view_idle: Duration::from_secs(12),
            view_memory: 256 << 20,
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
        Ok(EngineConfig::new(worker_beside(
            &program,
            std::env::consts::OS,
        )))
    }
}

/// Where the worker of a program is: beside it, except where an app keeps its command line alone.
/// In a Mac app it cannot be beside the window, whose name differs from its own only in the case.
/// On Windows the installer puts it in `bin`, the only folder it adds to the PATH, so that the
/// other programs and libraries are not exposed.
///
/// A worker elsewhere is taken only when the app is really there: a `bin` folder can be
/// anywhere, and whoever may write above it must not choose what this program runs.
fn worker_beside(program: &Path, system: &str) -> PathBuf {
    let name = format!("pdfapp-worker{}", std::env::consts::EXE_SUFFIX);
    let beside = program.with_file_name(&name);
    let folder = program.parent();
    let above = folder.and_then(Path::parent);
    // Where the app is, and its program.
    let app = match (folder, above) {
        (Some(folder), Some(above))
            if system == "macos" && folder.ends_with("Contents/Helpers") =>
        {
            Some((above.join("MacOS"), APP_NAME.to_owned()))
        }
        (Some(folder), Some(above)) if system == "windows" && folder.ends_with("bin") => {
            let program = format!("{APP_NAME}-desktop{}", std::env::consts::EXE_SUFFIX);
            Some((above.to_owned(), program))
        }
        _ => None,
    };
    match app {
        Some((app, program)) if !beside.is_file() && app.join(&program).is_file() => app.join(name),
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
            pool: Arc::new(
                Pool::new(config.worker.clone(), limit)
                    .viewers_within(config.view_idle, config.view_memory),
            ),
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
        self.render_with(file, page, max_px, &PageChanges::default())
    }

    /// Like [`Engine::render`], with some of the pieces of the page changed.
    pub fn render_with(
        &self,
        file: &InputFile,
        page: u32,
        max_px: u32,
        changes: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        self.check_images(changes)?;
        let request = Request::Render {
            input: file.clone(),
            page,
            max_px,
            changes: changes.clone(),
        };
        match self.query(file, &request)? {
            (Response::Bitmap { width, height }, rgba) => bitmap(width, height, rgba),
            _ => Err(unexpected()),
        }
    }

    /// Draws a rectangle of a page, in one of its layers. The pixels are RGBA with straight
    /// (not premultiplied) alpha; what is outside the page is transparent. Blocks: do not call
    /// it from the thread that draws.
    ///
    /// It draws the file as it is now: several rectangles put together must be asked for with
    /// [`Engine::render_area_for`] and a [`Query`] that expects one state of the file.
    pub fn render_area(&self, file: &InputFile, area: Area) -> Result<Bitmap, PdfError> {
        self.render_area_for(file, area, &Query::new())?
            .ok_or_else(unexpected)
    }

    /// Like [`Engine::render_area`], but `None` when the request was dropped.
    pub fn render_area_for(
        &self,
        file: &InputFile,
        area: Area,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.render_changed(file, area, &PageChanges::default(), query)
    }

    /// Like [`Engine::render_area_for`], with some of the pieces of the page changed, by the same code
    /// that saves them. Fails with the errors of the tool that saves, and with `file-changed` when a
    /// piece is not there any more.
    pub fn render_changed(
        &self,
        file: &InputFile,
        area: Area,
        changes: &PageChanges,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        area.check()?;
        self.check_images(changes)?;
        let request = Request::RenderArea {
            input: file.clone(),
            area,
            changes: changes.clone(),
        };
        match self.view(file, area.page, &request, query)? {
            Some((Response::Bitmap { width, height }, rgba)) => {
                bitmap(width, height, rgba).map(Some)
            }
            None => Ok(None),
            Some(_) => Err(unexpected()),
        }
    }

    /// Which layers of a page have something, 0-based, and whether they are exact. Blocks: do
    /// not call it from the thread that draws.
    pub fn page_layers(&self, file: &InputFile, page: u32) -> Result<PageLayers, PdfError> {
        self.page_layers_for(file, page, &Query::new())?
            .ok_or_else(unexpected)
    }

    /// Like [`Engine::page_layers`], but `None` when the request was dropped.
    pub fn page_layers_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageLayers>, PdfError> {
        let request = Request::PageLayers {
            input: file.clone(),
            page,
        };
        match self.view(file, page, &request, query)? {
            Some((Response::Layers(layers), _)) => Ok(Some(layers)),
            None => Ok(None),
            Some(_) => Err(unexpected()),
        }
    }

    /// Where the lines of text of a page are, 0-based. None for a page without text, such as a
    /// scan or an image. Blocks: do not call it from the thread that draws.
    pub fn text_lines(&self, file: &InputFile, page: u32) -> Result<PageText, PdfError> {
        self.text_lines_for(file, page, &Query::new())?
            .ok_or_else(unexpected)
    }

    /// Like [`Engine::text_lines`], but `None` when the request was dropped.
    pub fn text_lines_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageText>, PdfError> {
        let request = Request::TextLines {
            input: file.clone(),
            page,
        };
        match self.view(file, page, &request, query)? {
            Some((Response::Text(text), _)) => Ok(Some(text)),
            None => Ok(None),
            Some(_) => Err(unexpected()),
        }
    }

    /// The boxes of the form fields and annotations that hide what is added to the pages: only
    /// for the pages that have some. Blocks, and reads the whole document once: do not call it
    /// from the thread that draws.
    pub fn boxes_above(&self, file: &InputFile) -> Result<Vec<PageBoxes>, PdfError> {
        let request = Request::BoxesAbove {
            input: file.clone(),
        };
        match self.query(file, &request)? {
            (Response::Boxes(boxes), _) => Ok(boxes),
            _ => Err(unexpected()),
        }
    }

    /// Draws an image file upright, with its longest side of at most `max_px` pixels, and what is
    /// transparent in it still transparent: straight alpha. A smaller image is not made larger.
    /// Blocks: do not call it from the thread that draws.
    pub fn picture(&self, file: &InputFile, max_px: u32) -> Result<Bitmap, PdfError> {
        let request = Request::Picture {
            input: file.clone(),
            max_px,
        };
        match self.query(file, &request)? {
            (Response::Bitmap { width, height }, rgba) => bitmap(width, height, rgba),
            _ => Err(unexpected()),
        }
    }

    /// The lines of text and the images of a page, 0-based, that a person can change. `None` when the
    /// request was dropped, here and below. All of these block.
    pub fn pieces_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<Pieces>, PdfError> {
        let request = Request::Pieces {
            input: file.clone(),
            page,
        };
        match self.view(file, page, &request, query)? {
            Some((Response::Pieces(pieces), _)) => {
                let is_of_page = pieces.pieces.iter().all(|piece| piece.id.page.0 == page);
                is_of_page.then_some(Some(pieces)).ok_or_else(unexpected)
            }
            None => Ok(None),
            _ => Err(unexpected()),
        }
    }

    /// How a line of a page is written, and what can be written in it.
    pub fn letters_for(
        &self,
        file: &InputFile,
        piece: PieceId,
        query: &Query,
    ) -> Result<Option<Letters>, PdfError> {
        let request = Request::Letters {
            input: file.clone(),
            piece,
        };
        match self.view(file, piece.page.0, &request, query)? {
            Some((Response::Letters(letters), _)) => Ok(Some(letters)),
            None => Ok(None),
            _ => Err(unexpected()),
        }
    }

    /// One piece of a page alone, on nothing, with `scale` pixels in a point, or fewer for a large one:
    /// the part of the page that [`pdfapp_page::Piece::drawn_place`] says. The pixels are RGBA with
    /// straight alpha.
    pub fn picture_of(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.piece_alone(file, piece, scale, false, query)
    }

    /// The same to keep it, as when it is copied: with up to [`MOST_COPIED`](crate::MOST_COPIED) pixels.
    pub fn copy_of(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.piece_alone(file, piece, scale, true, query)
    }

    fn piece_alone(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        is_copy: bool,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        if !(scale.is_finite() && scale > 0.0) {
            let detail = format!("a piece at a scale of {scale}");
            return Err(PdfError::new(ErrorCode::RenderFailed, detail));
        }
        let request = Request::PictureOf {
            input: file.clone(),
            piece,
            scale,
            is_copy,
        };
        match self.view(file, piece.page.0, &request, query)? {
            Some((Response::Bitmap { width, height }, rgba)) => {
                bitmap(width, height, rgba).map(Some)
            }
            None => Ok(None),
            _ => Err(unexpected()),
        }
    }

    /// What will not come out as a person expects of the changes of a page, 0-based.
    pub fn foresee(
        &self,
        file: &InputFile,
        page: u32,
        changes: &[Change],
        query: &Query,
    ) -> Result<Option<Vec<Warning>>, PdfError> {
        let request = Request::Foresee {
            input: file.clone(),
            page,
            changes: changes.to_vec(),
        };
        match self.view(file, page, &request, query)? {
            Some((Response::Warnings(warnings), _)) => Ok(Some(warnings)),
            None => Ok(None),
            _ => Err(unexpected()),
        }
    }

    fn check_images(&self, changes: &PageChanges) -> Result<(), PdfError> {
        let mut images = changes.images.iter();
        images.try_for_each(|image| check_seen(&self.config.sandbox, &image.path))
    }

    /// How many requests about a page wait for a worker. For the tests, which cannot know it otherwise
    /// than by letting some time pass.
    #[doc(hidden)]
    pub fn waiting(&self) -> usize {
        self.pool.waiting()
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
        let view = View::of(&file.path);
        let mut lease = self
            .pool
            .lease(Lane::Interactive, Some(view), None, None)?
            .ok_or_else(|| PdfError::internal("a query was cancelled"))?;
        let limit = Limit::Answer(self.config.query_timeout);
        lease.ask(request, limit, None, |_, _| {})
    }

    /// A request about one page, which can be dropped. One page is drawn by one worker at a
    /// time: a second request for it waits, and then finds it drawn.
    fn view(
        &self,
        file: &InputFile,
        page: u32,
        request: &Request,
        query: &Query,
    ) -> Result<Option<(Response, Vec<u8>)>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        check_unchanged(file, query)?;
        check_seen(&self.config.sandbox, &file.path)?;
        let view = View {
            file: &file.path,
            page: Some(page),
        };
        let lease = self
            .pool
            .lease(Lane::Interactive, Some(view), None, Some(query))?;
        let Some(mut lease) = lease else {
            return Ok(None);
        };
        let limit = Limit::Answer(self.config.query_timeout);
        let answer = lease.ask(request, limit, Some(query), |_, _| {});
        // At once, even if the worker is still drawing.
        if query.is_cancelled() {
            return Ok(None);
        }
        // Looked at again: the file may have changed while it was read.
        check_unchanged(file, query)?;
        Ok(match answer? {
            (Response::Cancelled, _) => None,
            answer => Some(answer),
        })
    }
}

fn bitmap(width: u32, height: u32, rgba: Vec<u8>) -> Result<Bitmap, PdfError> {
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(unexpected());
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
    })
}

fn check_unchanged(file: &InputFile, query: &Query) -> Result<(), PdfError> {
    match query.expected {
        Some(expected) if Stamp::of(&file.path) != Some(expected) => Err(PdfError::new(
            ErrorCode::FileChanged,
            "the file is not in the expected state",
        )),
        _ => Ok(()),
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

    /// A folder with these files, and where the program `x` in `program` finds its worker.
    fn found(files: &[&str], program: &str, system: &str) -> String {
        let folder = tempfile::tempdir().unwrap();
        for file in files.iter().chain([&program]) {
            let file = folder.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, []).unwrap();
        }
        let worker = worker_beside(&folder.path().join(program), system);
        let worker = worker
            .strip_prefix(folder.path())
            .unwrap()
            .with_extension("");
        worker.to_str().unwrap().replace('\\', "/")
    }

    fn exe(name: &str) -> String {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn the_command_line_alone_in_bin_uses_the_worker_of_the_app_on_windows_only() {
        let app = exe(&format!("{APP_NAME}-desktop"));
        let installed = [app.as_str()];
        let of = |files: &[&str], system| found(files, "a/bin/x", system);
        let in_a = installed.map(|file| format!("a/{file}"));
        let in_a = [in_a[0].as_str()];
        assert_eq!(of(&in_a, "windows"), "a/pdfapp-worker");
        // A `bin` folder of the person, with a worker that someone left above it.
        let planted = exe("a/pdfapp-worker");
        assert_eq!(of(&[&planted], "windows"), "a/bin/pdfapp-worker");
        assert_eq!(of(&in_a, "linux"), "a/bin/pdfapp-worker");
        assert_eq!(of(&in_a, "macos"), "a/bin/pdfapp-worker");
        // Beside comes first.
        let beside = exe("a/bin/pdfapp-worker");
        assert_eq!(of(&[in_a[0], &beside], "windows"), "a/bin/pdfapp-worker");
    }

    #[test]
    fn the_command_line_inside_a_mac_app_uses_the_worker_of_the_app() {
        let app = format!("a.app/Contents/MacOS/{APP_NAME}");
        let of = |files: &[&str], system| found(files, "a.app/Contents/Helpers/x", system);
        assert_eq!(of(&[&app], "macos"), "a.app/Contents/MacOS/pdfapp-worker");
        assert_eq!(of(&[], "macos"), "a.app/Contents/Helpers/pdfapp-worker");
        assert_eq!(of(&[&app], "linux"), "a.app/Contents/Helpers/pdfapp-worker");
    }
}
