mod acting;
mod adding;
mod commands;
mod frame;
mod images;
mod keys;
mod lines;
mod looks;
mod painting;
mod pieces;
mod signature;
mod state;
mod styles;
mod view;
mod words;
mod work;
mod writing;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use pdfapp_core::{Lang, PageLayers, PageSize, PageText, Stamp};
use pdfapp_page::{
    Content, EditList, Fonts, ImageRef, MAX_CONTENT, MAX_OBJECTS, Object, ObjectId, PageKey,
    Placement, Point, Rect, Size,
};

pub use acting::{Cursor, Pointer};
pub use commands::{Command, Order};
pub use frame::{Damage, Frame, HANDLE_REACH, Letters, Mark, Over, PageFrame, SheetState};
pub use images::{Clip, Image};
pub use keys::{Key, KeyDone, Modifiers, System};
pub use looks::Look;
pub use pieces::{Picture, Piece};
pub use signature::{SignatureSource, Signing};
pub use styles::{Change, Properties, Shared};
pub use view::{Fit, Screen, View};
pub use words::ObjectView;

use images::with_only_used;
pub(crate) use images::write_private;
pub(crate) use pieces::simplified;
pub(crate) use styles::Styles;
pub(crate) use work::Work;

use crate::FileId;
use crate::history::History;
use crate::words::text;
use acting::Action;
use looks::Looks;
use pieces::Pieces;
use state::State;
use writing::Writing;

/// The fonts of the texts, for the shapes of their letters: see [`Fonts::outline`].
pub fn fonts() -> &'static Fonts {
    static FONTS: Fonts = Fonts::new();
    &FONTS
}

/// What a press of the pointer on a page does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Select,
    Text,
    Image,
    Highlight,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    /// Lines drawn by hand.
    Ink,
    Signature,
}

impl Tool {
    /// In the order in which to show them.
    pub const ALL: [Tool; 10] = [
        Tool::Select,
        Tool::Text,
        Tool::Image,
        Tool::Highlight,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::Ink,
        Tool::Signature,
    ];

    /// The key of the text with its name.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "app.editor.tool.select",
            Tool::Text => "app.editor.tool.text",
            Tool::Image => "app.editor.tool.image",
            Tool::Highlight => "app.editor.tool.highlight",
            Tool::Rectangle => "app.editor.tool.rectangle",
            Tool::Ellipse => "app.editor.tool.ellipse",
            Tool::Line => "app.editor.tool.line",
            Tool::Arrow => "app.editor.tool.arrow",
            Tool::Ink => "app.editor.tool.ink",
            Tool::Signature => "app.editor.tool.signature",
        }
    }

    /// Many are made one after the other: the others go back to [`Tool::Select`] after each.
    fn stays(self) -> bool {
        matches!(self, Tool::Highlight | Tool::Ink)
    }
}

/// What the app must do or tell, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// For who listens to a screen reader, and only for them: tell it as an announcement.
    Say(String),
    /// For everybody: a passing message.
    Tell(String),
    /// Ask for the images, and give them to [`Editor::add_images`].
    ChooseImages,
    /// There is no signature yet: show where to make one, and give it to
    /// [`Editor::sign_with`].
    MakeSignature,
}

/// Which changes go together in one step of undo, when nothing else is done between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Merge {
    #[default]
    Never,
    Nudge,
    Grow,
    Turn,
    Style(u8),
}

/// What the engine has said of the pages. `None` is a question without an answer yet.
#[derive(Default)]
struct Known {
    layers: HashMap<u32, Option<PageLayers>>,
    texts: HashMap<u32, Option<Arc<PageText>>>,
    has_asked_above: bool,
    above: HashMap<u32, Vec<Rect>>,
}

/// A document being edited. See the [module](self) for how an app uses it.
pub struct Editor {
    lang: Lang,
    system: System,
    file: FileId,
    /// Tells it from another opened later.
    number: u64,
    /// Of the file: see `Item::version`.
    version: u32,
    pub(crate) stamp: Option<Stamp>,
    is_outdated: bool,

    view: View,
    /// The app has said how large the window is.
    has_screen: bool,
    pieces: Pieces,
    known: Known,
    is_planned: bool,
    /// The zoom has just changed, and may change again at once.
    is_settling: bool,
    settles: u64,

    state: State,
    history: History<State>,
    merge: Merge,
    revisions: u64,
    saved: u64,
    next_id: u64,

    tool: Tool,
    styles: Styles,
    action: Action,
    pointer: Option<Pointer>,
    writing: Option<Writing>,
    images: Vec<Arc<Image>>,
    /// How many are being read.
    loading: usize,
    signature: Option<Clip>,

