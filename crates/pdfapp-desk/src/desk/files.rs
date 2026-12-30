//! Adding, removing and putting in order the files on the desk.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pdfapp_core::{Accepts, ToolId, ToolSpec};

use super::leaving::without;
use super::{Desk, Stage};
use crate::changes::{Changes, DeskEvent};
use crate::editor::Command;
use crate::item::{FileId, Item};
use crate::pages::{PageChooser, PageId, move_together, shifted};
use crate::scan::{Found, files_in, only_files};
use crate::words::{counted, number};

/// Some files given by the person, not on the desk yet.
pub(super) struct Adding {
    paths: Vec<PathBuf>,
    /// The app has already looked inside the folders.
    has_only_files: bool,
    place: Place,
    is_given_up: Arc<AtomicBool>,
    /// It is taking long enough to say it.
    is_slow: bool,
}

/// A wait shorter than this is not worth a word.
pub(super) const SLOW: Duration = Duration::from_millis(500);

/// The other files that people have. What has none of these endings may be a folder with a dot
/// in its name, such as that of a company.
const OTHER_KINDS: [&str; 40] = [
    "7z", "avi", "bmp", "csv", "dmg", "doc", "docx", "eml", "epub", "exe", "gif", "heic", "heif",
    "htm", "html", "json", "key", "mov", "mp3", "mp4", "msg", "numbers", "odp", "ods", "odt",
    "pages", "ppt", "pptx", "psd", "rar", "rtf", "svg", "tif", "tiff", "txt", "webp", "xls",
    "xlsx", "xml", "zip",
];

/// Remembered by what follows: other things may move before the new ones are ready.
#[derive(Clone, Copy)]
enum Place {
    End,
    Before(FileId),
    BeforePage(PageId),
}

/// The pages on screen have their own undo: it never reaches the files under them.
enum Undoes {
    Editor,
    Pages,
    Choice,
    Files,
    Nothing,
}

impl Desk {
    /// Files can be added now.
    pub fn can_add_files(&self) -> bool {
        self.stage != Stage::Running
    }

    /// What is added goes on the pages of the document being edited, and not on the desk.
    pub(super) fn adds_to_editor(&self) -> bool {
        self.is_editing() && !self.files.is_empty()
    }

    /// Whether the desk takes a file now, judging by its name.
    pub fn can_add(&self, path: &Path) -> bool {
        match self.tool {
            // On the pages being edited go images, and not another document.
            Some(_) if self.adds_to_editor() => {
                let images = ToolId::ImagesToPdf.spec();
                self.editor().is_some() && self.kinds().are_taken_by(images, path)
            }
            // Among the pages of a document there can be images too.
            Some(tool) if self.stage == Stage::Options && self.page_editor().is_none() => {
                self.kinds().are_taken_by(tool, path)
            }
            _ => self.kinds().have(path),
        }
    }

    /// Whether something dragged over the window could be dropped. It does not touch the disk,
    /// so what is not clearly a file of another kind may be a folder.
    pub fn could_drop(&self, paths: &[PathBuf]) -> bool {
        let is_other = |path: &PathBuf| {
            let extension = path.extension().unwrap_or_default();
            OTHER_KINDS
                .iter()
                .any(|kind| extension.eq_ignore_ascii_case(kind))
        };
        let kinds = self.kinds();
        // The editor takes only files.
        let takes_folders = !self.adds_to_editor();
        let may_be_a_folder =
            |path: &PathBuf| takes_folders && !kinds.have(path) && !is_other(path);
        self.can_add_files()
            && paths
                .iter()
                .any(|path| self.can_add(path) || may_be_a_folder(path))
    }

    /// The kinds of file to offer in a dialog for adding files. With a
    /// [`PhotoConverter`](crate::PhotoConverter) its photos are among the images.
    pub fn accepted_kinds(&self) -> Accepts {
        match self.tool {
            Some(_) if self.adds_to_editor() => ToolId::ImagesToPdf.spec().accepts,
            Some(tool) if self.stage == Stage::Options && self.page_editor().is_none() => {
                tool.accepts
            }
            _ => Accepts {
                pdf: true,
                images: true,
            },
        }
    }

    /// Adds some files at a position, or at the end: among the files, or among the pages when
    /// they are on screen. Folders give the files inside them, but not those of the folders that
    /// are only linked there: these are told among what is left out.
    ///
    /// They appear later: looking whether they are folders already waits for the disk.
    pub fn add(&mut self, paths: Vec<PathBuf>, position: Option<usize>) {
        self.add_all(paths, false, position);
    }

