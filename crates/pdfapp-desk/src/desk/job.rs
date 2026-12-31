//! The job: starting it, following it, stopping it, and what it leaves.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pdfapp_core::{FileOutcome, InputFile, JobEvent, JobSpec, PdfError, Sandbox, ToolId};

use super::{Desk, Stage, folder_of};
use crate::changes::{Changes, DeskEvent};
use crate::item::{FileId, Item, Stamp, State, display_name, guarded};
use crate::photos::{self, NotConverted};
use crate::service::{RunningJob, Service};
use crate::summary::{Summary, culprit};

pub(super) struct Job {
    /// Tells what arrives from this job from what is late from another.
    run: u64,
    /// The files it works on: with single pages, only those they come from.
    pub files: Vec<FileId>,
    /// `None` until it has started.
    running: Option<Started>,
    outcomes: Vec<FileOutcome>,
    /// Seen also by what is done before starting, away from here.
    is_stopping: Arc<AtomicBool>,
}

/// A job that somebody follows. It stops when nobody does any more, also when the window goes
/// while the news of its start is on its way. For a job that is over it makes no difference.
struct Started(Box<dyn RunningJob>);

impl Drop for Started {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Job {
    /// Asks it to stop.
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        if let Some(running) = &self.running {
            running.0.cancel();
        }
    }

    fn is_stopping(&self) -> bool {
        self.is_stopping.load(Ordering::SeqCst)
    }
}

/// How long to wait for a job that is asked to stop because the window closes: a program that
/// never answers must not keep the app open.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why a job has not started.
enum NotStarted {
    /// These files, by their place, are no longer those that were opened.
    Changed(Vec<usize>),
    DestinationMissing,
    /// The person changed their mind.
    Stopped,
    Refused(PdfError),
    NotConverted(NotConverted),
}

/// What is needed to start, away from the thread of the interface.
struct Order {
    spec: JobSpec,
    /// The folder chosen by the person, which may be gone.
    destination: Option<PathBuf>,
    /// How each file was when it was opened.
    opened: Vec<Option<Stamp>>,
    is_stopping: Arc<AtomicBool>,
}

impl Order {
    /// Blocks.
    fn start(
        mut self,
        service: &dyn Service,
        on_event: Box<dyn Fn(JobEvent) + Send + Sync>,
    ) -> Result<Started, NotStarted> {
        // One that the sandbox hides is left to the engine, which says why it refuses it.
        let gone = |folder: PathBuf| !folder.is_dir() && !Sandbox::of_this_program().hides(&folder);
        if self.destination.is_some_and(gone) {
            return Err(NotStarted::DestinationMissing);
        }
        let inputs = self.spec.inputs.iter().zip(&self.opened).enumerate();
        let changed: Vec<usize> = inputs
            // One that is no longer there is a mistake that the engine tells about.
            .filter(
                |(_, (input, before))| match (before, Stamp::of(&input.path)) {
                    (Some(before), Some(now)) => *before != now,
                    _ => false,
                },
            )
            .map(|(place, _)| place)
            .collect();
        if !changed.is_empty() {
            return Err(NotStarted::Changed(changed));
        }
        let converted = photos::convert(service, &mut self.spec.inputs, &self.is_stopping)
            .map_err(NotStarted::NotConverted)?;
        if self.is_stopping.load(Ordering::SeqCst) {
            return Err(NotStarted::Stopped);
        }
        let on_event = match converted {
            Some(converted) => Box::new(move |event| on_event(converted.tell(event))),
            None => on_event,
        };
        let job = guarded(|| service.submit(self.spec, on_event)).map_err(NotStarted::Refused)?;
        Ok(Started(job))
    }
}

impl Desk {
    /// Starts the job. When some files are locked their passwords are asked for first, one
    /// after the other: giving up on one leaves everything as it is, and those
    /// [skipped](Self::skip_password) are told among the results.
    ///
    /// With a document in the editor it saves it, and the editor stays as it is. Saving again, also
    /// from beside the results, makes another file.
    pub fn start(&mut self) {
        if !self.can_run() {
            return;
        }
        let waits = self
            .editor
            .as_ref()
            .filter(|editor| editor.waits_for_text());
        if let Some(editor) = waits.filter(|_| self.is_editing()) {
            self.saves_after_text = Some(editor.lost_texts());
            return self.changed(Changes::OPTIONS);
        }
        if self.stage == Stage::Results {
            self.go_back();
        }
        if self.can_run() && !self.ask_first(super::passwords::Purpose::Start) {
            self.launch();
        }
    }

