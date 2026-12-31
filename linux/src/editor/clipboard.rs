//! What is copied from the pages: in the form of the app, whole, and as a text or a picture for the other
//! programs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_desk::editor::{Clip, Editor};
use pdfapp_page::Point;

use super::EditorView;
use super::pasting::bytes_of;
use crate::picture::texture_of;

/// How many times a clipboard that somebody else is using is tried again: for half a second.
const TRIES: usize = 5;
const BETWEEN_TRIES: Duration = Duration::from_millis(100);

glib::wrapper! {
    /// It keeps what was copied, and makes the bytes only when somebody asks for them: with images it
    /// reads their files.
    pub struct Copied(ObjectSubclass<imp::Copied>)
        @extends gdk::ContentProvider;
}

impl Copied {
    fn new(clip: Clip) -> Copied {
        let copied: Copied = glib::Object::new();
        copied.imp().clip.replace(Some(clip));
        copied
    }

    pub fn clip(&self) -> Option<Clip> {
        self.imp().clip.borrow().clone()
    }
}

mod imp {
    use std::pin::Pin;

    use super::*;

    /// As the programs of Linux name a text.
    const TEXTS: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

    const PICTURE: &str = "image/png";

    #[derive(Default)]
    pub struct Copied {
        pub clip: RefCell<Option<Clip>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Copied {
        const NAME: &'static str = "DeskCopied";
        type Type = super::Copied;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Copied {}

    impl ContentProviderImpl for Copied {
        fn formats(&self) -> gdk::ContentFormats {
            let has_text = |clip: &Clip| !clip.text().is_empty();
            let mut types = vec![Clip::TYPE];
            if self.clip.borrow().as_ref().is_some_and(has_text) {
                types.extend(TEXTS);
            }
            if self
                .clip
                .borrow()
                .as_ref()
                .is_some_and(|clip| clip.picture().is_some())
            {
                types.push(PICTURE);
            }
            gdk::ContentFormats::new(&types)
        }

        fn write_mime_type_future(
            &self,
            mime: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (clip, stream) = (self.clip.borrow().clone(), stream.clone());
            let (is_ours, is_picture) = (mime == Clip::TYPE, mime == PICTURE);
            Box::pin(async move {
                let failed = || glib::Error::new(gio::IOErrorEnum::Failed, "nothing to give");
                let clip = clip.ok_or_else(failed)?;
                let bytes = if is_ours {
                    gio::spawn_blocking(move || clip.to_bytes())
                        .await
                        .map_err(|_| failed())?
                        .map_err(|_| failed())?
                } else if is_picture {
                    picture_of(clip).await.ok_or_else(failed)?
                } else {
                    clip.text().into_bytes()
                };
                let written = stream.write_all_future(bytes, priority).await;
                written.map(drop).map_err(|(_, error)| error)
            })
        }
    }
}

/// The bytes of a PNG: of the image itself, or of what is seen of it where its file can say more.
async fn picture_of(clip: Clip) -> Option<Vec<u8>> {
    if clip.png().is_some() {
        let read = gio::spawn_blocking(move || std::fs::read(clip.png()?).ok());
        return read.await.ok().flatten();
    }
    bytes_of(texture_of(clip.picture()?.clone())).await
}

/// An image of the document comes from the engine some time after the key.
#[derive(Default)]
pub struct Late {
    /// How many times something was put in the clipboard, by any program.
    changes: Cell<u64>,
    waits: RefCell<Option<Waits>>,
}

struct Waits {
    /// How many there had been at the key.
    since: u64,
    /// Something was to be pasted meanwhile, there or where it goes by itself.
    then_pastes: Option<Option<Point>>,
}

impl EditorView {
    pub(super) fn watch_the_clipboard(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.canvas.clipboard().connect_changed(move |_| {
            if let Some(view) = this.upgrade() {
                view.late.changes.set(view.late.changes.get() + 1);
            }
        });
    }

