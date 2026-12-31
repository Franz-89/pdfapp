//! What is pasted: it goes where it was asked for, or nowhere, and then that is said.
//!
//! Another program can take its time, and the person does something else meanwhile. Or it never answers what it
//! promised. On X11 GTK gives an answer to the first who asked for that form and is still waiting, also when it
//! was given up long before: so for each question without an answer one more is asked the next time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use pdfapp_desk::FileId;
use pdfapp_desk::editor::Clip;
use pdfapp_page::{ObjectId, PageKey, Point};

use super::EditorView;
use super::clipboard::Copied;
use super::images::{READ, is_image};

/// Files, as the file managers give them.
const FILES: &str = "text/uri-list";
/// How long another program can be silent before what it promised is given up. A large image from a slow
/// computer can take longer, as long as something of it arrives.
const SILENCE: Duration = Duration::from_secs(5);
/// What GTK reads by itself does not say how it goes.
const ALL_OF_IT: Duration = Duration::from_secs(20);
const PIECE: usize = 1 << 20;
/// A program that never answers is not asked more and more.
const MOST_ASKED: usize = 7;

/// Where something is to go: known when it is asked for, and looked at again when it comes.
pub struct Asked {
    file: Option<FileId>,
    /// The text that was being written, and its corner on the page: a new one has no number of its own.
    text: Option<(ObjectId, PageKey, Point)>,
    /// In the window, when the person pointed at it.
    at: Option<Point>,
    /// The scroll and the zoom then.
    from: (Point, f64),
    /// The same place on the page, or the middle of what was in sight.
    spot: (PageKey, Point),
}

impl Asked {
    fn is_the_same_text(&self, other: &Asked) -> bool {
        match (&self.text, &other.text) {
            (None, None) => true,
            (Some((id, page, corner)), Some((other_id, other_page, other_corner))) => {
                let apart = *corner - *other_corner;
                // On whole pixels it is not in the same place at another zoom.
                (id, page) == (other_id, other_page) && apart.x.abs().max(apart.y.abs()) < 2.0
            }
            _ => false,
        }
    }
}

/// How many questions had no answer, for each form of each clipboard.
#[derive(Default)]
pub struct Unanswered(RefCell<HashMap<(String, bool), usize>>);

