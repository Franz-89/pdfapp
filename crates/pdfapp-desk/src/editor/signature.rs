//! A signature drawn by hand or from an image. It is a picture: it does not have the value of a
//! digital signature, and the app says so where it is made.

use std::path::PathBuf;
use std::sync::Arc;

use pdfapp_page::{Color, Object, PageKey, Point, Rect, Size, Stroke, bounds_of};

use super::acting::UNBORN;
use super::adding::SIGNATURE;
use super::drawing::{Drawing, MOST_POINTS};
use super::images::{Clip, Source};
use super::looks::Look;
use super::work::{Load, Use, Work};
use super::{Editor, Tool, fonts};

/// The sheet where a person signs, with the mouse, a finger or a pen. The app shows it and passes on
/// the pointer, in units of its own from the top left corner.
#[derive(Clone, Debug, Default)]
pub struct Signing {
    lines: Vec<Drawing>,
    is_drawing: bool,
}

/// The pen, in units of the sheet.
const PEN: Stroke = Stroke {
    color: Color::BLACK,
    width: 2.5,
};
/// The sheet is a few hundred units wide, and is seen larger on many screens.
const TOLERANCE: f64 = 0.75;

impl Signing {
    pub fn press(&mut self, x: f64, y: f64) {
        let at = Point::new(x, y);
        let drawing = Drawing::new(PageKey::default(), at, PEN, 1.0, TOLERANCE);
        self.lines.push(drawing);
        self.is_drawing = true;
    }

    pub fn moved(&mut self, x: f64, y: f64) {
        let settled = self.lines.iter().map(|line| line.line().settled().len());
        let has_room = settled.sum::<usize>() < MOST_POINTS;
        if let Some(line) = self.lines.last_mut()
            && self.is_drawing
            && has_room
        {
            line.push(Point::new(x, y));
            line.update();
        }
    }

    pub fn release(&mut self) {
        self.is_drawing = false;
        self.lines.retain(|line| !line.line().is_empty());
    }

    /// Takes away the last line.
    pub fn undo(&mut self) {
        self.is_drawing = false;
        self.lines.pop();
    }

    pub fn clear(&mut self) {
        *self = Signing::default();
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.line().is_empty())
    }

    /// What to paint on the sheet, in its units: one after the other. At a movement only the last ones are
    /// new, however much was drawn: what is kept of the others, by [`Look::id`], is still good.
    pub fn looks(&self) -> Vec<Arc<Look>> {
        self.lines.iter().flat_map(Drawing::looks).collect()
    }

    /// The same all in one, made again every time: for a picture of it, and not while it is drawn.
    pub fn look(&self) -> Arc<Look> {
        let made = self.object();
        let draws = made.map_or_else(Vec::new, |made| pdfapp_page::draw(&made, fonts()));
        Look::new(draws, fonts())
    }

    fn object(&self) -> Option<Object> {
        let lines = self.lines.iter().map(Drawing::line);
        Object::hand_signature(UNBORN, PageKey::default(), lines, PEN).ok()
    }
}

/// What is written on the sheet where a person signs, in their language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningWords {
    pub title: String,
    /// In the empty sheet, until the first line.
    pub draw_here: String,
    /// Under the sheet: what a signature like this is not.
    pub note: String,
    /// The box to remember it, which is off at first, and what is under it, whether it is on or off.
    pub remember: String,
    pub kept: String,
    /// The buttons: an image instead, take away the last line, all of them, and the end.
    pub use_image: String,
    pub undo: String,
    pub clear: String,
    pub cancel: String,
    pub sign: String,
}

/// Where a signature comes from.
#[derive(Debug)]
pub enum SignatureSource {
    Drawn(Signing),
    File(PathBuf),
    Bytes(Vec<u8>),
}

impl Editor {
    pub fn signing_words(&self) -> SigningWords {
        let text = |key: &str| self.text(key, &[]);
        SigningWords {
            title: text("app.editor.signature.title"),
            draw_here: text("app.editor.signature.draw"),
            note: text("app.editor.signature.note"),
            remember: text("app.editor.signature.remember"),
            kept: text("app.editor.signature.kept"),
            use_image: text("app.editor.signature.image"),
            undo: text("app.editor.signature.undo"),
            clear: text("app.editor.signature.clear"),
            cancel: text("app.action.cancel"),
            sign: text("app.editor.signature.use"),
        }
    }

    /// Signs with a new signature: it is put in the middle of what is in sight, and it is the one
    /// that [`Tool::Signature`] puts from now on. With `remember` it is kept for the next times, in a
    /// file in the folder of the settings that only this user can read, and that is not encrypted.
    /// Without it nothing is kept: one kept before is deleted, or it would come back the next time in
    /// the place of this one.
    pub fn sign_with(&mut self, source: SignatureSource, remember: bool) {
        self.finish_writing();
        match source {
            SignatureSource::Drawn(signing) => {
                let Some(mut object) = signing.object() else {
                    return;
                };
                // The sheet is of any size: on the page it is as large as signatures are.
                let size = object.placement.size;
                let scale =
                    (SIGNATURE.width / 2.0 / size.width).min(SIGNATURE.height / 2.0 / size.height);
                object.placement.size = Size::new(size.width * scale, size.height * scale);
                self.use_signature(Clip::new(vec![object], |_| None), remember, true);
            }
            SignatureSource::File(path) => {
                let load = Load::Images(vec![Source::File(path)]);
                self.start_load(load, Use::AsSignature { remember });
            }
            SignatureSource::Bytes(bytes) => {
                let load = Load::Images(vec![Source::Bytes(bytes)]);
                self.start_load(load, Use::AsSignature { remember });
            }
        }
    }

    pub(super) fn use_signature(&mut self, signature: Clip, remember: bool, selects: bool) {
        self.signature = Some(signature.clone());
        let kept = remember.then(|| signature.clone());
        self.orders.push_back(Work::Remember(kept));
        if selects {
            self.choose_tool(Tool::Select);
        }
        let page = self.view.current_page();
        let at = self.middle_in_sight(page);
        self.add_clip_as(&signature, page, Some(at), "app.editor.did.sign", selects);
        self.changed();
    }

    /// There is one, so that [`Tool::Signature`] puts it with a click.
    pub fn has_signature(&self) -> bool {
        self.signature.is_some()
    }

    /// What the signature looks like and the box around it, in points, for a button that shows it.
    /// The picture of an image in it is that of [`Editor::signature_picture`].
    pub fn signature_look(&self) -> Option<(Arc<Look>, Rect)> {
        let objects = self.signature.as_ref()?.objects();
        let draws = objects
            .iter()
            .flat_map(|object| pdfapp_page::draw(object, fonts()))
            .collect();
        Some((Look::new(draws, fonts()), bounds_of(objects)?))
    }

    pub fn signature_picture(&self) -> Option<Arc<super::Picture>> {
        let image = self.signature.as_ref()?.images().first()?;
        Some(image.shown.clone())
    }

    /// Forgets the signature, and deletes the file with it if there is one. Those already on the
    /// pages stay.
    pub fn forget_signature(&mut self) {
        self.signature = None;
        self.orders.push_back(Work::Remember(None));
        if self.tool == Tool::Signature {
            self.tool = Tool::Select;
        }
        self.changed();
    }

    /// The one kept in the settings, or made in another document of this window.
    pub(crate) fn has_found_signature(&mut self, signature: Clip) {
        if self.signature.is_none() {
            self.signature = Some(signature);
            self.changed();
        }
    }

    pub(crate) fn signature(&self) -> Option<&Clip> {
        self.signature.as_ref()
    }
}
