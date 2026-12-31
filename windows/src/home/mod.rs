//! The window of the app: the desk with the documents, and the panel with the tools.
//!
//! What is being done is in [`pdfapp_desk::Desk`]; here it is said how it looks, and which
//! command answers to what the person does. The parts:
//!
//! - `desk`: the documents, or an invitation to bring some;
//! - `pages`: the pages one by one, in the place of the documents;
//! - `editor`: a document being edited, in the place of everything else;
//! - `panel`: the tools, the job in progress, the results;
//! - `options`: the options of a tool, drawn from the catalogue;
//! - `dialogs`: what must be answered first;
//! - `commands`: what menus and keys do;
//! - `menus`: what is in each menu.

mod commands;
mod desk;
mod dialogs;
mod editor;
mod menus;
mod options;
mod pages;
mod panel;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{APP_NAME, Lang, ToolId, texts};
use pdfapp_desk::editor::{Cursor, Editor, Key};
use pdfapp_desk::{
    AdviceKind, Background, Changes, Desk, DeskEvent, FileId, LeaveAnswer, Preferences,
    PreviewRequest, Service, Stage, Wake, counted, number, preview_pixels,
};

use crate::ui::{
    App, DropKind, Ending, Event, Held, Id, Keys, Length, MenuPlace, News, Node, Point, Rect, Room,
    Seen, Shortcut, ShortcutKey, Sight, Size, Surface, Sweep, Task, size,
};
use commands::Command;
use dialogs::Dialog;
use editor::{Editing, SHEETS};
use menus::MenuAction;
use pages::{PAGES, Pages};

/// The size of the content of a new window, and the least it can have.
pub const WINDOW: Size = size(1000.0, 680.0);
pub const LEAST_WINDOW: Size = size(720.0, 540.0);

/// How long a passing message stays.
const TOAST: Duration = Duration::from_secs(7);

/// The grid with the files.
const FILES: &str = "desk.files";

pub struct Home {
    lang: Lang,
    desk: Desk,
    preferences: Preferences,
    room: Room,
    /// The files on the desk, as the grid wants them.
    keys: Rc<Keys>,
    selected: Rc<BTreeSet<u32>>,
    /// Height for width of the tallest sheet.
    aspect: f32,
    /// How large the previews are.
    pixels: f64,
    pages: Pages,
    editing: Editing,
    /// The person has chosen a tool and has done nothing since: the pages get the keyboard as
    /// soon as they are known.
    awaits_pages: bool,
    /// The element with the keyboard.
    keyboard: Option<Id>,
    dialog: Option<Dialog>,
    /// Where one was signing when a question came over it.
    under: Option<Dialog>,
    toast: Option<String>,
    /// What has changed since the window last asked, all together.
    owes: News,
    /// Files that came during a job.
    waiting: Vec<PathBuf>,
    /// The password options that are shown as they are.
    in_clear: BTreeSet<&'static str>,
    is_dragged_over: bool,
    /// What the menu that is open does, by number.
    menu: Vec<MenuAction>,
    tasks: Vec<Task>,
    /// The window is closing: nothing new is taken.
    is_leaving: bool,
    can_leave: bool,
    /// The stage that was entered last.
    stage: Stage,
    /// A job has just stopped or could not start: the keyboard goes back to where it started.
    is_back_from_job: bool,
    /// Why the last job did not start, as it was told.
    failure: Option<String>,
    /// What gets the keyboard when the thing that had it is gone now: the first files after the button
    /// that brought them, that button after the last file, the tool that was left in the list.
    calls_to: Option<Id>,
    last_tool: Option<ToolId>,
    /// What the search has found, as it was told.
    found: Option<String>,
    /// It takes long to add some files, and it was told.
    is_adding: bool,
}

impl Home {
    pub fn new(
        lang: Lang,
        service: Arc<dyn Service>,
        preferences: Preferences,
        wake: Wake,
        files: Vec<PathBuf>,
    ) -> Home {
        Home::with_background(lang, service, preferences, wake, files, Background::new())
    }

