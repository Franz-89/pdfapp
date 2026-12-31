//! The document that is being edited, in the place of everything else in the window.
//!
//! What can be done, with which words and keys, is said by [`pdfapp_desk::editor`]. Here it gets its
//! place and its look, and what the person does goes back to it. The parts:
//!
//! - `view`: the window, and the pages with what is on them;
//! - `bar`: the tools above, and what is told of the job;
//! - `panel`: the properties of what is selected;
//! - `sheets`: the small pages on the left;
//! - `sign`: where a signature is made.

mod bar;
mod panel;
mod sheets;
mod sign;
mod view;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use pdfapp_core::Accepts;
use pdfapp_desk::editor::{
    Answer, Clip, Command, Cursor, Cut, Editor, Entry, Event as Told, Item, Key, Over, Pointer,
    SheetState, SignatureSource, Signing, Tool,
};
use pdfapp_desk::{Changes, FileId, Stage};
use pdfapp_page::{Counted, ObjectId, PageKey, Point as At, Quad, Rect as Around};

use super::Home;
use super::dialogs::Dialog;
use super::menus::MenuAction;
use crate::ui::board::{Images, on_board, screen};
use crate::ui::view::modifiers;
use crate::ui::{
    Color, Copied, Hand, Held, Id, Keys, MenuItem, MenuPlace, Pasted, Point, Put, Rect, Seen,
    Shortcut, ShortcutKey, Task, Typed, point,
};

pub use panel::property_of;
pub use sheets::SHEETS;

/// The large pages.
pub const BOARD: &str = "editor.board";
/// Before the number of something added.
const OBJECT: &str = "editor.object.";

/// How long a passing message of the editor stays.
const MESSAGE: Duration = Duration::from_secs(6);

