//! Finding out what the files are, and noticing that another program has changed them.

use std::path::PathBuf;

use super::{Desk, Stage};
use crate::background::Urgency;
use crate::changes::Changes;
use crate::item::{FileId, Item, Opened, Stamp, State};
use crate::words::number;

/// Some files are being opened again, because they have changed.
pub(super) struct Reopening {
    left: usize,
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
        let Some(item) = self.items.get(&id) else {
            return;
        };
        let (input, generation) = (item.input(), item.generation);
        self.slowly(
            Urgency::Patient,
            move |service| Opened::new(service, &input),
            move |desk, opened| {
                desk.opened(id, generation, opened);
                done(desk);
            },
        );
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
        if !self.can_edit_files() || self.is_reopening() {
            return Vec::new();
        }
        let sources = self
            .page_editor()
            .map_or(&[][..], |editor| editor.sources());
        let others = sources.iter().filter(|id| !self.files.contains(id));
        // The document made from an image is ours: nobody else changes it.
        let others = others.filter(|id| self.items[id].origin.is_none());
        let all = self.files.iter().chain(others).copied();
        all.filter(|id| self.items[id].state != State::Checking)
            .collect()
    }

    /// Opens again the files that are no longer what they were. What is known of them, such as
    /// that they are damaged or have no password, would otherwise be believed for ever. To call
    /// when the window comes to the front.
    pub fn look_again(&mut self) {
        self.look_at_destination();
        let files = self.open_files();
        // One look is enough: it has not answered yet.
        if files.is_empty() || self.is_looking {
            return;
        }
        self.is_looking = true;
        let paths: Vec<PathBuf> = self
            .those(&files)
            .map(|(_, item)| item.path.clone())
            .collect();
        let known: Vec<(FileId, u32)> = self
            .those(&files)
            .map(|(id, item)| (id, item.version))
            .collect();
        self.slowly(
            Urgency::Urgent,
            move |_| -> Vec<Option<Stamp>> { paths.iter().map(|path| Stamp::of(path)).collect() },
            move |desk, stamps| {
                desk.is_looking = false;
                let open = desk.open_files();
                let is_changed = |&((id, version), stamp): &((FileId, u32), Option<Stamp>)| {
                    // Opened again meanwhile: the answer is about before.
                    open.contains(&id)
                        && desk.items[&id].version == version
                        && desk.items[&id].stamp != stamp
                };
                let changed: Vec<FileId> = known
                    .into_iter()
                    .zip(stamps)
                    .filter(is_changed)
                    .map(|((id, _), _)| id)
                    .collect();
                desk.reopen(changed);
            },
        );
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
    pub(super) fn reopen(&mut self, ids: Vec<FileId>) {
        if ids.is_empty() || self.is_reopening() {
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
        for id in &ids {
            if let Some(item) = self.items.get_mut(id) {
                item.generation += 1;
            }
        }
        self.reopening = Some(Reopening {
            left: ids.len(),
            before: self
                .those(&ids)
                .map(|(id, item)| (id, item.page_count()))
                .collect(),
        });
        let paths: Vec<PathBuf> = self
            .those(&ids)
            .map(|(_, item)| item.path.clone())
            .collect();
        self.slowly(
            Urgency::Urgent,
            // The engine may still have the old one open.
            move |service| paths.iter().for_each(|path| service.release(path)),
            move |desk, ()| {
                for id in ids {
                    desk.open(id, move |desk| desk.one_reopened(id));
                }
            },
        );
        self.changed(Changes::OPTIONS);
    }

    fn one_reopened(&mut self, id: FileId) {
        if let Some(item) = self.items.get_mut(&id) {
            item.version += 1;
            let version = item.version;
            self.previews
                .forget(|key| key.request.file != id || key.version == version);
        }
        let Some(reopening) = &mut self.reopening else {
            return;
        };
        reopening.left -= 1;
        if reopening.left > 0 {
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
        let what = match untold.files.as_slice() {
            [] => return,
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
