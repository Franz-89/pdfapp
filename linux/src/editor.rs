//! The editor of the pages: the large pages with what was added to them, and what is around them.
//!
//! Every rule is in `pdfapp_desk::editor`, whose documentation says what an app does: pass on, paint,
//! tell. Here is how it is done with GTK.
//!
//! - `canvas`: the widget with the pages; `painting`: the nodes it is painted with;
//! - `elements`: what is on the pages, for who does not see it;
//! - `pointer` and `keys`: what is passed on;
//! - `typing` and `text_element`: writing, with the input method, and what a screen reader hears of it;
//! - `images`: those chosen, dropped and pasted;
//! - `menus`: the menus;
//! - `bar`: the tools and the button that saves, above; `foot`: the page and the zoom, below;
//! - `thumbs`: the small pictures of the pages;
//! - `room`: what holds all of it in the window;
//! - `strip`: what came of saving, and what to know about the document;
//! - `clipboard`: what is copied;
//! - `measure`: how fast it is;
//! - `properties` and `values`: the panel on the right, which is in `crate::panel`.
//!
//! The canvas follows the editor at once. The rest waits for the end of the turn, and for the end of what
//! is being dragged: many things change together, and none of the others is looked at meanwhile.

mod bar;
mod canvas;
mod clipboard;
mod elements;
mod foot;
mod images;
mod keys;
mod measure;
mod menus;
pub(crate) mod painting;
mod pasting;
mod pointer;
pub mod properties;
mod room;
mod signing;
mod strip;
mod text_element;
mod thumbs;
mod typing;
mod values;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_core::texts;
use pdfapp_desk::editor::{Answer, Command, Editor, Event, ObjectView, Tool};
use pdfapp_desk::{Changes, FileId, Stage};
use pdfapp_page::{ObjectId, PageKey, Point, Rect};

pub use menus::{Menu, accelerators};

use crate::files::choose_folder;
use crate::keyboard::holder;
use crate::session::Session;
use bar::Bar;
use canvas::{Asks, Canvas, PageView};
use foot::Foot;
use room::Room;
use strip::Strip;
use thumbs::Thumbs;

/// How wide the small pictures are, with what is around them.
pub const PICTURES_WIDTH: f64 = thumbs::ROOM;

/// How long nothing is written before what is around the pages follows the text.
const PAUSE: Duration = Duration::from_millis(500);

/// How long after the pages have stopped the lines and images in sight become elements.
const STILL: Duration = Duration::from_millis(150);
/// When there are many they are made a few at a time, with room for a frame between.
const BETWEEN: Duration = Duration::from_millis(10);

/// How long a passing message stays, in seconds.
const TOLD_FOR: u32 = 6;

pub struct EditorView {
    this: Weak<EditorView>,
    pub root: Room,
    pub(crate) session: Rc<Session>,
    pub(crate) canvas: Canvas,
    /// Around the canvas: the menus and the messages are over it.
    over: gtk::Overlay,
    hand: pointer::Hand,
    keys: gtk::EventControllerKey,
    input: typing::Input,
    bar: Bar,
    foot: Foot,
    strip: Strip,
    thumbs: Rc<Thumbs>,
    split: adw::OverlaySplitView,
    messages: adw::ToastOverlay,
    message: RefCell<Option<adw::Toast>>,
    sheet: RefCell<Option<Rc<signing::SigningSheet>>>,
    /// The document on screen.
    file: Cell<Option<FileId>>,
    is_looking_around: Cell<bool>,
    /// More than the letters of a text is different since the last look around.
    is_all_different: Cell<bool>,
    /// The look at all the rest, for when the person stops writing.
    pause: RefCell<Option<glib::SourceId>>,
    /// How far the pages were scrolled at the last look, and the zoom.
    looked_from: Cell<(Point, f64)>,
    /// The other look at what is on the pages, for when they no longer move or when some of it is left.
    rest: RefCell<Option<glib::SourceId>>,
    moved_at: Cell<Option<Instant>>,
    /// What to do again when something around the pages may be different.
    on_change: RefCell<Vec<Box<dyn Fn()>>>,
    on_leaving: RefCell<Vec<Box<dyn Fn()>>>,
    on_drop: RefCell<Vec<Box<dyn Fn()>>>,
    unanswered: pasting::Unanswered,
    late: clipboard::Late,
}