    /// For a key or a menu.
    pub(super) fn copy(&self, is_cut: bool) {
        self.late.waits.take();
        self.copy_then(is_cut, None);
    }

    /// The image is there. What the person has copied since the key, in any program, is newer: it stays, and the
    /// image stays on its page also when it was to be cut.
    pub(super) fn copy_what_was_late(&self, is_cut: bool) {
        let waits = self.late.waits.take();
        let then_pastes = waits.as_ref().and_then(|waits| waits.then_pastes);
        if waits.is_some_and(|waits| waits.since == self.late.changes.get()) {
            return self.copy_then(is_cut, then_pastes);
        }
        // Nothing keeps it any more.
        if is_cut {
            self.edit(Editor::begin_cut);
        } else {
            self.edit(Editor::copy);
        }
        self.show_message(self.session.text("app.editor.image-not-copied"));
    }

    /// True when what is to be pasted is still on its way: it is pasted then.
    pub(super) fn waits_for_the_copy(&self, at: Option<Point>) -> bool {
        let mut waits = self.late.waits.borrow_mut();
        let newest = waits
            .as_mut()
            .filter(|waits| waits.since == self.late.changes.get());
        newest.map(|waits| waits.then_pastes = Some(at)).is_some()
    }

    /// It can end without an image: the engine has none to give, or the document is another one. That has been
    /// told, and nothing is pasted.
    pub(super) fn give_up_the_copy(&self) {
        self.late.waits.take();
    }

    fn copy_then(&self, is_cut: bool, then_pastes: Option<Option<Point>>) {
        let ours = |clip: Clip| Copied::new(clip).upcast::<gdk::ContentProvider>();
        let text = |text: &str| gdk::ContentProvider::for_value(&text.to_value());
        let since = self.late.changes.get();
        let is_late = || {
            self.late.waits.replace(Some(Waits {
                since,
                then_pastes: None,
            }));
        };
        let (content, cut) = if is_cut {
            let Some(cut) = self.edit(Editor::begin_cut) else {
                return is_late();
            };
            let content = match (cut.clip(), cut.text()) {
                (Some(clip), _) => ours(clip.clone()),
                (_, words) => text(words.unwrap_or_default()),
            };
            (content, Some(cut))
        } else {
            let copied = match self.is_writing() {
                true => self.edit(Editor::copy_text).map(|words| text(&words)),
                false => self.edit(Editor::copy).map(ours),
            };
            let Some(content) = copied else {
                return is_late();
            };
            (content, None)
        };
        let (this, clipboard) = (self.this.clone(), self.canvas.clipboard());
        glib::spawn_future_local(async move {
            let mut is_there = clipboard.set_content(Some(&content)).is_ok();
            for _ in 0..TRIES {
                if is_there {
                    break;
                }
                glib::timeout_future(BETWEEN_TRIES).await;
                is_there = clipboard.set_content(Some(&content)).is_ok();
            }
            let Some(view) = this.upgrade() else { return };
            match cut {
                // Nothing is taken away before it is safe elsewhere.
                Some(cut) if is_there => drop(view.edit(|editor| editor.finish_cut(&cut))),
                _ if !is_there => view.show_message(view.session.text("app.editor.cannot-copy")),
                _ => {}
            }
            if let Some(at) = then_pastes.filter(|_| is_there) {
                view.paste(at);
            }
        });
    }

    pub(super) fn is_writing(&self) -> bool {
        self.session
            .read(|desk| desk.editor().is_some_and(Editor::is_writing))
    }

    /// What is selected in a text is at once what the middle button pastes, as in every field here.
    pub(super) fn give_the_selection(&self) {
        let selected = self.session.read(|desk| {
            let typing = desk.editor()?.typing()?;
            let text = typing.selected_text();
            (!text.is_empty()).then(|| text.to_owned())
        });
        if let Some(text) = selected {
            self.canvas.primary_clipboard().set_text(&text);
        }
    }
}
