//! What the app is doing, without any interface: the files on the desk, the tool chosen, its
//! options, the pages one by one, the previews, the job and its results. The apps for Mac,
//! Windows and Linux draw what is here and pass on what the person does, so that no rule is
//! written twice.
//!
//! # How an app uses it
//!
//! Each window has a [`Desk`], which stays on the thread of the interface. Its methods are of
//! two kinds:
//!
//! - **commands**, such as [`Desk::add`], [`Desk::choose`] and [`Desk::start`]. They return at
//!   once. What is slow, such as reading a file, is done in the background;
//! - **readings**, such as [`Desk::shown`], [`Desk::options`] and [`Desk::can_run`]. They give
//!   what to draw, with the words already in the language of the person. They are cheap, so an
//!   app keeps no copy of them.
//!
//! When the background has found something it calls `wake`, from any thread. The app then calls
//! [`Desk::pump`] on its own thread. After that, and after each command, it looks at
//! [`Desk::take_changes`] to know what to draw again, and at [`Desk::take_events`] for what it
//! has to ask or tell once.
//!
//! ```
//! use std::sync::{Arc, mpsc};
//!
//! use pdfapp_core::{Lang, ToolId};
//! use pdfapp_desk::{Changes, Desk, DeskEvent, EngineService, Preferences};
//!
//! # let settings = tempfile::tempdir().unwrap();
//! # let settings = settings.path().join("settings.json");
//! let preferences = Preferences::load(settings);
//! let service = Arc::new(EngineService::new(Lang::En));
//! service.prepare();
//! // Here a channel; in an app, a message to the thread of the interface.
//! let (wake, woken) = mpsc::channel();
//! let wake = Arc::new(move || {
//!     let _ = wake.send(());
//! });
//! let mut desk = Desk::new(service, preferences, Lang::En, wake);
//!
//! // The person drops a file and chooses a tool.
//! desk.add(vec!["contract.pdf".into()], None);
//! desk.choose(ToolId::Rotate);
//!
//! // The app is woken: this is what it does every time, and after each command too.
//! while desk.shown().is_empty() {
//!     woken.recv().unwrap();
//!     desk.pump();
//! }
//! if desk.take_changes().contains(Changes::FILES) {
//!     for file in desk.shown().iter().filter_map(|&id| desk.file(id)) {
//!         println!("{} {}", file.name, file.caption);
//!     }
//! }
//! for event in desk.take_events() {
//!     match event {
//!         DeskEvent::Skipped { message } => println!("{message}"),
//!         DeskEvent::PasswordNeeded { title, .. } => println!("{title}"),
//!         DeskEvent::PasswordTried { .. } | DeskEvent::CanClose => {}
//!     }
//! }
//! ```
//!
//! # The windows and the app
//!
//! - The windows of an app share the [`Preferences`] and the threads: give each desk a clone of
//!   both, with [`Desk::with_background`].
//! - To close a window: when [`Desk::must_ask_to_close`] says so, ask first. Then call
//!   [`Desk::close`], wait for [`DeskEvent::CanClose`] while going on as usual, and drop the
//!   desk. Meanwhile there can be a [`Desk::leave_question`]: see below.
//! - To quit close the windows in this way, one after the other. If one stays open, which is when
//!   [`Desk::is_leaving`] is false again and [`DeskEvent::CanClose`] has not come, the person has
//!   changed their mind. After closing them all, call [`Preferences::flush`] and
//!   [`remove_temporary_files`].
//! - When a window comes to the front call [`Desk::look_again`]: another program may have
//!   changed the files.
//! - At every movement tell the pages in sight with [`Desk::want_previews`]; a picture that is
//!   ready comes with [`Changes::PREVIEWS`].
//!
//! # The editor of the pages
//!
//! With the tool "edit" the desk has a document in an editor: its pages on a canvas, and what a
//! person adds to them. The module [`editor`] is the guide for the canvas of an app.
//!
//! # Tests
//!
//! With [`Background::by_hand`] nothing happens until the test says so, on its own thread. A
//! false [`Service`] takes the place of the engine.

mod background;
mod catalogue;
mod changes;
mod desk;
pub mod editor;
mod history;
mod item;
mod layout;
mod options;
mod pages;
mod photos;
mod preferences;
mod previews;
mod private;
mod scan;
mod service;
mod summary;
mod words;

pub use background::{Background, Wake};
pub use catalogue::{ToolGroup, ToolView};
pub use changes::{Changes, DeskEvent};
pub use desk::{
    Advice, AdviceKind, Cut, Desk, Destination, FileView, LeaveAnswer, LeaveQuestion, PageCommand,
    PageSet, PageTile, PageView, Stage,
};
pub use item::{FileId, FileState};
pub use layout::{Gap, PageLayout, Place, gap};
pub use options::{ChoiceView, OptionView, OptionsForm};
pub use pages::{GridPage, PageChange, PageChooser, PageEditor, PageEdits, PageId, PageSelection};
pub use photos::PhotoConverter;
pub use preferences::Preferences;
pub use previews::{PreviewRequest, preview_pixels};
pub use private::remove_temporary_files;
pub use service::{EngineService, RunningJob, Service};
pub use summary::{Note, Problem, Saving, Summary};
pub use words::{counted, file_size, number, percent};
