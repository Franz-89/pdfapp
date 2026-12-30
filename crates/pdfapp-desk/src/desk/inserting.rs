//! Other files among the pages of a document. They are opened together, and taken in order,
//! asking for the passwords that are needed.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::files::SLOW;
use super::{Desk, Stage, folder_of};
use crate::background::Urgency;
use crate::changes::{Changes, DeskEvent};
use crate::item::{FileId, Item, Opened, State, guarded, is_pdf};
use crate::pages::PageId;
use crate::scan::Found;
use crate::service::page_of_image;
use crate::words::counted;

pub(super) struct ToInsert {
    found: Found,
    /// The place is remembered by the page that follows: other pages may move before these are
    /// ready.
    next: Option<PageId>,
}

/// The files being opened, to take their pages.
pub(super) struct Insertion {
    /// The document they are for.
    number: u32,
    next: Option<PageId>,
    /// Those still to be taken. Whether they have been opened is in their state.
    waiting: VecDeque<FileId>,
    ready: Vec<FileId>,
    /// It is taking long enough to say it.
    is_slow: Arc<AtomicBool>,
    /// The person does not want to be asked for more passwords.
    leaves_locked: bool,
}

impl Insertion {
    pub fn files(&self) -> impl Iterator<Item = &FileId> {
        self.waiting.iter().chain(&self.ready)
    }

    pub fn has(&self, id: FileId) -> bool {
        self.files().any(|other| *other == id)
    }
}

impl Desk {
    /// Files are being opened, to take their pages.
    pub fn is_inserting(&self) -> bool {
        self.insertion.is_some()
    }

    /// Puts all the pages of some PDFs and images among those in the grid.
    pub(super) fn insert_pages(&mut self, found: Found, next: Option<PageId>) {
        self.to_insert.push_back(ToInsert { found, next });
        if self.insertion.is_none() {
            self.insert_next();
        }
    }

    fn insert_next(&mut self) {
        let is_open = self.stage == Stage::Options && self.page_editor().is_some();
        let (true, Some(arranged)) = (is_open, &self.arranged) else {
            self.to_insert.clear();
            return;
        };
        let number = arranged.number;
        let Some(ToInsert { found, next }) = self.to_insert.pop_front() else {
            return;
        };
        let count = found.files.len();
        let mut accepted = found.files;
        accepted.retain(|path| self.can_add(path));
        let refused = count - accepted.len() + found.left_out;
        if refused > 0 {
            let message = counted(self.lang, "app.skipped", refused);
            self.events.push(DeskEvent::Skipped { message });
        }
        let waiting: VecDeque<FileId> = accepted
            .into_iter()
            .map(|path| self.new_item(Item::new(path, None)))
            .collect();
        for &id in &waiting {
            self.open_to_insert(id);
        }
        let is_slow = Arc::new(AtomicBool::new(false));
        self.insertion = Some(Insertion {
            number,
            next,
            waiting,
            ready: Vec::new(),
            is_slow: is_slow.clone(),
            leaves_locked: false,
        });
        let tell = move |desk: &mut Desk| {
            let now = desk.insertion.as_ref();
            if now.is_some_and(|one| Arc::ptr_eq(&one.is_slow, &is_slow)) {
                is_slow.store(true, Ordering::Relaxed);
                desk.changed(Changes::OPTIONS);
            }
        };
        self.outbox.send_after(SLOW, Box::new(tell));
        self.changed(Changes::OPTIONS);
        self.go_on_inserting();
    }

    fn open_to_insert(&mut self, id: FileId) {
        let item = &self.items[&id];
        let (input, generation) = (item.input(), item.generation);
        let take = move |desk: &mut Desk, opened| {
            desk.opened(id, generation, opened);
            desk.go_on_inserting();
        };
        if is_pdf(&input.path) {
            return self.open_file(Urgency::Urgent, input, take);
        }
        let service = self.service.clone();
        // Making the page reads the image, for as long as its disk takes.
        self.ask_disk(
            folder_of(&input.path),
            move || guarded(|| page_of_image(&*service, &input.path)),
            move |desk, made| {
                let (made, folder) = match made {
                    Ok(made) => made,
                    Err(error) => return take(desk, Opened::failed(error)),
                };
                let Some(item) = desk.items.get_mut(&id) else {
                    return desk.remove_in_background(vec![folder]);
                };
                item.origin = Some(std::mem::replace(&mut item.path, made));
                item.folder = Some(Arc::new(folder));
                item.is_image = false;
                let page = item.input();
                desk.open_file(Urgency::Urgent, page, take);
            },
        );
    }

