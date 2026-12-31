//! What one window is doing. The parts:
//!
//! - this file: what a [`Desk`] holds, and how what is found in the background comes back;
//! - `stages`: from the tools to the options, to the job, to the results;
//! - `files`: adding, removing, putting in order, undo;
//! - `opening`: finding out what a file is, and noticing that it has changed;
//! - `passwords`: asking for them and trying them;
//! - `arranging`: the single pages, for the tools that work on them;
//! - `inserting`: other files among the pages of a document;
//! - `editing`: the document in the editor of the pages;
//! - `job`: starting, stopping, results;
//! - `leaving`: the question before something that loses what was added to a document;
//! - `advice`: what is missing and what to know before starting;
//! - `cells`: the files and the pages as an interface shows them.

mod advice;
mod arranging;
mod away;
mod cells;
mod editing;
mod files;
mod inserting;
mod job;
mod leaving;
mod opening;
mod passwords;
mod stages;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use pdfapp_core::{Bitmap, InputFile, Lang, ToolSpec};

pub use advice::{Advice, AdviceKind};
pub use arranging::{PageCommand, PageSet};
pub use cells::{Cut, Destination, FileView, PageTile, PageView};
pub use leaving::{LeaveAnswer, LeaveQuestion};
pub use stages::Stage;

pub(crate) use away::cannot_be_read;

use crate::background::{Background, Outbox, Urgency, Wake};
use crate::catalogue::Kinds;
use crate::changes::{Changes, DeskEvent};
use crate::editor::{Clip, Editor, Styles};
use crate::history::History;
use crate::item::{FileId, Item, Opened, Stamp, guarded};
use crate::options::OptionsForm;
use crate::pages::PageChooser;
use crate::photos;
use crate::preferences::Preferences;
use crate::previews::{Drawable, PreviewRequest, Previews};
use crate::service::Service;
use crate::summary::Summary;
use crate::words::text;

/// What the background answers: what to do with it on the thread of the interface.
type Message = Box<dyn FnOnce(&mut Desk) + Send>;

/// What one window is doing: the files on its desk, the tool chosen, the job and its results.
/// See the documentation of the crate for how an app uses it.
///
/// It stays on the thread of the interface:
///
/// ```compile_fail
/// fn is_send<T: Send>() {}
/// is_send::<pdfapp_desk::Desk>();
/// ```
pub struct Desk {
    lang: Lang,
    service: Arc<dyn Service>,
    background: Background,
    outbox: Arc<Outbox<Message>>,
    inbox: mpsc::Receiver<Message>,
    preferences: Preferences,
    changes: Changes,
    events: Vec<DeskEvent>,

    stage: Stage,
    tool: Option<&'static ToolSpec>,
    form: Option<OptionsForm>,
    /// Tells the options of now from those of a tool chosen before.
    form_number: u32,
    search: String,

    /// Every file something here refers to.
    items: HashMap<FileId, Item>,
    next_file: u32,
    /// Something may no longer refer to some of them.
    may_have_strangers: bool,
    files: Vec<FileId>,
    results: Vec<FileId>,
    undo: History<Vec<FileId>>,
    to_select: Vec<FileId>,
    /// What was added and is not on the desk yet: the first is being looked at.
    adding: VecDeque<files::Adding>,

    /// Some file is known better: to tell once for many of them.
    has_details: bool,
    reopening: Option<opening::Reopening>,
    untold: Option<opening::Untold>,
    /// The folders whose files are being looked at, to know whether they have changed.
    looking: HashSet<PathBuf>,

    asking: Option<passwords::Asking>,
    /// The files whose password is not to be asked for again, in the questions going on now.
    skipped: Vec<FileId>,
    attempts: Vec<passwords::Attempt>,
    next_attempt: u32,

    arranged: Option<arranging::Arranged>,
    next_arranged: u32,
    /// The pages put together are on screen, and not only put aside.
    shows_arranged: bool,
    chooser: Option<(u32, PageChooser)>,
    /// The one of before, while the pages are not on screen.
    resting_chooser: Option<(u32, PageChooser)>,
    insertion: Option<inserting::Insertion>,
    to_insert: VecDeque<inserting::ToInsert>,

    job: Option<job::Job>,
    next_run: u64,
    progress: f64,
    summary: Option<Summary>,
    start_failure: Option<String>,
    /// A save was asked for and waits for a text just typed. How many had been lost until then.
    saves_after_text: Option<u32>,
    is_closing: bool,

