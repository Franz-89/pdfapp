//! The habits shared by all the windows of an app.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use pdfapp_core::{Options, Settings, ToolId};

use crate::editor::Clip;
use crate::layout::PageLayout;

/// The habits shared by all the windows: a clone is the same. The core keeps them, and leaves
/// out passwords and pages.
///
/// They stay on the thread of the interface, and are written in the background, in order.
#[derive(Clone)]
pub struct Preferences(Rc<Shared>);

struct Shared {
    settings: RefCell<Settings>,
    /// Grows when the folder for the results changes.
    revision: Cell<u64>,
    /// Called when it does, to tell the other windows. False when the window is gone.
    windows: RefCell<Vec<Box<dyn Fn() -> bool>>>,
    writer: Writer,
    file: PathBuf,
}

impl Preferences {
    /// Reads the file, which is small: do it before the first window. A missing or damaged one
    /// gives the defaults.
    pub fn load(file: PathBuf) -> Preferences {
        Preferences(Rc::new(Shared {
            settings: RefCell::new(Settings::load(&file)),
            revision: Cell::new(0),
            windows: RefCell::default(),
            writer: Writer::new(file.clone()),
            file,
        }))
    }

    /// The folder for the results, or `None` for next to each original. The folder may be gone,
    /// such as one on a disk taken away. It is kept, because the results must not go to another
    /// place in silence.
    pub fn destination(&self) -> Option<PathBuf> {
        self.0.settings.borrow().destination.clone()
    }

    /// Every window is woken, to show the new one.
    pub fn set_destination(&self, folder: Option<PathBuf>) {
        if self.0.settings.borrow().destination == folder {
            return;
        }
        self.0.settings.borrow_mut().destination = folder;
        self.0.revision.set(self.0.revision.get() + 1);
        self.save();
        self.0.windows.borrow_mut().retain(|tell| tell());
    }

    /// How wide the pages are shown in the grid: see [`PageLayout`](crate::PageLayout).
    pub fn page_width(&self) -> u32 {
        let width = self.0.settings.borrow().page_width;
        let widths = PageLayout::WIDTHS;
        width.map_or(PageLayout::USUAL_WIDTH, |width| {
            width.clamp(*widths.start(), *widths.end())
        })
    }

    /// Of every window opened from now on: those open stay as they are.
    pub fn set_page_width(&self, width: u32) {
        if self.page_width() != width {
            self.0.settings.borrow_mut().page_width = Some(width);
            self.save();
        }
    }

    /// The options last used with a tool.
    pub fn options(&self, tool: ToolId) -> Options {
        self.0.settings.borrow().options(tool)
    }

    pub(crate) fn remember(&self, tool: ToolId, options: &Options) {
        self.0.settings.borrow_mut().remember(tool, options);
        self.save();
    }

    /// Where the signature is when the person has asked to keep it: only this user can read it, and it is
    /// not encrypted. `None` when the settings are in no folder.
    pub(crate) fn signature_file(&self) -> Option<PathBuf> {
        let file = &self.0.file;
        (!file.as_os_str().is_empty()).then(|| file.with_file_name("signature"))
    }

    /// Keeps a signature, in the background, or deletes the one kept. `failed` is called, from another
    /// thread, when it could not be done.
    pub(crate) fn keep_signature(
        &self,
        signature: Option<Clip>,
        failed: impl FnOnce() + Send + 'static,
    ) {
        match self.signature_file() {
            Some(file) => {
                let order = Order::Signature(file, signature, Box::new(failed));
                self.0.writer.send(order);
            }
            None if signature.is_some() => failed(),
            None => {}
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.0.revision.get()
    }

    /// `tell` returns false when it is no longer of use.
    pub(crate) fn when_destination_changes(&self, tell: impl Fn() -> bool + 'static) {
        self.0.windows.borrow_mut().push(Box::new(tell));
    }

    fn save(&self) {
        self.0.writer.write(self.0.settings.borrow().clone());
    }

    /// Waits for the file to be written: before quitting. It is a small file.
    pub fn flush(&self) {
        self.0.writer.flush();
    }
}

/// Writes the settings one after the other, in a thread of its own.
struct Writer {
    orders: Option<mpsc::Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

enum Order {
    Write(Box<Settings>),
    /// In this file, or nothing in it any more.
    Signature(PathBuf, Option<Clip>, Box<dyn FnOnce() + Send>),
    /// Answers when everything before is written.
    Tell(mpsc::Sender<()>),
}

impl Writer {
    fn new(file: PathBuf) -> Writer {
        let (orders, inbox) = mpsc::channel();
        Writer {
            orders: Some(orders),
            thread: Some(thread::spawn(move || write_all(&file, &inbox))),
        }
    }

    fn write(&self, settings: Settings) {
        self.send(Order::Write(Box::new(settings)));
    }

    fn send(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }

    fn flush(&self) {
        let (tell, told) = mpsc::channel();
        if let Some(orders) = &self.orders
            && orders.send(Order::Tell(tell)).is_ok()
        {
            let _ = told.recv();
        }
    }
}

impl Drop for Writer {
    /// What was asked for is still written.
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn write_all(file: &Path, orders: &mpsc::Receiver<Order>) {
    for order in orders {
        match order {
            // Losing a habit is not worth disturbing anyone.
            Order::Write(settings) => drop(settings.save(file)),
            Order::Signature(file, signature, failed) => {
                let delete = || match std::fs::remove_file(&file) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                };
                let done = match signature {
                    Some(signature) => signature
                        .to_bytes()
                        .and_then(|bytes| crate::editor::write_private(&file, &bytes))
                        // The one before must not come back in its place.
                        .inspect_err(|_| drop(delete())),
                    None => delete(),
                };
                if done.is_err() {
                    failed();
                }
            }
            Order::Tell(tell) => drop(tell.send(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn habits_are_written_and_shared() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("inside/settings.json");
        let preferences = Preferences::load(file.clone());
        let other_window = preferences.clone();
        let told = Rc::new(Cell::new(0));
        let count = told.clone();
        preferences.when_destination_changes(move || {
            count.set(count.get() + 1);
            true
        });

        other_window.set_destination(Some("/results".into()));
        other_window.set_destination(Some("/results".into()));
        preferences.remember(ToolId::Rotate, &Options::new().with("angle", "180"));
        assert_eq!(told.get(), 1);
        assert_eq!(preferences.destination(), Some("/results".into()));
        preferences.flush();
        let again = Preferences::load(file.clone());
        assert_eq!(again.destination(), Some("/results".into()));
        assert_eq!(again.options(ToolId::Rotate).text("angle"), "180");
        assert_eq!(again.page_width(), PageLayout::USUAL_WIDTH);

        again.set_page_width(200);
        preferences.flush();
        again.flush();
        assert_eq!(Preferences::load(file.clone()).page_width(), 200);
        again.set_page_width(5000);
        assert_eq!(again.page_width(), 420, "no wider than it can be");

        again.set_destination(None);
        drop(again);
        assert_eq!(
            Preferences::load(file).destination(),
            None,
            "written on leaving"
        );
    }
}
