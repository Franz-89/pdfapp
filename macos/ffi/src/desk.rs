//! What a window does, for Swift: see the documentation of `pdfapp-desk`, whose methods have the
//! same names here.
//!
//! [`DeskApp`] and [`Desk`] stay on the thread that made them, the main one. Using them on another,
//! or from inside one of their own calls, stops the app at once. After [`Waker::wake`], and after
//! every command, Swift asks for the [`News`].

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{Bitmap, Lang, Secret};
use pdfapp_desk::{self as desk, Background, EngineService, FileId, PageId, Preferences};

use crate::Language;
use crate::photos::{PhotoReader, Photos};
use crate::records::*;
use crate::stay::Stay;

/// The background has something for a desk.
#[uniffi::export(with_foreign)]
pub trait Waker: Send + Sync {
    /// Called from any thread, never from inside a call to the desk. It only asks the main thread
    /// to call `pump`, and returns at once.
    fn wake(&self);
}

/// What the windows share: the engine, the habits of the person and the threads.
#[derive(uniffi::Object)]
pub struct DeskApp {
    shared: Stay<Shared>,
    service: Arc<EngineService>,
}

struct Shared {
    preferences: Preferences,
    background: Background,
    lang: Lang,
}

impl DeskApp {
    fn with(
        worker: String,
        settings: String,
        language: Language,
        photos: Option<Arc<dyn PhotoReader>>,
        background: Background,
    ) -> Arc<DeskApp> {
        let lang = language.into();
        let service = EngineService::with_worker(worker.into(), lang);
        let service = match photos {
            Some(photos) => service.with_photos(Photos(photos)),
            None => service,
        };
        Arc::new(DeskApp {
            shared: Stay::new(Shared {
                preferences: Preferences::load(settings.into()),
                background,
                lang,
            }),
            service: Arc::new(service),
        })
    }
}

#[uniffi::export]
impl DeskApp {
    /// `worker` is the program that opens the PDFs, `settings` the file with the habits. Without
    /// `photos` the photos that only macOS reads are not taken.
    #[uniffi::constructor]
    pub fn new(
        worker: String,
        settings: String,
        language: Language,
        photos: Option<Arc<dyn PhotoReader>>,
    ) -> Arc<DeskApp> {
        Self::with(worker, settings, language, photos, Background::new())
    }

    /// For tests: nothing happens in the background until [`work`](Self::work) says so. The
    /// engine is the real one, and its jobs go on by themselves.
    #[uniffi::constructor]
    pub fn by_hand(
        worker: String,
        settings: String,
        language: Language,
        photos: Option<Arc<dyn PhotoReader>>,
    ) -> Arc<DeskApp> {
        Self::with(worker, settings, language, photos, Background::by_hand())
    }

    /// By hand: does on this thread what waits for the background, then lets the time go by.
    /// False when there was nothing to do.
    pub fn work(&self, milliseconds: u64) -> bool {
        // Not from inside: the work wakes the desks.
        let background = self.shared.with(|shared| shared.background.clone());
        let mut has_worked = false;
        while background.run_next() {
            has_worked = true;
        }
        background.advance(Duration::from_millis(milliseconds));
        has_worked
    }

    /// Makes the engine ready while the first window opens, and removes what an app closed by
    /// force had left. Returns at once.
    pub fn prepare(&self) {
        self.service.prepare();
    }

    pub fn open_desk(&self, waker: Arc<dyn Waker>) -> Arc<Desk> {
        let wake = Arc::new(move || waker.wake());
        let (service, desk) = (self.service.clone(), &self.shared);
        let desk = desk.with(|shared| {
            desk::Desk::with_background(
                service,
                shared.preferences.clone(),
                shared.lang,
                wake,
                shared.background.clone(),
            )
        });
        Arc::new(Desk(Stay::new(desk)))
    }

    /// Before quitting: writes the habits and removes the temporary files. Blocks for a moment.
    pub fn finish(&self) {
        let preferences = self.shared.with(|shared| shared.preferences.clone());
        preferences.flush();
        desk::remove_temporary_files();
    }
}

/// What one window is doing.
#[derive(uniffi::Object)]
pub struct Desk(pub(crate) Stay<desk::Desk>);

fn files(ids: Vec<u32>) -> BTreeSet<FileId> {
    ids.into_iter().map(FileId).collect()
}

fn pages(ids: Vec<u32>) -> BTreeSet<PageId> {
    ids.into_iter().map(PageId).collect()
}

fn numbers(ids: &[FileId]) -> Vec<u32> {
    ids.iter().map(|id| id.0).collect()
}

/// The news and the files.
#[uniffi::export]
impl Desk {
    /// Takes in what the background has finished. To call after each wake.
    pub fn pump(&self) {
        self.0.with(desk::Desk::pump);
    }

