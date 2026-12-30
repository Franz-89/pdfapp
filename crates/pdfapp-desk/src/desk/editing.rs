//! The document open in the editor of the pages: when it opens, how the engine is asked for what
//! it needs, and how it is saved.

use pdfapp_core::{ErrorCode, PdfError, ToolId};

use super::{Desk, Stage};
use crate::background::Urgency;
use crate::changes::Changes;
use crate::editor::{Clip, Editor, Work};
use crate::item::{State, guarded};

/// How long after a change of the zoom the sharp pieces are asked for: it may still be changing.
const SETTLING: std::time::Duration = std::time::Duration::from_millis(60);

impl Desk {
    /// The app has a canvas for the editor of the pages: only then the tool that edits is offered.
    /// To call once, at the start.
    pub fn offer_editor(&mut self) {
        self.offers_editor = true;
        self.changed(Changes::TOOLS);
    }

    /// The document in the editor, from when it has been read. It stays, with all that was added, during the
    /// job that saves it and beside its results, and also while the person is back at the tools.
    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref().filter(|_| self.shows_editor())
    }

    /// Does something with the document in the editor, such as
    /// `desk.edit(|editor| editor.press(pointer))`, and gives what it gives. `None` when there is no
    /// document in it. After it, as after each command, look at [`Desk::take_changes`]:
    /// [`Changes::EDITOR`] says that there is something to paint again, or to tell.
    pub fn edit<T>(&mut self, work: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        if !self.shows_editor() {
            return None;
        }
        let answer = self.editor.as_mut().map(work);
        self.follow_editor();
        answer
    }

    /// There is something in the editor that no file has, or an image on its way to it: for the mark
    /// in the title of the window. An app does not ask anything because of it: the desk does, with
    /// [`leave_question`](Self::leave_question).
    pub fn has_unsaved_edits(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| editor.is_unsaved() || editor.is_loading())
    }

    /// The document has changed on the disk: goes on with the new one, as soon as it has been read,
    /// with what was added where it was. When it has not all the pages that this needs, nothing
    /// changes and the editor tells it.
    pub fn accept_new_document(&mut self) {
        if self.editor.is_none() {
            return;
        }
        // Beside the results the files are not looked at.
        if self.stage == Stage::Results {
            self.go_back();
        }
        self.accepts_new = true;
        self.start_failure = None;
        self.update_editor();
        self.look_again();
        self.changed(Changes::OPTIONS);
    }

    pub(super) fn is_editing(&self) -> bool {
        self.tool.is_some_and(|tool| tool.id == ToolId::Edit)
    }

    fn shows_editor(&self) -> bool {
        self.is_editing() && self.stage != Stage::Tools
    }

    /// Opens the document when it can be read, and lets go of the one before when it has left.
    pub(super) fn update_editor(&mut self) {
        if let Some(editor) = &self.editor
            && !self.files.contains(&editor.file())
            && self.stage != Stage::Running
        {
            // Every command that takes a document away asks before. One that does not is a mistake,
            // which must not cost anybody their work: it is asked now.
            if self.has_unsaved_edits() {
                debug_assert!(self.leaving.is_some(), "a document left without asking");
                self.asks_first_and_stays(Desk::update_editor);
            } else {
                self.close_editor();
            }
        }
        if !self.shows_editor() || self.is_reopening() {
            return;
        }
        let &[file] = self.files.as_slice() else {
            return;
        };
        let item = &self.items[&file];
        let State::Pdf(document) = &item.state else {
            return;
        };
        let (version, stamp) = (item.version, item.stamp);
        if let Some(editor) = &mut self.editor {
            if editor.version() != version {
                let is_wanted = std::mem::take(&mut self.accepts_new) || editor.is_empty();
                if !is_wanted {
                    editor.outdate();
                } else if editor.fits_in(document.pages.len()) {
                    editor.renew(version, stamp, &document.pages);
                } else {
                    editor.outdate();
                    editor.tell_fewer_pages();
                }
            }
        } else {
            self.next_editor += 1;
            let number = self.next_editor;
            let mut editor = Editor::new(self.lang, file, number, version, stamp, &document.pages);
            editor.dress(self.styles.clone());
            if let Some(signature) = self.signature.clone() {
                editor.has_found_signature(signature);
            }
            self.editor = Some(editor);
            self.look_for_signature();
        }
        self.follow_editor();
    }

    /// Its colours and its signature are those of the next one.
    pub(super) fn close_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            self.styles = editor.styles().clone();
            self.signature = editor.signature().cloned();
            // Its images are files of ours.
            self.remove_in_background(vec![editor.into_images()]);
            self.changes |= Changes::EDITOR;
        }
    }

    /// Reads the signature kept in the settings, once.
    fn look_for_signature(&mut self) {
        let Some(file) = self.preferences.signature_file() else {
            return;
        };
        if std::mem::replace(&mut self.has_looked_for_signature, true) {
            return;
        }
        self.slowly(
            Urgency::Patient,
            move |service| {
                let bytes = std::fs::read(file).ok()?;
                Clip::from_bytes(service, &bytes)
            },
            |desk, found: Option<Clip>| {
                let Some(found) = found else { return };
                if let Some(editor) = &mut desk.editor {
                    editor.has_found_signature(found.clone());
                }
                desk.signature.get_or_insert(found);
                desk.follow_editor();
            },
        );
    }

    /// Asks for what the editor needs now, and passes on that it has changed.
    pub(super) fn follow_editor(&mut self) {
        let is_shown = self.shows_editor();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let was_ready = self.could_save;
        let can_save = !editor.is_empty() && !editor.is_loading();
        self.could_save = can_save;
        if editor.take_changed() {
            self.changes |= Changes::EDITOR;
        }
        if was_ready != can_save {
            self.changes |= Changes::OPTIONS;
        }
        if !is_shown {
            return;
        }
        while let Some(work) = self.editor.as_mut().and_then(Editor::next_work) {
            self.do_editor_work(work);
        }
    }

    /// The editor that asked, if it is still there, takes the answer.
    fn answer_editor(&mut self, number: u64, take: impl FnOnce(&mut Editor)) {
        if let Some(editor) = &mut self.editor
            && editor.number() == number
        {
            take(editor);
            self.follow_editor();
        }
    }

    fn do_editor_work(&mut self, work: Work) {
        let Some(editor) = &self.editor else { return };
        let (number, stamp) = (editor.number(), editor.stamp);
        let Some(item) = self.items.get(&editor.file()) else {
            return;
        };
        let input = item.input();
        match work {
            Work::Piece(key, query) => {
                let query = match stamp {
                    Some(stamp) => query.expecting(stamp),
                    None => query,
                };
                self.slowly(
                    Urgency::Urgent,
                    move |service| {
                        let area = key.area();
                        let drawn = guarded(|| service.render_area(&input, area, &query));
                        drawn.map(|drawn| {
                            drawn.map(|bitmap| crate::editor::simplified(bitmap, key.layer))
                        })
                    },
                    move |desk, answer| {
                        let is_changed = is_about_another_file(answer.as_ref().err());
                        let answer = answer.map_err(drop).transpose();
                        desk.answer_editor(number, |editor| {
                            // It is not the page that is wrong.
                            let answer = answer.filter(|_| !is_changed);
                            editor.piece_done(key, answer);
                            if is_changed {
                                editor.outdate();
                            }
                        });
                        if is_changed {
                            desk.look_again();
                        }
                    },
                );
            }
            Work::Layers(page) => self.slowly(
                Urgency::Urgent,
                move |service| guarded(|| service.page_layers(&input, page)).ok(),
                move |desk, layers| {
                    desk.answer_editor(number, |editor| editor.layers_found(page, layers));
                },
            ),
            Work::Text(page) => self.slowly(
                Urgency::Urgent,
                move |service| guarded(|| service.text_lines(&input, page)).ok(),
                move |desk, text| {
                    desk.answer_editor(number, |editor| editor.text_found(page, text));
                },
            ),
            Work::Above => self.slowly(
                Urgency::Patient,
                move |service| guarded(|| service.boxes_above(&input)).unwrap_or_default(),
                move |desk, boxes| {
                    desk.answer_editor(number, |editor| editor.above_found(boxes));
                },
            ),
            Work::Settle(settle) => {
                let settled = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.settled(settle));
                };
                self.outbox.send_after(SETTLING, Box::new(settled));
            }
            Work::Load { load, taken, then } => self.slowly(
                Urgency::Urgent,
                move |service| load.run(service, taken),
                move |desk, loaded| {
                    desk.answer_editor(number, |editor| editor.loaded(loaded, then));
                },
            ),
            Work::Remember(signature) => {
                if signature.is_none() {
                    self.signature = None;
                }
                self.preferences.keep_signature(signature);
            }
        }
    }

    /// Puts what was added in the option of the tool, just before the job.
    pub(super) fn prepare_edits(&mut self) -> Vec<std::sync::Arc<crate::editor::Image>> {
        let Some(editor) = &mut self.editor else {
            return Vec::new();
        };
        editor.finish();
        let (list, images) = editor.to_save();
        self.saving = Some((editor.number(), editor.revision()));
        if let Some(form) = &mut self.form {
            form.set("edits", list);
        }
        images
    }

    /// The job has made a file: what was in it is saved. What was changed meanwhile is not.
    pub(super) fn edits_are_saved(&mut self, is_saved: bool) {
        let saving = self.saving.take();
        // The list can be large, and the next job makes another.
        if let Some(form) = self.form.as_mut().filter(|_| saving.is_some()) {
            form.set("edits", pdfapp_core::EditList::default());
        }
        if let (Some((number, revision)), true) = (saving, is_saved) {
            self.answer_editor(number, |editor| editor.was_saved(revision));
        }
    }

    /// Some files dropped on the document being edited: images go on its page. Another document has
    /// no place here.
    pub(super) fn add_to_editor(&mut self, paths: Vec<std::path::PathBuf>) {
        let kinds = self.kinds();
        let images = ToolId::ImagesToPdf.spec();
        let (images, others): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|path| kinds.are_taken_by(images, path));
        // Without its password the document has no pages yet.
        let has_no_page = !images.is_empty() && self.editor().is_none();
        if !others.is_empty() || has_no_page {
            self.tell_one_document();
        }
        self.edit(|editor| editor.add_images(images, None));
    }

    pub(super) fn tell_one_document(&mut self) {
        let message = self.text("app.editor.one-file", &[]);
        self.events.push(crate::DeskEvent::Skipped { message });
    }

    /// Why what is in the editor cannot be saved now.
    pub(super) fn edits_missing(&self) -> Option<String> {
        let editor = self.editor.as_ref()?;
        if editor.is_outdated() {
            return Some(editor.outdated_text());
        }
        if editor.is_loading() {
            return Some(self.text("app.editor.loading", &[]));
        }
        editor
            .is_empty()
            .then(|| self.text("app.pages.unchanged", &[]))
    }
}

fn is_about_another_file(error: Option<&PdfError>) -> bool {
    error.is_some_and(|error| error.code == ErrorCode::FileChanged)
}
