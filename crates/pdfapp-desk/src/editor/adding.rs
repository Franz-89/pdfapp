//! Images, copies and signatures: what comes from outside of the page.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use pdfapp_page::{
    Content, ImageRef, Object, ObjectId, PageKey, Point, Signature, bounds_of, move_objects,
};

use super::acting::{UNBORN, owned};
use super::commands::COPY_STEP;
use super::images::{Clip, Image, NotLoaded, Source, numbered, set_image};
use super::looks::fitting;
use super::work::{Arrival, Load, Loaded, Moment, Use, Work};
use super::{Editor, Merge, Tool, centered};

/// What is being cut. See [`Editor::begin_cut`].
#[derive(Clone, Debug)]
pub struct Cut {
    /// Of which editor. No other one of the program has the number, in any window.
    editor: u64,
    what: What,
}

#[derive(Clone, Debug)]
enum What {
    Objects {
        clip: Clip,
        /// As they were on the page.
        copied: Vec<Arc<Object>>,
    },
    Text {
        /// The one being written.
        object: ObjectId,
        /// In bytes.
        place: Range<usize>,
        text: String,
    },
}

impl Cut {
    /// Some objects, for the clipboard as in [`Editor::copy`].
    pub fn clip(&self) -> Option<&Clip> {
        match &self.what {
            What::Objects { clip, .. } => Some(clip),
            What::Text { .. } => None,
        }
    }

    /// A part of a text, for the clipboard as in [`Editor::copy_text`].
    pub fn text(&self) -> Option<&str> {
        match &self.what {
            What::Objects { .. } => None,
            What::Text { text, .. } => Some(text),
        }
    }
}

impl Editor {
    // --------------------------------------------------------------------------------- the images

    /// Adds some images to a page: where they were dropped in the window, or else in the middle of
    /// what is in sight. They are read in the background, and are on the page when they are ready:
    /// see [`Editor::is_loading`]. What cannot be used is told.
    pub fn add_images(&mut self, files: Vec<PathBuf>, at: Option<Point>) {
        if at.is_some() {
            // Dropped there: if nothing came of the last paste, or of the last request for an image, it has
            // nothing to do with it.
            self.forget_paste();
        }
        let mut sources: Vec<Source> = files.into_iter().map(Source::File).collect();
        let replacing = self
            .replacing
            .take()
            .filter(|(piece, since)| *since == self.moment() && self.state.piece() == Some(*piece));
        if let Some((piece, _)) = replacing {
            // One goes in the place of one.
            sources.truncate(1);
            if !sources.is_empty() {
                self.start_load(Load::Images(sources), Use::InPlaceOf { piece });
            }
            return;
        }
        self.load(sources, at);
    }

    /// An image pasted, or given by another program: a PNG, a JPEG or, where the app reads them, a
    /// HEIC. A system that has it in another form turns it into a PNG first.
    pub fn add_image_bytes(&mut self, bytes: Vec<u8>, at: Option<Point>) {
        self.load(vec![Source::Bytes(bytes)], at);
    }

    /// What comes now was not pasted.
    pub(crate) fn forget_paste(&mut self) {
        self.replacing = None;
        self.pasting = None;
    }

    fn load(&mut self, sources: Vec<Source>, at: Option<Point>) {
        if sources.is_empty() {
            return;
        }
        // Of now: the person can scroll meanwhile.
        let (page, at) = self.place_for(at);
        self.start_load(Load::Images(sources), Use::OnPage { page, at });
    }

    /// The page and the place of it for something that is added.
    fn place_for(&self, at: Option<Point>) -> (PageKey, Point) {
        match at.filter(|at| at.is_finite()) {
            Some(at) => {
                let page = self.view.page_near(at);
                (page, self.view.to_page(page, at))
            }
            None => {
                let page = self.view.current_page();
                (page, self.middle_in_sight(page))
            }
        }
    }

    pub(super) fn start_load(&mut self, load: Load, then: Use) {
        self.loading += 1;
        let taken = self
            .images
            .iter()
            .map(|image| image.shown.bitmap.rgba.len());
        let taken = taken.sum();
        let then = Arrival {
            then,
            number: self.asked,
            since: self.pasting.take().unwrap_or_else(|| self.moment()),
        };
        self.asked += 1;
        self.orders.push_back(Work::Load { load, taken, then });
        self.changed();
    }