    pub fn with_background(
        lang: Lang,
        service: Arc<dyn Service>,
        preferences: Preferences,
        wake: Wake,
        files: Vec<PathBuf>,
        background: Background,
    ) -> Home {
        let desk = Desk::with_background(service, preferences.clone(), lang, wake, background);
        let mut home = Home {
            lang,
            desk,
            preferences,
            room: Room {
                size: WINDOW,
                text_scale: 1.0,
            },
            keys: Rc::default(),
            selected: Rc::default(),
            aspect: 1.25,
            pixels: 256.0,
            pages: Pages::default(),
            editing: Editing::default(),
            awaits_pages: false,
            keyboard: None,
            dialog: None,
            under: None,
            toast: None,
            owes: News::All,
            waiting: Vec::new(),
            in_clear: BTreeSet::new(),
            is_dragged_over: false,
            menu: Vec::new(),
            tasks: Vec::new(),
            is_leaving: false,
            can_leave: false,
            stage: Stage::Tools,
            is_back_from_job: false,
            failure: None,
            calls_to: None,
            last_tool: None,
            found: None,
            is_adding: false,
        };
        home.desk.offer_editor();
        home.desk.add(files, None);
        home.look();
        home
    }

    /// Writes what is still to be written: before the program ends.
    pub fn flush(preferences: &Preferences) {
        preferences.flush();
        pdfapp_desk::remove_temporary_files();
    }

