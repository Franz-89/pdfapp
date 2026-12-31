//! A desk with a false engine, where everything happens on the thread of the test and only
//! when it says so.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use pdfapp_core::{
    Area, Bitmap, DocInfo, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec, Lang, Layer,
    PageBoxes, PageChanges, PageLayers, PageSize, PageText, PdfError, Query, Secret, ToolId, texts,
};
use pdfapp_desk::{
    AdviceKind, Background, Desk, DeskEvent, FileId, FileState, PhotoConverter, Preferences,
    RunningJob, Service,
};
use pdfapp_page::{
    Change, Color, Letter, Letters, Matrix, Piece, PieceId, Pieces, Rect, Style, Warning, Written,
};
use tempfile::TempDir;

use crate::photos::FakePhotos;

pub type OnEvent = Arc<dyn Fn(JobEvent) + Send + Sync>;

/// An engine that answers what the test says, by the name of the file.
#[derive(Default)]
pub struct FakeService {
    pub says: Mutex<Says>,
    pub is_cancelled: Arc<AtomicBool>,
    pub photos: Option<FakePhotos>,
}

#[derive(Default)]
pub struct Says {
    pub documents: HashMap<String, DocInfo>,
    pub passwords: HashMap<String, String>,
    pub broken: HashSet<String>,
    pub refusal: Option<PdfError>,
    /// The fonts of the app are not where they should be.
    pub lacks_fonts: bool,
    pub job: Option<JobSpec>,
    pub on_event: Option<OnEvent>,
    pub released: Vec<PathBuf>,
    pub inspected: usize,
    /// The names and the pages drawn.
    pub drawn: Vec<(String, u32)>,
    /// The tiles of pages drawn for the editor, and those given up before.
    pub areas: Vec<Area>,
    pub given_up: usize,
    /// The pages that cannot be drawn.
    pub dead_pages: HashSet<u32>,
    pub layers: HashMap<u32, PageLayers>,
    pub texts: HashMap<u32, PageText>,
    pub boxes: Vec<PageBoxes>,
    /// What was already on each page. See [`color_of`].
    pub pieces: HashMap<u32, Vec<Piece>>,
    pub pieces_asked: Vec<u32>,
    /// The tiles drawn with some changes.
    pub changed_areas: Vec<(Area, Vec<Change>)>,
    /// The files of the new images with which pages were drawn.
    pub new_images: std::collections::BTreeSet<String>,
    /// Pieces drawn alone, and how sharp.
    pub alone: Vec<(PieceId, f64)>,
    /// The same to copy them.
    pub copied: Vec<(PieceId, f64)>,
    pub letters_asked: Vec<PieceId>,
    /// The same with those that were given up or lost.
    pub letters_begun: usize,
    /// The engine is wrong about the letters of a line: they are these.
    pub letters_say: Option<String>,
    /// Nothing can be drawn alone.
    pub loses_alone: bool,
    /// What is foreseen of the changes of these pieces, and how many times it was asked.
    pub warnings: Vec<Warning>,
    pub foreseen: usize,
    /// The same as the engine gives them, whatever is changed.
    pub warnings_as_they_are: Vec<Warning>,
    /// The small pictures drawn with changes: the page, the size and how many changes.
    pub small: Vec<(u32, u32, usize)>,
    /// The fonts of the document have no outlines.
    pub has_no_outlines: bool,
    /// Pages cannot be drawn with changes, for this reason.
    pub refuses_changes: Option<ErrorCode>,
    /// The engine never makes a page with one of these changes.
    pub refuses: Option<fn(&Change) -> bool>,
    /// The tiles asked for with some changes, also when they were refused.
    pub changed_begun: usize,
    /// So many of the next questions about layers, text and boxes are lost, as when the worker
    /// dies.
    pub loses: usize,
    /// The next tiles of this page, so many, make the worker die.
    pub kills: Option<(u32, usize)>,
    /// The pages whose layers were asked for.
    pub layers_asked: Vec<u32>,
    /// Another program has changed the file.
    pub is_changed: bool,
    /// The file cannot be read, for this reason, and how many times it was tried.
    pub away: Option<ErrorCode>,
    /// Only this page of it, for the editor.
    pub away_page: Option<u32>,
    pub tries: usize,
    /// What happens to the file while the next small picture is drawn.
    pub meanwhile: Option<Box<dyn FnOnce() + Send>>,
    /// The next tile of a page says here that it has begun, and waits. When it can go on, the file
    /// is another one.
    pub waits: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    /// The next image to be read says here that it has begun, and waits.
    pub image_waits: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    /// How many jobs have started.
    pub jobs: usize,
}