    /// Like [`add`](Self::add), for an app that looks inside the folders by itself. A folder still
    /// among the files, such as one that is only linked, is not opened: it is left out, and told.
    pub fn add_files(&mut self, paths: Vec<PathBuf>, position: Option<usize>) {
        self.add_all(paths, true, position);
    }

    fn add_all(&mut self, paths: Vec<PathBuf>, has_only_files: bool, position: Option<usize>) {
        if self.stage == Stage::Running || paths.is_empty() {
            return;
        }
        let place = match (position, self.page_editor()) {
            (Some(at), Some(editor)) => {
                let page = editor.pages().get(at);
                page.map_or(Place::End, |page| Place::BeforePage(page.id))
            }
            (Some(at), None) if self.stage != Stage::Results => {
                let file = self.files.get(at);
                file.map_or(Place::End, |id| Place::Before(*id))
            }
            _ => Place::End,
        };
        // The same file must always have the same name. This does not touch the disk.
        let paths = paths
            .into_iter()
            .map(|path| std::path::absolute(&path).unwrap_or(path))
            .collect();
        if self.adds_to_editor() {
            return self.add_to_editor(paths);
        }
        self.adding.push_back(Adding {
            paths,
            has_only_files,
            place,
            is_given_up: Arc::default(),
            is_slow: false,
        });
        // One at a time, or a quick one would overtake those before it.
        if self.adding.len() == 1 {
            self.look_at_next();
        }
        self.changed(Changes::OPTIONS);
    }

    fn look_at_next(&mut self) {
        let Some(next) = self.adding.front_mut() else {
            return;
        };
        let paths = std::mem::take(&mut next.paths);
        let has_only_files = next.has_only_files;
        let outbox = self.outbox.clone();
        let (is_given_up, this) = (next.is_given_up.clone(), next.is_given_up.clone());
        let is_first = move |desk: &Desk| {
            let first = desk.adding.front();
            first.is_some_and(|first| Arc::ptr_eq(&first.is_given_up, &this))
        };
        let is_still_first = is_first.clone();
        self.ask_disk(
            paths.first().cloned().unwrap_or_default(),
            move || {
                let is_over = || outbox.is_closed() || is_given_up.load(Ordering::Relaxed);
                match has_only_files {
                    true => only_files(paths, &is_over),
                    false => files_in(&paths, &is_over),
                }
            },
            move |desk, found| {
                if !is_first(desk) {
                    return;
                }
                if let Some(added) = desk.adding.pop_front() {
                    desk.insert(found, added.place);
                }
                desk.look_at_next();
                desk.changed(Changes::OPTIONS);
            },
        );
        let tell = move |desk: &mut Desk| {
            if is_still_first(desk)
                && let Some(first) = desk.adding.front_mut()
            {
                first.is_slow = true;
                desk.changed(Changes::OPTIONS);
            }
        };
        self.outbox.send_after(SLOW, Box::new(tell));
    }

    /// Some files given to [`add`](Self::add) are still to appear: whether they are folders,
    /// and what is inside, is being looked at. The job cannot start meanwhile, and after a
    /// moment [`what_is_missing`](Self::what_is_missing) says why.
    pub fn is_adding(&self) -> bool {
        !self.adding.is_empty()
    }

    /// Those still to appear are taking a while: it is time to show it. Before, a word that comes
    /// and goes would only be a flash.
    pub fn is_adding_slow(&self) -> bool {
        self.adding.front().is_some_and(|first| first.is_slow) || self.is_inserting_slow()
    }

    /// Gives up the files still to appear, also among the pages, such as those on a disk that
    /// does not answer.
    pub fn stop_adding(&mut self) {
        for one in self.adding.drain(..) {
            one.is_given_up.store(true, Ordering::Relaxed);
        }
        self.stop_inserting();
        self.changed(Changes::OPTIONS);
    }