    fn text(&self, key: &str) -> &'static str {
        texts::get(self.lang, key)
    }

    fn format(&self, key: &str, values: &[&str]) -> String {
        texts::format(self.lang, key, values)
    }

    /// Takes in what has changed on the desk, after every command and every news.
    fn look(&mut self) -> bool {
        self.look_after(false)
    }

    /// `is_passing` when what the person does goes on, such as a movement of the pointer.
    fn look_after(&mut self, is_passing: bool) -> bool {
        let events = self.desk.take_events();
        let changes = self.desk.take_changes();
        let has_news = !events.is_empty() || !changes.is_empty();
        for event in events {
            self.hear(event);
        }
        if let Some(Dialog::Password(asked)) = &self.dialog
            && self.desk.password_asked_for() != Some(asked.file)
        {
            self.dialog = None;
        }
        if matches!(self.dialog, Some(Dialog::Stop)) && !self.desk.must_ask_to_close() {
            // The job has ended by itself: its results are worth a look.
            self.dialog = None;
        }
        if changes.intersects(Changes::FILES | Changes::STAGE) {
            self.take_files();
        }
        if changes.intersects(Changes::FILES | Changes::DETAILS | Changes::OPTIONS) {
            self.aspect = self.tallest();
        }
        self.take_question();
        self.take_pages(changes);
        if changes.contains(Changes::STAGE) {
            self.enter_stage();
        }
        if changes.contains(Changes::PREVIEWS) {
            // All that can be seen is drawn again anyway.
            self.desk.take_drawn();
            self.desk.take_failed_previews();
        }
        self.tell_failure();
        self.tell_adding();
        let is_only_board = self.take_editor(changes);
        let is_little = is_passing && self.is_editing() && self.tasks.is_empty();
        let news = match (is_little, has_news, is_only_board) {
            (true, false, _) => News::None,
            (true, true, true) => News::Board,
            _ => News::All,
        };
        // Not only of this event: several can come before the window shows anything.
        self.owes = self.owes.max(news);
        if self.dialog.is_none() && !self.is_leaving {
            // The question has its answer, and the person stays: what was drawn is still there.
            self.dialog = self.under.take();
        }
        has_news
    }

    /// A question that does not wait. A signature that is being drawn comes back after it.
    fn ask(&mut self, question: Dialog) {
        let before = self.dialog.replace(question);
        if matches!(before, Some(Dialog::Sign(..))) {
            self.under = before;
        }
    }

    /// The desk asks before what was added to a document is lost.
    fn take_question(&mut self) {
        let is_asked = matches!(self.dialog, Some(Dialog::Leave));
        if self.desk.leave_question().is_some() {
            self.ask(Dialog::Leave);
        } else if is_asked {
            self.dialog = None;
        }
        // The file could not be made, and the window stays.
        let is_stopping = self.desk.stage() == Stage::Running;
        self.is_leaving &= self.can_leave || self.desk.is_leaving() || is_stopping;
    }

    fn hear(&mut self, event: DeskEvent) {
        match event {
            DeskEvent::Skipped { message } => self.say(message),
            DeskEvent::PasswordNeeded { file, title } => {
                self.ask(Dialog::password(file, title));
            }
            DeskEvent::PasswordTried { file, is_right } => self.password_tried(file, is_right),
            DeskEvent::CanClose => {
                self.can_leave = true;
                self.tasks.push(Task::Leave);
            }
        }
    }

    /// The grid shows the files that are on the desk now.
    fn take_files(&mut self) {
        let shown: Vec<u32> = self.desk.shown().iter().map(|id| id.0).collect();
        let has_changed = self.keys.list() != shown;
        if has_changed {
            let was_empty = self.keys.is_empty();
            let is_on_file = |on: &Id| on.as_cell().is_some_and(|(grid, _)| grid.as_str() == FILES);
            self.calls_to = match &self.keyboard {
                Some(on) if was_empty => {
                    let has_brought = matches!(on.as_str(), "desk.choose" | "desk.stop-adding");
                    has_brought.then(|| FILES.into())
                }
                Some(on) if shown.is_empty() && is_on_file(on) => Some("desk.choose".into()),
                _ => None,
            };
            // The results are said in another way, and so is what has the keyboard.
            let is_same_stage = self.stage == self.desk.stage() && self.stage != Stage::Results;
            if shown.len() > self.keys.len() && is_same_stage && self.calls_to.is_none() {
                self.tasks.push(Task::Mention(self.desk.title().0));
            }
            self.keys = Keys::new(shown);
        }
        // It is about the last change of the list: after that the person may have chosen others.
        let to_select = if has_changed {
            self.desk.files_to_select()
        } else {
            &[]
        };
        let wanted: BTreeSet<u32> = if to_select.is_empty() {
            self.selected.iter().copied().collect()
        } else {
            to_select.iter().map(|id| id.0).collect()
        };
        let is_here = |key: &u32| self.keys.position(*key).is_some();
        let selected: BTreeSet<u32> = wanted.into_iter().filter(is_here).collect();
        if *self.selected != selected {
            if let Some(first) = self.keys.list().iter().find(|key| selected.contains(key)) {
                let first = Id::of_cell(&FILES.into(), *first);
                self.tasks.push(Task::Show(first));
            }
            self.selected = Rc::new(selected);
        }
    }

    /// Of the pages as they will be turned. An unknown one is upright.
    fn tallest(&self) -> f32 {
        let files = self.desk.shown().iter();
        let aspects = files.filter_map(|id| self.desk.file(*id)).map(|file| {
            let sheet = desk::sheet(&file, None);
            sheet.aspect()
        });
        aspects.reduce(f32::max).unwrap_or(1.25)
    }

    fn has_failed(&self) -> bool {
        let mut notes = self.desk.notes().into_iter();
        notes.any(|note| note.kind == AdviceKind::NotStarted)
    }

    /// A job that does not start leaves its reason near the button: who listens hears it.
    fn tell_failure(&mut self) {
        let notes = self.desk.notes().into_iter();
        let failure = notes
            .filter(|note| note.kind == AdviceKind::NotStarted)
            .map(|note| note.message)
            .next();
        if self.failure != failure {
            self.tasks.extend(failure.clone().map(Task::Say));
            self.failure = failure;
        }
    }

    /// That files are on their way, when it takes long.
    fn tell_adding(&mut self) {
        let is_adding = self.desk.is_adding_slow();
        if is_adding && !self.is_adding {
            let words = self.text("app.adding").to_owned();
            self.tasks.push(Task::Mention(words));
        }
        self.is_adding = is_adding;
    }

    fn forget_found(&mut self) {
        if self.found.take().is_some() {
            self.tasks.push(Task::Unmention);
        }
    }

    /// The tool that Enter would choose, and how many the search has found: who writes in it does
    /// not see them change.
    fn tell_found(&mut self) {
        if self.desk.search().trim().is_empty() {
            // That is not a search: all the tools are there.
            return self.forget_found();
        }
        let groups = self.desk.offered_tools();
        let tools: Vec<&str> = groups
            .iter()
            .flat_map(|group| group.tools.iter().map(|tool| tool.name))
            .collect();
        // That there are none is written, and is said from there.
        let found = tools.first().map(|first| {
            let count = counted(self.lang, "app.tools", tools.len());
            format!("{first}, {count}")
        });
        if self.found != found {
            let told = found.clone().map_or(Task::Unmention, Task::Mention);
            self.tasks.push(told);
            self.found = found;
        }
    }

    fn enter_stage(&mut self) {
        let before = std::mem::replace(&mut self.stage, self.desk.stage());
        if self.stage == Stage::Tools {
            let tool = match before {
                Stage::Options => self.last_tool,
                // Another tool: from the first one.
                _ => self.first_tool(),
            };
            self.calls_to = tool.map(|tool| format!("tool.{}", tool.as_str()).into());
        }
        // Every search is a new one.
        self.forget_found();
        self.is_back_from_job = before == Stage::Running && self.stage == Stage::Options;
        // Another password has to be asked for before it is seen.
        self.in_clear.clear();
        match self.stage {
            Stage::Results => {
                if let Some(summary) = self.desk.summary() {
                    let told = format!("{}. {}", summary.title(), summary.detail());
                    self.tasks.push(Task::Say(told));
                }
            }
            // A job that could not start says why.
            Stage::Options if self.is_back_from_job && !self.has_failed() => {
                let stopped = self.text("app.result.stopped").to_owned();
                self.tasks.push(Task::Say(stopped));
            }
            Stage::Tools | Stage::Options | Stage::Running => {}
        }
        // Not beside the results: they would go away before anybody has seen them.
        let is_free = matches!(self.desk.stage(), Stage::Tools | Stage::Options);
        if is_free && !self.waiting.is_empty() {
            let files = std::mem::take(&mut self.waiting);
            self.desk.add(files, None);
        }
    }

    /// A passing message, also for who listens.
    fn say(&mut self, message: String) {
        self.say_for(message, TOAST);
    }

    fn say_for(&mut self, message: String, time: Duration) {
        self.tasks.push(Task::Say(message.clone()));
        self.tasks.push(Task::Wait(time));
        self.toast = Some(message);
    }

    /// The first window does not answer, so this one has opened beside it.
    pub fn say_there_is_another(&mut self) {
        self.say(self.text("app.open.another").to_owned());
    }

    fn add(&mut self, files: Vec<PathBuf>, position: Option<usize>) {
        if files.is_empty() {
            return;
        }
        if self.desk.can_add_files() {
            self.desk.add(files, position);
        } else {
            self.waiting.extend(files);
            self.say(self.text("app.adding.later").to_owned());
        }
    }

    fn leave(&mut self) {
        self.is_leaving = true;
        self.desk.close();
    }

    fn selected_files(&self) -> BTreeSet<FileId> {
        self.selected.iter().map(|key| FileId(*key)).collect()
    }

    /// The keyboard goes there, when it is this that is called: see `calls_to`.
    fn if_called(&self, id: &str, node: Node) -> Node {
        if self
            .calls_to
            .as_ref()
            .is_some_and(|called| called.as_str() == id)
        {
            node.entrance()
        } else {
            node
        }
    }

    fn panel_width(&self) -> f32 {
        // Larger words need more room, as long as the desk keeps its own.
        let wanted = 320.0 * (1.0 + (self.room.text_scale - 1.0) * 0.45);
        wanted.min(self.room.size.width * 0.5).max(320.0)
    }

    fn pressed(&mut self, id: &str) {
        if let Some(rest) = id.strip_prefix("file.") {
            self.file_button_pressed(rest);
        } else if self.dialog.is_some() {
            self.dialog_pressed(id);
        } else if !self.editor_pressed(id)
            && !self.page_button_pressed(id)
            && !self.option_pressed(id)
        {
            self.panel_pressed(id);
        }
    }

    fn typed(&mut self, id: &str, text: &str) {
        if id == "search" {
            self.desk.search_for(text);
            self.tell_found();
        } else if let Some(key) = id.strip_prefix("option.") {
            self.desk.type_option(key, text);
        } else if id == "editor.page-number" {
            self.page_typed(text);
        } else if editor::property_of(id).is_some() {
            self.property_typed(id, text);
        }
    }

    fn submitted(&mut self, id: &str) {
        match id {
            "search" => self.choose_first_tool(),
            "dialog.password" => self.try_password(),
            "editor.page-number" => self.use_typed_page(false),
            _ if editor::property_of(id).is_some() => self.use_typed_number(false),
            _ => self.run(Command::Start),
        }
    }

    fn dropped(&mut self, paths: Vec<PathBuf>, position: Option<usize>) {
        self.is_dragged_over = false;
        self.add(paths, position);
    }

    fn escape(&mut self) {
        if self.dialog.is_some() {
            self.dialog_pressed("dialog.cancel");
        } else if self.toast.take().is_some() {
            // Only the message goes.
        } else if self.desk.stage() == Stage::Running {
            self.run(Command::Stop);
        } else if self.is_editing() {
            self.escape_editor();
        } else if !self.desk.search().is_empty() {
            self.desk.search_for("");
            self.forget_found();
        } else {
            self.desk.go_back();
        }
    }
}

