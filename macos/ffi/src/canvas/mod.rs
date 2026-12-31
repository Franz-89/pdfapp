//! The editor of the pages, for Swift: [`Canvas`] has the methods of `pdfapp_desk::editor::Editor`,
//! with the same names, and the documentation of that module is the guide.
//!
//! Without a document in the editor the commands do nothing and the readings are empty.

mod frame;
mod records;
mod signature;
mod writing;

use std::collections::HashMap;
use std::sync::Arc;

use pdfapp_desk::Desk as Inside;
use pdfapp_desk::editor::{self as ed, Editor};
use pdfapp_page::{ObjectId, PageKey, Point};

pub use frame::*;
pub use records::*;
pub use signature::*;
pub use writing::*;

use crate::desk::{Desk, Picture};
use crate::stay::Stay;

/// What Swift was told last, to answer when it asks what a number stands for.
#[derive(Default)]
struct Told {
    frame: Option<ed::Frame>,
    before: Option<ed::Frame>,
    number: u64,
    /// Over the small pictures of the pages.
    beside: HashMap<u32, Vec<ed::Mark>>,
}

/// The document in the editor of a window, whichever it is now.
#[derive(uniffi::Object)]
pub struct Canvas {
    desk: Arc<Desk>,
    told: Stay<Told>,
}

impl Canvas {
    fn edit<T>(&self, work: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        self.desk.0.with(|desk| desk.edit(work))
    }

    fn read<T>(&self, read: impl FnOnce(&Editor) -> T) -> Option<T> {
        self.desk.0.with(|desk| desk.editor().map(read))
    }
}

#[uniffi::export]
impl Desk {
    /// The app has a canvas: from now on the tool that edits is offered.
    pub fn canvas(self: Arc<Self>) -> Arc<Canvas> {
        self.0.with(Inside::offer_editor);
        Arc::new(Canvas {
            desk: self,
            told: Stay::new(Told::default()),
        })
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.0.with(|desk| desk.has_unsaved_edits())
    }

    pub fn accept_new_document(&self) {
        self.0.with(Inside::accept_new_document);
    }

    /// The question to ask now, before something that would lose what was added.
    pub fn leave_question(&self) -> Option<LeaveQuestion> {
        let question = self.0.with(|desk| desk.leave_question())?;
        Some(LeaveQuestion {
            title: question.title,
            detail: question.detail,
            save: question.save,
            can_save: question.can_save,
            discard: question.discard,
            stay: question.stay,
        })
    }

    pub fn answer_leaving(&self, answer: LeaveAnswer) {
        self.0.with(|desk| desk.answer_leaving(answer.into()));
    }

    /// The keys of the editor, in groups, as people write them on a Mac: also without a document.
    pub fn editor_shortcuts(&self) -> Vec<EditorKeyGroup> {
        let groups = self.0.with(|desk| desk.editor_shortcuts());
        let groups = groups.into_iter().map(|group| EditorKeyGroup {
            title: group.title,
            rows: group
                .rows
                .into_iter()
                .map(|row| EditorKeyRow {
                    label: row.label,
                    keys: row.keys,
                })
                .collect(),
        });
        groups.collect()
    }