    looks: Looks,
    told_covered: HashSet<ObjectId>,
    warning: Option<String>,
    has_unfinished_input: bool,
    orders: VecDeque<Work>,
    events: Vec<Event>,
    is_changed: bool,
}

/// More steps than anybody goes back.
const MOST_STEPS: usize = 1000;

/// What of an object stays on the page, to take it again, in points.
const KEPT_ON_PAGE: f64 = 10.0;

impl Editor {
    pub(crate) fn new(
        lang: Lang,
        file: FileId,
        number: u64,
        version: u32,
        stamp: Option<Stamp>,
        pages: &[PageSize],
    ) -> Editor {
        Editor {
            lang,
            system: System::of_this_program(),
            file,
            number,
            version,
            stamp,
            is_outdated: false,
            view: View::new(pages),
            has_screen: false,
            pieces: Pieces::default(),
            known: Known::default(),
            is_planned: false,
            is_settling: false,
            settles: 0,
            state: State::default(),
            history: History::default(),
            merge: Merge::Never,
            revisions: 0,
            saved: 0,
            next_id: 1,
            tool: Tool::Select,
            styles: Styles::default(),
            action: Action::None,
            pointer: None,
            writing: None,
            images: Vec::new(),
            loading: 0,
            signature: None,
            looks: Looks::default(),
            told_covered: HashSet::new(),
            warning: None,
            has_unfinished_input: false,
            orders: VecDeque::new(),
            events: Vec::new(),
            is_changed: true,
        }
    }

    // ------------------------------------------------------------------------------ the document

    /// The file it is about, for [`Desk::file`](crate::Desk::file) and for the small pictures of the
    /// pages, with [`Desk::want_previews`](crate::Desk::want_previews).
    pub fn file(&self) -> FileId {
        self.file
    }

    pub fn page_count(&self) -> usize {
        self.view.page_count()
    }

    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    pub(crate) fn version(&self) -> u32 {
        self.version
    }

    fn text(&self, key: &str, values: &[&str]) -> String {
        text(self.lang, key, values)
    }

    /// There is something that no saved file has: ask before closing the window or leaving the
    /// document.
    pub fn is_unsaved(&self) -> bool {
        self.state.revision != self.saved && !self.state.is_empty() || self.is_writing_something()
    }

    /// Nothing has been added: there is nothing to save.
    pub fn is_empty(&self) -> bool {
        self.state.is_empty() && !self.is_writing_something()
    }

    /// Images are being read, to be added.
    pub fn is_loading(&self) -> bool {
        self.loading > 0
    }

    /// The document has changed on the disk since it was opened. What was added is still here, and
    /// is not saved in a document that is another one: see
    /// [`Desk::accept_new_document`](crate::Desk::accept_new_document).
    pub fn is_outdated(&self) -> bool {
        self.is_outdated
    }

    /// What is written beside the pages when [`Editor::is_outdated`].
    pub fn outdated_text(&self) -> String {
        self.text("app.editor.outdated", &[])
    }

    /// What to write on a page with [`SheetState::Failed`].
    pub fn failed_page_text(&self) -> String {
        self.text("app.editor.failed-page", &[])
    }