impl EditorView {
    pub fn new(session: &Rc<Session>) -> Rc<EditorView> {
        let canvas = Canvas::default();
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&canvas)
            // One finger draws, and two are followed in `pointer`.
            .kinetic_scrolling(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        let over = gtk::Overlay::builder().child(&scrolled).build();
        // Seen while files are held over the window: the frame of the desk is behind the pages.
        let frame = gtk::Box::builder()
            .css_classes(["drop-frame"])
            .can_target(false)
            .build();
        over.add_overlay(&frame);
        let messages = adw::ToastOverlay::new();
        messages.set_child(Some(&over));
        let thumbs = Thumbs::new(session, &canvas);
        let split = adw::OverlaySplitView::builder()
            .content(&messages)
            .sidebar(&thumbs.root)
            .min_sidebar_width(thumbs::ROOM)
            .max_sidebar_width(thumbs::ROOM)
            // They do not grow with the text, as they would by themselves.
            .sidebar_width_unit(adw::LengthUnit::Px)
            .vexpand(true)
            .css_classes(["editor-pages"])
            .build();
        let bar = Bar::new(session);
        let strip = Strip::new(session);
        let foot = Foot::new(session, &split);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        column.append(&bar.root);
        column.append(&strip.root);
        column.append(&split);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        column.append(&foot.root);
        let root = Room::with(&column);

        let view = Rc::new_cyclic(|this| EditorView {
            this: this.clone(),
            root,
            session: session.clone(),
            canvas,
            over,
            hand: pointer::Hand::default(),
            keys: gtk::EventControllerKey::new(),
            input: typing::Input::default(),
            bar,
            foot,
            strip,
            thumbs,
            split,
            messages,
            message: RefCell::default(),
            sheet: RefCell::default(),
            file: Cell::default(),
            is_looking_around: Cell::default(),
            is_all_different: Cell::default(),
            pause: RefCell::default(),
            looked_from: Cell::default(),
            rest: RefCell::default(),
            moved_at: Cell::default(),
            on_change: RefCell::default(),
            on_leaving: RefCell::default(),
            on_drop: RefCell::default(),
            unanswered: pasting::Unanswered::default(),
            late: clipboard::Late::default(),
        });
        stay_where_there_is_room(&view.split);
        view.follow_the_canvas();
        pointer::follow(&view);
        keys::follow(&view);
        view.take_drops();
        view.watch_the_clipboard();
        view.bar.follow(&view);
        view.foot.follow(&view);
        view.thumbs.follow(&view);
        measure::start_if_asked(&view);
        view
    }

    fn follow_the_canvas(self: &Rc<Self>) {
        let (resized, scrolled) = (Rc::downgrade(self), Rc::downgrade(self));
        let ink = Rc::downgrade(self);
        let (session, focused) = (Rc::downgrade(&self.session), Rc::downgrade(self));
        self.canvas.follow(Asks {
            resized: Box::new(move || {
                if let Some(view) = resized.upgrade() {
                    view.tell_the_size();
                }
            }),
            scrolled: Box::new(move |across, down| {
                if let Some(view) = scrolled.upgrade() {
                    view.edit(|editor| editor.scroll_to(across, down));
                }
            }),
            ink: Box::new(move || ink.upgrade()?.color_of_the_text()),
            session: Rc::downgrade(&self.session),
            picture: Box::new(move |image| {
                let session = session.upgrade()?;
                session.read(|desk| desk.editor()?.picture(image))
            }),
            focused: Box::new(move |id| {
                let Some(view) = focused.upgrade() else {
                    return;
                };
                // The keyboard also follows what is selected: then it is already so.
                let is_selected = view.session.read(|desk| {
                    let editor = desk.editor();
                    editor.is_some_and(|editor| editor.selected().contains(&id))
                });
                if !is_selected {
                    view.edit(|editor| editor.focus(id));
                }
            }),
        });
        // Another window is in front: nobody will say when the button is released.
        let this = Rc::downgrade(self);
        self.canvas.connect_map(move |canvas| {
            let Some(window) = canvas.root().and_downcast::<gtk::Window>() else {
                return;
            };
            let this = this.clone();
            window.connect_is_active_notify(move |window| {
                if let Some(view) = this.upgrade().filter(|_| !window.is_active()) {
                    pointer::give_up(&view);
                    view.confirm_the_composition();
                }
            });
        });
    }