    /// What is new since the last time.
    pub fn news(&self) -> News {
        self.0.with(|desk| {
            let those = |requests: Vec<desk::PreviewRequest>| {
                requests.into_iter().map(Into::into).collect()
            };
            News {
                changes: desk.take_changes().into(),
                events: desk.take_events().into_iter().map(Into::into).collect(),
                drawn: those(desk.take_drawn()),
                not_drawn: those(desk.take_failed_previews()),
            }
        })
    }

    pub fn title(&self) -> Title {
        let (title, detail) = self.0.with(|desk| desk.title());
        Title { title, detail }
    }

    pub fn shown(&self) -> Vec<u32> {
        self.0.with(|desk| numbers(desk.shown()))
    }

    pub fn file(&self, id: u32) -> Option<DeskFile> {
        self.0.with(|desk| desk.file(FileId(id)).map(Into::into))
    }

    /// The height of the tallest file shown for its width. `None` when some is not known yet.
    pub fn tallest_file(&self) -> Option<f64> {
        self.0.with(|desk| desk.tallest_file())
    }

    pub fn files_to_select(&self) -> Vec<u32> {
        self.0.with(|desk| numbers(desk.files_to_select()))
    }

    pub fn can_add_files(&self) -> bool {
        self.0.with(|desk| desk.can_add_files())
    }

    pub fn can_add(&self, path: String) -> bool {
        self.0.with(|desk| desk.can_add(&PathBuf::from(path)))
    }

    /// Whether something dragged over the window could be dropped, without touching the disk.
    pub fn could_drop(&self, paths: Vec<String>) -> bool {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        self.0.with(|desk| desk.could_drop(&paths))
    }

    pub fn accepted_kinds(&self) -> FileKinds {
        self.0.with(|desk| desk.accepted_kinds().into())
    }

    /// Folders are not opened: Swift does it, in the order of Finder. Those still among the files
    /// are left out, and told.
    pub fn add_files(&self, paths: Vec<String>, position: Option<u32>) {
        let paths = paths.into_iter().map(PathBuf::from).collect();
        let position = position.map(|position| position as usize);
        self.0.with(|desk| desk.add_files(paths, position));
    }

    /// Some files given to `add` are still to appear.
    pub fn is_adding(&self) -> bool {
        self.0.with(|desk| desk.is_adding() || desk.is_inserting())
    }

    pub fn can_edit_files(&self) -> bool {
        self.0.with(|desk| desk.can_edit_files())
    }

    pub fn can_order_files(&self) -> bool {
        self.0.with(|desk| desk.can_order_files())
    }

    pub fn remove(&self, ids: Vec<u32>) {
        self.0.with(|desk| desk.remove(&files(ids)));
    }

    pub fn move_to(&self, ids: Vec<u32>, position: u32) {
        self.0
            .with(|desk| desk.move_to(&files(ids), position as usize));
    }

    /// Gives what to say to who listens.
    pub fn shift(&self, ids: Vec<u32>, later: bool) -> Option<String> {
        self.0.with(|desk| desk.shift(&files(ids), later))
    }

    pub fn retry(&self) {
        self.0.with(desk::Desk::retry);
    }

    pub fn retry_file(&self, id: u32) {
        self.0.with(|desk| desk.retry_file(FileId(id)));
    }

    pub fn look_again(&self) {
        self.0.with(desk::Desk::look_again);
    }

    pub fn undo_name(&self) -> Option<String> {
        self.0.with(|desk| desk.undo_name())
    }

    pub fn redo_name(&self) -> Option<String> {
        self.0.with(|desk| desk.redo_name())
    }

    pub fn undo(&self) {
        self.0.with(desk::Desk::undo);
    }

    pub fn redo(&self) {
        self.0.with(desk::Desk::redo);
    }

    // -------------------------------------------------------------------------- the passwords

    pub fn password_asked_for(&self) -> Option<u32> {
        self.0
            .with(|desk| desk.password_asked_for().map(|file| file.0))
    }

    pub fn ask_password(&self, file: u32) {
        self.0.with(|desk| desk.ask_password(FileId(file)));
    }

    pub fn ask_passwords(&self) {
        self.0.with(desk::Desk::ask_passwords);
    }

    pub fn unlock(&self, file: u32, password: String) {
        let password = Secret::new(password);
        self.0.with(|desk| desk.unlock(FileId(file), password));
    }

    pub fn give_up_password(&self) {
        self.0.with(desk::Desk::give_up_password);
    }
}

/// The tools, the options, the job and its results.
#[uniffi::export]
impl Desk {
    pub fn stage(&self) -> Stage {
        self.0.with(|desk| desk.stage().into())
    }

    pub fn tool(&self) -> Option<DeskTool> {
        self.0.with(|desk| desk.tool().map(Into::into))
    }

    pub fn search(&self) -> String {
        self.0.with(|desk| desk.search().to_owned())
    }

