//! What a desk asks of the engine.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;

use pdfapp_core::{
    Area, Bitmap, DocInfo, Engine, EngineConfig, FileOutcome, InputFile, JobEvent, JobHandle,
    JobSpec, Lang, Options, PageBoxes, PageChanges, PageLayers, PageText, PdfError, Query, ToolId,
};

use pdfapp_page::{Change, FontId, Letters, PieceId, Pieces, Warning};

use crate::photos::{PhotoConverter, readable};
use crate::private::{PrivateFolder, remove_abandoned};

/// What a desk asks of the engine. [`EngineService`] is the real one; tests put a false one in
/// its place.
///
/// `inspect` and `render` block, and are called from the threads of [`Background`]. They get
/// images too, by their name, as documents with one page.
///
/// [`Background`]: crate::Background
pub trait Service: Send + Sync + 'static {
    fn inspect(&self, file: &InputFile) -> Result<DocInfo, PdfError>;

    /// Draws a page, from 0, with the longest side of `max_px` pixels.
    fn render(&self, file: &InputFile, page: u32, max_px: u32) -> Result<Bitmap, PdfError>;

    /// Draws a rectangle of a page of a document, in one of its layers: see
    /// [`Engine::render_area_for`]. `None` when it was given up. This and those after it are for the
    /// editor of the pages: a false service without one leaves them out.
    fn render_area(
        &self,
        _file: &InputFile,
        _area: Area,
        _query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        Err(no_editor())
    }

    /// Which layers of a page, from 0, have something.
    fn page_layers(&self, _file: &InputFile, _page: u32) -> Result<PageLayers, PdfError> {
        Err(no_editor())
    }

    /// Where the lines of text of a page, from 0, are.
    fn text_lines(&self, _file: &InputFile, _page: u32) -> Result<PageText, PdfError> {
        Err(no_editor())
    }

    /// The lines of text and the images that are on a page, from 0, and that a person can change.
    fn pieces(&self, _file: &InputFile, _page: u32) -> Result<Pieces, PdfError> {
        Ok(Pieces {
            pieces: Vec::new(),
            is_complete: true,
        })
    }

    /// Like [`pieces`](Self::pieces), but `None` when the request was given up.
    fn pieces_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<Pieces>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        self.pieces(file, page).map(Some)
    }

    /// How a line of the original page is written, and what can be written in it. `None` when it was given
    /// up.
    fn letters(
        &self,
        _file: &InputFile,
        _piece: PieceId,
        _query: &Query,
    ) -> Result<Option<Letters>, PdfError> {
        Err(no_editor())
    }

    /// One piece of the original page alone, on a transparent ground, with `scale` pixels in a point: the
    /// part of the page that [`Piece::drawn_place`] says. `None` when it was given up.
    ///
    /// [`Piece::drawn_place`]: pdfapp_page::Piece::drawn_place
    fn picture_of(
        &self,
        _file: &InputFile,
        _piece: PieceId,
        _scale: f64,
        _query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        Err(no_editor())
    }

    /// The same to keep it, as when it is copied: with up to [`pdfapp_core::MOST_COPIED`] pixels.
    fn copy_of(
        &self,
        _file: &InputFile,
        _piece: PieceId,
        _scale: f64,
        _query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        Err(no_editor())
    }

    /// Like [`render`](Self::render), with some of the pieces of the page changed: for the small pictures
    /// beside the editor.
    fn render_with(
        &self,
        file: &InputFile,
        page: u32,
        max_px: u32,
        changes: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        if changes.list.is_empty() {
            return self.render(file, page, max_px);
        }
        Err(no_editor())
    }

    /// What will not come out as one expects of these changes of a page. `None` when it was given up.
    fn foresee(
        &self,
        _file: &InputFile,
        _page: u32,
        _changes: &[Change],
        _query: &Query,
    ) -> Result<Option<Vec<Warning>>, PdfError> {
        Ok(Some(Vec::new()))
    }

    /// Like [`render_area`](Self::render_area), with some of the pieces of the page changed, by the same
    /// code that saves them. Also for the layers over the page: a link or a highlight goes with its line.
    fn render_changed(
        &self,
        file: &InputFile,
        area: Area,
        changes: &PageChanges,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        if changes.list.is_empty() {
            return self.render_area(file, area, query);
        }
        Err(no_editor())
    }

    /// Like [`page_layers`](Self::page_layers), but `None` when the request was given up.
    fn page_layers_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageLayers>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        self.page_layers(file, page).map(Some)
    }

    /// Like [`text_lines`](Self::text_lines), but `None` when the request was given up.
    fn text_lines_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageText>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        self.text_lines(file, page).map(Some)
    }

    /// The form fields and annotations of a document that hide what is added to its pages.
    fn boxes_above(&self, _file: &InputFile) -> Result<Vec<PageBoxes>, PdfError> {
        Err(no_editor())
    }

    /// Draws an image file by itself, with what is transparent in it: see [`Engine::picture`].
    fn picture(&self, _file: &InputFile, _max_px: u32) -> Result<Bitmap, PdfError> {
        Err(no_editor())
    }

    /// Whether the app can write on pages: see [`FontId::check`].
    fn check_fonts(&self) -> Result<(), PdfError> {
        FontId::ALL
            .iter()
            .try_for_each(|font| font.check())
            .map_err(PdfError::from)
    }

    /// Starts a job. The events arrive one at a time from any thread, and
    /// [`JobEvent::Finished`] is always the last.
    fn submit(
        &self,
        job: JobSpec,
        on_event: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Box<dyn RunningJob>, PdfError>;

    /// Closes a file that was drawn: the engine keeps it open for a while.
    fn release(&self, path: &Path);

    /// What reads the photos that the engine does not, if there is something.
    fn photos(&self) -> Option<&dyn PhotoConverter> {
        None
    }
}