    fn insert(&mut self, found: Found, place: Place) {
        if self.stage == Stage::Running {
            return;
        }
        if self.page_editor().is_some() {
            let next = match place {
                Place::BeforePage(page) => Some(page),
                _ => None,
            };
            return self.insert_pages(found, next);
        }
        // With nothing that can be added the results stay where they are.
        let has_some = found.files.iter().any(|path| self.can_add(path));
        if self.stage == Stage::Results && has_some {
            if self.editor.is_some() && self.has_unsaved_edits() {
                self.asks_first(move |desk| desk.insert(found, place));
                return;
            }
            self.start_over(&found.files);
        }

        // The same file twice makes sense only when putting files together.
        let allows_repeats = self.is_ordered();
        let mut present: HashSet<PathBuf> = self
            .those(&self.files)
            .map(|(_, item)| item.path.clone())
            .collect();
        let mut accepted = Vec::new();
        let mut again: HashSet<PathBuf> = HashSet::new();
        let mut refused = found.left_out;
        for path in found.files {
            if !self.can_add(&path) {
                refused += 1;
            } else if allows_repeats || present.insert(path.clone()) {
                accepted.push(path);
            } else {
                again.insert(path);
            }
        }

        if self.is_editing() {
            // Also when many come at once.
            let room = 1_usize.saturating_sub(self.files.len());
            if accepted.len() > room {
                accepted.truncate(room);
                self.tell_one_document();
            }
        }
        if !accepted.is_empty() {
            let new: Vec<FileId> = accepted
                .into_iter()
                .map(|path| self.new_item(Item::new(path, None)))
                .collect();
            let at = match place {
                Place::Before(file) => self.files.iter().position(|id| *id == file),
                _ => None,
            };
            let mut next = self.files.clone();
            let at = at.unwrap_or(next.len());
            next.splice(at..at, new.iter().copied());
            self.did("app.action.add-files");
            self.arrange(next);
            for id in new {
                self.check(id);
            }
        }
        // Dropping a file that is already here may mean that it is another one now, or that it
        // can be read at last.
        if !again.is_empty() {
            self.retry_those(|item| again.contains(&item.path));
            self.look_again();
        }
        if refused > 0 {
            let message = counted(self.lang, "app.skipped", refused);
            self.events.push(DeskEvent::Skipped { message });
        }
    }

    /// New files after a job: the old ones have had their turn. The tool stays if it takes
    /// them.
    fn start_over(&mut self, paths: &[PathBuf]) {
        self.leave_results();
        let before = std::mem::take(&mut self.files);
        self.start_afresh(&before);
        let kinds = self.kinds();
        let is_taken = |tool: &ToolSpec| paths.iter().any(|path| kinds.are_taken_by(tool, path));
        if self.tool.is_some_and(is_taken) {
            self.stage = Stage::Options;
        } else {
            self.tool = None;
            self.form = None;
            self.stage = Stage::Tools;
        }
        self.changed(Changes::STAGE | Changes::FILES | Changes::OPTIONS | Changes::TOOLS);
    }

    // ------------------------------------------------------------------------------ the order

    /// Files can be removed now.
    pub fn can_edit_files(&self) -> bool {
        matches!(self.stage, Stage::Tools | Stage::Options)
    }

    /// The files make one result, so their order can be changed.
    pub fn can_order_files(&self) -> bool {
        self.can_edit_files() && self.is_ordered()
    }

    pub(super) fn is_ordered(&self) -> bool {
        self.tool
            .is_some_and(|tool| tool.grouping == pdfapp_core::Grouping::Together)
    }

    /// Takes some files away from the desk. They stay where they are on the disk.
    pub fn remove(&mut self, ids: &BTreeSet<FileId>) {
        let Some(first) = self.files.iter().position(|id| ids.contains(id)) else {
            return;
        };
        if !self.can_edit_files() {
            return;
        }
        let next = without(&self.files, ids);
        let these = ids.clone();
        if self.asks_before_losing(&next, move |desk| desk.remove(&these)) {
            return;
        }
        self.did("app.action.remove");
        self.arrange(next);
        // Going on from the one that takes their place.
        let last = self.files.len().saturating_sub(1);
        self.to_select = self
            .files
            .get(first.min(last))
            .copied()
            .into_iter()
            .collect();
    }

    /// Moves some files, together and in their order, before the one that is now at `position`.
    pub fn move_to(&mut self, ids: &BTreeSet<FileId>, position: usize) {
        if !self.can_edit_files() {
            return;
        }
        let next = move_together(&self.files, position, |id| ids.contains(id));
        if next != self.files {
            self.did("app.action.reorder");
            self.arrange(next);
            self.to_select = self.in_order(ids);
        }
    }

    /// Moves some files, together, one place earlier or later. Gives what to say to who
    /// listens.
    pub fn shift(&mut self, ids: &BTreeSet<FileId>, later: bool) -> Option<String> {
        if !self.can_order_files() {
            return None;
        }
        self.move_to(
            ids,
            shifted(
                self.files.iter().map(|id| ids.contains(id)),
                if later { 1 } else { -1 },
            )?,
        );
        let position = self.files.iter().position(|id| ids.contains(id))?;
        Some(self.position_in_words(position, self.files.len()))
    }

    pub(super) fn position_in_words(&self, position: usize, count: usize) -> String {
        let (position, count) = (number(self.lang, position + 1), number(self.lang, count));
        self.text("app.announce.position", &[&position, &count])
    }

    fn in_order(&self, ids: &BTreeSet<FileId>) -> Vec<FileId> {
        let files = self.files.iter();
        files.filter(|id| ids.contains(id)).copied().collect()
    }

