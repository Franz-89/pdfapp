//! Images, copies and signatures: what comes from outside of the page.

use std::path::PathBuf;
use std::sync::Arc;

use pdfapp_page::{Content, ImageRef, Object, PageKey, Point, Signature, bounds_of, move_objects};

use super::acting::{UNBORN, owned};
use super::commands::COPY_STEP;
use super::images::{Clip, Image, NotLoaded, Source, set_image};
use super::looks::fitting;
use super::work::{Load, Loaded, Use, Work};
use super::{Editor, Merge, Tool, centered};

impl Editor {
    // --------------------------------------------------------------------------------- the images

    /// Adds some images to a page: where they were dropped in the window, or else in the middle of
    /// what is in sight. They are read in the background, and are on the page when they are ready:
    /// see [`Editor::is_loading`]. What cannot be used is told.
    pub fn add_images(&mut self, files: Vec<PathBuf>, at: Option<Point>) {
        let sources = files.into_iter().map(Source::File).collect();
        self.load(sources, at);
    }

    /// An image pasted, or given by another program: a PNG, a JPEG or, where the app reads them, a
    /// HEIC. A system that has it in another form turns it into a PNG first.
    pub fn add_image_bytes(&mut self, bytes: Vec<u8>, at: Option<Point>) {
        self.load(vec![Source::Bytes(bytes)], at);
    }

    fn load(&mut self, sources: Vec<Source>, at: Option<Point>) {
        if sources.is_empty() {
            return;
        }
        self.finish_writing();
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
        self.orders.push_back(Work::Load { load, taken, then });
        self.changed();
    }

    /// The answer to [`Work::Load`].
    pub(crate) fn loaded(&mut self, loaded: Loaded, then: Use) {
        self.loading -= 1;
        self.changed();
        match (loaded, then) {
            (Loaded::Images(images), Use::OnPage { page, at }) => {
                self.finish_writing();
                self.place_images(images, page, at);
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
                    self.use_signature(clip, remember);
                }
            }
            (Loaded::Clip(Some(clip)), Use::OnPage { page, at }) => {
                self.finish_writing();
                self.add_clip(&clip, page, Some(at), "app.editor.did.paste");
            }
            (Loaded::Clip(Some(clip)), Use::InPlace { page }) => {
                self.finish_writing();
                self.add_clip(&clip, page, None, "app.editor.did.paste");
            }
            (Loaded::Clip(None), _) => {
                self.tell(self.text("app.editor.cannot-paste", &[]));
            }
            (Loaded::Images(_), Use::InPlace { .. })
            | (Loaded::Clip(_), Use::AsSignature { .. }) => {}
        }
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
    ) {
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
        if self.put("app.editor.did.add", page, objects) {
            self.tool = Tool::Select;
            self.reveal_selected();
            self.say_added();
        }
    }

    /// The number of an image in this document.
    fn keep_image(&mut self, image: Arc<Image>) -> ImageRef {
        let known = self
            .images
            .iter()
            .position(|other| Arc::ptr_eq(other, &image));
        let place = known.unwrap_or_else(|| {
            self.images.push(image);
            self.images.len() - 1
        });
        ImageRef(place as u32)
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

    /// Takes away what [`Editor::copy`] or [`Editor::copy_text`] has given.
    pub fn cut(&mut self) {
        self.give_up_action();
        if self.writing.is_some() {
            let has_some = self.copy_text().is_some();
            if has_some {
                self.delete_to(pdfapp_page::Motion::Left);
            }
            return;
        }
        let (page, ids) = (self.state.page, self.state.selected.clone());
        self.commit("app.editor.did.cut", Merge::Never, |state| {
            state.remove(page, &ids);
        });
    }

    /// Pastes objects on the page in sight, where they were on their page, or around a point of the
    /// window. Pasted twice in the same place they are moved a little, to see both.
    pub fn paste(&mut self, clip: &Clip, at: Option<Point>) {
        self.give_up_action();
        self.finish_writing();
        let (page, place) = self.place_for(at);
        self.add_clip(clip, page, at.map(|_| place), "app.editor.did.paste");
    }

    /// The same from the bytes of [`Clip::to_bytes`], read in the background.
    pub fn paste_bytes(&mut self, bytes: Vec<u8>, at: Option<Point>) {
        self.give_up_action();
        self.finish_writing();
        let (page, place) = self.place_for(at);
        let then = match at {
            Some(_) => Use::OnPage { page, at: place },
            None => Use::InPlace { page },
        };
        self.start_load(Load::Clip(bytes), then);
    }

    /// Pastes a text: in the text being written, or as a new one in the middle of what is in sight.
    pub fn paste_text(&mut self, text: &str) {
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
        if self.put(name, page, objects) {
            self.tool = Tool::Select;
            self.reveal_selected();
            self.say_added();
        }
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