    destination_revision: u64,
    is_destination_missing: bool,
    /// The one being looked at, by its revision.
    destination_looked_at: Option<u64>,

    previews: Previews,

    /// The app has where to show it.
    offers_editor: bool,
    editor: Option<Editor>,
    /// The colours and the signature of the document edited last, for the next one.
    styles: Styles,
    signature: Option<Clip>,
    has_looked_for_signature: bool,
    /// The person has made one, or deleted the one there was: the one kept in the settings is old.
    has_new_signature: bool,
    /// The editor and the changes that the job is saving.
    saving: Option<(u64, u64)>,
    could_save: bool,
    /// The person goes on with the document as it is now on the disk.
    accepts_new: bool,
    away: away::Away,
    leaving: Option<leaving::Leaving>,
}

impl Desk {
    /// `wake` is called from any thread when there is something to take in: it must only ask
    /// the app to call [`pump`](Self::pump) on its own thread, such as by posting a message.
    /// It is called once until then, however much there is, and never from inside a command or
    /// a reading of a desk.
    pub fn new(
        service: Arc<dyn Service>,
        preferences: Preferences,
        lang: Lang,
        wake: Wake,
    ) -> Desk {
        Self::with_background(service, preferences, lang, wake, Background::new())
    }

    /// Like [`new`](Self::new), for the windows of an app to share their threads, and for tests
    /// to do the work [by hand](Background::by_hand).
    pub fn with_background(
        service: Arc<dyn Service>,
        preferences: Preferences,
        lang: Lang,
        wake: Wake,
        background: Background,
    ) -> Desk {
        let (outbox, inbox) = Outbox::new(&background, wake);
        let window = Arc::downgrade(&outbox);
        preferences.when_destination_changes(move || {
            let window = window.upgrade();
            let is_there = window.as_ref();
            is_there.inspect(|outbox| outbox.wake_from_afar()).is_some()
        });
        let mut desk = Desk {
            lang,
            service,
            background,
            outbox,
            inbox,
            destination_revision: preferences.revision(),
            preferences,
            changes: Changes::NONE,
            events: Vec::new(),
            stage: Stage::Tools,
            tool: None,
            form: None,
            form_number: 0,
            search: String::new(),
            items: HashMap::new(),
            next_file: 0,
            may_have_strangers: false,
            files: Vec::new(),
            results: Vec::new(),
            undo: History::default(),
            to_select: Vec::new(),
            adding: VecDeque::new(),
            has_details: false,
            reopening: None,
            untold: None,
            looking: HashSet::new(),
            asking: None,
            skipped: Vec::new(),
            attempts: Vec::new(),
            next_attempt: 0,
            arranged: None,
            next_arranged: 0,
            shows_arranged: false,
            chooser: None,
            resting_chooser: None,
            insertion: None,
            to_insert: VecDeque::new(),
            job: None,
            next_run: 0,
            progress: 0.0,
            summary: None,
            start_failure: None,
            saves_after_text: None,
            is_closing: false,
            is_destination_missing: false,
            destination_looked_at: None,
            previews: Previews::default(),
            offers_editor: false,
            editor: None,
            styles: Styles::default(),
            signature: None,
            has_looked_for_signature: false,
            has_new_signature: false,
            saving: None,
            could_save: false,
            accepts_new: false,
            away: away::Away::default(),
            leaving: None,
        };
        desk.look_at_destination();
        desk
    }

    /// Takes in what the background has finished. To call after each wake.
    pub fn pump(&mut self) {
        self.outbox.has_come();
        while let Ok(message) = self.inbox.try_recv() {
            message(self);
        }
        if self.preferences.revision() != self.destination_revision {
            self.destination_changed();
        }
        if std::mem::take(&mut self.has_details) {
            self.changed(Changes::DETAILS | Changes::OPTIONS);
        }
        if std::mem::take(&mut self.may_have_strangers) {
            self.forget_strangers();
        }
        self.draw_previews();
        self.follow_editor();
        self.go_on_saving();
        self.go_on_leaving();
    }

    /// What changed since the last call, to draw only that. To look at after [`pump`](Self::pump)
    /// and after every command.
    pub fn take_changes(&mut self) -> Changes {
        std::mem::take(&mut self.changes)
    }