    /// The files to select after the last change: those that undo has brought back, or that
    /// moved, or the one that took the place of those removed. When it is empty the selection
    /// stays as it is.
    pub fn files_to_select(&self) -> &[FileId] {
        &self.to_select
    }

    // ---------------------------------------------------------------------------------- undo

    /// To call before a change to the files that can be undone.
    fn did(&mut self, name: &'static str) {
        self.undo.did(name, self.files.clone());
    }

    /// Every change to which files there are goes through here.
    fn arrange(&mut self, next: Vec<FileId>) {
        let staying: HashSet<FileId> = next.iter().copied().collect();
        let mut gone = std::mem::replace(&mut self.files, next);
        gone.retain(|id| !staying.contains(id));
        // The pages put together from a file go away with it.
        self.drop_arranged_without(&gone);
        if let Some(untold) = &mut self.untold {
            untold.files.retain(|id| !gone.contains(id));
        }
        self.to_select.clear();
        self.start_failure = None;
        self.forget(&gone);
        self.changed(Changes::FILES | Changes::TOOLS | Changes::OPTIONS);
    }

    /// What undo is about now.
    fn undoes(&self) -> Undoes {
        if self.editor().is_some() {
            Undoes::Editor
        } else if self.stage == Stage::Options && self.page_editor().is_some() {
            Undoes::Pages
        } else if self.stage == Stage::Options && self.page_chooser().is_some() {
            Undoes::Choice
        } else if self.can_edit_files() {
            Undoes::Files
        } else {
            Undoes::Nothing
        }
    }

    /// The name of what undo would take back, when there is something.
    pub fn undo_name(&self) -> Option<String> {
        let name = match self.undoes() {
            Undoes::Editor => self.editor()?.undo_key(),
            Undoes::Pages => self.page_editor()?.undo_name(),
            Undoes::Choice => self.page_chooser()?.undo_name(),
            Undoes::Files => self.undo.undo_name(),
            Undoes::Nothing => None,
        };
        name.map(|name| self.text(name, &[]))
    }

    pub fn redo_name(&self) -> Option<String> {
        let name = match self.undoes() {
            Undoes::Editor => self.editor()?.redo_key(),
            Undoes::Pages => self.page_editor()?.redo_name(),
            Undoes::Choice => self.page_chooser()?.redo_name(),
            Undoes::Files => self.undo.redo_name(),
            Undoes::Nothing => None,
        };
        name.map(|name| self.text(name, &[]))
    }

    /// Takes back the last change of what is on screen: to the pages of a document being put
    /// together, to those of the document in the editor, to the pages chosen for a tool, or to the files.
    pub fn undo(&mut self) {
        match self.undoes() {
            Undoes::Editor => drop(self.edit(|editor| editor.run(Command::Undo))),
            Undoes::Pages => self.edit_pages(|editor| editor.undo()),
            Undoes::Choice => self.change_choice(PageChooser::undo),
            Undoes::Files => {
                let next = self.undo.undo_state().cloned();
                if self.asks_before_going_to(next) {
                    return;
                }
                let before = self.undo.undo(self.files.clone());
                self.bring_back(before);
            }
            Undoes::Nothing => {}
        }
    }

    pub fn redo(&mut self) {
        match self.undoes() {
            Undoes::Editor => drop(self.edit(|editor| editor.run(Command::Redo))),
            Undoes::Pages => self.edit_pages(|editor| editor.redo()),
            Undoes::Choice => self.change_choice(PageChooser::redo),
            Undoes::Files => {
                let next = self.undo.redo_state().cloned();
                if self.asks_before_going_to(next) {
                    return;
                }
                let after = self.undo.redo(self.files.clone());
                self.bring_back(after);
            }
            Undoes::Nothing => {}
        }
    }

    /// Saving forgets what could be undone: these files are remembered here.
    fn asks_before_going_to(&mut self, next: Option<Vec<FileId>>) -> bool {
        let Some(next) = next else { return false };
        let files = next.clone();
        self.asks_before_losing(&next, move |desk| desk.bring_back(Some(files)))
    }

    fn bring_back(&mut self, files: Option<Vec<FileId>>) {
        let Some(mut next) = files else { return };
        // The tool may have been chosen after: it cannot get files it does not take.
        if let Some(tool) = self.tool {
            next.retain(|&id| self.is_taken_by(tool, id));
        }
        let present: HashSet<FileId> = self.files.iter().copied().collect();
        let returned = next.iter().filter(|id| !present.contains(id));
        let returned: Vec<FileId> = returned.copied().collect();
        self.arrange(next);
        self.to_select = returned;
        // They may have changed while they were away.
        self.look_again();
    }
}