impl App for Home {
    fn title(&self) -> String {
        if !self.is_editing() {
            return APP_NAME.to_owned();
        }
        // As the programs of Windows that write in a document.
        let mark = if self.desk.has_unsaved_edits() || self.is_writing_another_number() {
            "*"
        } else {
            ""
        };
        format!("{mark}{} - {APP_NAME}", self.desk.title().0)
    }

    fn view(&self) -> Node {
        if let Some(editor) = self.desk.editor() {
            let window = [self.editor_view(editor)].into_iter();
            return Node::layers(window.chain(self.dialog_view()).collect());
        }
        let line = Node::column(Vec::new())
            .on(Surface::Separator)
            .width(Length::Fixed(1.0))
            .height(Length::Fill);
        let window = Node::line(vec![self.desk_view(), line, self.panel_view()])
            .width(Length::Fill)
            .height(Length::Fill);
        let layers = [window].into_iter().chain(self.dialog_view());
        Node::layers(layers.collect())
    }

    fn cell(&self, grid: &Id, index: usize) -> Option<Node> {
        if grid.as_str() == PAGES {
            self.page_view(grid, index)
        } else if grid.as_str() == SHEETS {
            self.sheet_view(grid, index)
        } else {
            self.file_view(grid, index)
        }
    }

    fn in_sight(&mut self, grid: &Id, sight: &Sight) -> bool {
        if grid.as_str() == PAGES {
            return self.pages_in_sight(sight);
        }
        if grid.as_str() == SHEETS {
            return self.sheets_in_sight(sight);
        }
        let before = preview_pixels(self.pixels);
        self.pixels = sight.pixels;
        let seen = &self.keys.list()[sight.seen.clone()];
        let wanted: Vec<PreviewRequest> = seen.iter().map(|key| self.preview_of(*key)).collect();
        self.desk.want_previews(&wanted);
        before != preview_pixels(self.pixels)
    }