    pub fn search_for(&self, typed: String) {
        self.0.with(|desk| desk.search_for(&typed));
    }

    pub fn offered_tools(&self) -> Vec<DeskToolGroup> {
        let groups = self.0.with(|desk| desk.offered_tools());
        groups.into_iter().map(Into::into).collect()
    }

    /// The name of a tool that does not exist does nothing.
    pub fn choose(&self, tool: String) {
        if let Ok(tool) = tool.parse() {
            self.0.with(|desk| desk.choose(tool));
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.0.with(|desk| desk.can_go_back())
    }

    pub fn go_back(&self) {
        self.0.with(desk::Desk::go_back);
    }

    pub fn continue_with_results(&self) {
        self.0.with(desk::Desk::continue_with_results);
    }

    pub fn options(&self) -> Vec<DeskOption> {
        let options = self.0.with(|desk| desk.options());
        options.into_iter().map(Into::into).collect()
    }

    pub fn choose_option(&self, key: String, value: String) {
        self.0.with(|desk| desk.set_option(&key, value));
    }

    pub fn switch_option(&self, key: String, is_on: bool) {
        self.0.with(|desk| desk.set_option(&key, is_on));
    }

    /// What was typed in the field of an option, whatever its kind.
    pub fn type_option(&self, key: String, typed: String) {
        self.0.with(|desk| desk.type_option(&key, &typed));
    }

    /// What to know before starting, above the button that starts.
    pub fn notes(&self) -> Vec<Advice> {
        let notes = self.0.with(|desk| desk.notes());
        notes.into_iter().map(Into::into).collect()
    }

    /// The line under the button that starts.
    pub fn needs(&self) -> Option<String> {
        self.0.with(|desk| desk.needs())
    }

    pub fn destination(&self) -> Option<Destination> {
        self.0.with(|desk| desk.destination().map(Into::into))
    }

    pub fn set_destination(&self, folder: Option<String>) {
        self.0
            .with(|desk| desk.set_destination(folder.map(PathBuf::from)));
    }

    /// Where to open the dialog that chooses the folder.
    pub fn folder_to_start_from(&self) -> Option<String> {
        self.0
            .with(|desk| desk.folder_to_start_from().map(|folder| path(&folder)))
    }

    pub fn can_run(&self) -> bool {
        self.0.with(|desk| desk.can_run())
    }

    pub fn start(&self) {
        self.0.with(desk::Desk::start);
    }

    pub fn stop(&self) {
        self.0.with(desk::Desk::stop);
    }

    pub fn progress(&self) -> f64 {
        self.0.with(|desk| desk.progress())
    }

    pub fn is_stopping(&self) -> bool {
        self.0.with(|desk| desk.is_stopping())
    }

    pub fn summary(&self) -> Option<JobSummary> {
        self.0.with(|desk| {
            let lang = desk.lang();
            let done = desk.summary()?;
            Some(summary(lang, tool(lang, done.tool()), done))
        })
    }

    pub fn must_ask_to_close(&self) -> bool {
        self.0.with(|desk| desk.must_ask_to_close())
    }

    /// Stops the job, if there is one, and answers with [`DeskEvent::CanClose`].
    pub fn close(&self) {
        self.0.with(desk::Desk::close);
    }
}

/// The pages one by one.
#[uniffi::export]
impl Desk {
    /// `None` when the files are on screen, and not the pages.
    pub fn page_grid(&self) -> Option<PageGrid> {
        self.0.with(|desk| {
            let is_ours = desk.stage() == desk::Stage::Options;
            let chooser = desk.page_chooser();
            let is_chosen_by_hand = chooser.is_none_or(|chooser| chooser.is_open());
            Some(PageGrid {
                set: match desk.page_set()? {
                    desk::PageSet::Arranged(number) => PageSet::Arranged { number },
                    desk::PageSet::Chosen(file) => PageSet::Chosen { file: file.0 },
                },
                is_open: is_ours && is_chosen_by_hand,
                is_chosen_by_hand,
                is_splitting: chooser.is_some_and(|chooser| chooser.is_splitting()),
            })
        })
    }

    pub fn page_tiles(&self) -> Vec<PageTile> {
        let tiles = self.0.with(|desk| desk.page_tiles());
        tiles.into_iter().map(Into::into).collect()
    }

    /// The page at a place of the grid, from 0.
    pub fn page(&self, index: u32) -> Option<DeskPage> {
        self.0
            .with(|desk| desk.page(index as usize).map(Into::into))
    }

    pub fn tallest_page(&self) -> Option<f64> {
        self.0.with(|desk| desk.tallest_page())
    }

    pub fn pages_to_select(&self) -> Vec<u32> {
        let pages = self.0.with(|desk| desk.pages_to_select());
        pages.into_iter().map(|page| page.0).collect()
    }

