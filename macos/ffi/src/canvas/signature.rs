//! The signature: the sheet where it is made, and the one that is kept.

use std::sync::{Mutex, MutexGuard};

use super::*;

/// The sheet where a person signs. See `pdfapp_desk::editor::Signing`.
#[derive(uniffi::Object)]
pub struct Signing(Mutex<ed::Signing>);

impl Signing {
    fn inside(&self) -> MutexGuard<'_, ed::Signing> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[uniffi::export]
impl Signing {
    #[uniffi::constructor]
    pub fn new() -> Arc<Signing> {
        Arc::new(Signing(Mutex::default()))
    }

    pub fn press(&self, at: EditorPoint) {
        self.inside().press(at.x, at.y);
    }

    pub fn moved(&self, at: EditorPoint) {
        self.inside().moved(at.x, at.y);
    }

    pub fn release(&self) {
        self.inside().release();
    }

    /// Takes away the last line.
    pub fn undo(&self) {
        self.inside().undo();
    }

    pub fn clear(&self) {
        self.inside().clear();
    }

    pub fn is_empty(&self) -> bool {
        self.inside().is_empty()
    }

    /// The numbers of what to paint, one after the other. At a movement only the last ones are new.
    pub fn looks(&self) -> Vec<u64> {
        self.inside().looks().iter().map(|look| look.id).collect()
    }

    /// The shapes of one of `looks`, which never change.
    pub fn look(&self, id: u64) -> Option<EditorLook> {
        let looks = self.inside().looks();
        let look = looks.iter().find(|look| look.id == id)?;
        Some((&**look).into())
    }
}

/// What is written on the sheet, in the language of the person.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SigningWords {
    pub title: String,
    pub draw_here: String,
    pub note: String,
    pub remember: String,
    pub kept: String,
    pub use_image: String,
    pub undo: String,
    pub clear: String,
    pub cancel: String,
    pub sign: String,
}

/// The signature that a click puts on the page, to show it.
#[derive(Clone, uniffi::Record)]
pub struct EditorSignature {
    pub look: EditorLook,
    /// Around it.
    pub place: EditorRect,
    /// The pixels of the image in it, when it was not drawn by hand.
    pub picture: Option<Arc<Picture>>,
}

#[uniffi::export]
impl Canvas {
    pub fn signing_words(&self) -> Option<SigningWords> {
        let words = self.read(Editor::signing_words)?;
        Some(SigningWords {
            title: words.title,
            draw_here: words.draw_here,
            note: words.note,
            remember: words.remember,
            kept: words.kept,
            use_image: words.use_image,
            undo: words.undo,
            clear: words.clear,
            cancel: words.cancel,
            sign: words.sign,
        })
    }

    pub fn sign_with_drawing(&self, signing: Arc<Signing>, remember: bool) {
        let drawn = ed::SignatureSource::Drawn(signing.inside().clone());
        self.edit(|editor| editor.sign_with(drawn, remember));
    }

    pub fn sign_with_image(&self, path: String, remember: bool) {
        let image = ed::SignatureSource::File(path.into());
        self.edit(|editor| editor.sign_with(image, remember));
    }

    /// A PNG, for a picture of a kind that only macOS reads.
    pub fn sign_with_bytes(&self, bytes: Vec<u8>, remember: bool) {
        let image = ed::SignatureSource::Bytes(bytes);
        self.edit(|editor| editor.sign_with(image, remember));
    }

    /// `None` when there is none yet.
    pub fn signature(&self) -> Option<EditorSignature> {
        let found = self.read(|editor| {
            let (look, place) = editor.signature_look()?;
            Some((look, place, editor.signature_picture()))
        });
        let (look, place, picture) = found.flatten()?;
        Some(EditorSignature {
            look: (&*look).into(),
            place: place.into(),
            picture: picture.map(|picture| Arc::new(Picture::Piece(picture))),
        })
    }
}
