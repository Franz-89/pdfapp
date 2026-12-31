//! What is copied from the pages: in the form of the app, whole, and as text for the other programs.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_desk::editor::{Clip, Editor};

use pdfapp_page::Point;

use super::EditorView;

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
        let Some(clip) = self.edit(Editor::copy) else {
            return;
        };
        let copied = Copied::new(clip);
        if self.canvas.clipboard().set_content(Some(&copied)).is_ok() && is_cut {
            self.edit(Editor::cut);
        }
    }

    pub(super) fn paste(self: &Rc<Self>, at: Option<Point>) {
        let clipboard = self.canvas.clipboard();
        // From this window there is nothing to read.
        let ours = clipboard.content().and_downcast::<Copied>();
        if let Some(clip) = ours.and_then(|copied| copied.clip()) {
            return self.edit(|editor| editor.paste(&clip, at));
        }
        if !clipboard.formats().contain_mime_type(Clip::TYPE) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(bytes) = read(&clipboard, &[Clip::TYPE]).await else {
                return;
            };
            if let Some(view) = this.upgrade() {
                view.edit(|editor| editor.paste_bytes(bytes, at));
            }
        });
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