    /// A message to show for as long as it is so, such as the characters that cannot be written.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// What the app must do or tell, once. To look at together with the changes of the desk.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn say(&mut self, words: String) {
        self.events.push(Event::Say(words));
    }

    fn tell(&mut self, words: String) {
        self.events.push(Event::Tell(words));
    }

    /// Something is to be painted again.
    fn changed(&mut self) {
        self.is_changed = true;
    }

    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.is_changed)
    }

    /// What was being done with the pointer is given up, and a text being written is on its page.
    pub(crate) fn finish(&mut self) {
        self.give_up_action();
        self.finish_writing();
    }

    pub(crate) fn dress(&mut self, styles: Styles) {
        self.styles = styles;
    }

    pub(crate) fn styles(&self) -> &Styles {
        &self.styles
    }

    /// The document is closed: removing its images waits for the disk.
    pub(crate) fn into_images(self) -> Vec<Arc<Image>> {
        self.images
    }

    /// The list to save, and the images it uses, in order.
    pub(crate) fn to_save(&self) -> (EditList, Vec<Arc<Image>>) {
        let objects = self.state.all().map(|object| (**object).clone()).collect();
        let (objects, images) = with_only_used(objects, |image| self.image(image).cloned());
        (EditList::new(objects), images)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.state.revision
    }

    /// These changes are in a file.
    pub(crate) fn was_saved(&mut self, revision: u64) {
        self.saved = revision;
        self.changed();
    }

    /// The file has been opened again, and is another one.
    pub(crate) fn outdate(&mut self) {
        if !self.is_outdated {
            self.is_outdated = true;
            self.pieces.want(Vec::new());
            self.changed();
        }
    }

    pub(crate) fn tell_fewer_pages(&mut self) {
        self.tell(self.text("app.editor.outdated.fewer-pages", &[]));
        self.changed();
    }

    pub(crate) fn renew(&mut self, version: u32, stamp: Option<Stamp>, pages: &[PageSize]) {
        let (screen, zoom) = (self.view.screen(), self.view.zoom());
        let page = self.view.current_page();
        self.view = View::new(pages);
        self.view.set_screen(screen);
        self.view.zoom_at(zoom, Point::default());
        self.view.go_to(page);
        self.version = version;
        self.stamp = stamp;
        self.is_outdated = false;
        self.pieces.clear();
        self.known = Known::default();
        self.looks.forget_covered();
        self.plan_again();
        self.changed();
    }

    /// Whether what was added has a page in a document with so many.
    pub(crate) fn fits_in(&self, pages: usize) -> bool {
        self.state.pages().all(|page| (page.0 as usize) < pages)
    }

    // ------------------------------------------------------------------------------ the pages

    /// Where the pages are, the zoom, and how to go from the window to a page and back.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The part of the window with the pages has this size: at the start, and when it changes.
    pub fn set_screen(&mut self, screen: Screen) {
        let is_first = !std::mem::replace(&mut self.has_screen, true);
        if self.view.set_screen(screen) || is_first {
            self.view_changed(!is_first);
        }
    }

    /// Scrolls by so many units of the window. While something is dragged it follows the pointer.
    pub fn scroll_by(&mut self, x: f64, y: f64) {
        let before = self.view.scroll();
        self.view.scroll_by(Point::new(x, y));
        if self.view.scroll() != before {
            self.view_changed(false);
        }
    }

    /// For the bars that scroll: see [`View::scroll`] and [`View::content`].
    pub fn scroll_to(&mut self, x: f64, y: f64) {
        let now = self.view.scroll();
        self.scroll_by(x - now.x, y - now.y);
    }

    /// Shows a page from its top.
    pub fn go_to(&mut self, page: PageKey) {
        self.view.go_to(page);
        self.view_changed(false);
    }

    /// Makes everything larger or smaller, 1 being as it is, around a point of the window: that of
    /// the pointer or of the two fingers.
    pub fn zoom_by(&mut self, factor: f64, around: Point) {
        self.zoom_to(self.view.zoom() * factor, around);
    }

    /// 1 for 100%.
    pub fn zoom_to(&mut self, zoom: f64, around: Point) {
        let before = self.view.zoom();
        self.view.zoom_at(zoom, around);
        self.view_changed(self.view.zoom() != before);
    }

    /// Follows the size of the window until the zoom is changed.
    pub fn fit(&mut self, fit: Fit) {
        self.view.set_fit(fit);
        self.view_changed(true);
    }

    fn view_changed(&mut self, is_zoom: bool) {
        self.plan_again();
        self.changed();
        if is_zoom {
            self.is_settling = true;
            self.settles += 1;
            self.orders.push_back(Work::Settle(self.settles));
        }
        // What is dragged stays under the pointer.
        if let Some(pointer) = self.pointer.filter(|_| self.action.is_going_on()) {
            self.moved(pointer);
        }
    }

    // ------------------------------------------------------------------------------ the tools

    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Chooses what the pointer does. What was being done ends; a text being written stays.
    pub fn choose_tool(&mut self, tool: Tool) {
        self.give_up_action();
        self.finish_writing();
        if tool != Tool::Select {
            self.deselect();
        }
        self.tool = tool;
        self.is_planned = false;
        match tool {
            Tool::Image => {
                // The place is asked for afterwards: they go in the middle of the page.
                self.tool = Tool::Select;
                self.events.push(Event::ChooseImages);
            }
            Tool::Signature if self.signature.is_none() => {
                self.events.push(Event::MakeSignature);
            }
            _ => {}
        }
        self.changed();
    }

    /// An object is on the page.
    fn tool_is_done(&mut self) {
        if !self.tool.stays() {
            self.tool = Tool::Select;
        }
    }

    // ------------------------------------------------------------------------------ the objects

    /// The numbers of the objects selected, all on one page.
    pub fn selected(&self) -> &[ObjectId] {
        &self.state.selected
    }

    /// The object as it is now, also in the middle of a drag.
    pub fn object(&self, id: ObjectId) -> Option<Arc<Object>> {
        let object = self.state.find(id)?;
        Some(self.now(object))
    }

    fn image(&self, image: ImageRef) -> Option<&Arc<Image>> {
        self.images.get(image.0 as usize)
    }

    /// The pixels to draw for an image of [`Look::draws`]. It can be smaller than the image: what is
    /// saved is all of it.
    pub fn picture(&self, image: ImageRef) -> Option<Arc<Picture>> {
        self.image(image).map(|image| image.shown.clone())
    }

    fn page_size(&self, page: PageKey) -> Size {
        self.view.page_size(page).unwrap_or(Size::new(1.0, 1.0))
    }

    fn new_id(&mut self) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Changes what is on the pages, in one step of undo with this name. Without a real change
    /// there is no step.
    fn commit(
        &mut self,
        name: &'static str,
        merge: Merge,
        change: impl FnOnce(&mut State),
    ) -> bool {
        let before = self.state.clone();
        change(&mut self.state);
        if self.state.has_same_objects(&before) {
            self.changed();
            return false;
        }
        self.revisions += 1;
        self.state.revision = self.revisions;
        if merge == Merge::Never || merge != self.merge {
            self.history.did(name, before);
            self.history.forget_beyond(MOST_STEPS);
        }
        self.merge = merge;
        self.look_after();
        true
    }

    /// After the objects have changed.
    fn look_after(&mut self) {
        let there: HashSet<ObjectId> = self.state.all().map(|object| object.id).collect();
        self.looks.keep_only(|id| there.contains(&id));
        self.told_covered.retain(|id| there.contains(id));
        self.tell_covered();
        self.changed();
    }

    /// Says it once, when an object goes under something that hides it.
    fn tell_covered(&mut self) {
        let covered: HashSet<ObjectId> = self.covered().into_iter().collect();
        let is_new = covered.iter().any(|id| !self.told_covered.contains(id));
        self.told_covered = covered;
        if is_new {
            self.tell(self.text("app.editor.covered", &[]));
        }
    }

    /// The objects partly under a form field or an annotation, which every program draws over
    /// them. To mark them, such as beside their properties.
    pub fn covered(&self) -> Vec<ObjectId> {
        let mut covered = Vec::new();
        for page in self.state.pages() {
            let Some(above) = self.known.above.get(&page.0) else {
                continue;
            };
            let on_page = self.state.on(page).iter();
            let hidden = on_page.filter(|object| self.looks.is_covered(object, above, fonts()));
            covered.extend(hidden.map(|object| object.id));
        }
        covered
    }

    /// Whether these can be added without going over the limits of a list. If not, it says so.
    fn has_room_for(&mut self, new: &[Object]) -> bool {
        let count = self.state.all().count() + new.len();
        let old = self.state.all().map(|object| object.content.amount());
        let content: usize = old.chain(new.iter().map(|o| o.content.amount())).sum();
        let has_room = count <= MAX_OBJECTS && content <= MAX_CONTENT;
        if !has_room {
            self.tell(self.text("app.editor.full", &[]));
        }
        has_room
    }

    /// Adds some objects to a page, selected, and leaves none of them out of it. The images they
    /// speak of are already here.
    fn put(&mut self, name: &'static str, page: PageKey, mut objects: Vec<Object>) -> bool {
        if objects.is_empty() || !self.has_room_for(&objects) {
            return false;
        }
        for object in &mut objects {
            object.page = page;
            object.id = self.new_id();
        }
        let objects = self.kept_on_page(page, objects);
        let ids: Vec<ObjectId> = objects.iter().map(|object| object.id).collect();
        self.commit(name, Merge::Never, |state| {
            for object in objects {
                state.add(object);
            }
            state.select(page, ids);
        });
        self.changed();
        true
    }

    fn deselect(&mut self) {
        self.select(self.state.page, Vec::new());
    }

    fn select(&mut self, page: PageKey, ids: Vec<ObjectId>) {
        if (page, &ids) != (self.state.page, &self.state.selected) {
            self.state.select(page, ids);
            self.merge = Merge::Never;
            self.changed();
        }
    }

    /// Scrolls to an object if it is out of sight.
    fn reveal_selected(&mut self) {
        if let Some(bounds) = self.state.bounds_of_chosen() {
            self.reveal(self.state.page, bounds);
        }
    }

    fn reveal(&mut self, page: PageKey, on_page: Rect) {
        let to_window = self.view.to_window(page);
        let corners = pdfapp_page::Quad::from(on_page).0;
        let Some(place) = Rect::around(corners.map(|corner| to_window.apply(corner))) else {
            return;
        };
        let screen = self.view.screen();
        let is_in_sight = place.left >= 0.0
            && place.top >= 0.0
            && place.right <= screen.width
            && place.bottom <= screen.height;
        if !is_in_sight {
            self.view.reveal(place);
            self.view_changed(false);
        }
    }
}

/// In the middle of a part of a page.
fn centered(center: Point, size: Size) -> Placement {
    Placement {
        center,
        size,
        angle: 0.0,
    }
}

fn is_text(object: &Object) -> bool {
    matches!(object.content, Content::Text(_))
}
