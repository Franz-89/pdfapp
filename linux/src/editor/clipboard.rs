//! What is copied from the pages: in the form of the app, whole, and as text for the other programs.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_desk::editor::{Clip, Editor};

use pdfapp_page::Point;

use super::EditorView;
use super::images::{READ, is_image};

/// How many times a clipboard that somebody else is using is tried again: for half a second.
const TRIES: usize = 5;
/// Files, as the file managers give them.
const FILES: &str = "text/uri-list";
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

    fn clip(&self) -> Option<Clip> {
        self.imp().clip.borrow().clone()
    }
}

mod imp {
    use std::pin::Pin;

    use super::*;

    /// As the programs of Linux name a text.
    const TEXTS: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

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
            gdk::ContentFormats::new(&types)
        }

        fn write_mime_type_future(
            &self,
            mime: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (clip, stream) = (self.clip.borrow().clone(), stream.clone());
            let is_ours = mime == Clip::TYPE;
            Box::pin(async move {
                let failed = || glib::Error::new(gio::IOErrorEnum::Failed, "nothing to give");
                let clip = clip.ok_or_else(failed)?;
                let bytes = match is_ours {
                    true => gio::spawn_blocking(move || clip.to_bytes())
                        .await
                        .map_err(|_| failed())?
                        .map_err(|_| failed())?,
                    false => clip.text().into_bytes(),
                };
                let written = stream.write_all_future(bytes, priority).await;
                written.map(drop).map_err(|(_, error)| error)
            })
        }
    }
}

impl EditorView {
    pub(super) fn copy(&self, is_cut: bool) {
        let ours = |clip: Clip| Copied::new(clip).upcast::<gdk::ContentProvider>();
        let text = |text: &str| gdk::ContentProvider::for_value(&text.to_value());
        let (content, cut) = if is_cut {
            let Some(cut) = self.edit(Editor::begin_cut) else {
                return;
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
            let Some(content) = copied else { return };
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
        });
    }

    pub(super) fn is_writing(&self) -> bool {
        self.session
            .read(|desk| desk.editor().is_some_and(Editor::is_writing))
    }

    /// Our own things first, then files copied in the file manager, a text and a picture. The text goes before
    /// the picture because who copies the cells of a spreadsheet gets both, and means the words; a picture
    /// copied as such has no words. In a text that is being written only a text goes.
    pub(super) fn paste(self: &Rc<Self>, at: Option<Point>) {
        let clipboard = self.canvas.clipboard();
        if self.is_writing() {
            return self.paste_text(&clipboard);
        }
        // From this window there is nothing to read.
        let ours = clipboard.content().and_downcast::<Copied>();
        if let Some(clip) = ours.and_then(|copied| copied.clip()) {
            return self.edit(|editor| editor.paste(&clip, at));
        }
        let formats = clipboard.formats();
        // With all that GTK can make of what there is.
        let kinds = formats.clone().union_deserialize_types();
        let has = |kind: glib::Type| kinds.contains_type(kind);
        if formats.contain_mime_type(Clip::TYPE) {
            self.paste_with(at, async move |view, at| {
                let bytes = read(&clipboard, &[Clip::TYPE]).await?;
                view.upgrade()?.edit(|editor| editor.paste_bytes(bytes, at));
                Some(())
            });
        } else if formats.contain_mime_type(FILES) {
            self.paste_with(at, async move |view, at| {
                let kind = gdk::FileList::static_type();
                let files = clipboard
                    .read_value_future(kind, glib::Priority::DEFAULT)
                    .await;
                let files = files.ok()?.get::<gdk::FileList>().ok()?.files();
                let paths = files.iter().filter_map(|file| file.path());
                let images: Vec<_> = paths.filter(|path| is_image(path)).collect();
                let view = view.upgrade()?;
                match images.is_empty() {
                    // The addresses of the files, or whatever text there is with them.
                    true => view.paste_text(&clipboard),
                    false => view.add_files(images, at),
                }
                Some(())
            });
        } else if has(glib::Type::STRING) {
            self.paste_text(&clipboard);
        } else if let Some(form) = READ
            .into_iter()
            .find(|form| formats.contain_mime_type(form))
        {
            self.paste_with(at, async move |view, at| {
                let bytes = read(&clipboard, &[form]).await?;
                view.upgrade()?
                    .edit(|editor| editor.add_image_bytes(bytes, at));
                Some(())
            });
        } else if has(gdk::Texture::static_type()) {
            self.paste_with(at, async move |view, at| {
                let picture = clipboard.read_texture_future().await.ok()??;
                view.upgrade()?.add_texture(&picture, at);
                Some(())
            });
        }
    }

    /// Reads what another program has, which can take a while: the document may be closed when it comes.
    fn paste_with(
        &self,
        at: Option<Point>,
        read: impl AsyncFnOnce(Weak<EditorView>, Option<Point>) -> Option<()> + 'static,
    ) {
        let view = self.this.clone();
        glib::spawn_future_local(async move {
            // Nothing: it has changed its mind, or it has gone.
            let _ = read(view, at).await;
        });
    }

    pub(super) fn paste_text(self: &Rc<Self>, clipboard: &gdk::Clipboard) {
        let (this, clipboard) = (Rc::downgrade(self), clipboard.clone());
        glib::spawn_future_local(async move {
            let text = clipboard.read_text_future().await.ok().flatten();
            if let (Some(view), Some(text)) = (this.upgrade(), text) {
                view.edit(|editor| editor.paste_text(&text));
            }
        });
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

/// All that the clipboard has in the first of these forms that it has.
async fn read(clipboard: &gdk::Clipboard, forms: &[&str]) -> Option<Vec<u8>> {
    let (stream, _) = clipboard
        .read_future(forms, glib::Priority::DEFAULT)
        .await
        .ok()?;
    let into = gio::MemoryOutputStream::new_resizable();
    let flags =
        gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET;
    into.splice_future(&stream, flags, glib::Priority::DEFAULT)
        .await
        .ok()?;
    Some(into.steal_as_bytes().to_vec())
}