    /// The save that waited for a text, now that it is there. When the text could not be added the person was told
    /// so, and has to decide again.
    pub(super) fn go_on_saving(&mut self) {
        let (Some(lost), Some(editor)) = (self.saves_after_text, &self.editor) else {
            return;
        };
        let is_here = self.shows_editor();
        // The file can be looked at again in the same moment.
        let is_reading = self.is_checking() || self.is_reopening();
        if is_here && (editor.is_loading() || is_reading) {
            return;
        }
        let is_all_there = editor.lost_texts() == lost;
        self.saves_after_text = None;
        self.changed(Changes::OPTIONS);
        if is_here && is_all_there {
            self.start();
        }
    }

    /// The next password, or the job when there are no more to ask for.
    pub(super) fn go_on_starting(&mut self) {
        if !self.can_run() || self.ask_next(super::passwords::Purpose::Start) {
            return;
        }
        // Without one of the files nothing can be put together, and without any that opens there
        // is nothing to do. To repair a file it does not have to open.
        let is_repair = self.tool.is_some_and(|tool| tool.id == ToolId::Repair);
        let is_of_use = |item: &Item| match item.state {
            State::Locked => false,
            State::Failed(_) => is_repair,
            _ => true,
        };
        let has_use = self.those(&self.files).any(|(_, item)| is_of_use(item));
        if self.locked_files().is_empty() || (!self.is_ordered() && has_use) {
            self.launch();
        }
    }

    pub(super) fn launch(&mut self) {
        let images = if self.is_editing() {
            self.prepare_edits()
        } else {
            Vec::new()
        };
        let (Some(tool), Some(form)) = (self.tool, &self.form) else {
            return;
        };
        let options = form.request();
        self.preferences.remember(tool.id, &options);
        let files = match self.page_editor() {
            // Also when others have been added beside it.
            _ if self.is_editing() => self.editor.iter().map(|one| one.file()).collect(),
            Some(editor) => editor.request().0,
            None => self.files.clone(),
        };
        let destination = self.preferences.destination();
        // The page made from an image and a photo converted are in a temporary folder: next to
        // them is not where the results go.
        let has_photos = self.kinds().has_photos;
        let first = self.those(&files).next();
        let beside = first
            .and_then(|(_, item)| {
                let photo = (has_photos && photos::is_photo(&item.path)).then_some(&item.path);
                item.origin.as_ref().or(photo)?.parent()
            })
            .map(Path::to_owned);
        let first_path = self.those(&files).next().map(|(_, item)| item.path.clone());
        let is_stopping = Arc::new(AtomicBool::new(false));
        let order = Order {
            spec: JobSpec {
                tool: tool.id,
                inputs: self
                    .those(&files)
                    .map(|(_, item)| item.input())
                    // What was added to the pages speaks of them in this order.
                    .chain(images.iter().map(|image| InputFile::new(&image.path)))
                    .collect(),
                options,
                dest: destination.clone().or(beside),
            },
            destination,
            opened: self.those(&files).map(|(_, item)| item.stamp).collect(),
            is_stopping: is_stopping.clone(),
        };
        // What the job reads stays until its end, even if the window closes before.
        let folders: Vec<_> = self
            .those(&files)
            .filter_map(|(_, item)| item.folder.clone())
            .collect();

        for id in &files {
            if let Some(item) = self.items.get_mut(id) {
                item.job_failure = None;
            }
        }
        self.undo.clear();
        self.to_select.clear();
        self.next_run += 1;
        let run = self.next_run;
        self.job = Some(Job {
            run,
            files,
            running: None,
            outcomes: Vec::new(),
            is_stopping,
        });
        self.progress = 0.0;
        self.start_failure = None;
        self.stage = Stage::Running;
        self.changed(Changes::STAGE | Changes::PROGRESS);

        let outbox = self.outbox.clone();
        let on_event = Box::new(move |event| {
            let _kept = (&folders, &images);
            let is_last = matches!(event, JobEvent::Finished { .. });
            let message: super::Message =
                Box::new(move |desk: &mut Desk| desk.job_event(run, event));
            // Files end by the thousand, and the bar moves all the time.
            if is_last {
                outbox.send(message);
            } else {
                outbox.send_soon(message);
            }
        });
        let service = self.service.clone();
        let folder = first_path.as_deref().map(folder_of).unwrap_or_default();
        self.ask_disk(
            folder,
            move || order.start(&*service, on_event),
            move |desk, started| desk.job_started(run, started),
        );
    }