impl EditorView {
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
        if formats.contain_mime_type(Clip::TYPE) {
            let Some(asked) = self.ask(at) else { return };
            let this = self.clone();
            glib::spawn_future_local(async move {
                let bytes = this.read(&clipboard, Clip::TYPE).await;
                this.arrived(&asked, bytes, |view, bytes, at| {
                    view.edit(|editor| editor.paste_bytes(bytes, at));
                });
            });
        } else if formats.contain_mime_type(FILES) {
            self.paste_files(&clipboard, at);
        } else if kinds.contains_type(glib::Type::STRING) {
            self.paste_text(&clipboard);
        } else {
            self.paste_picture(&clipboard, at);
        }
    }

    fn paste_files(self: &Rc<Self>, clipboard: &gdk::Clipboard, at: Option<Point>) {
        let Some(asked) = self.ask(at) else { return };
        let (this, clipboard) = (self.clone(), clipboard.clone());
        glib::spawn_future_local(async move {
            let kind = gdk::FileList::static_type();
            let ask = || clipboard.read_value_future(kind, glib::Priority::DEFAULT);
            let files = this.question(&clipboard, FILES, SILENCE, ask).await;
            let images = files.and_then(|files| {
                let files = files.get::<gdk::FileList>().ok()?.files();
                let paths = files.iter().filter_map(|file| file.path());
                Some(
                    paths
                        .filter(|path| is_image(path))
                        .collect::<Vec<PathBuf>>(),
                )
            });
            // The address of a picture on the web comes with the picture, and other files with their names.
            let kinds = clipboard.formats().union_deserialize_types();
            this.arrived(&asked, images, |view, images, at| {
                if !images.is_empty() {
                    view.add_files(images, at);
                } else if kinds.contains_type(gdk::Texture::static_type()) {
                    view.paste_picture(&clipboard, at);
                } else {
                    view.paste_text(&clipboard);
                }
            });
        });
    }

    fn paste_picture(self: &Rc<Self>, clipboard: &gdk::Clipboard, at: Option<Point>) {
        let formats = clipboard.formats();
        let form = READ
            .into_iter()
            .find(|form| formats.contain_mime_type(form));
        let can_be_read = formats
            .union_deserialize_types()
            .contains_type(gdk::Texture::static_type());
        let Some(asked) = self.ask(at).filter(|_| can_be_read) else {
            return;
        };
        let (this, clipboard) = (self.clone(), clipboard.clone());
        glib::spawn_future_local(async move {
            let bytes = match form {
                Some(form) => this.read(&clipboard, form).await,
                None => {
                    let ask = || clipboard.read_texture_future();
                    let picture = this.question(&clipboard, "picture", ALL_OF_IT, ask).await;
                    match picture.flatten() {
                        Some(picture) => bytes_of(picture).await,
                        None => None,
                    }
                }
            };
            this.arrived(&asked, bytes, |view, bytes, at| {
                view.edit(|editor| editor.add_image_bytes(bytes, at));
            });
        });
    }

    pub(super) fn paste_text(self: &Rc<Self>, clipboard: &gdk::Clipboard) {
        let Some(asked) = self.ask(None) else { return };
        let (this, clipboard) = (self.clone(), clipboard.clone());
        glib::spawn_future_local(async move {
            let ask = || clipboard.read_text_future();
            let text = this.question(&clipboard, "text", SILENCE, ask).await;
            this.arrived(&asked, text.flatten(), |view, text, _| {
                view.edit(|editor| editor.paste_text(&text));
            });
        });
    }

    /// Pixels that another program lets go on the pages, in whatever form it has them.
    pub(super) fn drop_texture(self: &Rc<Self>, picture: &gdk::Texture, at: Point) {
        let Some(asked) = self.ask(Some(at)) else {
            return;
        };
        let (this, picture) = (self.clone(), picture.clone());
        glib::spawn_future_local(async move {
            let bytes = bytes_of(picture).await;
            this.arrived(&asked, bytes, |view, bytes, at| {
                view.edit(|editor| match at {
                    Some(at) => editor.drop_image_bytes(bytes, at),
                    None => editor.add_image_bytes(bytes, None),
                });
            });
        });
    }

    fn ask(&self, at: Option<Point>) -> Option<Asked> {
        self.session.read(|desk| {
            let editor = desk.editor()?;
            let view = editor.view();
            let text = editor.is_writing().then(|| {
                let written = editor.objects().into_iter().find(|one| one.is_writing)?;
                let corner = Point::new(written.place.left, written.place.top);
                let corner = view.to_page(written.page, corner);
                Some((written.id, written.page, corner))
            });
            let screen = view.screen();
            let middle = Point::new(screen.width / 2.0, screen.height / 2.0);
            let page = at.map_or(view.current_page(), |at| view.page_near(at));
            Some(Asked {
                file: Some(editor.file()),
                text: text.flatten(),
                at,
                from: (view.scroll(), view.zoom()),
                spot: (page, view.to_page(page, at.unwrap_or(middle))),
            })
        })
    }

    /// Does something with what has come, where it was asked for. When that is no longer there it is said, as
    /// when nothing has come. Of a document that is no longer open nobody asks any more.
    fn arrived<T>(
        self: &Rc<Self>,
        asked: &Asked,
        what: Option<T>,
        put: impl FnOnce(&Rc<Self>, T, Option<Point>),
    ) {
        let Some(now) = self.ask(asked.at).filter(|now| now.file == asked.file) else {
            return;
        };
        let Some(what) = what.filter(|_| now.is_the_same_text(asked)) else {
            return self.show_message(self.session.text("app.editor.cannot-paste"));
        };
        let at = match now.from == asked.from {
            true => asked.at,
            false => self.session.read(|desk| {
                let (page, spot) = asked.spot;
                Some(desk.editor()?.view().to_window(page).apply(spot))
            }),
        };
        put(self, what, at);
    }

    /// The first answer to a question about a clipboard, or nothing after some time.
    async fn question<T, F: Future<Output = Result<T, glib::Error>>>(
        &self,
        clipboard: &gdk::Clipboard,
        form: &str,
        patience: Duration,
        ask: impl Fn() -> F,
    ) -> Option<T> {
        let is_primary = *clipboard == self.canvas.primary_clipboard();
        let key = (form.to_owned(), is_primary);
        let before = self.unanswered.0.borrow().get(&key).copied();
        let before = before.unwrap_or_default();
        let mut asked: Vec<Pin<Box<F>>> = (0..=before).map(|_| Box::pin(ask())).collect();
        let first = poll_fn(|context| {
            for one in &mut asked {
                if let Poll::Ready(answer) = one.as_mut().poll(context) {
                    return Poll::Ready(answer);
                }
            }
            Poll::Pending
        });
        match glib::future_with_timeout(patience, first).await {
            Ok(answer) => answer.ok(),
            Err(_) => {
                let waiting = (before + before + 1).min(MOST_ASKED);
                self.unanswered.0.borrow_mut().insert(key, waiting);
                None
            }
        }
    }

    /// All that the clipboard has in one form. Nothing when it stops arriving.
    async fn read(&self, clipboard: &gdk::Clipboard, form: &str) -> Option<Vec<u8>> {
        let forms = [form];
        let ask = || clipboard.read_future(&forms, glib::Priority::DEFAULT);
        let (stream, _) = self.question(clipboard, form, SILENCE, ask).await?;
        let mut all = Vec::new();
        loop {
            let piece = stream.read_bytes_future(PIECE, glib::Priority::DEFAULT);
            let piece = glib::future_with_timeout(SILENCE, piece).await.ok()?.ok()?;
            if piece.is_empty() {
                return Some(all);
            }
            all.extend_from_slice(&piece);
        }
    }
}

/// In a form that the engine reads. A large one takes a while.
pub(super) async fn bytes_of(picture: gdk::Texture) -> Option<Vec<u8>> {
    let bytes = gio::spawn_blocking(move || picture.save_to_png_bytes().to_vec());
    bytes.await.ok()
}