    /// The pages that the last change moved or made, to bring them in sight.
    pub fn touched_pages(&self) -> Vec<u32> {
        self.0.with(|desk| {
            let editor = desk.page_editor();
            let touched = editor.iter().flat_map(|editor| editor.touched());
            touched.map(|page| page.0).collect()
        })
    }

    /// The person has selected these pages of a document being put together.
    pub fn select_pages(&self, ids: Vec<u32>) {
        self.0.with(|desk| desk.select_pages(pages(ids)));
    }

    /// The person has chosen exactly these pages, from 0, for a tool that takes a range. While a
    /// rectangle or a click goes on, `is_sweep`, all of it is one change: until `end_sweep`.
    pub fn choose_pages(&self, chosen: Vec<u32>, is_sweep: bool) {
        let chosen: BTreeSet<u32> = chosen.into_iter().collect();
        self.0.with(|desk| {
            if is_sweep {
                desk.sweep_pages(|pages| pages.choose(&chosen));
            } else {
                desk.choose_pages(|pages| pages.choose(&chosen));
            }
        });
    }

    pub fn end_sweep(&self) {
        self.0.with(desk::Desk::end_sweep);
    }

    /// Gives what to say to who listens.
    pub fn toggle_cut(&self, page: u32) -> Option<String> {
        self.0.with(|desk| desk.toggle_cut(page))
    }

    pub fn can_do_with_pages(&self, command: PageCommand, has_selection: bool) -> bool {
        self.0
            .with(|desk| desk.can_do_with_pages(command.into(), has_selection))
    }

    /// Gives what to say to who listens.
    pub fn do_with_pages(&self, command: PageCommand, ids: Vec<u32>) -> Option<String> {
        self.0
            .with(|desk| desk.do_with_pages(command.into(), &pages(ids)))
    }

    /// Moves some pages, together, some places later, or earlier when it is negative. Gives what
    /// to say to who listens.
    pub fn shift_pages(&self, ids: Vec<u32>, by: i32) -> Option<String> {
        self.0
            .with(|desk| desk.shift_pages(&pages(ids), by as isize))
    }

    /// Moves some pages, together, before the one that is now at `position`. Gives what to say to
    /// who listens.
    pub fn move_pages(&self, ids: Vec<u32>, position: u32) -> Option<String> {
        self.0
            .with(|desk| desk.move_pages(&pages(ids), position as usize))
    }

    /// Copies some pages before the one that is now at `position`.
    pub fn copy_pages(&self, ids: Vec<u32>, position: u32) {
        let ids = pages(ids);
        self.0.with(|desk| {
            desk.edit_pages(|editor| editor.duplicate(&ids, Some(position as usize)));
        });
    }

    /// Where new pages go, for `add`: after those selected, or at the end.
    pub fn insert_position(&self, selected: Vec<u32>) -> Option<u32> {
        let position = self.0.with(|desk| desk.insert_position(&pages(selected)));
        position.map(|position| position as u32)
    }

    // --------------------------------------------------------------------------- the previews

    /// Says which pages are on screen, or about to be, the most urgent first.
    pub fn want_previews(&self, wanted: Vec<PreviewRequest>) {
        let wanted: Vec<_> = wanted.into_iter().map(Into::into).collect();
        self.0.with(|desk| desk.want_previews(&wanted));
    }

    /// The picture of a page, or the one in another size while this one is not ready.
    pub fn preview(&self, request: PreviewRequest) -> Option<Arc<Picture>> {
        let bitmap = self.0.with(|desk| desk.preview(request.into()))?;
        Some(Arc::new(Picture::Page(bitmap)))
    }
}

/// The size to ask for, for a page whose longest side is as many pixels of the screen.
#[uniffi::export]
pub fn preview_pixels(longest_side: f64) -> u32 {
    desk::preview_pixels(longest_side)
}

/// The pixels of a page, shared with the desk: they are not copied, and stay as they are for as
/// long as this is held. It can be used and let go on any thread.
#[derive(uniffi::Object)]
pub enum Picture {
    Page(Arc<Bitmap>),
    /// Of the canvas.
    Piece(Arc<desk::editor::Picture>),
}

impl Picture {
    fn bitmap(&self) -> &Bitmap {
        match self {
            Picture::Page(bitmap) => bitmap,
            Picture::Piece(picture) => &picture.bitmap,
        }
    }
}

#[uniffi::export]
impl Picture {
    pub fn width(&self) -> u32 {
        self.bitmap().width
    }

    pub fn height(&self) -> u32 {
        self.bitmap().height
    }

    /// Where the pixels are in memory: 4 bytes each, RGBA, not multiplied by their alpha, rows from
    /// the top without padding. Only to read, and only while this is held.
    pub fn address(&self) -> u64 {
        self.bitmap().rgba.as_ptr() as u64
    }
}