    /// The person was asked something, or a file is being saved, before going on with what they
    /// wanted.
    pub fn is_leaving(&self) -> bool {
        self.0.with(|desk| desk.is_leaving())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorKeyGroup {
    pub title: String,
    pub rows: Vec<EditorKeyRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EditorKeyRow {
    pub label: String,
    /// Each of them does it.
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LeaveQuestion {
    pub title: String,
    pub detail: String,
    pub save: String,
    /// When it cannot, `detail` says why.
    pub can_save: bool,
    pub discard: String,
    pub stay: String,
}

records::same! { LeaveAnswer = pdfapp_desk::LeaveAnswer { Save, Discard, Stay } }

/// An object as a screen reader needs it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorObject {
    pub id: u64,
    pub kind: EditorObjectKind,
    pub page: u32,
    pub name: String,
    /// In the window, also when it is out of sight.
    pub place: EditorRect,
    pub is_selected: bool,
    pub is_writing: bool,
    pub is_covered: bool,
}

/// What to show for the right button.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorContextMenu {
    pub at: EditorPoint,
    pub entries: Vec<Option<EditorItem>>,
}

fn pointer(at: EditorPoint, held: EditorHeld, clicks: u32) -> ed::Pointer {
    ed::Pointer {
        at: at.into(),
        held: held.into(),
        clicks,
    }
}

/// The pages.
#[uniffi::export]
impl Canvas {
    /// The number of the file, while there is a document in the editor.
    pub fn file(&self) -> Option<u32> {
        self.read(|editor| editor.file().0)
    }

    pub fn page_count(&self) -> u32 {
        self.read(|editor| editor.page_count() as u32).unwrap_or(0)
    }

    /// `pixels` is how many there are in a point of the window.
    pub fn set_screen(&self, width: f64, height: f64, pixels: f64) {
        let screen = ed::Screen {
            width,
            height,
            pixels,
            per_point: 1.0,
        };
        self.edit(|editor| editor.set_screen(screen));
    }

    /// All that is to be painted now. The numbers in it are answered by `look` and `picture` until
    /// the next.
    pub fn frame(&self) -> Option<EditorFrame> {
        self.told.with(|told| {
            told.number += 1;
            told.before = told.frame.take();
            let both = self.read(|editor| {
                let new = editor.frame();
                let before = told.before.as_ref();
                (frame::frame(editor, &new, before, told.number), new)
            });
            let (frame, new) = both.unzip();
            told.frame = new;
            frame
        })
    }

    /// The pixels of a tile of the last frame, shared and not copied.
    pub fn picture(&self, id: u64) -> Option<Arc<Picture>> {
        let picture = self.told.with(|told| {
            let frame = told.frame.as_ref()?;
            frame.picture(id).cloned()
        });
        picture.map(|picture| Arc::new(Picture::Tile(picture)))
    }

    /// The shapes of an object of the last frame, or of the last `marks_on` of a page.
    pub fn look(&self, id: u64) -> Option<EditorLook> {
        self.told.with(|told| {
            let on_pages = told.frame.as_ref().and_then(|frame| frame.look(id));
            let beside = || {
                let mut marks = told.beside.values().flatten();
                marks.find_map(|mark| match mark {
                    ed::Mark::Object { look, .. } if look.id == id => Some(look),
                    _ => None,
                })
            };
            on_pages.or_else(beside).map(|look| (&**look).into())
        })
    }

    /// What a look of the last frame has more than one of the frame before, when both are of a transparent
    /// line that is being drawn. Otherwise there is only the whole look.
    pub fn longer_look(&self, id: u64, before: u64) -> Option<EditorLongerLook> {
        self.told.with(|told| {
            let look = told.frame.as_ref()?.look(id)?;
            frame::longer(look, told.before.as_ref()?.look(before)?)
        })
    }

    /// The pixels of an image that was added, which can be fewer than those that are saved.
    pub fn image(&self, image: u32) -> Option<Arc<Picture>> {
        let image = pdfapp_page::ImageRef(image);
        let picture = self.read(|editor| editor.picture(image)).flatten();
        picture.map(|picture| Arc::new(Picture::Tile(picture)))
    }

    /// What was added to a page, to paint it over its small picture: in points of the page, each of which
    /// is so many pixels there.
    pub fn marks_on(&self, page: u32, pixels_in_a_point: f64) -> Vec<EditorMark> {
        let marks = self.read(|editor| editor.marks_on_at(PageKey(page), pixels_in_a_point));
        let marks = marks.unwrap_or_default();
        let told = marks.iter().map(Into::into).collect();
        self.told.with(|before| {
            if marks.is_empty() {
                before.beside.remove(&page);
            } else {
                before.beside.insert(page, marks);
            }
        });
        told
    }

    /// In points. `None` for a page that does not exist.
    pub fn page_size(&self, page: u32) -> Option<crate::PageSize> {
        let size = self.read(|editor| editor.view().page_size(PageKey(page)));
        size.flatten().map(|size| crate::PageSize {
            width: size.width as f32,
            height: size.height as f32,
        })
    }

    pub fn try_page_again(&self, page: u32) {
        self.edit(|editor| editor.try_page_again(PageKey(page)));
    }

    pub fn failed_page_text(&self) -> String {
        self.read(Editor::failed_page_text).unwrap_or_default()
    }

    /// What to tell when the document has changed on the disk. `None` when it has not.
    pub fn outdated_text(&self) -> Option<String> {
        let text = self.read(|editor| editor.is_outdated().then(|| editor.outdated_text()));
        text.flatten()
    }

    /// What the app must do or tell, once.
    pub fn events(&self) -> Vec<EditorEvent> {
        let events = self.edit(Editor::take_events).unwrap_or_default();
        events.into_iter().map(Into::into).collect()
    }

    // ------------------------------------------------------------------------- scrolling, zoom

    pub fn wheel(&self, x: f64, y: f64, at: EditorPoint, held: EditorHeld) {
        self.edit(|editor| editor.wheel(x, y, at.into(), held.into()));
    }

    pub fn scroll_by(&self, x: f64, y: f64) {
        self.edit(|editor| editor.scroll_by(x, y));
    }

    pub fn scroll_to(&self, x: f64, y: f64) {
        self.edit(|editor| editor.scroll_to(x, y));
    }

    pub fn zoom_by(&self, factor: f64, around: EditorPoint) {
        self.edit(|editor| editor.zoom_by(factor, around.into()));
    }

    /// A double tap with two fingers.
    pub fn smart_zoom(&self, at: EditorPoint) {
        self.edit(|editor| editor.smart_zoom(at.into()));
    }

    pub fn go_to(&self, page: u32) {
        self.edit(|editor| editor.go_to(PageKey(page)));
    }

    pub fn go_to_typed(&self, typed: String) -> bool {
        self.edit(|editor| editor.go_to_typed(&typed))
            .unwrap_or(false)
    }

    pub fn page_words(&self) -> String {
        self.read(Editor::page_words).unwrap_or_default()
    }

    pub fn zoom_words(&self) -> String {
        self.read(Editor::zoom_words).unwrap_or_default()
    }

    pub fn zoom_menu(&self) -> Vec<Option<EditorItem>> {
        records::entries(self.read(Editor::zoom_menu).unwrap_or_default())
    }
}

/// The pointer, the keys and the commands.
#[uniffi::export]
impl Canvas {
    pub fn press(&self, at: EditorPoint, held: EditorHeld, clicks: u32) {
        self.edit(|editor| editor.press(pointer(at, held, clicks)));
    }

    pub fn moved(&self, at: EditorPoint, held: EditorHeld) {
        self.edit(|editor| editor.moved(pointer(at, held, 1)));
    }

    /// All the places since the last time, in order: see `Editor::moved_through`.
    pub fn moved_through(&self, places: Vec<EditorPoint>, held: EditorHeld) {
        let pointers: Vec<_> = places.into_iter().map(|at| pointer(at, held, 1)).collect();
        self.edit(|editor| editor.moved_through(&pointers));
    }

    pub fn release(&self, at: EditorPoint, held: EditorHeld) {
        self.edit(|editor| editor.release(pointer(at, held, 1)));
    }

    pub fn give_up(&self) {
        self.edit(Editor::give_up);
    }

    /// How much to scroll now, because something is dragged near a side.
    /// `seconds` is the time since the last one.
    pub fn drag_scroll_in(&self, seconds: f64) -> EditorPoint {
        let by = self.read(|editor| editor.drag_scroll_in(seconds));
        by.unwrap_or(Point::new(0.0, 0.0)).into()
    }

    pub fn cursor(&self, at: EditorPoint) -> EditorCursor {
        let cursor = self.read(|editor| editor.cursor(at.into()));
        cursor.unwrap_or(ed::Cursor::Arrow).into()
    }

    pub fn is_dragging(&self) -> bool {
        self.read(Editor::is_dragging).unwrap_or(false)
    }

    /// Lines are being drawn by hand: every movement of the pointer counts.
    pub fn is_drawing(&self) -> bool {
        self.read(|editor| editor.is_dragging() && editor.tool() == ed::Tool::Ink)
            .unwrap_or(false)
    }

    pub fn is_writing(&self) -> bool {
        self.read(Editor::is_writing).unwrap_or(false)
    }

    pub fn key(&self, key: EditorKey, held: EditorHeld) -> EditorAnswer {
        let Some(key) = key.theirs() else {
            return EditorAnswer::Ignored;
        };
        let answer = self.edit(|editor| editor.key(key, held.into()));
        answer.unwrap_or(ed::Answer::Ignored).into()
    }

    /// The same for a key of the row of the digits, with the digit of its place.
    pub fn key_at(&self, typed: String, digit: u8, held: EditorHeld) -> EditorAnswer {
        let answer = typed
            .chars()
            .next()
            .and_then(|character| self.edit(|editor| editor.key_at(character, digit, held.into())));
        answer.map_or(EditorAnswer::Ignored, Into::into)
    }

    pub fn can(&self, command: EditorCommand) -> bool {
        self.read(|editor| editor.can(command.into()))
            .unwrap_or(false)
    }

    pub fn run(&self, command: EditorCommand) -> EditorAnswer {
        let answer = self.edit(|editor| editor.run(command.into()));
        answer.unwrap_or(ed::Answer::Ignored).into()
    }

    pub fn item(&self, command: EditorCommand) -> Option<EditorItem> {
        self.read(|editor| editor.item(command.into()).into())
    }

    pub fn menus(&self) -> Vec<EditorMenu> {
        let menus = self.read(Editor::menus).unwrap_or_default();
        menus.into_iter().map(Into::into).collect()
    }

    /// `None` for the key of the menus, which has no place.
    pub fn open_menu(&self, at: Option<EditorPoint>) -> Option<EditorContextMenu> {
        let menu = self.edit(|editor| editor.open_menu(at.map(Into::into)))?;
        Some(EditorContextMenu {
            at: menu.at.into(),
            entries: records::entries(menu.entries),
        })
    }

    pub fn tools(&self) -> Vec<EditorToolGroup> {
        let tools = self.read(Editor::tools).unwrap_or_default();
        tools.into_iter().map(Into::into).collect()
    }

    pub fn choose_tool(&self, tool: EditorTool) {
        self.edit(|editor| editor.choose_tool(tool.into()));
    }

    pub fn panel(&self) -> Option<EditorPanel> {
        self.read(|editor| editor.panel().into())
    }

    pub fn change(&self, change: EditorChange) {
        self.edit(|editor| editor.change(change.into()));
    }

    /// `None` when it is not a number: put back what was there.
    pub fn typed_number(&self, property: EditorProperty, typed: String) -> Option<EditorChange> {
        let change = self.read(|editor| editor.typed_number(property.into(), &typed));
        change.flatten().map(Into::into)
    }

    pub fn objects(&self) -> Vec<EditorObject> {
        let objects = self.read(Editor::objects).unwrap_or_default();
        let objects = objects.into_iter().map(|object| EditorObject {
            id: object.id.0,
            kind: object.kind.into(),
            page: object.page.0,
            name: object.name,
            place: object.place.into(),
            is_selected: object.is_selected,
            is_writing: object.is_writing,
            is_covered: object.is_covered,
        });
        objects.collect()
    }

    /// The numbers of what is selected. Much cheaper than all the objects, of which a page can have thousands.
    pub fn selected(&self) -> Vec<u64> {
        let numbers = self.read(|editor| editor.selected().iter().map(|id| id.0).collect());
        numbers.unwrap_or_default()
    }

    pub fn focus(&self, id: u64) -> bool {
        self.edit(|editor| editor.focus(ObjectId(id)))
            .unwrap_or(false)
    }
}

/// What was copied from the pages.
#[derive(uniffi::Object)]
pub struct Clip(ed::Clip);

#[uniffi::export]
impl Clip {
    /// For the other programs.
    pub fn text(&self) -> String {
        self.0.text()
    }

    /// The file of an image of the document, with all its pixels, for a program that takes only a picture. `None` for
    /// one that was added, or when it cannot be read. Slow with a large one.
    pub fn png(&self) -> Option<Vec<u8>> {
        std::fs::read(self.0.png()?).ok()
    }

    /// The same for any image. A large one has fewer pixels here.
    pub fn picture(&self) -> Option<Arc<Picture>> {
        let picture = self.0.picture()?.clone();
        Some(Arc::new(Picture::Tile(picture)))
    }

    /// For another window, or another time. Slow with images, whose files it reads. `None` when they
    /// cannot be read.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        self.0.to_bytes().ok()
    }
}

/// What is being cut: objects, or a text.
#[derive(uniffi::Object)]
pub struct Cut(ed::Cut);

#[uniffi::export]
impl Cut {
    pub fn clip(&self) -> Option<Arc<Clip>> {
        self.0.clip().map(|clip| Arc::new(Clip(clip.clone())))
    }