    fn keyboard_on(&mut self, id: Option<Id>) {
        self.keyboard = id;
    }

    fn first_focus(&self) -> Option<Id> {
        Some(if self.keys.is_empty() {
            "desk.choose".into()
        } else {
            FILES.into()
        })
    }

    fn fit(&mut self, room: Room) {
        self.room = room;
    }

    fn fit_board(&mut self, place: Rect, scale: f32) -> bool {
        self.fit_editor(place, scale)
    }

    fn board(&self) -> Option<Seen> {
        self.seen()
    }

    fn take_news(&mut self) -> News {
        let news = std::mem::take(&mut self.owes);
        // Without a board there is nothing else to show than all of it.
        if self.is_editing() { news } else { News::All }
    }

    fn board_key(&mut self, key: Key, held: Held) -> bool {
        self.awaits_pages = false;
        self.calls_to = None;
        let is_used = self.key_on_board(key, held);
        self.look();
        is_used
    }

    fn board_digit(&mut self, character: char, digit: u8, held: Held) -> bool {
        self.awaits_pages = false;
        self.calls_to = None;
        let is_used = self.digit_on_board(character, digit, held);
        self.look();
        is_used
    }

    fn editor(&self) -> Option<&Editor> {
        self.desk.editor()
    }

    fn input_has_finished(&mut self) {
        self.desk.edit(Editor::input_method_finished);
        self.look();
    }

    fn board_cursor(&self, at: Point) -> Cursor {
        self.cursor_on_board(at)
    }

    fn take_tasks(&mut self) -> Vec<Task> {
        std::mem::take(&mut self.tasks)
    }

    fn pump(&mut self) -> bool {
        self.desk.pump();
        // The pictures of the pages come one by one.
        self.look_after(true)
    }