    pub(super) fn is_inserting_slow(&self) -> bool {
        let insertion = self.insertion.as_ref();
        insertion.is_some_and(|one| one.is_slow.load(Ordering::Relaxed))
    }

    pub(super) fn leave_out_locked(&mut self) {
        if let Some(insertion) = &mut self.insertion {
            insertion.leaves_locked = true;
        }
    }

    /// Those found locked up to now, still to be asked for.
    pub(super) fn locked_to_insert(&self) -> Vec<FileId> {
        let waiting = self.insertion.iter().flat_map(|one| one.waiting.iter());
        waiting
            .filter(|id| self.items[id].state == State::Locked)
            .copied()
            .collect()
    }

    /// Gives up the files being opened: the answers still to come find nobody.
    pub(super) fn stop_inserting(&mut self) {
        self.to_insert.clear();
        if let Some(insertion) = self.insertion.take() {
            self.asking.take_if(|asking| insertion.has(asking.file));
            let files: Vec<FileId> = insertion.files().copied().collect();
            self.forget(&files);
        }
    }

    /// The files are for a document on screen: when it goes, nobody waits for them any more.
    pub(super) fn check_insertion(&mut self) {
        let insertion = self.insertion.as_ref();
        if insertion.is_some_and(|one| !self.is_for_this(one)) {
            self.stop_inserting();
        }
    }

    /// Takes the files that are ready, up to one that is not.
    pub(super) fn go_on_inserting(&mut self) {
        while let Some(insertion) = &self.insertion {
            let Some(&id) = insertion.waiting.front() else {
                return self.end_insertion();
            };
            // When the document is no longer on screen, or the person has had enough, nothing
            // more is asked.
            let is_wanted = self.is_for_this(insertion) && !insertion.leaves_locked;
            match &self.items[&id].state {
                State::Checking => return,
                State::Locked if is_wanted => return self.ask_to_insert(id),
                State::Locked => self.leave_out(id),
                State::Failed(error) => {
                    let name = self.items[&id].name();
                    let message = format!("{name}: {}", error.message(self.lang));
                    self.events.push(DeskEvent::Skipped { message });
                    self.leave_out(id);
                }
                State::Pdf(_) | State::Image(_) => {
                    if let Some(insertion) = &mut self.insertion {
                        insertion.waiting.pop_front();
                        insertion.ready.push(id);
                    }
                }
            }
        }
    }

    /// The document the files are for is still on screen.
    fn is_for_this(&self, insertion: &Insertion) -> bool {
        let arranged = self.arranged.as_ref().filter(|_| self.shows_arranged);
        arranged.is_some_and(|arranged| arranged.number == insertion.number)
    }

    /// The pages of this file are not taken.
    pub(super) fn leave_out(&mut self, id: FileId) {
        if let Some(insertion) = &mut self.insertion {
            insertion.waiting.retain(|other| *other != id);
        }
        self.forget(&[id]);
    }

    fn end_insertion(&mut self) {
        let Some(insertion) = self.insertion.take() else {
            return;
        };
        // Meanwhile another tool may have been chosen: nothing changes out of sight.
        if self.is_for_this(&insertion) && !insertion.ready.is_empty() {
            let files: Vec<(FileId, u32)> = self
                .those(&insertion.ready)
                .filter_map(|(id, item)| Some((id, item.page_count()?)))
                .collect();
            if let Some(arranged) = &mut self.arranged {
                let next = insertion.next;
                let position = next.and_then(|page| arranged.editor.position(page));
                arranged.editor.insert(&files, position);
                arranged.select_touched();
            }
            self.start_failure = None;
        } else {
            self.forget(&insertion.ready);
        }
        self.changed(Changes::PAGES | Changes::OPTIONS);
        self.insert_next();
    }
}
