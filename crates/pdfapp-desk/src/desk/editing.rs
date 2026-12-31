//! The document open in the editor of the pages: when it opens, how the engine is asked for what
//! it needs, and how it is saved.

use std::sync::atomic::{AtomicU64, Ordering};

use pdfapp_core::{ErrorCode, InputFile, PdfError, Query, ToolId};

use super::away::cannot_be_read;
use super::{Desk, Stage};
use crate::background::Urgency;
use crate::changes::Changes;
use crate::editor::{Clip, Editor, KeyGroup, Lost, System, Tool, Wish, Work, as_image, key_groups};
use crate::item::{Item, State, guarded};
use crate::service::Service;

/// How long after a change of the zoom the sharp tiles are asked for: it may still be changing.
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
    /// with what was added where it was. What was on a page that is no longer there is told by the
    /// editor, and can be put on the last page: see
    /// [`Command::BringBack`](crate::editor::Command::BringBack).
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
        // First, for the editor to know that there may be a newer one still.
        self.look_again();
        self.update_editor();
        self.changed(Changes::OPTIONS);
    }

    /// All the keys of the editor of the pages, in groups with a title, as people write them on this
    /// system: for the window that lists the shortcuts of the app, also without a document.
    /// Nothing when the editor [was not offered](Self::offer_editor).
    pub fn editor_shortcuts(&self) -> Vec<KeyGroup> {
        self.editor_shortcuts_of(&Tool::ALL)
    }

    /// The same for an app that has only some of the tools yet.
    pub fn editor_shortcuts_of(&self, tools: &[Tool]) -> Vec<KeyGroup> {
        if !self.offers_editor {
            return Vec::new();
        }
        key_groups(self.lang, System::of_this_program(), tools)
    }

    pub(super) fn is_editing(&self) -> bool {
        self.tool.is_some_and(|tool| tool.id == ToolId::Edit)
    }

    pub(super) fn shows_editor(&self) -> bool {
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
        // The one being edited stays so beside others, and is still followed.
        let edited = self.editor.as_ref().map(Editor::file);
        let edited = edited.filter(|file| self.files.contains(file));
        let file = match (edited, self.files.as_slice()) {
            (Some(file), _) | (None, &[file]) => file,
            _ => return,
        };
        let item = &self.items[&file];
        let State::Pdf(document) = &item.state else {
            if let (State::Failed(error), Some(editor)) = (&item.state, &mut self.editor)
                && std::mem::take(&mut self.accepts_new)
            {
                // The one before is still here.
                editor.tell_failure(error.message(self.lang));
                self.follow_editor();
            }
            return;
        };
        let (version, stamp) = (item.version, item.stamp);
        if document.needs_adobe {
            // Nothing done on its pages could be saved: the notes say so.
            let words = self.text(&format!("error.{}", ErrorCode::UnsupportedForm), &[]);
            if let Some(editor) = self.editor.as_mut().filter(|one| one.version() != version) {
                editor.outdate();
                if std::mem::take(&mut self.accepts_new) {
                    // The one before is still here.
                    editor.tell_failure(words);
                }
                self.follow_editor();
            }
            return;
        }
        if let Some(editor) = &mut self.editor {
            if editor.version() != version {
                if self.accepts_new || editor.has_nothing() {
                    // The one on the disk may be newer still: it is accepted too, also when it
                    // waits for its password.
                    self.accepts_new &= !self.looking.is_empty();
                    editor.renew(version, stamp, &document.pages);
                    self.forget_old_pictures(file);
                    self.previews.try_again(file);
                } else if stamp.is_some()
                    && editor.stamp == stamp
                    && editor.has_pages(&document.pages)
                {
                    // It was away, and it is the same one again.
                    editor.go_on(version);
                    self.forget_old_pictures(file);
                    self.previews.try_again(file);
                } else {
                    editor.outdate();
                }
            }
        } else {
            // From here on a text can be written at any moment, and the measure of a text cannot fail.
            if let Err(error) = self.service.check_fonts() {
                self.start_failure = Some(error.message(self.lang));
                self.changes |= Changes::OPTIONS;
                return;
            }
            // Of all the windows: what is cut in one means nothing in another.
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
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
            self.accepts_new = false;
            self.saves_after_text = None;
            self.forget_the_file();
            self.styles = editor.styles().clone();
            self.signature = editor.signature().cloned();
            // Its images are files of ours.
            self.remove_in_background(vec![editor.into_images()]);
            self.changes |= Changes::EDITOR;
        }
        self.check_leaving();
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
                // Read before the person made another one, or deleted it.
                let Some(found) = found.filter(|_| !desk.has_new_signature) else {
                    return;
                };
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
        self.check_leaving();
        let is_shown = self.shows_editor();
        let can_save = self.edits_missing().is_none();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let was_ready = self.could_save;
        self.could_save = can_save;
        if editor.take_changed() {
            self.changes |= Changes::EDITOR;
        }
        let file = editor.file();
        let small = editor.take_small_news();
        if !small.is_empty() {
            self.previews.are_different(file, &small);
            self.changes |= Changes::PREVIEWS;
        }
        if was_ready != can_save {
            self.changes |= Changes::OPTIONS;
        }
        if !is_shown {
            editor.let_go_of_pictures();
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

    /// The person goes on with a document that has not changed after all, or not again.
    pub(super) fn nothing_new_to_accept(&mut self) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let item = self.items.get(&editor.file());
        // It will be another one as soon as it is read, or has its password.
        let is_waiting = |item: &Item| matches!(item.state, State::Checking | State::Locked);
        if item.is_some_and(is_waiting) || !std::mem::take(&mut self.accepts_new) {
            return;
        }
        if let Some((item, document)) = item.and_then(|item| Some((item, item.document()?)))
            && editor.is_outdated()
        {
            editor.renew(item.version, item.stamp, &document.pages);
            let file = editor.file();
            self.forget_old_pictures(file);
            self.previews.try_again(file);
            self.follow_editor();
        }
    }

    /// Asks the engine something about the document as it was when it was opened. The answer is `None`
    /// when it was given up, and an error when it was lost. One about a document that is another one
    /// meanwhile, because it was opened again, is nobody's.
    fn ask_of_document<T: Send + 'static>(
        &mut self,
        query: Query,
        ask: impl FnOnce(&dyn Service, &InputFile, &Query) -> Result<Option<T>, PdfError>
        + Send
        + 'static,
        take: impl FnOnce(&mut Editor, Option<Result<T, Lost>>) + Send + 'static,
    ) {
        let Some(editor) = &self.editor else { return };
        let (number, edition, stamp) = (editor.number(), editor.edition(), editor.stamp);
        let Some(item) = self.items.get(&editor.file()) else {
            return;
        };
        let input = item.input();
        let query = match stamp {
            Some(stamp) => query.expecting(stamp),
            None => query,
        };
        self.slowly(
            Urgency::Urgent,
            move |service| guarded(|| ask(service, &input, &query)),
            move |desk, answer| {
                let error = answer.as_ref().err();
                let is_changed = error.is_some_and(|error| error.code == ErrorCode::FileChanged);
                let is_unread = error.is_some_and(cannot_be_read);
                let is_ours = desk
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.number() == number && editor.edition() == edition);
                if !is_ours {
                    return;
                }
                if matches!(answer, Ok(Some(_))) {
                    desk.file_was_read();
                }
                let is_away = is_unread && desk.file_was_not_read();
                let mut begins_to_hold = false;
                desk.answer_editor(number, |editor| {
                    // Of a file that is another one it is not the page that is wrong.
                    let answer = answer.map_err(|error| Lost::of(error.code)).transpose();
                    take(editor, answer.filter(|_| !is_changed && !is_away));
                    if is_changed {
                        editor.outdate();
                    } else if is_away {
                        begins_to_hold = editor.hold();
                    }
                });
                if begins_to_hold {
                    desk.end_the_hold_in_time();
                }
            },
        );
    }

    fn do_editor_work(&mut self, work: Work) {
        let Some(editor) = &self.editor else { return };
        let number = editor.number();
        match work {
            Work::Tile(key, changes, query) => self.ask_of_document(
                query,
                move |service, input, query| {
                    let drawn = service.render_changed(input, key.area(), &changes, query)?;
                    Ok(drawn.map(|bitmap| crate::editor::simplified(bitmap, key.layer)))
                },
                move |editor, answer| editor.tile_done(key, answer),
            ),
            Work::Layers(page, query) => self.ask_of_document(
                query,
                move |service, input, query| service.page_layers_for(input, page, query),
                move |editor, answer| editor.layers_found(page, answer),
            ),
            Work::Text(page, query) => self.ask_of_document(
                query,
                move |service, input, query| service.text_lines_for(input, page, query),
                move |editor, answer| editor.text_found(page, answer),
            ),
            Work::Pieces(page, query) => self.ask_of_document(
                query,
                move |service, input, query| service.pieces_for(input, page, query),
                move |editor, answer| editor.pieces_found(page, answer),
            ),
            Work::Figure(piece, Wish::Letters, query) => self.ask_of_document(
                query,
                move |service, input, query| service.letters(input, piece, query),
                move |editor, answer| editor.letters_found(piece, answer),
            ),
            Work::Figure(piece, Wish::Picture(sharp), query) => self.ask_of_document(
                query,
                move |service, input, query| service.picture_of(input, piece, sharp.scale(), query),
                move |editor, answer| editor.picture_found(piece, sharp, answer),
            ),
            Work::Copy(piece, scale, taken, query) => self.ask_of_document(
                query,
                move |service, input, query| {
                    let drawn = service.copy_of(input, piece, scale, query)?;
                    drawn.map(|drawn| as_image(&drawn, taken)).transpose()
                },
                move |editor, answer| editor.piece_copied(piece, answer),
            ),
            Work::Foresee(page, set, changes, query) => self.ask_of_document(
                query,
                move |service, input, query| service.foresee(input, page, &changes, query),
                move |editor, answer| editor.foreseen_on(page, set, answer),
            ),
            Work::SmallLater(revision, time) => {
                let later = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.small_can_be_drawn(revision));
                };
                self.outbox.send_after(time, Box::new(later));
            }
            Work::Small(page, pixels, changes, edits) => {
                self.ask_of_document(
                    Query::new(),
                    move |service, input, _| {
                        let drawn = service.render_with(input, page, pixels, &changes);
                        drawn.map(Some)
                    },
                    move |editor, answer| editor.small_drawn(page, edits, answer),
                );
            }
            Work::Rested(key, time) => {
                let rested = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.hand_rested(key));
                };
                self.outbox.send_after(time, Box::new(rested));
            }
            Work::Above => self.ask_of_document(
                Query::new(),
                move |service, input, _| service.boxes_above(input).map(Some),
                move |editor, answer| editor.above_found(answer),
            ),
            Work::Settle(settle) => {
                let settled = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.settled(settle));
                };
                self.outbox.send_after(SETTLING, Box::new(settled));
            }
            Work::Look(time) => {
                let look = move |desk: &mut Desk| {
                    desk.answer_editor(number, Editor::looked_at_time);
                };
                self.outbox.send_after(time, Box::new(look));
            }
            Work::Tidy(time) => {
                let tidy = move |desk: &mut Desk| {
                    desk.answer_editor(number, Editor::tidy_up);
                };
                self.outbox.send_after(time, Box::new(tidy));
            }
            Work::LetGo(early, time) => {
                let let_go = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.let_go(early));
                };
                self.outbox.send_after(time, Box::new(let_go));
            }
            Work::Rest(pause, time) => {
                let rested = move |desk: &mut Desk| {
                    desk.answer_editor(number, |editor| editor.rested(pause));
                };
                self.outbox.send_after(time, Box::new(rested));
            }
            Work::Load { load, taken, then } => self.slowly(
                Urgency::Urgent,
                move |service| load.run(service, taken),
                move |desk, loaded| {
                    desk.answer_editor(number, |editor| editor.loaded(loaded, then));
                },
            ),
            Work::Remember(signature) => {
                // What this window has for the next document is that of the editor, when it closes.
                self.signature = None;
                self.has_new_signature = true;
                let is_deleting = signature.is_none();
                let outbox = self.outbox.clone();
                let failed = move || {
                    let tell = move |desk: &mut Desk| {
                        desk.answer_editor(number, |editor| {
                            editor.tell_signature_not_kept(is_deleting);
                        });
                    };
                    outbox.send(Box::new(tell));
                };
                self.preferences.keep_signature(signature, failed);
            }
        }
    }

    /// Puts what was added in the option of the tool, just before the job.
    pub(super) fn prepare_edits(&mut self) -> Vec<std::sync::Arc<crate::editor::Image>> {
        let Some(editor) = &mut self.editor else {
            return Vec::new();
        };
        editor.finish();
        editor.tell_lost();
        editor.waits_no_more();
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
        if saving.is_some() {
            self.leaving_has_saved(is_saved);
        }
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
        self.edit(|editor| {
            editor.forget_paste();
            editor.add_images(images, None);
        });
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
        // For a text just typed one can ask to save, once.
        if editor.waits_for_text() && self.saves_after_text.is_none() {
            return None;
        }
        if let Some(words) = editor.loading_text() {
            return Some(words);
        }
        let nothing = || self.text("app.pages.unchanged", &[]);
        let reason = || editor.lost_text().unwrap_or_else(nothing);
        editor.is_empty().then(reason)
    }
}