    fn handle(&mut self, event: Event) {
        let is_passing = match &event {
            Event::Board(hand) => hand.is_passing(),
            Event::Typed(_) | Event::Traced(_) => true,
            _ => false,
        };
        self.awaits_pages &= matches!(event, Event::CameToFront | Event::TimeIsUp);
        self.calls_to = None;
        if is_an_act(&event) {
            self.use_typed_number(true);
        }
        match event {
            Event::Pressed(id) => self.pressed(id.as_str()),
            ref toggled if Home::is_of_signature(toggled) => self.sign_pressed("dialog.remember"),
            Event::Pen(_, pen) => self.pen(pen),
            Event::Toggled(id) => {
                if !self.property_chosen(id.as_str()) {
                    self.option_toggled(id.as_str());
                }
            }
            Event::Selected(id) => {
                if !self.property_chosen(id.as_str()) {
                    self.option_selected(id.as_str());
                }
            }
            Event::Left(id) if id.as_str() == "editor.page-number" => self.use_typed_page(true),
            Event::Left(_) => self.use_typed_number(true),
            Event::Board(hand) => self.hand(hand),
            Event::Traced(places) => self.traced(&places),
            Event::Reached(id) => self.reached(&id),
            Event::ColorChosen(color) => self.color_chosen(color),
            Event::Edited(id, text) => self.typed(id.as_str(), &text),
            Event::PasswordEdited(id, secret) => self.password_typed(id.as_str(), secret),
            Event::Submitted(id) => self.submitted(id.as_str()),
            Event::Stepped(id, is_more) => self.stepped(id.as_str(), is_more),
            Event::Picked(..) => {}
            Event::Chosen(grid, keys) if grid.as_str() == PAGES => self.pages_chosen(keys),
            Event::Chosen(grid, keys) if grid.as_str() == SHEETS => self.sheet_chosen(&keys),
            Event::Chosen(_, keys) => self.selected = Rc::new(keys),
            Event::Swept(grid, sweep) if grid.as_str() == PAGES => self.pages_swept(sweep),
            Event::Swept(grid, _) if grid.as_str() == SHEETS => {}
            Event::Swept(_, Sweep::Goes(keys) | Sweep::GivenUp(keys)) => {
                self.selected = Rc::new(keys);
            }
            Event::Swept(_, Sweep::Ends) => {}
            Event::Opened(id) => self.opened(&id),
            Event::Moved(grid, moved) if grid.as_str() == PAGES => self.pages_moved(&moved),
            Event::Moved(_, moved) => {
                let ids = moved.keys.into_iter().map(FileId).collect();
                self.desk.move_to(&ids, moved.to);
            }
            Event::Slid(_, width) => self.set_page_width(f64::from(width)),
            Event::Zoomed(_, steps) => self.zoom_by_wheel(steps),
            Event::MenuAsked(id, place) => self.context_menu(id, place),
            Event::MenuPicked(number) => self.menu_picked(number),
            Event::Pressing(shortcut) if shortcut.key == ShortcutKey::Escape => self.escape(),
            Event::Pressing(shortcut) => {
                if let Some(by) = self.shift_of(shortcut) {
                    self.shift_pages(by);
                } else if let Some(command) = self.command_of(shortcut) {
                    self.run(command);
                } else if let Some(key) = self.key_for_editor(shortcut) {
                    self.key_on_board(key, shortcut.held);
                }
            }
            Event::Dropped(paths, position) => self.dropped(paths, position),
            Event::DroppedAt(paths, at) => self.dropped_on_board(paths, at),
            Event::Typed(typed) => self.typed_on_board(typed),
            Event::TextSelected(part) => self.select_text(part),
            Event::StillReading => {
                let words = self.desk.editor().and_then(Editor::loading_text);
                // An image can still be on its way to the editor.
                let words = words.unwrap_or_else(|| self.text("app.editor.loading").to_owned());
                self.tasks.push(Task::Say(words));
            }
            Event::Copied { cuts, is_done } => self.copied(cuts, is_done),
            Event::Pasted(pasted) => self.pasted(pasted),
            Event::FilesChosen(paths) if self.is_editing() => self.images_chosen(paths),
            Event::FilesChosen(paths) => {
                // Among the pages: after those selected.
                let place = self.desk.insert_position(&self.selected_pages());
                self.add(paths, place);
            }
            Event::Handed(paths) => self.add(paths, None),
            Event::FolderChosen(folder) => self.desk.set_destination(Some(folder)),
            Event::CouldNotOpen => self.say(self.text("app.open.failed").to_owned()),
            Event::CouldNotShow => self.say(self.text("app.reveal.failed").to_owned()),
            Event::ShownOnly(count) => {
                let count = number(self.lang, count);
                self.say(self.format("app.reveal.first", &[&count]));
            }
            Event::TimeIsUp => self.toast = None,
            Event::CameToFront => self.desk.look_again(),
        }
        self.look_after(is_passing);
    }