fn no_editor() -> PdfError {
    PdfError::internal("this service has no editor")
}

/// A job in progress. Letting it go does not stop it.
pub trait RunningJob: Send + Sync {
    /// Asks it to stop, and returns at once.
    fn cancel(&self);
}

impl RunningJob for JobHandle {
    fn cancel(&self) {
        JobHandle::cancel(self);
    }
}

/// The real engine. It is made the first time it is needed, in the background, so that the
/// window does not wait for it.
pub struct EngineService {
    worker: Option<PathBuf>,
    lang: Lang,
    photos: Option<Box<dyn PhotoConverter>>,
    engine: Mutex<Option<Arc<Engine>>>,
}

impl EngineService {
    /// With the worker that is beside the program of the app. `lang` is the language of the
    /// names of the results.
    pub fn new(lang: Lang) -> EngineService {
        EngineService {
            worker: None,
            lang,
            photos: None,
            engine: Mutex::default(),
        }
    }

    /// With a worker that is somewhere else.
    pub fn with_worker(worker: PathBuf, lang: Lang) -> EngineService {
        EngineService {
            worker: Some(worker),
            ..Self::new(lang)
        }
    }

    /// With the photos that the system of the computer reads.
    pub fn with_photos(self, photos: impl PhotoConverter) -> EngineService {
        EngineService {
            photos: Some(Box::new(photos)),
            ..self
        }
    }