pub fn document(pages: usize) -> DocInfo {
    let page = PageSize {
        width: 595.0,
        height: 842.0,
    };
    DocInfo {
        pages: vec![page; pages],
        encrypted: false,
        restricted: false,
        damaged: false,
        signed: false,
        pdfa: false,
        tagged: false,
        needs_adobe: false,
    }
}

pub fn encrypted() -> DocInfo {
    DocInfo {
        encrypted: true,
        ..document(1)
    }
}

pub fn signed() -> DocInfo {
    DocInfo {
        signed: true,
        ..document(1)
    }
}

pub fn damaged() -> DocInfo {
    DocInfo {
        damaged: true,
        ..document(1)
    }
}

/// Its pages are made only by Adobe Acrobat.
pub fn only_for_adobe() -> DocInfo {
    DocInfo {
        needs_adobe: true,
        ..document(1)
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl FakeService {
    pub fn says(&self) -> MutexGuard<'_, Says> {
        self.says.lock().unwrap()
    }

    pub fn with(documents: &[(&str, DocInfo)]) -> FakeService {
        let service = FakeService::default();
        let owned = |(name, document): &(&str, DocInfo)| (name.to_string(), document.clone());
        service.says().documents = documents.iter().map(owned).collect();
        service
    }

    pub fn lock(self, passwords: &[(&str, &str)]) -> FakeService {
        for (name, password) in passwords {
            let (name, password) = (name.to_string(), password.to_string());
            self.says().passwords.insert(name, password);
        }
        self
    }

    fn may_be_away(&self) -> Result<(), PdfError> {
        let mut says = self.says();
        says.away.map_or(Ok(()), |code| {
            says.tries += 1;
            Err(PdfError::new(code, ""))
        })
    }

    fn may_lose(&self) -> Result<(), PdfError> {
        self.may_be_away()?;
        let mut says = self.says();
        if says.loses > 0 {
            says.loses -= 1;
            return Err(PdfError::new(ErrorCode::Internal, "the worker died"));
        }
        Ok(())
    }

    pub fn breaks(self, names: &[&str]) -> FakeService {
        self.says().broken = names.iter().map(|name| name.to_string()).collect();
        self
    }
}

/// A line of a font where every letter is a square as wide as 8 points, and has nothing between them.
pub fn letters_of(words: &str, has_outlines: bool) -> Letters {
    const SIZE: f64 = 16.0;
    let mut known: Vec<char> = Vec::new();
    known.extend(words.chars().chain("abcdefghi 0123456789".chars()));
    known.sort_unstable();
    known.dedup();
    let square =
        pdfapp_page::Path::polygon(pdfapp_page::Quad::from(Rect::new(0.0, -0.5, 0.5, 0.0)).0);
    let letters = known.iter().map(|&c| Letter {
        text: c.to_string(),
        outline: has_outlines.then(|| {
            if c == ' ' {
                Default::default()
            } else {
                square.clone()
            }
        }),
        width: 0.5,
    });
    let style = Style {
        letters: letters.collect(),
        shape: Matrix::IDENTITY.after(SIZE, SIZE, Default::default()),
        spacing: 0.0,
        color: Color::BLACK,
        similar: Default::default(),
    };
    let line = words.chars().enumerate().map(|(i, c)| Written {
        style: 0,
        letter: known.binary_search(&c).unwrap() as u32,
        at: pdfapp_page::Point::new(8.0 * i as f64, 0.0),
    });
    Letters::new(vec![style], line.collect()).unwrap()
}

/// Where a piece is, the false engine paints this.
pub fn color_of(piece: &Piece) -> [u8; 4] {
    [(20 + 20 * piece.id.index % 220) as u8, 0, 0, 255]
}

/// Paints each piece where the changes leave it.
fn paint(rgba: &mut [u8], area: Area, pieces: &[Piece], changes: &[Change]) {
    for change in changes {
        let piece = pieces.iter().find(|piece| piece.id == change.piece);
        assert!(change.is_about(piece.expect("a piece of the page")));
        assert_eq!(change.piece.page.0, area.page);
    }
    for piece in pieces {
        let change = changes.iter().find(|change| change.piece == piece.id);
        let Some(spot) = piece.spot(change.map(|change| &change.to), None) else {
            continue;
        };
        let place = Rect::around(spot.quad.0).unwrap();
        // The pixels whose middle is in it.
        let pixels = |from: f64, to: f64, start: u32, length: u32| {
            let at = |along: f64| {
                (along * area.scale - 0.5 - f64::from(start))
                    .ceil()
                    .max(0.0)
            };
            let end = (at(to) as usize).min(length as usize);
            (at(from) as usize).min(end)..end
        };
        let columns = pixels(place.left, place.right, area.x, area.width);
        for y in pixels(place.top, place.bottom, area.y, area.height) {
            let row = y * area.width as usize;
            for pixel in rgba.as_chunks_mut::<4>().0[row..][..area.width as usize][columns.clone()]
                .iter_mut()
            {
                *pixel = color_of(piece);
            }
        }
    }
}

struct FakeJob(Arc<AtomicBool>);

impl RunningJob for FakeJob {
    fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Service for FakeService {
    fn inspect(&self, file: &InputFile) -> Result<DocInfo, PdfError> {
        self.may_be_away()?;
        let mut says = self.says();
        says.inspected += 1;
        let name = name(&file.path);
        assert!(name != "panic.pdf", "a mistake of ours");
        if says.broken.contains(&name) {
            return Err(PdfError::new(ErrorCode::DamagedPdf, ""));
        }
        if let Some(password) = says.passwords.get(&name) {
            match &file.password {
                None => return Err(PdfError::new(ErrorCode::PasswordRequired, "")),
                Some(given) if given.reveal() != password => {
                    return Err(PdfError::new(ErrorCode::WrongPassword, ""));
                }
                Some(_) => {}
            }
        }
        Ok(says.documents.get(&name).cloned().unwrap_or(document(1)))
    }

    fn render(&self, file: &InputFile, page: u32, max_px: u32) -> Result<Bitmap, PdfError> {
        if self.says().dead_pages.contains(&page) {
            return Err(PdfError::new(ErrorCode::RenderFailed, ""));
        }
        self.may_be_away()?;
        self.says().drawn.push((name(&file.path), page));
        let meanwhile = self.says().meanwhile.take();
        if let Some(happens) = meanwhile {
            happens();
        }
        if name(&file.path) == "blank.pdf" {
            return Err(PdfError::new(ErrorCode::RenderFailed, ""));
        }
        Ok(Bitmap {
            width: max_px,
            height: 1,
            rgba: vec![255; max_px as usize * 4],
        })
    }

    fn pieces(&self, _: &InputFile, page: u32) -> Result<Pieces, PdfError> {
        self.says().pieces_asked.push(page);
        self.may_lose()?;
        Ok(Pieces {
            pieces: self.says().pieces.get(&page).cloned().unwrap_or_default(),
            is_complete: true,
        })
    }

    fn letters(
        &self,
        _: &InputFile,
        piece: PieceId,
        query: &Query,
    ) -> Result<Option<Letters>, PdfError> {
        self.says().letters_begun += 1;
        if query.is_cancelled() {
            return Ok(None);
        }
        self.may_lose()?;
        let mut says = self.says();
        says.letters_asked.push(piece);
        if says.is_changed {
            return Err(PdfError::new(ErrorCode::FileChanged, ""));
        }
        if says.loses_alone {
            return Err(PdfError::new(ErrorCode::PageNotEditable, ""));
        }
        let has_outlines = !says.has_no_outlines;
        let found = says.pieces[&piece.page.0]
            .iter()
            .find(|one| one.id == piece);
        let words = &found.and_then(Piece::line).expect("a line").text;
        let words = says.letters_say.as_ref().unwrap_or(words);
        if words.len() > pdfapp_page::MAX_LINE_TEXT {
            return Err(PdfError::new(ErrorCode::PageNotEditable, "too long"));
        }
        Ok(Some(letters_of(words, has_outlines)))
    }

    fn foresee(
        &self,
        _: &InputFile,
        page: u32,
        changes: &[Change],
        query: &Query,
    ) -> Result<Option<Vec<Warning>>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        let mut says = self.says();
        says.foreseen += 1;
        if says
            .refuses
            .is_some_and(|refuses| changes.iter().any(refuses))
        {
            return Err(PdfError::new(ErrorCode::InvalidOption, "edits"));
        }
        let is_about = |warning: &&Warning| {
            let mut changes = changes.iter();
            warning.piece.page.0 == page && changes.any(|change| change.piece == warning.piece)
        };
        let about = says.warnings.iter().filter(is_about);
        let all = about.chain(&says.warnings_as_they_are);
        Ok(Some(all.copied().collect()))
    }

    /// Of one color, which says how many changes there are.
    fn render_with(
        &self,
        file: &InputFile,
        page: u32,
        max_px: u32,
        changes: &PageChanges,
    ) -> Result<Bitmap, PdfError> {
        let changes = &changes.list;
        if changes.is_empty() {
            return self.render(file, page, max_px);
        }
        self.says().small.push((page, max_px, changes.len()));
        Ok(Bitmap {
            width: 1,
            height: 1,
            rgba: vec![changes.len() as u8; 4],
        })
    }

    fn picture_of(
        &self,
        _: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        self.may_lose()?;
        let mut says = self.says();
        says.alone.push((piece, scale));
        if says.loses_alone {
            return Err(PdfError::new(ErrorCode::RenderFailed, ""));
        }
        let mut found = says.pieces[&piece.page.0].iter();
        let found = found.find(|one| one.id == piece).expect("a piece");
        let size = found.drawn_place().unwrap().size();
        let (width, height) = ((size.width * scale) as u32, (size.height * scale) as u32);
        Ok(Some(Bitmap {
            width,
            height,
            rgba: color_of(found).repeat((width * height) as usize),
        }))
    }

    /// So large a picture is not made here: only its first pixels.
    fn copy_of(
        &self,
        _: &InputFile,
        piece: PieceId,
        scale: f64,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        if query.is_cancelled() {
            return Ok(None);
        }
        self.may_lose()?;
        let mut says = self.says();
        if says.is_changed {
            return Err(PdfError::new(ErrorCode::FileChanged, ""));
        }
        says.copied.push((piece, scale));
        if says.loses_alone {
            return Err(PdfError::new(ErrorCode::RenderFailed, ""));
        }
        Ok(Some(Bitmap {
            width: 2,
            height: 1,
            rgba: vec![9; 8],
        }))
    }

    fn render_area(
        &self,
        file: &InputFile,
        area: Area,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        self.render_changed(file, area, &PageChanges::default(), query)
    }

    /// Each layer has its colour, and no tile is plain.
    fn render_changed(
        &self,
        _: &InputFile,
        area: Area,
        changes: &PageChanges,
        query: &Query,
    ) -> Result<Option<Bitmap>, PdfError> {
        area.check()?;
        for image in changes.list.iter().filter_map(Change::image) {
            let file = &changes.images[image.0 as usize];
            self.says().new_images.insert(name(&file.path));
        }
        let changes = &changes.list[..];
        let waits = self.says().waits.take();
        if let Some((begun, go_on)) = waits {
            begun.send(()).unwrap();
            go_on.recv().unwrap();
            return Err(PdfError::new(ErrorCode::FileChanged, ""));
        }
        self.may_be_away()?;
        let mut says = self.says();
        if says.away_page == Some(area.page) {
            says.tries += 1;
            return Err(PdfError::new(ErrorCode::FileInUse, ""));
        }
        if query.is_cancelled() {
            says.given_up += 1;
            return Ok(None);
        }
        if says.is_changed {
            return Err(PdfError::new(ErrorCode::FileChanged, ""));
        }
        if let Some((page, left)) = &mut says.kills
            && *page == area.page
            && *left > 0
        {
            *left -= 1;
            return Err(PdfError::new(ErrorCode::WorkerCrashed, ""));
        }
        if says.dead_pages.contains(&area.page) {
            return Err(PdfError::new(ErrorCode::RenderFailed, ""));
        }
        if !changes.is_empty() {
            says.changed_begun += 1;
            if let Some(code) = says.refuses_changes {
                return Err(PdfError::new(code, ""));
            }
            if says
                .refuses
                .is_some_and(|refuses| changes.iter().any(refuses))
            {
                return Err(PdfError::new(ErrorCode::InvalidOption, "edits"));
            }
            says.changed_areas.push((area, changes.to_vec()));
        }
        says.areas.push(area);
        let shade = match area.layer {
            Layer::Page => 200,
            Layer::Multiply => 100,
            Layer::Above => 50,
        };
        let mut rgba = vec![shade; (area.width * area.height * 4) as usize];
        rgba[0] = 1;
        if let Some(pieces) = says
            .pieces
            .get(&area.page)
            .filter(|_| area.layer == Layer::Page)
        {
            paint(&mut rgba, area, pieces, changes);
        }
        Ok(Some(Bitmap {
            width: area.width,
            height: area.height,
            rgba,
        }))
    }

    fn page_layers(&self, _: &InputFile, page: u32) -> Result<PageLayers, PdfError> {
        self.says().layers_asked.push(page);
        self.may_lose()?;
        let nothing = PageLayers {
            multiply: false,
            above: false,
            exact: true,
        };
        Ok(self.says().layers.get(&page).copied().unwrap_or(nothing))
    }

    fn text_lines(&self, _: &InputFile, page: u32) -> Result<PageText, PdfError> {
        self.may_lose()?;
        let nothing = PageText {
            lines: Vec::new(),
            complete: true,
        };
        Ok(self.says().texts.get(&page).cloned().unwrap_or(nothing))
    }

    fn boxes_above(&self, _: &InputFile) -> Result<Vec<PageBoxes>, PdfError> {
        self.may_lose()?;
        Ok(self.says().boxes.clone())
    }

    fn picture(&self, file: &InputFile, max_px: u32) -> Result<Bitmap, PdfError> {
        let waits = self.says().image_waits.take();
        if let Some((begun, go_on)) = waits {
            begun.send(()).unwrap();
            go_on.recv().unwrap();
        }
        if self.says().broken.contains(&name(&file.path)) {
            return Err(PdfError::new(ErrorCode::DamagedImage, ""));
        }
        let side = max_px.min(400);
        Ok(Bitmap {
            width: side,
            height: side / 2,
            rgba: vec![9; (side * (side / 2) * 4) as usize],
        })
    }

    fn check_fonts(&self) -> Result<(), PdfError> {
        if self.says().lacks_fonts {
            return Err(PdfError::new(ErrorCode::FontsUnavailable, ""));
        }
        Ok(())
    }

    fn submit(
        &self,
        job: JobSpec,
        on_event: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Box<dyn RunningJob>, PdfError> {
        let mut says = self.says();
        if let Some(refusal) = &says.refusal {
            return Err(refusal.clone());
        }
        let folder = job.dest.clone().unwrap_or_default();
        if job.tool == ToolId::ImagesToPdf && name(&folder).starts_with("pdfapp-private-") {
            // The page made from an image, done at once.
            let image = &job.inputs[0].path;
            let mut outcome = outcome(image, &[]);
            if says.broken.contains(&name(image)) {
                outcome.error = Some(PdfError::new(ErrorCode::DamagedImage, ""));
            } else {
                let made = folder.join("made (1).pdf");
                fs::write(&made, "").unwrap();
                outcome.outputs.push(made);
            }
            on_event(JobEvent::File(outcome));
            on_event(JobEvent::Finished { cancelled: false });
        } else {
            says.jobs += 1;
            says.job = Some(job);
            says.on_event = Some(Arc::from(on_event));
        }
        Ok(Box::new(FakeJob(self.is_cancelled.clone())))
    }

    fn release(&self, path: &Path) {
        self.says().released.push(path.to_owned());
    }

    fn photos(&self) -> Option<&dyn PhotoConverter> {
        self.photos.as_ref().map(|photos| photos as _)
    }
}

/// The path of a file that is not there: the false engine does not look.
pub fn at(name: &str) -> PathBuf {
    std::path::absolute(Path::new("/files").join(name)).unwrap()
}

pub fn outcome(input: &Path, outputs: &[&str]) -> FileOutcome {
    FileOutcome {
        inputs: vec![input.to_owned()],
        outputs: outputs.iter().map(|name| at(name)).collect(),
        error: None,
        notices: Vec::new(),
        bytes_before: 0,
        bytes_after: 0,
    }
}

pub fn failed(input: &str, code: ErrorCode) -> FileOutcome {
    FileOutcome {
        error: Some(PdfError::new(code, "")),
        ..outcome(&at(input), &[])
    }
}

pub fn error(code: ErrorCode) -> String {
    texts::get(Lang::En, &format!("error.{code}")).to_owned()
}

pub fn text(key: &str, values: &[&str]) -> String {
    texts::format(Lang::En, key, values)
}

pub struct Bench {
    pub desk: Desk,
    pub service: Arc<FakeService>,
    pub background: Background,
    pub preferences: Preferences,
    pub wakes: Arc<AtomicUsize>,
    /// Everything the desk has said, in order.
    pub events: Vec<DeskEvent>,
    /// For the files that must be there.
    pub folder: TempDir,
}

impl Bench {
    pub fn new() -> Bench {
        Bench::with(FakeService::default())
    }

    pub fn with(service: FakeService) -> Bench {
        let folder = tempfile::tempdir().unwrap();
        let preferences = Preferences::load(folder.path().join("settings.json"));
        let (service, background) = (Arc::new(service), Background::by_hand());
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let wake = move || {
            count.fetch_add(1, Ordering::SeqCst);
        };
        let desk = Desk::with_background(
            service.clone(),
            preferences.clone(),
            Lang::En,
            Arc::new(wake),
            background.clone(),
        );
        Bench {
            desk,
            service,
            background,
            preferences,
            wakes,
            events: Vec::new(),
            folder,
        }
    }

    /// A tool is chosen, with some files.
    pub fn on(service: FakeService, tool: ToolId, files: &[&str]) -> Bench {
        let mut bench = Bench::with(service);
        bench.add(files);
        bench.choose(tool);
        bench
    }

    /// The same, and the job is running.
    pub fn running(service: FakeService, tool: ToolId, files: &[&str]) -> Bench {
        let mut bench = Bench::on(service, tool, files);
        bench.start();
        assert_eq!(bench.desk.stage(), pdfapp_desk::Stage::Running);
        bench
    }

    /// Until there is nothing more to do. What asks for itself again and again never comes to it, and fails.
    pub fn settle(&mut self) {
        const MOST: usize = 5_000;
        let mut done = 0;
        loop {
            let mut has_worked = false;
            while self.background.run_next() {
                has_worked = true;
                done += 1;
                assert!(done < MOST, "it never ends");
            }
            self.background.advance(Duration::from_millis(30));
            let is_woken = self.wakes.swap(0, Ordering::SeqCst) > 0;
            self.desk.pump();
            self.events.extend(self.desk.take_events());
            if !has_worked && !is_woken {
                return;
            }
        }
    }

    /// The next thing only, and what the desk makes of it. False when there was nothing.
    pub fn step(&mut self) -> bool {
        let has_worked = self.background.run_next();
        self.wakes.store(0, Ordering::SeqCst);
        self.desk.pump();
        self.events.extend(self.desk.take_events());
        has_worked
    }

    /// The same for one of those that wait, whichever, as with threads that are not all as quick. The
    /// number is any.
    pub fn step_at(&mut self, number: usize) -> bool {
        let has_worked = match self.background.waiting() {
            0 => self.background.run_next(),
            waiting => self.background.run_at(number % waiting),
        };
        self.wakes.store(0, Ordering::SeqCst);
        self.desk.pump();
        self.events.extend(self.desk.take_events());
        has_worked
    }

    /// Long enough for all that was lost to be asked for again, or given up.
    pub fn rest(&mut self) {
        for _ in 0..10 {
            self.background.advance(Duration::from_millis(200));
            self.settle();
        }
    }

    pub fn add(&mut self, names: &[&str]) {
        self.add_at(names, None);
    }

    pub fn add_at(&mut self, names: &[&str], position: Option<usize>) {
        let paths = names.iter().map(|name| at(name)).collect();
        self.desk.add(paths, position);
        self.settle();
    }

    /// Adds a file that is really there, with this content.
    pub fn add_real(&mut self, name: &str, content: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        self.desk.add(vec![path.clone()], None);
        self.settle();
        path
    }

    pub fn choose(&mut self, tool: ToolId) {
        self.desk.choose(tool);
        self.settle();
    }

    pub fn start(&mut self) {
        self.desk.start();
        self.settle();
    }

    /// Something happens in the job.
    pub fn tell(&mut self, event: JobEvent) {
        let on_event = self.service.says().on_event.clone().unwrap();
        on_event(event);
        self.settle();
    }

    pub fn done(&mut self, input: &str, outputs: &[&str]) {
        self.tell(JobEvent::File(outcome(&at(input), outputs)));
    }

    pub fn finish(&mut self, cancelled: bool) {
        self.tell(JobEvent::Finished { cancelled });
    }

    pub fn unlock(&mut self, name: &str, password: &str) {
        self.desk.unlock(self.id(name), Secret::new(password));
        self.settle();
    }

    pub fn names(&self) -> Vec<String> {
        let shown = self.desk.shown().iter();
        shown.map(|&id| self.desk.file(id).unwrap().name).collect()
    }

    pub fn id(&self, name: &str) -> FileId {
        let mut shown = self.desk.shown().iter().copied();
        shown
            .find(|&id| self.desk.file(id).unwrap().name == name)
            .unwrap_or_else(|| panic!("{name} is not among {:?}", self.names()))
    }

    pub fn states(&self) -> Vec<FileState> {
        let shown = self.desk.shown().iter();
        shown.map(|&id| self.desk.file(id).unwrap().state).collect()
    }

    pub fn offered(&self) -> Vec<ToolId> {
        let groups = self.desk.offered_tools();
        let tools = groups.iter().flat_map(|group| &group.tools);
        tools.map(|tool| tool.id).collect()
    }

    pub fn advice(&self) -> Vec<AdviceKind> {
        self.desk.advice().iter().map(|one| one.kind).collect()
    }

    /// Why the job did not start.
    pub fn failure(&self) -> Option<String> {
        let mut notes = self.desk.notes().into_iter();
        notes
            .find(|note| note.kind == AdviceKind::NotStarted)
            .map(|note| note.message)
    }

    /// The files left out, in words.
    pub fn skipped(&self) -> Vec<String> {
        let events = self.events.iter();
        events
            .filter_map(|event| match event {
                DeskEvent::Skipped { message } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    /// The pages in the grid: `a1` is the first of the first file, `a1>` is turned to the right.
    pub fn order(&self) -> String {
        let pages = self.desk.page_editor().expect("pages on screen").pages();
        let one = |page: &pdfapp_desk::GridPage| {
            let turn = ["", ">", "v", "<"][usize::from(page.rotation / 90)];
            let file = char::from(b'a' + page.source as u8);
            format!("{file}{}{turn}", page.page + 1)
        };
        pages.iter().map(one).collect::<Vec<_>>().join(" ")
    }
}