    fn takes_files(&self) -> bool {
        !self.is_leaving
    }

    fn takes(&self, shortcut: Shortcut) -> bool {
        if shortcut.key == ShortcutKey::Escape {
            return true;
        }
        // Under a dialog nothing answers.
        self.dialog.is_none()
            && (self.shift_of(shortcut).is_some()
                || self.command_of(shortcut).is_some()
                || self.key_for_editor(shortcut).is_some())
    }

    fn could_drop(&self, paths: &[PathBuf]) -> Option<DropKind> {
        let is_possible = self.dialog.is_none() && self.desk.could_drop(paths);
        is_possible.then(|| {
            let is_ordered = self.desk.can_order_files() && !self.keys.is_empty();
            if is_ordered || self.arranges() {
                DropKind::Between
            } else {
                DropKind::Anywhere
            }
        })
    }

    fn dragged_over(&mut self, is_over: bool) {
        self.is_dragged_over = is_over;
        if !is_over {
            self.held_over_board(&[], None);
        }
    }

    fn dragged_to(&mut self, files: &[PathBuf], at: Option<Point>) -> bool {
        self.held_over_board(files, at)
    }

    fn progress(&self) -> Option<f64> {
        (self.desk.stage() == Stage::Running).then(|| self.desk.progress())
    }

    fn close(&mut self) -> bool {
        self.use_typed_number(true);
        if self.has_half_a_signature() && !self.desk.has_unsaved_edits() {
            // As with every dialog of Windows, the window under it does not close: what was drawn is in no
            // file, and nobody would ask about it. The dialog says so.
            self.asks_to_sign();
            self.look();
        } else if self.desk.must_ask_to_close() {
            self.ask(Dialog::Stop);
        } else {
            self.leave();
            self.look();
        }
        // It is in the tasks as soon as it can.
        false
    }

    fn ending(&mut self) -> Ending {
        self.use_typed_number(true);
        if self.desk.has_unsaved_edits() {
            // As when the person closes the window: the desk asks.
            self.leave();
            self.look();
            if let Some(question) = self.desk.leave_question() {
                return Ending::Busy(question.title);
            }
        }
        if !self.desk.must_ask_to_close() {
            return Ending::CanEnd;
        }
        self.ask(Dialog::Stop);
        Ending::Busy(self.text("app.close.reason").to_owned())
    }

    fn stop_now(&mut self) -> bool {
        if !self.can_leave {
            self.leave();
            // Nobody can answer any more.
            self.desk.answer_leaving(LeaveAnswer::Discard);
            self.desk.pump();
            self.look();
        }
        if self.can_leave {
            Home::flush(&self.preferences);
        }
        self.can_leave
    }
}

/// Whether the person has gone on to something else. What was being written in a field, with the
/// keyboard still there, counts before it: or it would be seen and not saved. Escape gives it up.
fn is_an_act(event: &Event) -> bool {
    match event {
        Event::Pressing(shortcut) => shortcut.key != ShortcutKey::Escape,
        Event::Board(hand) => !hand.is_passing(),
        Event::Pressed(_)
        | Event::Toggled(_)
        | Event::Selected(_)
        | Event::Chosen(..)
        | Event::Opened(_)
        | Event::MenuAsked(..)
        | Event::MenuPicked(_)
        | Event::Dropped(..)
        | Event::DroppedAt(..)
        | Event::Pasted(_)
        | Event::Handed(_) => true,
        _ => false,
    }
}

/// The menu opens where the button is.
fn under(id: &'static str) -> MenuPlace {
    under_any(id)
}

fn under_any(id: &str) -> MenuPlace {
    MenuPlace::At(id.into())
}