/// Those that this window can use.
const TOOLS: [Tool; 10] = [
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

/// What the window remembers of the document that is being edited.
#[derive(Default)]
pub struct Editing {
    /// Which document. `None` when there is none.
    file: Option<FileId>,
    /// Where the pages are in the window.
    place: Rect,
    scale: f32,
    /// One of the pages in sight, when they were last shown, cannot be drawn.
    has_failed: Cell<bool>,
    sheets: Rc<Keys>,
    /// The page in sight, as the small pages show it.
    current: Rc<BTreeSet<u32>>,
    /// The small page that was chosen, and which one was in sight then: they are not the same at the
    /// end of a document, where a page cannot come to the middle.
    chosen: Option<(u32, u32)>,
    /// The longest side of a small page, in pixels.
    pixels: f64,
    /// What is being written in a field of the panel, and not yet used.
    typed: Option<(String, String)>,
    /// The same for the number of the page.
    typed_page: Option<String>,
    /// The messages that are in the window now.
    said: Vec<String>,
    /// The window was to be closed with a signature that is drawn and not used.
    asks_to_sign: bool,
    /// What is said under the text that is being written.
    warned: Option<String>,
    /// What an image that is held over it would take the place of.
    drops_on: Option<ObjectId>,
    /// A paste that was asked for while what is to be pasted was on its way.
    is_paste_due: bool,
    /// What is being cut, until it is in the clipboard.
    cut: Option<Cut>,
    /// For what a colour is being chosen in the dialog of Windows.
    colors: Option<pdfapp_desk::editor::Property>,
    /// When the pages last scrolled by themselves, because of something dragged out of the window.
    scrolled: Option<Instant>,
    /// Where there is little room, the person has asked for them.
    shows_panel: bool,
    shows_sheets: bool,
}

/// Those that can be put on a page.
const IMAGES: Accepts = Accepts {
    pdf: false,
    images: true,
};

/// What is selected, in all the forms in which it can be used elsewhere.
fn copied(editor: &mut Editor) -> Option<Copied> {
    if editor.is_writing() {
        return Some(Copied {
            text: editor.copy_text()?,
            ..Copied::default()
        });
    }
    let clip = editor.copy()?;
    Some(Copied {
        text: clip.text(),
        picture: clip.picture().cloned(),
        clip: Some(clip),
    })
}

/// One under the other, and dots for those that would be too many.
fn lines_of(all: &[String], most: usize) -> String {
    let dots = (all.len() > most).then(|| "…".to_owned());
    let lines: Vec<String> = all.iter().take(most).cloned().chain(dots).collect();
    lines.join("\n")
}

pub fn id_of(object: ObjectId) -> Id {
    format!("{OBJECT}{}", object.0).into()
}

fn object_of(id: &Id) -> Option<ObjectId> {
    let number = id.as_str().strip_prefix(OBJECT)?;
    number.parse().ok().map(ObjectId)
}

/// The colour of the text being written.
fn ink_of(editor: &Editor) -> Color {
    let ink = editor.typing().map(|typing| typing.text_box().color);
    let pdfapp_page::Color(red, green, blue) = ink.unwrap_or(pdfapp_page::Color::BLACK);
    Color { red, green, blue }
}

impl Home {
    pub(super) fn is_editing(&self) -> bool {
        self.desk.editor().is_some()
    }

    /// Does something with the document, when it is there.
    fn edit<T>(&mut self, work: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        self.desk.edit(work)
    }

    // What the window asks.

    pub(super) fn fit_editor(&mut self, place: Rect, scale: f32) -> bool {
        (self.editing.place, self.editing.scale) = (place, scale);
        let screen = screen(place, scale);
        let is_same = |editor: &Editor| editor.view().screen() == screen;
        if place.is_empty() || self.desk.editor().is_none_or(is_same) {
            return false;
        }
        self.edit(|editor| editor.set_screen(screen));
        true
    }

    pub(super) fn seen(&self) -> Option<Seen> {
        let editor = self.desk.editor()?;
        let view = editor.view();
        let (content, scroll) = (view.content(), view.scroll());
        let mut frame = editor.frame();
        if self.drops_on_image() {
            // It is the one that is selected.
            let around = frame.over.iter().find_map(|over| match over {
                Over::Outline(Quad(corners)) => Around::around(*corners),
                _ => None,
            });
            // A tint alone is hard to see over a photo.
            let line = |far: f64| {
                around.map(|place| {
                    let (left, top) = (place.left - far, place.top - far);
                    Over::Around(Around::new(
                        left,
                        top,
                        place.right + far,
                        place.bottom + far,
                    ))
                })
            };
            frame.over.extend(around.map(Over::Sweep));
            frame
                .over
                .extend([line(1.0), line(2.0)].into_iter().flatten());
        }
        let mut pages = frame.pages.iter();
        let has_failed = pages.any(|page| page.sheet == SheetState::Failed);
        self.editing.has_failed.set(has_failed);
        let marks = frame.pages.iter().flat_map(|page| &page.marks);
        Some(Seen {
            images: Images::of(editor, marks),
            ink: ink_of(editor),
            frame,
            content: (content.width as f32, content.height as f32),
            scroll: (scroll.x as f32, scroll.y as f32),
        })
    }

    pub(super) fn cursor_on_board(&self, at: Point) -> Cursor {
        let at = on_board(at, self.editing.place);
        let editor = self.desk.editor();
        editor.map_or(Cursor::Arrow, |editor| editor.cursor(at))
    }

    // What has happened.

    /// After every change on the desk. Whether only the pages have something new to show.
    pub(super) fn take_editor(&mut self, changes: Changes) -> bool {
        let file = self.desk.editor().map(Editor::file);
        if self.editing.file != file {
            // It would wait for an answer, unseen.
            self.under = None;
            if matches!(self.dialog, Some(Dialog::Sign(..))) {
                self.dialog = None;
            }
            self.editing = Editing {
                file,
                ..Editing::default()
            };
            if let Some(editor) = self.desk.editor() {
                let count = editor.page_count() as u32;
                self.editing.sheets = Keys::new((0..count).collect());
                self.tasks.push(Task::StartAgain(SHEETS.into()));
                if std::mem::take(&mut self.awaits_pages) {
                    self.tasks.push(Task::Enter);
                }
            }
        }
        if file.is_none() {
            return false;
        }
        // Also when nothing on the pages is different: it may have only something to ask.
        for told in self.edit(Editor::take_events).unwrap_or_default() {
            match told {
                Told::Say(words) => self.tasks.push(Task::Say(words)),
                Told::Tell(words) => self.say_too(words),
                Told::ChooseImages => self.tasks.push(Task::ChooseFiles(IMAGES)),
                Told::MakeSignature => {
                    self.editing.asks_to_sign = false;
                    self.dialog = Some(Dialog::Sign(Signing::default(), false));
                }
                Told::Answer(answer) => self.answer(answer, true),
            }
        }
        // After the answer, which puts in the clipboard what is to be pasted.
        let is_copying = self.desk.editor().is_some_and(Editor::is_copying);
        if !is_copying && std::mem::take(&mut self.editing.is_paste_due) {
            self.paste();
        }
        if !changes.contains(Changes::EDITOR) {
            return false;
        }
        self.follow_the_page();
        // The words on a page that cannot be drawn go with it, and are not of the board.
        let is_only_board = changes == Changes::EDITOR && !self.editing.has_failed.get();
        // It says why a letter has not appeared, and cannot wait for a pause.
        let warning = self.desk.editor().and_then(Editor::warning);
        let is_warned = self.editing.warned.as_deref() != warning;
        if is_warned {
            self.editing.warned = warning.map(str::to_owned);
        }
        is_only_board && !is_warned
    }

    /// The small pages show which one is in sight.
    fn follow_the_page(&mut self) {
        let Some(editor) = self.desk.editor() else {
            return;
        };
        let count = editor.page_count();
        let in_sight = editor.view().current_page().0;
        let chosen = self.editing.chosen.filter(|(_, then)| *then == in_sight);
        let current = chosen.map_or(in_sight, |(page, _)| page);
        self.editing.chosen = chosen;
        if self.editing.sheets.len() != count {
            self.editing.sheets = Keys::new((0..count as u32).collect());
        }
        if !self.editing.current.contains(&current) {
            self.editing.current = Rc::new([current].into());
            let sheet = Id::of_cell(&SHEETS.into(), current);
            self.tasks.push(Task::Show(sheet));
        }
    }

    // What the person does.

    pub(super) fn hand(&mut self, hand: Hand) {
        if let Hand::Menu(at) = hand {
            return self.board_menu(Some(at));
        }
        let now = Instant::now();
        let last = self.editing.scrolled.take();
        let is_waiting = matches!(hand, Hand::Wait);
        self.editing.scrolled = is_waiting.then_some(now);
        // The first time, as long as a frame of most screens.
        let passed = last.map_or(1.0 / 60.0, |last| (now - last).as_secs_f64());
        self.edit(|editor| match hand {
            Hand::Press(pointer) => editor.press(pointer),
            Hand::Release(pointer) => editor.release(pointer),
            Hand::GiveUp => editor.give_up(),
            Hand::Wheel { x, y, at, held } => editor.wheel(x, y, at, modifiers(held)),
            Hand::Pinch { factor, at, x, y } => {
                editor.zoom_by(factor, at);
                editor.scroll_by(x, y);
            }
            Hand::SecondTap(pointer) => {
                if !editor.double_tap(pointer.at) {
                    editor.press(pointer);
                }
            }
            Hand::ScrollTo(x, y) => editor.scroll_to(x, y),
            Hand::Wait => {
                let by = editor.drag_scroll_in(passed.min(0.1));
                if (by.x, by.y) != (0.0, 0.0) {
                    editor.scroll_by(by.x, by.y);
                }
            }
            Hand::Menu(_) => {}
        });
    }

    /// With the button down, through all these places.
    pub(super) fn traced(&mut self, places: &[Pointer]) {
        self.editing.scrolled = None;
        self.edit(|editor| editor.moved_through(places));
    }

    /// Returns whether the key did something.
    pub(super) fn key_on_board(&mut self, key: Key, held: Held) -> bool {
        let answer = self.edit(|editor| editor.key(key, modifiers(held)));
        self.has_answered(answer)
    }

    pub(super) fn digit_on_board(&mut self, character: char, digit: u8, held: Held) -> bool {
        let answer = self.edit(|editor| editor.key_at(character, digit, modifiers(held)));
        self.has_answered(answer)
    }

    fn has_answered(&mut self, answer: Option<Answer>) -> bool {
        let answer = answer.unwrap_or(Answer::Ignored);
        self.answer(answer, false);
        answer.is_for_us()
    }

    pub(super) fn command_on_board(&mut self, command: Command) {
        let answer = self.edit(|editor| editor.run(command));
        self.answer(answer.unwrap_or(Answer::Ignored), false);
    }

    /// `is_late` when what was asked for has been on its way until now.
    fn answer(&mut self, answer: Answer, is_late: bool) {
        match answer {
            Answer::Ignored | Answer::Done => {}
            Answer::Copy => {
                let copied = self.edit(copied).flatten();
                self.copy(copied, false, is_late);
            }
            Answer::Cut => {
                self.editing.cut = self.edit(Editor::begin_cut).flatten();
                let copied = self.editing.cut.as_ref().map(|cut| Copied {
                    text: cut.text().map_or_else(
                        || cut.clip().map_or_else(String::new, Clip::text),
                        str::to_owned,
                    ),
                    clip: cut.clip().cloned(),
                    picture: cut.clip().and_then(Clip::picture).cloned(),
                });
                self.copy(copied, true, is_late);
            }
            // Until then the clipboard has what was there before the copy.
            Answer::Paste if self.desk.editor().is_some_and(Editor::is_copying) => {
                self.editing.is_paste_due = true;
            }
            Answer::Paste => self.paste(),
        }
    }

    fn paste(&mut self) {
        let only_text = self.desk.editor().is_some_and(Editor::is_writing);
        self.tasks.push(Task::Paste { only_text });
    }

    /// The pixels of an image of the document come a moment after the key: until then there is nothing.
    fn copy(&mut self, copied: Option<Copied>, cuts: bool, is_late: bool) {
        self.tasks.push(match copied {
            Some(copied) => Task::Copy {
                copied,
                cuts,
                is_late,
            },
            None => Task::WillCopy,
        });
    }

    /// What was to be cut is removed only when it is in the clipboard, which another program may hold.
    pub(super) fn copied(&mut self, cuts: bool, how: Put) {
        let cut = self.editing.cut.take().filter(|_| cuts);
        let why = match how {
            Put::Done => {
                if let Some(cut) = cut {
                    self.edit(|editor| editor.finish_cut(&cut));
                }
                return;
            }
            Put::Busy => "app.editor.cannot-copy",
            Put::Overtaken => "app.editor.image-not-copied-meanwhile",
        };
        self.say(self.text(why).to_owned());
    }

    pub(super) fn pasted(&mut self, pasted: Pasted) {
        self.edit(|editor| match pasted {
            Pasted::Clip(clip) => editor.paste(&clip, None),
            Pasted::Objects(bytes) => editor.paste_bytes(bytes, None),
            Pasted::Image(bytes) => editor.add_image_bytes(bytes, None),
            Pasted::Files(files) => editor.add_images(files, None),
            Pasted::Text(text) => editor.paste_text(&text),
        });
    }

    /// Of several images that cannot be read each is told by itself, and all of them are to be seen: what
    /// comes while the last message is still there is written under it.
    fn say_too(&mut self, words: String) {
        const MOST: usize = 6;
        let is_there = !self.editing.said.is_empty()
            && self.toast.as_deref() == Some(&*lines_of(&self.editing.said, MOST));
        if !is_there {
            self.editing.said.clear();
        }
        if !self.editing.said.contains(&words) {
            self.editing.said.push(words.clone());
        }
        self.say_for(words, MESSAGE);
        self.toast = Some(lines_of(&self.editing.said, MOST));
    }

    pub(super) fn typed_on_board(&mut self, typed: Typed) {
        self.edit(|editor| match typed {
            Typed::Letters(letters) => editor.type_text(&letters),
            Typed::Composing(text, caret) => {
                let caret = Counted::Utf16.to_bytes(&text, caret..caret);
                editor.compose(&text, caret, None);
            }
            Typed::GivenUp => {
                if editor
                    .typing()
                    .is_some_and(|typing| typing.marked().is_some())
                {
                    editor.compose("", 0..0, None);
                }
            }
            Typed::Kept => editor.confirm(),
        });
    }

    pub(super) fn select_text(&mut self, part: std::ops::Range<usize>) {
        self.edit(|editor| editor.select_text(part.start, part.end));
    }

    /// Images go where they were left. What else can be done with a file is said by the desk.
    pub(super) fn dropped_on_board(&mut self, files: Vec<PathBuf>, at: Point) {
        self.is_dragged_over = false;
        let at = on_board(at, self.editing.place);
        let (images, others): (Vec<PathBuf>, Vec<PathBuf>) =
            files.into_iter().partition(|file| IMAGES.path(file));
        self.editing.drops_on = None;
        self.edit(|editor| editor.drop_images(images, at));
        self.add(others, None);
    }

    /// What one image that is held over the pages would take the place of, to show it. Returns whether that is
    /// something else than before.
    pub(super) fn held_over_board(&mut self, files: &[PathBuf], at: Option<Point>) -> bool {
        let mut images = files.iter().filter(|file| IMAGES.path(file));
        let is_one = images.next().is_some() && images.next().is_none();
        let place = self.editing.place;
        let editor = self.desk.editor().filter(|_| is_one);
        let drops_on = editor.and_then(|editor| editor.drop_target(on_board(at?, place)));
        std::mem::replace(&mut self.editing.drops_on, drops_on) != drops_on
    }

    /// The image of the document that would be replaced has its own sign, and the pages have none.
    pub(super) fn drops_on_image(&self) -> bool {
        self.editing.drops_on.is_some()
    }

    pub(super) fn images_chosen(&mut self, files: Vec<PathBuf>) {
        if let Some(Dialog::Sign(_, remembers)) = self.dialog {
            if let Some(file) = files.into_iter().next() {
                self.dialog = None;
                self.sign(SignatureSource::File(file), remembers);
            }
            return;
        }
        self.edit(|editor| editor.add_images(files, None));
        self.tasks.push(Task::Focus(BOARD.into()));
    }

    /// The keys with Ctrl do the same with the keyboard on a button beside the pages.
    pub(super) fn key_for_editor(&self, shortcut: Shortcut) -> Option<Key> {
        let is_ours = self.is_editing()
            && shortcut.held.ctrl
            && !shortcut.held.alt
            && !shortcut.in_field
            && self.dialog.is_none();
        let key = match shortcut.key {
            ShortcutKey::Letter(letter) => Key::Character(letter.to_ascii_lowercase()),
            ShortcutKey::Plus => Key::Character('+'),
            ShortcutKey::Minus => Key::Character('-'),
            _ => return None,
        };
        is_ours.then_some(key)
    }

    pub(super) fn reached(&mut self, id: &Id) {
        if let Some(object) = object_of(id) {
            self.edit(|editor| editor.focus(object));
        }
    }

    pub(super) fn choose_tool(&mut self, tool: Tool) {
        self.edit(|editor| editor.choose_tool(tool));
        // It is on the pages that it is used.
        self.tasks.push(Task::Focus(BOARD.into()));
    }

    /// Escape, with the keyboard elsewhere or with nothing to give up on the pages.
    pub(super) fn escape_editor(&mut self) {
        let is_typing =
            self.editing.typed.take().is_some() | self.editing.typed_page.take().is_some();
        if is_typing {
            self.tasks.push(Task::Focus(BOARD.into()));
        } else if self.editing.shows_panel || self.editing.shows_sheets {
            (self.editing.shows_panel, self.editing.shows_sheets) = (false, false);
        } else if self.desk.stage() == Stage::Results {
            self.desk.go_back();
        } else {
            self.tasks.push(Task::Focus(BOARD.into()));
        }
    }

    // The menus.

    /// Without a point it is the key of the menus.
    pub(super) fn board_menu(&mut self, at: Option<At>) {
        if self.dialog.is_some() {
            return;
        }
        let Some(menu) = self.edit(|editor| editor.open_menu(at)) else {
            return;
        };
        self.menu.clear();
        let items = self.menu_items(menu.entries);
        let corner = self.editing.place;
        let at = point(corner.x + menu.at.x as f32, corner.y + menu.at.y as f32);
        self.tasks.push(Task::Menu(items, MenuPlace::Point(at)));
    }

    pub(super) fn menu_items(&mut self, entries: Vec<Entry>) -> Vec<MenuItem> {
        let item = |entry| match entry {
            Entry::Line => MenuItem::Line,
            Entry::Item(Item {
                command,
                label,
                shortcut,
                is_enabled,
                is_checked,
            }) => self.item(
                MenuAction::Edit(command),
                label,
                shortcut.map(|shortcut| shortcut.words),
                is_enabled,
                is_checked,
            ),
        };
        entries.into_iter().map(item).collect()
    }

    /// The main menu, while a document is being edited.
    pub(super) fn editor_menus(&mut self) -> Vec<MenuItem> {
        let mut menus = self
            .desk
            .editor()
            .map_or_else(Vec::new, Editor::menus)
            .into_iter();
        let first = menus.next().map(|menu| self.menu_items(menu.entries));
        let mut items = first.unwrap_or_default();
        items.push(MenuItem::Line);
        for menu in menus {
            items.push(MenuItem::Menu {
                name: menu.label,
                items: self.menu_items(menu.entries),
            });
        }
        items
    }

    /// A button of the editor was used. False when it is of something else.
    pub(super) fn editor_pressed(&mut self, id: &str) -> bool {
        let Some(id) = id.strip_prefix("editor.") else {
            return self.property_pressed(id);
        };
        if let Some(tool) = id.strip_prefix("tool.") {
            if let Some(tool) = TOOLS.into_iter().find(|one| bar::word_of(*one) == tool) {
                self.choose_tool(tool);
            }
            return true;
        }
        match id {
            "shapes" => self.shapes_menu(),
            "zoom-out" => self.command_on_board(Command::ZoomOut),
            "zoom-in" => self.command_on_board(Command::ZoomIn),
            "zoom" => {
                let entries = self.desk.editor().map(Editor::zoom_menu);
                self.menu.clear();
                let items = self.menu_items(entries.unwrap_or_default());
                self.tasks
                    .push(Task::Menu(items, MenuPlace::At("editor.zoom".into())));
            }
            "accept" => self.desk.accept_new_document(),
            "show-panel" => {
                self.editing.shows_panel = !self.editing.shows_panel;
                self.editing.shows_sheets = false;
            }
            "show-sheets" => {
                self.editing.shows_sheets = !self.editing.shows_sheets;
                self.editing.shows_panel = false;
            }
            "page" => {
                self.editing.typed_page = Some(String::new());
                self.tasks.push(Task::Focus("editor.page-number".into()));
            }
            _ => {
                if let Some(page) = id.strip_prefix("again.").and_then(|page| page.parse().ok()) {
                    self.edit(|editor| editor.try_page_again(PageKey(page)));
                }
            }
        }
        true
    }

    /// Whether what was added can go in a file now. Beside the results it makes another one.
    pub(super) fn can_save(&self) -> bool {
        self.is_editing() && self.desk.can_run()
    }

    /// Back to the tools, also from beside the results.
    pub(super) fn leave_editor(&mut self) {
        if self.desk.stage() == Stage::Results {
            self.desk.go_back();
        }
        self.desk.go_back();
    }

    /// For the tests: where a point of the first page is in the window.
    #[cfg(test)]
    pub(super) fn on_page(&self, x: f64, y: f64) -> Point {
        let editor = self.desk.editor().expect("a document is being edited");
        let at = editor.view().to_window(PageKey(0)).apply(At::new(x, y));
        let place = self.editing.place;
        point(place.x + at.x as f32, place.y + at.y as f32)
    }
}