    /// The job with this number, while it is in progress.
    fn job_of(&mut self, run: u64) -> Option<&mut Job> {
        let is_running = self.stage == Stage::Running;
        self.job.as_mut().filter(|job| is_running && job.run == run)
    }

    fn job_started(&mut self, run: u64, started: Result<Started, NotStarted>) {
        let Some(job) = self.job_of(run) else {
            return;
        };
        let reason = match started {
            Ok(running) => {
                job.running = Some(running);
                // Asked while it was starting, when there was nobody to tell yet.
                if job.is_stopping() {
                    job.stop();
                }
                return;
            }
            Err(reason) => reason,
        };
        self.edits_are_saved(false);
        let files = self.end_job().map(|job| job.files).unwrap_or_default();
        self.stage = Stage::Options;
        match reason {
            NotStarted::Changed(places) => {
                self.reopen(places.into_iter().map(|place| files[place]).collect());
            }
            NotStarted::DestinationMissing => {
                let folder = self.preferences.destination();
                let name = folder.as_deref().map(display_name).unwrap_or_default();
                self.start_failure = Some(self.text("app.destination.missing", &[&name]));
                self.look_at_destination();
            }
            NotStarted::Refused(error) => self.start_failure = Some(error.message(self.lang)),
            NotStarted::NotConverted(NotConverted { name, error }) => {
                self.start_failure = Some(format!("{name}: {}", error.message(self.lang)));
            }
            NotStarted::Stopped => {}
        }
        self.changed(Changes::STAGE | Changes::OPTIONS);
        self.close_if_asked();
    }

    fn job_event(&mut self, run: u64, event: JobEvent) {
        let is_editing = self.is_editing();
        let Some(job) = self.job_of(run) else {
            return;
        };
        match event {
            JobEvent::Progress { done, total } => {
                self.progress = f64::from(done) / f64::from(total.max(1));
                self.changed(Changes::PROGRESS);
            }
            JobEvent::File(mut outcome) => {
                // The images are files of ours, that nobody has heard of: unless one of them is the
                // reason, it is about the document.
                let about = outcome.error.as_ref().and_then(|error| error.input);
                if is_editing && about.is_none_or(|input| input == 0) {
                    outcome.inputs.truncate(1);
                }
                job.outcomes.push(outcome);
            }
            JobEvent::Finished { cancelled } => self.finish(cancelled),
        }
    }

    /// The job is over, one way or another.
    fn end_job(&mut self) -> Option<Job> {
        self.job.take()
    }

    /// The window was waiting for the job. If something was added to a document meanwhile there is a
    /// question first.
    fn close_if_asked(&mut self) {
        if std::mem::take(&mut self.is_closing) && !self.asks_before_closing() {
            self.events.push(DeskEvent::CanClose);
        }
    }

    fn finish(&mut self, cancelled: bool) {
        self.take_results(cancelled);
        self.close_if_asked();
        // Asked during the job, when the files are not looked at.
        if self.accepts_new {
            self.accept_new_document();
        }
    }