    pub fn text(&self) -> Option<String> {
        self.0.text().map(str::to_owned)
    }
}

/// The type of the bytes of a [`Clip`] in the clipboard.
#[uniffi::export]
pub fn clip_type() -> String {
    ed::Clip::TYPE.to_owned()
}

/// The clipboard, which is of the app: see `EditorAnswer`.
#[uniffi::export]
impl Canvas {
    pub fn copy(&self) -> Option<Arc<Clip>> {
        let clip = self.edit(Editor::copy).flatten();
        clip.map(|clip| Arc::new(Clip(clip)))
    }

    /// What to put in the clipboard for a cut. Nothing is taken away until `finish_cut`.
    pub fn begin_cut(&self) -> Option<Arc<Cut>> {
        let cut = self.edit(Editor::begin_cut).flatten();
        cut.map(|cut| Arc::new(Cut(cut)))
    }

    /// It is in the clipboard. False when there was nothing to take away.
    pub fn finish_cut(&self, cut: Arc<Cut>) -> bool {
        self.edit(|editor| editor.finish_cut(&cut.0))
            .unwrap_or(false)
    }

    /// `at` is where the menu was opened. `None` for the keys.
    pub fn paste(&self, clip: Arc<Clip>, at: Option<EditorPoint>) {
        self.edit(|editor| editor.paste(&clip.0, at.map(Into::into)));
    }

    pub fn paste_bytes(&self, bytes: Vec<u8>, at: Option<EditorPoint>) {
        self.edit(|editor| editor.paste_bytes(bytes, at.map(Into::into)));
    }
}

/// A new value for a property that is a number, in the units of its field.
#[uniffi::export]
pub fn number_change(property: EditorProperty, value: f64) -> Option<EditorChange> {
    ed::Change::number(property.into(), value).map(Into::into)
}

/// A new colour for a property, or none.
#[uniffi::export]
pub fn color_change(property: EditorProperty, color: Option<EditorColor>) -> Option<EditorChange> {
    ed::Change::color(property.into(), color.map(Into::into)).map(Into::into)
}