    /// The answer to [`Work::Load`].
    ///
    /// It comes when it can, and the person is doing something else meanwhile: a text being written, a
    /// drag, a tool just chosen, another selection stay as they are. Only when nothing has been
    /// touched since what was added is selected.
    ///
    /// One that was asked for earlier, and takes longer to be read, goes on its page before.
    pub(crate) fn loaded(&mut self, loaded: Loaded, arrival: Arrival) {
        self.early_arrivals
            .insert(arrival.number, (loaded, arrival));
        while let Some((loaded, arrival)) = self.early_arrivals.remove(&self.arrives) {
            self.arrives += 1;
            self.arrived(loaded, arrival);
        }
    }

    fn arrived(&mut self, loaded: Loaded, arrival: Arrival) {
        self.loading -= 1;
        self.changed();
        let selects = self.is_untouched(arrival.since);
        match (loaded, arrival.then) {
            (Loaded::Images(images), Use::OnPage { page, at }) => {
                self.place_images(images, page, at, selects);
            }
            (Loaded::Images(images), Use::AsSignature { remember }) => {
                let found: Vec<Arc<Image>> = self.only_loaded(images);
                if let Some(image) = found.into_iter().next() {
                    let content = Content::Signature(Signature::Image(ImageRef(0)));
                    let size = fitting(image.size, SIGNATURE);
                    let object = Object {
                        id: UNBORN,
                        page: PageKey::default(),
                        placement: centered(Point::default(), size),
                        opacity: 1.0,
                        content,
                    };
                    let clip = Clip::new(vec![object], |_| Some(image.clone()));
                    self.use_signature(clip, remember, selects);
                }
            }
            (Loaded::Clip(Some(clip)), Use::OnPage { page, at }) => {
                self.add_clip_as(&clip, page, Some(at), "app.editor.did.paste", selects);
            }
            (Loaded::Clip(Some(clip)), Use::InPlace { page }) => {
                self.add_clip_as(&clip, page, None, "app.editor.did.paste", selects);
            }
            (Loaded::Images(images), Use::InPlaceOf { piece }) => {
                if let Some(image) = self.only_loaded(images).into_iter().next() {
                    self.put_in_place_of(piece, image);
                }
            }
            (Loaded::Clip(None), _) => {
                self.tell(self.text("app.editor.cannot-paste", &[]));
            }
            (Loaded::Images(_), Use::InPlace { .. })
            | (Loaded::Clip(_), Use::AsSignature { .. } | Use::InPlaceOf { .. }) => {}
        }
    }

    /// Nothing has been done since, and nothing is going on: what comes can be selected.
    fn is_untouched(&self, since: Moment) -> bool {
        since == self.moment() && self.writing.is_none() && !self.action.is_going_on()
    }

    fn only_loaded(&mut self, images: Vec<Result<Arc<Image>, NotLoaded>>) -> Vec<Arc<Image>> {
        let mut found = Vec::new();
        for image in images {
            match image {
                Ok(image) => found.push(image),
                Err(NotLoaded { name, error }) => {
                    let why = error.message(self.lang);
                    self.tell(match name {
                        Some(name) => format!("{name}: {why}"),
                        None => why,
                    });
                }
            }
        }
        found
    }

    fn place_images(
        &mut self,
        images: Vec<Result<Arc<Image>, NotLoaded>>,
        page: PageKey,
        at: Point,
        selects: bool,
    ) {
        // The document can have fewer pages by now.
        let page = PageKey(page.0.min(self.page_count() as u32 - 1));
        let page_size = self.page_size(page);
        let mut objects = Vec::new();
        for (i, image) in (0..).zip(self.only_loaded(images)) {
            let size = fitting(image.size, page_size);
            let step = Point::new(COPY_STEP, COPY_STEP) * f64::from(i);
            objects.push(Object {
                id: UNBORN,
                page,
                placement: centered(inside(at + step, size, page_size), size),
                opacity: 1.0,
                content: Content::Image(self.keep_image(image)),
            });
        }
        self.put_arrived("app.editor.did.add", page, objects, selects);
    }

    fn put_arrived(
        &mut self,
        name: &'static str,
        page: PageKey,
        objects: Vec<Object>,
        selects: bool,
    ) {
        let count = objects.len();
        if !self.put_as(name, page, objects, selects, true) {
            return;
        }
        if selects {
            self.tool = Tool::Select;
            self.reveal_selected();
        }
        // It has its name among the others only now.
        let words = match self.state.on(page).last() {
            Some(only) if count == 1 => self.name_on_page(only),
            _ => crate::words::counted(self.lang, "app.editor.objects", count),
        };
        self.say_added_as(words);
    }

