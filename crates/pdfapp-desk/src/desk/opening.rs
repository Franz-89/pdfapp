//! Finding out what the files are, and noticing that another program has changed them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::{Desk, Stage, folder_of};
use crate::background::Urgency;
use crate::changes::Changes;
use crate::item::{FileId, Item, Opened, Stamp, State};
use crate::words::number;

/// Some files are being opened again, because they have changed.
#[derive(Default)]
pub(super) struct Reopening {
    /// Those with no answer yet, and the generation the answer will be about.
    waiting: HashMap<FileId, u32>,
    /// How many pages each had.
    before: Vec<(FileId, Option<u32>)>,
}

/// Files that changed on the disk, until the person has been told.
#[derive(Default)]
pub(super) struct Untold {
    pub files: Vec<FileId>,
    /// What had been done to the pages was removed.
    pub has_lost_pages: bool,
}

impl Desk {
    /// Opens the file to know what it is.
    pub(super) fn check(&mut self, id: FileId) {
        self.open(id, |desk| desk.has_details = true);
    }

    fn open(&mut self, id: FileId, done: impl FnOnce(&mut Desk) + Send + 'static) {
        // It has left for good: who waits for the answer must not wait for ever.
        let Some(item) = self.items.get(&id) else {
            return done(self);
        };
        let (input, generation) = (item.input(), item.generation);
        self.open_file(Urgency::Patient, input, move |desk, opened| {
            desk.opened(id, generation, opened);
            done(desk);
        });
    }

    /// Keeps what was found, unless it is about something that is no longer so.
    pub(super) fn opened(&mut self, id: FileId, generation: u32, opened: Opened) {
        if let Some(item) = self.items.get_mut(&id)
            && item.generation == generation
        {
            item.state = opened.state;
            item.stamp = opened.stamp;
            item.bytes = opened.bytes;
        }
    }

    /// Some file has not been opened yet.
    pub(super) fn is_checking(&self) -> bool {
        self.those(&self.files)
            .any(|(_, item)| item.state == State::Checking)
    }

    pub(super) fn is_reopening(&self) -> bool {
        self.reopening.is_some()
    }

    /// The files that can be opened again now: those on the desk and those that gave pages.
    fn open_files(&self) -> Vec<FileId> {
        if !self.can_edit_files() {
            return Vec::new();
        }
        let reopening = self.reopening.as_ref();
        let waiting: HashSet<FileId> = reopening
            .iter()
            .flat_map(|one| one.waiting.keys().copied())
            .collect();
        let sources = self
            .page_editor()
            .map_or(&[][..], |editor| editor.sources());
        let others = sources.iter().filter(|id| !self.files.contains(id));
        // The document made from an image is ours: nobody else changes it.
        let others = others.filter(|id| self.items[id].origin.is_none());
        let all = self.files.iter().chain(others).copied();
        all.filter(|id| self.items[id].state != State::Checking && !waiting.contains(id))
            .collect()
    }

    /// Opens again the files that are no longer what they were. What is known of them, such as
    /// that they are damaged or have no password, would otherwise be believed for ever. To call
    /// when the window comes to the front.
    pub fn look_again(&mut self) {
        self.away.start_over();
        self.look_at_destination();
        self.look_at_files();
    }

    pub(super) fn look_at_files(&mut self) {
        // By folder: one that does not answer must not hide what happens in the others.
        let mut folders: HashMap<PathBuf, Vec<(FileId, u32, PathBuf)>> = HashMap::new();
        for (id, item) in self.those(&self.open_files()) {
            let files = folders.entry(folder_of(&item.path)).or_default();
            files.push((id, item.version, item.path.clone()));
        }
        for (folder, files) in folders {
            // One look is enough: it has not answered yet.
            if !self.looking.insert(folder.clone()) {
                continue;
            }
            let looked_at: Vec<FileId> = files.iter().map(|(id, ..)| *id).collect();
            self.ask_disk(
                folder.clone(),
                move || {
                    let look = |(id, version, path): (FileId, u32, PathBuf)| {
                        (id, version, Stamp::of(&path))
                    };
                    files.into_iter().map(look).collect::<Vec<_>>()
                },
                move |desk, stamps| {
                    desk.looking.remove(&folder);
                    let open: HashSet<FileId> = desk.open_files().into_iter().collect();
                    let is_changed = |(id, version, stamp): &(FileId, u32, Option<Stamp>)| {
                        // Opened again meanwhile: the answer is about before.
                        open.contains(id)
                            && desk.items[id].version == *version
                            && desk.items[id].stamp != *stamp
                    };
                    let changed = stamps.into_iter().filter(is_changed);
                    let changed = changed.map(|(id, ..)| id).collect();
                    let changed: Vec<FileId> = changed;
                    let editing = desk.editor.as_ref().map(|editor| editor.file());
                    if editing
                        .is_some_and(|file| looked_at.contains(&file) && !changed.contains(&file))
                    {
                        desk.nothing_new_to_accept();
                        desk.file_is_as_known();
                    }
                    desk.reopen(changed);
                },
            );
        }
    }

    /// Opens again the files that could not be opened: the reason may have been of a moment.
    pub fn retry(&mut self) {
        self.retry_those(|_| true);
    }