    /// What the interface must ask or tell, once. To look at together with
    /// [`take_changes`](Self::take_changes).
    pub fn take_events(&mut self) -> Vec<DeskEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    fn changed(&mut self, changes: Changes) {
        self.changes |= changes;
        if changes.intersects(Changes::STAGE | Changes::FILES | Changes::PAGES) {
            self.may_have_strangers = true;
        }
        let on_pages = Changes::STAGE | Changes::FILES | Changes::DETAILS | Changes::OPTIONS;
        if changes.intersects(on_pages) {
            self.update_editor();
            self.update_pages();
        }
        // A question about something the person has left behind goes away.
        if changes.contains(Changes::STAGE) {
            self.give_up_password();
        }
    }

    fn text(&self, key: &str, values: &[&str]) -> String {
        text(self.lang, key, values)
    }

    /// Does something slow in the background, and `then` something with what it gave, here.
    fn slowly<T: Send + 'static>(
        &self,
        urgency: Urgency,
        work: impl FnOnce(&dyn Service) -> T + Send + 'static,
        then: impl FnOnce(&mut Desk, T) + Send + 'static,
    ) {
        let (service, outbox) = (self.service.clone(), self.outbox.clone());
        self.background.run(urgency, move || {
            // The window is gone: nobody waits for the answer.
            if outbox.is_closed() {
                return;
            }
            let found = work(&*service);
            answer(&outbox, urgency, found, then);
        });
    }

    /// Asks the disk something about what is in a folder. It may take minutes, when the disk is
    /// no longer there: nothing else waits for it.
    fn ask_disk<T: Send + 'static>(
        &self,
        folder: PathBuf,
        look: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Desk, T) + Send + 'static,
    ) {
        let outbox = self.outbox.clone();
        self.background.run_on_disk(folder, move || {
            if !outbox.is_closed() {
                let found = look();
                answer(&outbox, Urgency::Urgent, found, then);
            }
        });
    }

    /// Opens a file to know what it is.
    fn open_file(
        &self,
        urgency: Urgency,
        input: InputFile,
        then: impl FnOnce(&mut Desk, Opened) + Send + 'static,
    ) {
        let (service, outbox) = (self.service.clone(), self.outbox.clone());
        let path = input.path.clone();
        self.background.look(
            folder_of(&path),
            move || Stamp::of(&path),
            urgency,
            move |stamp| {
                if !outbox.is_closed() {
                    let opened = Opened::new(&*service, &input, stamp);
                    answer(&outbox, urgency, opened, then);
                }
            },
        );
    }

    // ------------------------------------------------------------------------- the files known

    fn kinds(&self) -> Kinds {
        Kinds {
            has_photos: self.service.photos().is_some(),
        }
    }

    /// Whether a tool takes a file, judging by its name.
    fn is_taken_by(&self, tool: &ToolSpec, id: FileId) -> bool {
        self.kinds().are_taken_by(tool, &self.items[&id].path)
    }

    fn new_item(&mut self, item: Item) -> FileId {
        self.next_file += 1;
        let id = FileId(self.next_file);
        self.items.insert(id, item);
        id
    }

    /// The items of a list, in order.
    fn those<'a>(&'a self, ids: &'a [FileId]) -> impl Iterator<Item = (FileId, &'a Item)> {
        ids.iter().filter_map(|id| Some((*id, self.items.get(id)?)))
    }

    /// Whether something on screen or put aside needs this file. One that can only come back
    /// with undo is not here.
    fn is_here(&self, id: FileId) -> bool {
        let arranged = self.arranged.as_ref();
        self.files.contains(&id)
            || self.results.contains(&id)
            || arranged.is_some_and(|arranged| arranged.editor.sources().contains(&id))
            || self.insertion.as_ref().is_some_and(|one| one.has(id))
    }

    /// The files that leave are kept to be able to undo, but not their passwords: if they come
    /// back, they are asked for again.
    fn forget(&mut self, ids: &[FileId]) {
        for id in ids {
            let Some(item) = self.items.get_mut(id) else {
                continue;
            };
            let had_password = item.password.take().is_some();
            if had_password {
                item.state = crate::item::State::Locked;
                item.version += 1;
            }
            // An answer about the password must not bring it back. What a file is, without
            // one, is still good to know.
            if had_password || item.state != crate::item::State::Checking {
                item.generation += 1;
            }
        }
        self.previews.forget(|key| !ids.contains(&key.request.file));
        self.release(ids);
        self.may_have_strangers = true;
        self.stop_waiting_for(ids);
    }

    /// Lets go of the files, so that they can be moved, deleted or ejected at once.
    fn release(&self, ids: &[FileId]) {
        let paths: Vec<PathBuf> = self.those(ids).map(|(_, item)| item.path.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let service = self.service.clone();
        // Also when the window has closed.
        self.background.run(Urgency::Urgent, move || {
            paths.iter().for_each(|path| service.release(path));
        });
    }

    /// Lets go of the files nothing refers to any more, and of what was made for them.
    fn forget_strangers(&mut self) {
        let mut known: HashSet<FileId> = HashSet::with_capacity(self.items.len());
        known.extend(&self.files);
        known.extend(&self.results);
        known.extend(self.editor.iter().map(|editor| editor.file()));
        known.extend(self.undo.states().flatten());
        known.extend(self.job.iter().flat_map(|job| &job.files));
        known.extend(self.arranged.iter().flat_map(|one| one.editor.sources()));
        known.extend(self.insertion.iter().flat_map(|one| one.files()));
        if known.len() == self.items.len() {
            return;
        }
        let strangers: Vec<FileId> = self
            .items
            .keys()
            .filter(|id| !known.contains(id))
            .copied()
            .collect();
        self.previews
            .forget(|key| known.contains(&key.request.file));
        let folders: Vec<_> = strangers
            .iter()
            .filter_map(|id| self.items.remove(id)?.folder)
            .collect();
        self.remove_in_background(folders);
    }

    /// Removing a folder waits for the disk.
    fn remove_in_background<T: Send + 'static>(&self, folders: Vec<T>) {
        if !folders.is_empty() {
            self.background.run(Urgency::Patient, move || drop(folders));
        }
    }

    // ---------------------------------------------------------------------------- the previews

    /// Says which pages are on screen, or about to be: the most urgent first. What was asked
    /// before and is no longer here is given up. To call at every movement, and when the files
    /// change; a file that cannot be drawn yet is drawn as soon as it can.
    pub fn want_previews(&mut self, wanted: &[PreviewRequest]) {
        self.previews.want(wanted);
        self.draw_previews();
        if let Some(editor) = &mut self.editor {
            let (pages, pixels) = self.previews.wanted_of(editor.file());
            editor.want_small(pages, pixels);
            self.follow_editor();
        }
    }

    /// The picture of a page, or the one in another size while this one is not ready. Never the
    /// one of a file as it was before a change, except beside the editor: its small pictures are of
    /// the document that is being edited until the person accepts the new one.
    ///
    /// Beside the editor it also has what is changed of what was already on the page. What was added is
    /// painted over it: see [`Editor::marks_on_at`].
    pub fn preview(&self, request: PreviewRequest) -> Option<Arc<Bitmap>> {
        let editor = self.editor_beside(request.file);
        if let Some(changed) = editor.and_then(|editor| editor.small_picture(request.page)) {
            return Some(changed.clone());
        }
        self.previews
            .get(request, self.shown_version(request.file)?)
    }

    /// Of which version of a file the pictures are.
    fn shown_version(&self, file: FileId) -> Option<u32> {
        let item = self.items.get(&file)?;
        let editor = self.editor_beside(file);
        Some(editor.map_or(item.version, Editor::version))
    }

    /// The editor, if it is on screen and is about this file.
    fn editor_beside(&self, file: FileId) -> Option<&Editor> {
        let editor = self.editor.as_ref()?;
        (editor.file() == file && self.shows_editor()).then_some(editor)
    }

    /// Lets go of the pictures of a file as it was, but not of those beside the editor.
    fn forget_old_pictures(&mut self, file: FileId) {
        let item = self.items.get(&file).map(|item| item.version);
        let editor = self.editor.as_ref().filter(|editor| editor.file() == file);
        let kept = [item, editor.map(Editor::version)];
        self.previews
            .forget(|key| key.request.file != file || kept.contains(&Some(key.version)));
    }

    /// The previews that have become ready since the last call, with [`Changes::PREVIEWS`].
    pub fn take_drawn(&mut self) -> Vec<PreviewRequest> {
        self.previews.take_drawn()
    }

    /// The previews that could not be drawn since the last call, with [`Changes::PREVIEWS`].
    pub fn take_failed_previews(&mut self) -> Vec<PreviewRequest> {
        self.previews.take_failed()
    }

    /// The page cannot be drawn, so its picture is not on its way: a plain sheet is all there
    /// is to show. It is tried again only when the file changes.
    pub fn has_preview_failed(&self, request: PreviewRequest) -> bool {
        let version = self.shown_version(request.file);
        version.is_some_and(|version| self.previews.has_failed(request, version))
    }

    fn draw_previews(&mut self) {
        // The document that is being edited is no longer on the disk: what was not drawn yet cannot be.
        let edited = self.editor.as_ref().map(Editor::file);
        let gone = edited.filter(|&file| {
            let version = self.items.get(&file).map(|item| item.version);
            let editor = self.editor_beside(file);
            editor.is_some_and(|editor| editor.is_outdated() || Some(editor.version()) != version)
        });
        if let Some((file, version)) = gone.and_then(|file| Some((file, self.shown_version(file)?)))
            && self.previews.give_up(file, version)
        {
            self.changes |= Changes::PREVIEWS;
        }
        loop {
            let items = &self.items;
            let next = self.previews.next(|request| {
                let item = items.get(&request.file)?;
                if gone == Some(request.file) {
                    return None;
                }
                Some(Drawable {
                    version: item.version,
                    size: item.page_size(request.page)?,
                })
            });
            let Some((key, is_given_up)) = next else {
                return;
            };
            let request = key.request;
            let item = &self.items[&request.file];
            let input = item.input();
            // It may have been replaced since the last look, and the pages would be of the one before.
            let stamp = self.editor_beside(request.file).map(|_| item.stamp);
            let is_edited = stamp.is_some();
            self.slowly(
                Urgency::Urgent,
                move |service| {
                    let is_wanted = !is_given_up.load(std::sync::atomic::Ordering::Relaxed);
                    let draw = || photos::render(service, &input, request.page, request.pixels);
                    let drawn = is_wanted.then(|| guarded(draw));
                    let failure = drawn.as_ref().and_then(|drawn| drawn.as_ref().err());
                    let is_unread = failure.is_some_and(cannot_be_read);
                    let is_other = drawn.is_some()
                        && stamp.is_some_and(|stamp| is_unread || Stamp::of(&input.path) != stamp);
                    (drawn.map(|drawn| drawn.map_err(drop)), is_other)
                },
                move |desk, (answer, is_other)| {
                    let item = desk.items.get(&request.file);
                    let is_current = item.is_some_and(|item| item.version == key.version);
                    // Not drawn again: until the disk has answered it would be the other one each time.
                    let answer = if is_other { Some(Err(())) } else { answer };
                    // A page that cannot be drawn says nothing about the file.
                    let is_read = is_edited && matches!(answer, Some(Ok(_)));
                    desk.previews.done(key, answer, is_current);
                    if is_current && is_read {
                        desk.file_was_read();
                    } else if is_current && is_other {
                        desk.file_was_not_read();
                    }
                    if desk.previews.has_news() {
                        desk.changes |= Changes::PREVIEWS;
                    }
                },
            );
        }
    }
}

fn answer<T: Send + 'static>(
    outbox: &Arc<Outbox<Message>>,
    urgency: Urgency,
    found: T,
    then: impl FnOnce(&mut Desk, T) + Send + 'static,
) {
    let message: Message = Box::new(move |desk| then(desk, found));
    match urgency {
        Urgency::Urgent => outbox.send(message),
        Urgency::Patient => outbox.send_soon(message),
    }
}

/// Files in the same folder are on the same disk.
fn folder_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_owned()
}

impl Drop for Desk {
    /// The window has closed: the files are let go, and nothing more is asked of it. A job still
    /// in progress is stopped; see [`close`](Desk::close) to wait for it.
    fn drop(&mut self) {
        self.outbox.close();
        self.close_editor();
        if let Some(job) = &self.job {
            job.stop();
        }
        let all: Vec<FileId> = self.items.keys().copied().collect();
        self.release(&all);
        let items = std::mem::take(&mut self.items);
        let folders = items.into_values().filter_map(|item| item.folder).collect();
        self.remove_in_background::<Arc<crate::private::PrivateFolder>>(folders);
    }
}