    fn session_window(&self) -> Option<gtk::Window> {
        self.root.root().and_downcast()
    }

    /// Does again, every time that something around the pages may be different, what `run` does.
    pub fn when_it_changes(&self, run: impl Fn() + 'static) {
        self.on_change.borrow_mut().push(Box::new(run));
    }

    // ------------------------------------------------------------------------- the commands

    /// Does something with the document, if there is one.
    pub(crate) fn edit<T: Default>(&self, work: impl FnOnce(&mut Editor) -> T) -> T {
        self.is_all_different.set(true);
        self.do_in_editor(work)
    }

    /// The same for the letters of the text that is being written: they come one after the other, and what is
    /// around the pages can wait for a pause.
    pub(crate) fn write<T: Default>(&self, work: impl FnOnce(&mut Editor) -> T) -> T {
        self.do_in_editor(work)
    }

    fn do_in_editor<T: Default>(&self, work: impl FnOnce(&mut Editor) -> T) -> T {
        let done = self.session.run(|desk| desk.edit(work));
        if let Some(view) = self.this.upgrade() {
            view.look_after_the_input();
        }
        done.unwrap_or_default()
    }

    /// A command of a menu or of a button.
    pub fn run(self: &Rc<Self>, command: Command) {
        self.run_at(command, None);
    }

    /// The same from a menu opened at a point of the pages. The point lives as long as the menu.
    fn run_at(self: &Rc<Self>, command: Command, at: Option<Point>) {
        self.confirm_typed();
        if let Some(answer) = self.edit(|editor| Some(editor.run(command))) {
            self.answer(answer, at);
        }
    }

    /// Does what is of the app in the answer to a key or to a command. False when there was nothing to do.
    fn answer(self: &Rc<Self>, answer: Answer, at: Option<Point>) -> bool {
        match answer {
            Answer::Copy | Answer::Cut => self.copy(answer == Answer::Cut),
            Answer::Paste if self.waits_for_the_copy(at) => {}
            Answer::Paste => self.paste(at),
            Answer::Ignored | Answer::Done => {}
        }
        answer.is_for_us()
    }

    /// Saves in a new file. When there is no folder for it, it is asked for first.
    pub fn save(&self) {
        self.confirm_typed();
        if !self.session.read(|desk| desk.can_run()) {
            return;
        }
        self.take_the_keyboard();
        if self.session.needs_destination() {
            choose_folder(&self.root, &self.session, |session| {
                session.run(|desk| desk.start());
            });
        } else {
            self.session.run(|desk| desk.start());
        }
    }

    /// A number typed in the panel is meant also without Enter. The field changes it only when the keyboard
    /// leaves it, which is after what makes it leave: so before every command, and before every press on the
    /// pages, for what is selected until then.
    pub fn confirm_typed(&self) {
        let focus = self.session_window().and_then(|window| {
            let focus = gtk::prelude::GtkWindowExt::focus(&window)?;
            focus.ancestor(gtk::SpinButton::static_type())
        });
        if let Some(field) = focus.and_downcast::<gtk::SpinButton>() {
            field.update();
        }
    }

    // ------------------------------------------------------------------------- the keyboard

    /// The keyboard is on the pages.
    pub fn has_keyboard(&self) -> bool {
        self.canvas.is_focus() || holder(&self.canvas).is_some()
    }

    /// Puts it on the pages: on what is selected, if something is. False when they cannot have it, because the
    /// panel is over them.
    pub fn take_the_keyboard(&self) -> bool {
        if !self.has_keyboard() && !self.canvas.grab_focus() {
            return false;
        }
        // The element is there a moment longer than the text is written.
        let written = self.canvas.written().filter(|_| self.is_writing());
        self.follow_the_selection(written);
        true
    }

    /// The person is done with the panel. Where it is over the pages it goes away.
    pub fn leave_the_panel(&self) {
        self.on_leaving.borrow().iter().for_each(|run| run());
        self.take_the_keyboard();
    }

    /// Does it when the person is done with the panel.
    pub fn when_the_panel_is_left(&self, run: impl Fn() + 'static) {
        self.on_leaving.borrow_mut().push(Box::new(run));
    }

    /// Does it when something was let go on the pages.
    pub fn when_something_is_dropped(&self, run: impl Fn() + 'static) {
        self.on_drop.borrow_mut().push(Box::new(run));
    }