    /// Makes the engine ready while the window opens, and removes what an app that was closed
    /// by force had left. Returns at once.
    pub fn prepare(self: &Arc<Self>) {
        let service = self.clone();
        thread::spawn(move || {
            // If it cannot be made, who asks for something is told why.
            let _ = service.engine();
            remove_abandoned(&std::env::temp_dir());
        });
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Engine>>> {
        self.engine
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn engine(&self) -> Result<Arc<Engine>, PdfError> {
        let mut made = self.lock();
        if let Some(engine) = &*made {
            return Ok(engine.clone());
        }
        let config = match &self.worker {
            Some(worker) => EngineConfig::new(worker),
            None => EngineConfig::beside_this_program()?,
        };
        let engine = Arc::new(Engine::new(EngineConfig {
            lang: self.lang,
            ..config
        })?);
        *made = Some(engine.clone());
        Ok(engine)
    }
}

impl Service for EngineService {
    fn inspect(&self, file: &InputFile) -> Result<DocInfo, PdfError> {
        self.engine()?.inspect(file)
    }

    fn render(&self, file: &InputFile, page: u32, max_px: u32) -> Result<Bitmap, PdfError> {
        self.engine()?.render(file, page, max_px)
    }

    fn render_area(
        &self,
        file: &InputFile,
        area: Area,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.engine()?.render_area_for(file, area, query)
    }

    fn page_layers(&self, file: &InputFile, page: u32) -> Result<PageLayers, PdfError> {
        self.engine()?.page_layers(file, page)
    }

    fn text_lines(&self, file: &InputFile, page: u32) -> Result<PageText, PdfError> {
        self.engine()?.text_lines(file, page)
    }

    fn page_layers_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageLayers>, PdfError> {
        self.engine()?.page_layers_for(file, page, query)
    }

    fn text_lines_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<PageText>, PdfError> {
        self.engine()?.text_lines_for(file, page, query)
    }

    fn pieces(&self, file: &InputFile, page: u32) -> Result<Pieces, PdfError> {
        let pieces = self.pieces_for(file, page, &Query::new())?;
        pieces.ok_or_else(|| PdfError::internal("nobody gave it up"))
    }

    fn pieces_for(
        &self,
        file: &InputFile,
        page: u32,
        query: &Query,
    ) -> Result<Option<Pieces>, PdfError> {
        self.engine()?.pieces_for(file, page, query)
    }

    fn letters(
        &self,
        file: &InputFile,
        piece: PieceId,
        query: &Query,
    ) -> Result<Option<Letters>, PdfError> {
        self.engine()?.letters_for(file, piece, query)
    }

    fn picture_of(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.engine()?.picture_of(file, piece, scale, query)
    }

    fn copy_of(
        &self,
        file: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.engine()?.copy_of(file, piece, scale, query)
    }

    fn render_with(
        &self,
        file: &InputFile,
        page: u32,
        max_px: u32,
        changes: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        self.engine()?.render_with(file, page, max_px, changes)
    }

    fn foresee(
        &self,
        file: &InputFile,
        page: u32,
        changes: &[Change],
        query: &Query,
    ) -> Result<Option<Vec<Warning>>, PdfError> {
        self.engine()?.foresee(file, page, changes, query)
    }

    fn render_changed(
        &self,
        file: &InputFile,
        area: Area,
        changes: &PageChanges,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.engine()?.render_changed(file, area, changes, query)
    }

    fn boxes_above(&self, file: &InputFile) -> Result<Vec<PageBoxes>, PdfError> {
        self.engine()?.boxes_above(file)
    }

    fn picture(&self, file: &InputFile, max_px: u32) -> Result<Bitmap, PdfError> {
        self.engine()?.picture(file, max_px)
    }

    fn submit(
        &self,
        job: JobSpec,
        on_event: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Box<dyn RunningJob>, PdfError> {
        Ok(Box::new(self.engine()?.submit(job, on_event)?))
    }

    fn release(&self, path: &Path) {
        // Without an engine nothing is open.
        let engine = self.lock().clone();
        if let Some(engine) = engine {
            engine.release(path);
        }
    }

    fn photos(&self) -> Option<&dyn PhotoConverter> {
        self.photos.as_deref()
    }
}

/// A document with an image as its only page, as "merge" would make it, in a folder of its own.
/// Blocks.
pub(crate) fn page_of_image(
    service: &dyn Service,
    image: &Path,
) -> Result<(PathBuf, PrivateFolder), PdfError> {
    let folder = PrivateFolder::new().map_err(|error| PdfError::writing(&error))?;
    let readable = readable(service, image, folder.path())?;
    let (sender, events) = mpsc::channel();
    let job = JobSpec {
        tool: ToolId::ImagesToPdf,
        inputs: vec![InputFile::new(readable)],
        options: Options::new(),
        dest: Some(folder.path().to_owned()),
    };
    let _job = service.submit(
        job,
        Box::new(move |event| {
            let _ = sender.send(event);
        }),
    )?;
    let mut outcome: Option<FileOutcome> = None;
    // Ends with the last event also when it goes without saying it.
    for event in events {
        match event {
            JobEvent::File(file) => outcome = Some(file),
            JobEvent::Finished { .. } => break,
            JobEvent::Progress { .. } => {}
        }
    }
    let outcome = outcome.ok_or_else(|| PdfError::internal("no page was made"))?;
    if let Some(error) = outcome.error {
        return Err(error);
    }
    let made = outcome.outputs.into_iter().next();
    let made = made.ok_or_else(|| PdfError::internal("no page was made"))?;
    // The result of the next job takes its name from this file.
    let mut name = image.file_stem().unwrap_or_default().to_owned();
    name.push(".pdf");
    let wanted = folder.path().join(name);
    if wanted != made {
        std::fs::rename(&made, &wanted).map_err(|error| PdfError::writing(&error))?;
    }
    Ok((wanted, folder))
}
