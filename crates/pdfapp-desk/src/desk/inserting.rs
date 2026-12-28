//! Other files among the pages of a document. They are opened together, and taken in order,
//! asking for the passwords that are needed.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use super::{Desk, Stage};
use crate::background::Urgency;
use crate::changes::{Changes, DeskEvent};
use crate::item::{FileId, Item, Opened, State, guarded, is_pdf};
use crate::pages::PageId;
use crate::service::page_of_image;
use crate::words::counted;

pub(super) struct ToInsert {
    paths: Vec<PathBuf>,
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
    pub(super) fn insert_pages(&mut self, paths: Vec<PathBuf>, next: Option<PageId>) {
        self.to_insert.push_back(ToInsert { paths, next });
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
        let Some(ToInsert { paths, next }) = self.to_insert.pop_front() else {
            return;
        };
        let count = paths.len();
        let mut accepted = paths;
        accepted.retain(|path| self.can_add(path));
        if accepted.len() < count {
            let message = counted(self.lang, "app.skipped", count - accepted.len());
            self.events.push(DeskEvent::Skipped { message });
        }
        let waiting: VecDeque<FileId> = accepted
            .into_iter()
            .map(|path| self.new_item(Item::new(path, None)))
            .collect();
        for &id in &waiting {
            self.open_to_insert(id);
        }
        self.insertion = Some(Insertion {
            number,
            next,
            waiting,
            ready: Vec::new(),
        });
        self.changed(Changes::OPTIONS);
        self.go_on_inserting();
    }

    fn open_to_insert(&mut self, id: FileId) {
        let item = &self.items[&id];
        let (input, generation) = (item.input(), item.generation);
        self.slowly(
            Urgency::Urgent,
            move |service| {
                if is_pdf(&input.path) {
                    return (Opened::new(service, &input), None);
                }
                match guarded(|| page_of_image(service, &input.path)) {
                    Ok((made, folder)) => {
                        let page = Item::new(made.clone(), None).input();
                        (Opened::new(service, &page), Some((made, folder)))
                    }
                    Err(error) => (Opened::failed(error), None),
                }
            },
            move |desk, (opened, made)| {
                if let Some((made, folder)) = made {
                    match desk.items.get_mut(&id) {
                        Some(item) => {
                            item.origin = Some(std::mem::replace(&mut item.path, made));
                            item.folder = Some(Arc::new(folder));
                            item.is_image = false;
                        }
                        None => desk.remove_in_background(vec![folder]),
                    }
                }
                desk.opened(id, generation, opened);
                desk.go_on_inserting();
            },
        );
    }

    /// Takes the files that are ready, up to one that is not.
    pub(super) fn go_on_inserting(&mut self) {
        while let Some(insertion) = &self.insertion {
            let Some(&id) = insertion.waiting.front() else {
                return self.end_insertion();
            };
            // When the document is no longer on screen, nothing more is asked about it.
            let is_wanted = self.is_for_this(insertion);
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
            }
            self.pages_to_select = super::arranging::Selected::Touched;
            self.start_failure = None;
        } else {
            self.forget(&insertion.ready);
        }
        self.changed(Changes::PAGES | Changes::OPTIONS);
        self.insert_next();
    }
}