    /// Ends what the hand and the keyboard are in the middle of, as they would: when nobody can any more.
    pub fn finish_what_is_begun(self: &Rc<Self>) {
        self.confirm_typed();
        pointer::let_go(self);
        self.edit(|editor| {
            editor.confirm();
            // It ends the text too, which goes away if nothing of it can be written.
            if editor.is_writing() {
                editor.choose_tool(Tool::Select);
            }
        });
    }

    /// While the pages have the keyboard, it is on the element of what is selected: a screen reader says it.
    fn follow_the_selection(&self, written: Option<ObjectId>) {
        if !self.has_keyboard() {
            return;
        }
        let selected = written.or_else(|| {
            self.session
                .read(|desk| desk.editor()?.selected().first().copied())
        });
        let element = selected.and_then(|id| self.canvas.element_of(id));
        match element.as_ref().map(elements::Element::widget) {
            Some(element) if !element.is_focus() => drop(element.grab_focus()),
            None if holder(&self.canvas)
                .is_some_and(|child| child.is::<elements::PageElement>()) =>
            {
                self.canvas.grab_focus();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------- showing what changed

    pub fn is_open(&self) -> bool {
        self.session.read(|desk| desk.editor().is_some())
    }

    pub fn update(self: &Rc<Self>, changes: Changes) {
        let file = self.session.read(|desk| desk.editor().map(Editor::file));
        let before = self.file.replace(file);
        if file.is_none() {
            if before.is_some() {
                self.canvas.clear();
                self.thumbs.clear();
                self.leave_the_sheet();
                self.look_around_later();
            }
            return;
        }
        let is_new = before != file;
        if is_new {
            // Its size did not change, but this document has not heard it.
            self.tell_the_size();
        }
        if is_new || changes != Changes::EDITOR {
            self.is_all_different.set(true);
        }
        if changes.contains(Changes::EDITOR) || is_new {
            let events = self.do_in_editor(Editor::take_events);
            self.look_after_the_input();
            self.show_the_frame();
            self.look_at_the_sheet();
            events.into_iter().for_each(|event| self.tell(event));
            let is_outdated =
                |desk: &pdfapp_desk::Desk| desk.editor().is_some_and(Editor::is_outdated);
            if is_new || self.session.read(is_outdated) {
                self.give_up_the_copy();
            }
        }
        if changes.intersects(Changes::STAGE | Changes::OPTIONS) || is_new {
            self.strip.refresh(self);
        }
        if changes.intersects(Changes::PROGRESS | Changes::STAGE) {
            self.bar.show_progress(&self.session);
        }
        if changes.contains(Changes::PREVIEWS) {
            self.thumbs.take_drawn();
        }
        self.look_around_later();
    }

    fn tell_the_size(&self) {
        if let Some(screen) = self.canvas.screen() {
            let is_known = self
                .session
                .read(|desk| Some(desk.editor()?.view().screen() == screen));
            // The first time it is told in any case.
            if is_known == Some(false) || !self.canvas.has_frame() {
                self.edit(|editor| editor.set_screen(screen));
            }
        }
    }

    fn show_the_frame(&self) {
        let shown = self.session.read(|desk| {
            let editor = desk.editor()?;
            let view = editor.view();
            Some((editor.frame(), view.scroll(), view.content()))
        });
        // Before it has a size there is nothing to see.
        if let (Some((frame, scroll, content)), Some(_)) = (shown, self.canvas.screen()) {
            self.canvas.show(frame, scroll, content);
        }
    }

    fn tell(self: &Rc<Self>, event: Event) {
        match event {
            Event::Say(words) => self
                .canvas
                .announce(&words, gtk::AccessibleAnnouncementPriority::Medium),
            Event::Tell(words) => {
                if words == self.session.text("app.editor.image-not-copied") {
                    self.give_up_the_copy();
                }
                self.show_message(&words);
            }
            Event::ChooseImages => self.choose_images(),
            Event::MakeSignature => self.ask_to_sign(),
            Event::Answer(answer) => self.copy_what_was_late(answer == Answer::Cut),
        }
    }

    /// A passing message, in the place of the one before.
    fn show_message(&self, words: &str) {
        let message = adw::Toast::builder().timeout(TOLD_FOR).build();
        // Its own title is of one line, and cuts what does not fit.
        let line = crate::panel::words(words, &["heading"]);
        line.set_max_width_chars(60);
        message.set_custom_title(Some(&line));
        if let Some(before) = self.message.replace(Some(message.clone())) {
            before.dismiss();
        }
        self.messages().add_toast(message);
    }

    /// Looks at all that is around the pages at the end of this turn, before the next frame.
    fn look_around_later(self: &Rc<Self>) {
        if self.is_looking_around.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(view) = this.upgrade() {
                view.is_looking_around.set(false);
                view.look_around();
            }
            glib::ControlFlow::Break
        });
    }

    fn look_around(self: &Rc<Self>) {
        let is_dragging = |desk: &pdfapp_desk::Desk| desk.editor().is_some_and(Editor::is_dragging);
        if self.session.read(is_dragging) {
            return;
        }
        if self.is_open() {
            self.bar.refresh(&self.session);
            let view = |desk: &pdfapp_desk::Desk| {
                let editor = desk.editor()?;
                let from = (editor.view().scroll(), editor.view().zoom());
                Some((editor.is_writing(), from))
            };
            let (is_writing, from) = self.session.read(view).unwrap_or_default();
            let has_moved = self.looked_from.replace(from) != from;
            if has_moved {
                self.moved_at.set(Some(Instant::now()));
            }
            if self.is_all_different.take() || has_moved || !is_writing {
                self.look_at_all();
            } else {
                self.canvas.tell_what_is_written();
                self.look_at_all_after_a_pause();
            }
        }
        self.on_change.borrow().iter().for_each(|run| run());
    }

    fn look_at_all(self: &Rc<Self>) {
        if let Some(pause) = self.pause.take() {
            pause.remove();
        }
        self.foot.refresh(&self.session);
        self.thumbs.refresh();
        let objects = self.session.read(|desk| desk.editor().map(Editor::objects));
        let objects = objects.unwrap_or_default();
        let written = objects.iter().find(|object| object.is_writing);
        let written = written.map(|object| (object.id, object.place));
        self.show_the_elements(objects);
        self.show_the_fallen();
        self.show_the_warning(written.map(|(_, place)| place));
        self.follow_the_selection(written.map(|(id, _)| id));
    }

    /// The text can be very long, and all that was added is looked at again.
    fn look_at_all_after_a_pause(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let pause = glib::timeout_add_local_once(PAUSE, move || {
            if let Some(view) = this.upgrade() {
                view.pause.take();
                view.is_all_different.set(true);
                view.look_around();
            }
        });
        if let Some(before) = self.pause.replace(Some(pause)) {
            before.remove();
        }
    }

    /// The pages in sight and those with something on them.
    fn show_the_elements(self: &Rc<Self>, objects: Vec<ObjectView>) {
        let lang = self.session.lang;
        let pages = self.session.read(|desk| {
            let Some(editor) = desk.editor() else {
                return Vec::new();
            };
            let view = editor.view();
            let count = editor.page_count().to_string();
            let page = |page: PageKey| PageView {
                page,
                name: texts::format(
                    lang,
                    "app.editor.page-of",
                    &[&(page.0 + 1).to_string(), &count],
                ),
                place: view.place(page),
                objects: Vec::new(),
                pieces: Vec::new(),
            };
            let mut pages: Vec<PageView> = view.visible().map(PageKey).map(page).collect();
            let screen = view.screen();
            for object in objects {
                let is_piece = object.kind.is_of_document();
                let is_in_sight = object.place.right > 0.0
                    && object.place.bottom > 0.0
                    && object.place.left < screen.width
                    && object.place.top < screen.height;
                // Tab goes also to those that are out of sight, and then they come into it.
                if is_piece && !is_in_sight && !object.is_selected {
                    continue;
                }
                // What is in the document comes after all that was added, on whatever page.
                let place = pages.iter().position(|page| page.page == object.page);
                let place = place.unwrap_or_else(|| {
                    pages.push(page(object.page));
                    pages.len() - 1
                });
                match is_piece {
                    true => pages[place].pieces.push(object),
                    false => pages[place].objects.push(object),
                }
            }
            pages.sort_by_key(|page| page.page);
            pages
        });
        let name = self.session.read(|desk| {
            let file = desk.file(desk.editor()?.file())?;
            Some(file.name)
        });
        self.canvas
            .update_property(&[Property::Label(&name.unwrap_or_default())]);
        let since = self.moved_at.get().map(|moved| moved.elapsed());
        let still = since.map_or(Duration::ZERO, |since| STILL.saturating_sub(since));
        let is_whole = self.canvas.show_elements(pages, !still.is_zero());
        self.look_again_later((!is_whole).then_some(still.max(BETWEEN)));
    }

    /// For what is left of the elements.
    fn look_again_later(self: &Rc<Self>, after: Option<Duration>) {
        let this = Rc::downgrade(self);
        let rest = after.map(|after| {
            // After what the person does and what is painted.
            glib::timeout_add_local_full(after, glib::Priority::LOW, move || {
                if let Some(view) = this.upgrade() {
                    view.rest.take();
                    view.is_all_different.set(true);
                    view.look_around();
                }
                glib::ControlFlow::Break
            })
        });
        if let Some(before) = self.rest.replace(rest) {
            before.remove();
        }
    }

    /// It is among the notes of the panel too, but who writes looks at the text.
    fn show_the_warning(&self, written: Option<Rect>) {
        let words = self
            .session
            .read(|desk| Some(desk.editor()?.warning()?.to_owned()));
        self.canvas.set_warning(words.as_deref().zip(written));
    }

    /// What is written on the pages that cannot be drawn.
    fn show_the_fallen(self: &Rc<Self>) {
        let failed = self.canvas.failed();
        if failed == self.canvas.fallen() {
            return;
        }
        let words = self
            .session
            .read(|desk| desk.editor().map(Editor::failed_page_text));
        let words = words.unwrap_or_default();
        let one = |page: PageKey| {
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(12)
                .css_classes(["fallen"])
                .build();
            let label = crate::panel::words(&words, &[]);
            label.set_justify(gtk::Justification::Center);
            label.set_xalign(0.5);
            label.set_max_width_chars(36);
            column.append(&label);
            let again = gtk::Button::builder()
                .label(self.session.text("app.action.retry"))
                .halign(gtk::Align::Center)
                .build();
            let this = Rc::downgrade(self);
            again.connect_clicked(move |_| {
                if let Some(view) = this.upgrade() {
                    view.canvas.grab_focus();
                    view.edit(|editor| editor.try_page_again(page));
                }
            });
            column.append(&again);
            (page, column.upcast())
        };
        self.canvas
            .set_fallen(failed.into_iter().map(one).collect());
    }

    /// Where there is little room the small pictures are away, and a button shows them over the pages.
    pub fn set_narrow(&self, is_narrow: bool) {
        if self.split.is_collapsed() != is_narrow {
            self.split.set_collapsed(is_narrow);
            self.split.set_show_sidebar(!is_narrow);
            self.foot.set_narrow(is_narrow);
        }
    }

    /// The small pictures go away where they are over the pages. False when they are not.
    pub fn uncover_the_pages(&self) -> bool {
        let are_over = self.split.is_collapsed() && self.split.shows_sidebar();
        if are_over {
            self.leave_the_pictures();
        }
        are_over
    }

    /// A page has been chosen: the small pictures have done their work, and where they are over the pages they
    /// go away.
    fn leave_the_pictures(&self) {
        if self.split.is_collapsed() {
            self.split.set_show_sidebar(false);
        }
        self.take_the_keyboard();
    }

    /// After a menu that was opened from a button: when it was sent away the button would keep the keyboard.
    pub fn after_a_menu(&self, button: &impl IsA<gtk::Widget>) {
        let (this, button) = (self.this.clone(), button.clone().upcast::<gtk::Widget>());
        glib::idle_add_local_once(move || {
            let has_keyboard = button.is_focus() || holder(&button).is_some();
            if let Some(view) = this.upgrade().filter(|view| has_keyboard && view.is_open()) {
                view.take_the_keyboard();
            }
        });
    }

    /// It is being saved.
    fn is_running(session: &Session) -> bool {
        session.read(|desk| Some(desk.stage())) == Some(Stage::Running)
    }
}

/// What is beside the pages can go away only where a button brings it back, which is where it is over them. A
/// button pressed while the window was becoming larger would hide it for good.
pub fn stay_where_there_is_room(split: &adw::OverlaySplitView) {
    split.connect_show_sidebar_notify(|split| {
        if !split.is_collapsed() && !split.shows_sidebar() {
            split.set_show_sidebar(true);
        }
    });
}