    /// Opens again one file, if it could not be opened.
    pub fn retry_file(&mut self, id: FileId) {
        let mut failed = self.open_files();
        failed.retain(|other| *other == id && self.items[other].is_failed());
        self.reopen(failed);
    }

    pub(super) fn retry_those(&mut self, is_wanted: impl Fn(&Item) -> bool) {
        let mut failed = self.open_files();
        failed.retain(|id| self.items[id].is_failed() && is_wanted(&self.items[id]));
        self.reopen(failed);
    }

    /// Opens files again: what is on the desk is no longer what they are.
    pub(super) fn reopen(&mut self, mut ids: Vec<FileId>) {
        ids.retain(|id| self.items.contains_key(id));
        if ids.is_empty() {
            return;
        }
        // Of a file that could not be seen there is nothing to look at again.
        let known = self.untold.as_ref().map_or(&[][..], |untold| &untold.files);
        let seen: Vec<FileId> = self
            .those(&ids)
            .filter(|(id, item)| item.page_count().is_some() && !known.contains(id))
            .map(|(id, _)| id)
            .collect();
        if !seen.is_empty() {
            self.untold.get_or_insert_default().files.extend(seen);
        }
        // With those already on their way: it is told once for all of them.
        let mut reopening = self.reopening.take().unwrap_or_default();
        for id in &ids {
            if let Some(item) = self.items.get_mut(id) {
                item.generation += 1;
                reopening.waiting.insert(*id, item.generation);
            }
        }
        let counts = self.those(&ids).map(|(id, item)| (id, item.page_count()));
        reopening.before.extend(counts);
        self.reopening = Some(reopening);
        let paths: Vec<PathBuf> = self
            .those(&ids)
            .map(|(_, item)| item.path.clone())
            .collect();
        let ids: Vec<(FileId, u32)> = self
            .those(&ids)
            .map(|(id, item)| (id, item.generation))
            .collect();
        self.slowly(
            Urgency::Urgent,
            // The engine may still have the old one open.
            move |service| paths.iter().for_each(|path| service.release(path)),
            move |desk, ()| {
                for (id, generation) in ids {
                    desk.open(id, move |desk| desk.one_reopened(id, generation));
                }
            },
        );
        self.changed(Changes::OPTIONS);
    }

    fn one_reopened(&mut self, id: FileId, generation: u32) {
        // An answer to an older question.
        let reopening = self.reopening.as_ref();
        if reopening.and_then(|one| one.waiting.get(&id)) != Some(&generation) {
            return;
        }
        if let Some(item) = self.items.get_mut(&id) {
            item.version += 1;
            self.forget_old_pictures(id);
        }
        self.stop_waiting_for(&[id]);
        self.file_was_reopened(id);
    }

    /// These files have been opened again, or have left: a disk that does not answer must not
    /// stop those that remain.
    pub(super) fn stop_waiting_for(&mut self, ids: &[FileId]) {
        let Some(reopening) = &mut self.reopening else {
            return;
        };
        reopening.waiting.retain(|id, _| !ids.contains(id));
        if !reopening.waiting.is_empty() {
            return;
        }
        let before = std::mem::take(&mut reopening.before);
        self.reopening = None;

        let is_different = before.iter().any(|(id, count)| {
            let is_used = |editor: &crate::pages::PageEditor| editor.sources().contains(id);
            let arranged = self.arranged.as_ref();
            arranged.is_some_and(|arranged| is_used(&arranged.editor))
                && self.items.get(id).and_then(Item::page_count) != *count
        });
        if is_different {
            let is_changed = |one: &super::arranging::Arranged| one.editor.is_changed();
            if self.arranged.as_ref().is_some_and(is_changed)
                && let Some(untold) = &mut self.untold
            {
                untold.has_lost_pages = true;
            }
            self.drop_arranged();
        }
        self.tell_changes();
        self.changed(Changes::FILES | Changes::DETAILS | Changes::OPTIONS | Changes::PAGES);
    }

    /// Says it now if there is where to read it, that is beside the options. Otherwise it waits
    /// for a tool to be chosen, and is said only once.
    pub(super) fn tell_changes(&mut self) {
        if self.stage != Stage::Options || self.is_reopening() {
            return;
        }
        let Some(mut untold) = self.untold.take() else {
            return;
        };
        let takes_pages = self.tool.is_some_and(super::arranging::takes_pages);
        untold
            .files
            .retain(|id| self.files.contains(id) || (takes_pages && self.is_here(*id)));
        if self.is_editing()
            && let Some(editor) = &self.editor
            && !editor.has_nothing()
        {
            // It says it by itself, beside the pages, for as long as it is so.
            return;
        }
        let what = match untold.files.as_slice() {
            [] => return,
            [file] if self.is_editing() => {
                self.text("app.changed.edit", &[&self.items[file].name()])
            }
            [file] => self.text("app.changed.one", &[&self.items[file].name()]),
            many => self.text("app.changed.many", &[&number(self.lang, many.len())]),
        };
        self.start_failure = Some(if untold.has_lost_pages {
            format!("{what} {}", self.text("app.changed.pages", &[]))
        } else {
            what
        });
    }
}