    /// The number of an image in this document.
    pub(super) fn keep_image(&mut self, image: Arc<Image>) -> ImageRef {
        numbered(&mut self.images, &image)
    }

    // --------------------------------------------------------------------------- copy and paste

    /// What is selected, for [`Editor::paste`] in this document or in another, and for the clipboard
    /// of the system: see [`Clip`]. While writing there is only text: see
    /// [`Editor::copy_text`].
    pub fn copy(&mut self) -> Option<Clip> {
        if self.writing.is_some() || self.state.selected.is_empty() {
            return None;
        }
        let objects = owned(&self.state.chosen());
        Some(Clip::new(objects, |image| self.image(image).cloned()))
    }

    /// The text selected while writing.
    pub fn copy_text(&mut self) -> Option<String> {
        self.confirm();
        let text = self.writing.as_ref()?.typing.selected_text();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// What to put in the clipboard for a cut: the text selected while writing, or the objects
    /// selected. Nothing is taken away yet: when it is in the clipboard give it to
    /// [`Editor::finish_cut`], and otherwise forget it.
    pub fn begin_cut(&mut self) -> Option<Cut> {
        let what = if self.writing.is_none() {
            What::Objects {
                clip: self.copy()?,
                copied: self.state.chosen(),
            }
        } else {
            let text = self.copy_text()?;
            let writing = self.writing.as_ref()?;
            What::Text {
                object: writing.object.id,
                place: writing.typing.selection(),
                text,
            }
        };
        Some(Cut {
            editor: self.number,
            what,
        })
    }

    /// Takes away what [`Editor::begin_cut`] has given, now that it is in the clipboard. The person
    /// may have done something else meanwhile: another selection stays, and what is not as it was
    /// copied stays too. While letters are being composed it is done at their end, for not to end them
    /// here. Returns false when there was nothing to take away.
    pub fn finish_cut(&mut self, cut: &Cut) -> bool {
        if cut.editor != self.number {
            return false;
        }
        match &cut.what {
            What::Text {
                object,
                place,
                text,
            } => {
                if self.is_as_cut(*object, place, text) && self.is_composing() {
                    self.cutting = Some(cut.clone());
                    return true;
                }
                self.cut_text(*object, place.clone(), text)
            }
            What::Objects { copied, .. } => self.cut_objects(copied),
        }
    }

    pub(super) fn is_composing(&self) -> bool {
        let writing = self.writing.as_ref();
        writing.is_some_and(|writing| writing.typing.marked().is_some())
    }

    /// The cut that was waiting for the end of what was being composed.
    pub(super) fn go_on_cutting(&mut self) {
        if !self.is_composing()
            && let Some(cut) = self.cutting.take()
        {
            self.finish_cut(&cut);
        }
    }

    fn is_as_cut(&self, object: ObjectId, place: &Range<usize>, text: &str) -> bool {
        self.writing.as_ref().is_some_and(|writing| {
            let there = writing.typing.text().get(place.clone());
            writing.object.id == object && there == Some(text)
        })
    }

    fn cut_text(&mut self, object: ObjectId, place: Range<usize>, text: &str) -> bool {
        if !self.is_as_cut(object, &place, text) {
            return false;
        }
        let Some(writing) = &self.writing else {
            return false;
        };
        let typing = &writing.typing;
        let (now, head) = (typing.selection(), typing.head().index);
        let anchor = if head == now.start {
            now.end
        } else {
            now.start
        };
        self.select_text(place.start, place.end);
        self.delete_to(pdfapp_page::Motion::Left);
        // Where the caret was, in the text that is left.
        let left = |at: usize| match at {
            at if at <= place.start => at,
            at if at >= place.end => at - place.len(),
            _ => place.start,
        };
        self.select_text(left(anchor), left(head));
        true
    }

    fn cut_objects(&mut self, copied: &[Arc<Object>]) -> bool {
        let Some(page) = copied.first().map(|object| object.page) else {
            return false;
        };
        let writing = self.writing.as_ref().map(|writing| writing.object.id);
        let is_as_copied = |object: &&Arc<Object>| {
            writing != Some(object.id) && self.state.find(object.id) == Some(*object)
        };
        let copied = copied.iter().filter(is_as_copied);
        let ids: Vec<ObjectId> = copied.map(|object| object.id).collect();
        if ids.iter().any(|&id| self.state.is_selected(id)) {
            self.give_up_action();
        }
        self.commit("app.editor.did.cut", Merge::Never, |state| {
            state.remove(page, &ids);
        })
    }

    /// Both halves at once, without knowing whether what was copied is in the clipboard. Another
    /// program can keep it busy, and then what was cut is lost: use [`Editor::begin_cut`] and
    /// [`Editor::finish_cut`]. It stays only until the apps have them.
    pub fn cut(&mut self) {
        self.give_up_action();
        if let Some(cut) = self.begin_cut() {
            self.finish_cut(&cut);
        }
    }

    /// Pastes objects on the page in sight, where they were on their page, or around a point of the
    /// window. Pasted twice in the same place they are moved a little, to see both.
    /// They are selected if nothing was touched since [`Answer::Paste`](super::Answer::Paste).
    pub fn paste(&mut self, clip: &Clip, at: Option<Point>) {
        let since = self.pasting.take().unwrap_or_else(|| self.moment());
        let selects = self.is_untouched(since);
        let (page, place) = self.place_for(at);
        let at = at.map(|_| place);
        self.add_clip_as(clip, page, at, "app.editor.did.paste", selects);
    }

    /// The same from the bytes of [`Clip::to_bytes`], read in the background.
    pub fn paste_bytes(&mut self, bytes: Vec<u8>, at: Option<Point>) {
        let (page, place) = self.place_for(at);
        let then = match at {
            Some(_) => Use::OnPage { page, at: place },
            None => Use::InPlace { page },
        };
        self.start_load(Load::Clip(bytes), then);
    }

    /// Pastes a text: in the text being written, or as a new one in the middle of what is in sight.
    pub fn paste_text(&mut self, text: &str) {
        self.pasting = None;
        self.give_up_action();
        if text.trim().is_empty() && self.writing.is_none() {
            return;
        }
        self.confirm();
        if self.writing.is_none() {
            let page = self.view.current_page();
            let at = self.middle_in_sight(page);
            let width = self.page_size(page).width.min(250.0);
            self.write_new(page, at - Point::new(width / 2.0, 0.0), Some(width));
        }
        self.write_ours(text);
    }

    pub(super) fn add_clip(
        &mut self,
        clip: &Clip,
        page: PageKey,
        at: Option<Point>,
        name: &'static str,
    ) {
        self.add_clip_as(clip, page, at, name, true);
    }

    pub(super) fn add_clip_as(
        &mut self,
        clip: &Clip,
        page: PageKey,
        at: Option<Point>,
        name: &'static str,
        selects: bool,
    ) {
        let page = PageKey(page.0.min(self.page_count() as u32 - 1));
        let mut objects = clip.objects().to_vec();
        for object in &mut objects {
            if let Some(ImageRef(old)) = object.content.image() {
                let Some(image) = clip.images().get(old as usize).cloned() else {
                    return;
                };
                let new = self.keep_image(image);
                set_image(object, new);
            }
        }
        let Some(bounds) = bounds_of(&objects) else {
            return;
        };
        if let Some(at) = at {
            objects = move_objects(&objects, at - bounds.center());
        } else {
            while self.is_taken(page, &objects[0]) {
                objects = move_objects(&objects, Point::new(COPY_STEP, COPY_STEP));
            }
        }
        for object in &mut objects {
            object.page = page;
        }
        self.put_arrived(name, page, objects, selects);
    }

    /// Something is already exactly there.
    fn is_taken(&self, page: PageKey, new: &Object) -> bool {
        self.state.on(page).iter().any(|object| {
            let far = (object.placement.center - new.placement.center).length();
            far < 0.5 && object.placement.size == new.placement.size
        })
    }
}

/// How large a signature is at first, at most, in points.
pub(super) const SIGNATURE: pdfapp_page::Size = pdfapp_page::Size::new(300.0, 100.0);

/// Moves the center of a box so that it is in the page, when it is not larger than it.
fn inside(center: Point, size: pdfapp_page::Size, page: pdfapp_page::Size) -> Point {
    let along = |center: f64, length: f64, page: f64| {
        if length >= page {
            page / 2.0
        } else {
            center.clamp(length / 2.0, page - length / 2.0)
        }
    };
    Point::new(
        along(center.x, size.width, page.width),
        along(center.y, size.height, page.height),
    )
}