    fn take_results(&mut self, cancelled: bool) {
        let (Some(job), Some(tool)) = (self.end_job(), self.tool) else {
            return;
        };
        let Job {
            files,
            mut outcomes,
            ..
        } = job;
        let is_made = outcomes.iter().any(|outcome| !outcome.outputs.is_empty());
        if cancelled {
            // Also when the file was already made: the person has changed their mind.
            self.give_up_leaving();
        }
        self.edits_are_saved(is_made);
        if cancelled && outcomes.is_empty() {
            // Stopped before anything was done: there is nothing to show.
            self.stage = Stage::Options;
            return self.changed(Changes::STAGE | Changes::OPTIONS);
        }

        let mut by_path: HashMap<PathBuf, Vec<FileId>> = HashMap::new();
        for (id, item) in self.those(&files) {
            by_path.entry(item.path.clone()).or_default().push(id);
        }
        let ids_of = |path: &Path| by_path.get(path).map_or(&[][..], Vec::as_slice);
        // They arrive as they end: told in the order of the files.
        let places: HashMap<FileId, usize> = files.iter().copied().zip(0..).collect();
        outcomes.sort_by_key(|outcome| {
            let first = outcome.inputs.first().and_then(|path| ids_of(path).first());
            first.map_or(0, |id| places[id])
        });
        let summary = Summary::new(self.lang, tool.id, &outcomes, cancelled, |path| {
            // The name of the image, not that of the page made from it.
            let item = ids_of(path).first().and_then(|id| self.items.get(id));
            item.map_or_else(|| display_name(path), Item::name)
        });

        let new_password = self.form.as_ref().and_then(|form| form.new_password());
        let new_password = new_password.cloned();
        let mut results = Vec::new();
        for outcome in &outcomes {
            // A result keeps the protection of its original, unless it has a new one.
            let original = outcome.inputs.first().and_then(|path| ids_of(path).first());
            let original = original.and_then(|id| self.items[id].password.clone());
            let password = new_password.clone().or(original);
            for output in &outcome.outputs {
                results.push(self.new_item(Item::new(output.clone(), password.clone())));
            }
        }
        for outcome in &outcomes {
            let (Some(error), Some(path)) = (&outcome.error, culprit(outcome)) else {
                continue;
            };
            if summary.is_not_ready() {
                continue;
            }
            for id in ids_of(path) {
                if let Some(item) = self.items.get_mut(id) {
                    item.job_failure = Some(error.message(self.lang));
                }
                // The originals that failed stay on the desk, beside the results.
                results.push(*id);
            }
        }
        // Nothing new, or a result of all the files that could not be made: they are all still
        // to be used.
        if summary.created().is_empty() {
            results.clone_from(&self.files);
        }
        self.results = results;
        self.summary = Some(summary);
        self.stage = Stage::Results;
        self.changed(Changes::STAGE | Changes::FILES);
        for id in self.results.clone() {
            if self.items[&id].state == State::Checking {
                self.check(id);
            }
        }
    }

    /// Asks the job to stop. The files already done stay.
    pub fn stop(&mut self) {
        if let Some(job) = &self.job
            && !job.is_stopping()
        {
            job.stop();
            self.changed(Changes::PROGRESS);
        }
    }

    /// How far the job is, from 0 to 1.
    pub fn progress(&self) -> f64 {
        self.progress
    }

    /// The job has been asked to stop and has not stopped yet.
    pub fn is_stopping(&self) -> bool {
        self.job.as_ref().is_some_and(Job::is_stopping)
    }

    /// What came out of the last job, while its results are on the desk.
    pub fn summary(&self) -> Option<&Summary> {
        self.summary.as_ref()
    }

    /// Closing the window now would stop a job: ask first. When there is also something added to a
    /// document that is in no file, it is [`close`](Self::close) that asks, only once.
    pub fn must_ask_to_close(&self) -> bool {
        self.stage == Stage::Running && !self.has_unsaved_edits()
    }

    /// Closes the desk: stops the job, if there is one, and says with
    /// [`DeskEvent::CanClose`] when it is really over, with its temporary files removed. A
    /// program that never answers is waited for only some seconds. Then drop the desk.
    ///
    /// With something added to a document that is in no file, there is first a
    /// [`leave_question`](Self::leave_question): the rest comes after the answer, or never if the
    /// person stays.
    pub fn close(&mut self) {
        if self.asks_before_closing() {
            return;
        }
        if self.stage != Stage::Running {
            self.events.push(DeskEvent::CanClose);
            return;
        }
        self.stop();
        if std::mem::replace(&mut self.is_closing, true) {
            return;
        }
        let give_up = |desk: &mut Desk| desk.close_if_asked();
        self.outbox.send_after(PATIENCE, Box::new(give_up));
    }

    /// The tool of the last job or of the next one makes documents, and not images.
    pub(super) fn makes_documents(&self) -> bool {
        self.tool.is_none_or(|tool| tool.id != ToolId::PdfToImages)
    }
}
