//! What ties the window to its [`Desk`]: commands go in, changes come out.
//!
//! Every view asks the desk for what it shows, and is told what changed. No view keeps a copy,
//! and none is borrowed from the desk while a widget is being changed: widgets answer at once,
//! often with another command.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::glib;
use pdfapp_core::{Lang, texts};
use pdfapp_desk::{Changes, Desk, DeskEvent, EngineService, Preferences};
use pdfapp_linux::{portal, worker};

/// What the window does with what comes out of the desk.
pub trait Views {
    fn update(&self, changes: Changes);
    fn event(&self, event: DeskEvent);
}

pub struct Session {
    pub lang: Lang,
    /// Gone when the window is closing.
    desk: RefCell<Option<Desk>>,
    views: OnceCell<Weak<dyn Views>>,
    is_telling: Cell<bool>,
    /// Some file is known only as the document portal shows it.
    has_portal_files: Cell<bool>,
}

thread_local! {
    /// The session of the window, for what arrives from other threads: they can hold nothing
    /// that belongs to this one.
    static CURRENT: RefCell<Weak<Session>> = const { RefCell::new(Weak::new()) };
}

impl Session {
    pub fn new(lang: Lang, preferences: Preferences) -> Rc<Session> {
        let service = Arc::new(match worker::named(std::env::var_os(worker::VARIABLE)) {
            Some(worker) => EngineService::with_worker(worker, lang),
            None => EngineService::new(lang),
        });
        service.prepare();
        // Before the drawing, so that what has arrived is in the next frame.
        let wake = || {
            glib::idle_add_full(glib::Priority::HIGH_IDLE, || {
                if let Some(session) = CURRENT.with_borrow(Weak::upgrade) {
                    session.run(Desk::pump);
                }
                glib::ControlFlow::Break
            });
        };
        let desk = Desk::new(service, preferences, lang, Arc::new(wake));
        let session = Rc::new(Session {
            lang,
            desk: RefCell::new(Some(desk)),
            views: OnceCell::new(),
            is_telling: Cell::new(false),
            has_portal_files: Cell::new(false),
        });
        CURRENT.set(Rc::downgrade(&session));
        session
    }

    /// Who is told of the changes, from now on.
    pub fn tell(&self, views: Weak<dyn Views>) {
        let _ = self.views.set(views);
    }

    pub fn text(&self, key: &str) -> &'static str {
        texts::get(self.lang, key)
    }

    /// Asks the desk for something to show. When the window is closing there is nothing.
    pub fn read<T: Default>(&self, read: impl FnOnce(&Desk) -> T) -> T {
        self.desk.borrow().as_ref().map(read).unwrap_or_default()
    }

    /// Does something, and shows what changed.
    pub fn run<T: Default>(&self, command: impl FnOnce(&mut Desk) -> T) -> T {
        let done = self.desk.borrow_mut().as_mut().map(command);
        self.tell_changes();
        done.unwrap_or_default()
    }

    /// A widget may answer to what it is told with another command: what that changes is told
    /// in the next turn, and not in the middle of this one.
    fn tell_changes(&self) {
        let Some(views) = self.views.get().and_then(Weak::upgrade) else {
            return;
        };
        if self.is_telling.replace(true) {
            return;
        }
        loop {
            let take = |desk: &mut Desk| (desk.take_changes(), desk.take_events());
            let news = self.desk.borrow_mut().as_mut().map(take);
            let Some((changes, events)) = news else { break };
            if changes.is_empty() && events.is_empty() {
                break;
            }
            views.update(changes);
            events.into_iter().for_each(|event| views.event(event));
        }
        self.is_telling.set(false);
    }

    /// Adds files where they really are, at a position or at the end.
    pub fn add(self: &Rc<Self>, paths: Vec<PathBuf>, position: Option<usize>) {
        if paths.iter().any(|path| portal::is_document(path)) {
            let session = self.clone();
            glib::spawn_future_local(async move {
                let paths = portal::real_paths(paths).await;
                if paths.iter().any(|path| portal::is_document(path)) {
                    session.has_portal_files.set(true);
                }
                session.run(|desk| desk.add(paths, position));
            });
        } else {
            self.run(|desk| desk.add(paths, position));
        }
    }

    /// Whether the results have no folder where they can go: some file is known only through
    /// the portal, and nobody has said where to save.
    pub fn needs_destination(&self) -> bool {
        // Nearly always: there is no need to look at every file.
        if !self.has_portal_files.get() {
            return false;
        }
        self.read(|desk| {
            let mut files = desk.shown().iter().filter_map(|&id| desk.file(id));
            desk.destination().is_none() && files.any(|file| portal::is_document(&file.path))
        })
    }

    /// Lets the desk go, with its files and its programs.
    pub fn end(&self) {
        drop(self.desk.take());
    }
}
