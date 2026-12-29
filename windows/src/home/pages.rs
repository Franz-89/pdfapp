//! The pages one by one, in the place of the documents: those of a document being put together,
//! or those of the only document, to choose some.
//!
//! What they are is in [`pdfapp_desk::Desk`]. Here they get the keys of a grid, which are the
//! numbers of their [`PageId`]s: a page that moves is still the same for the keyboard and for
//! assistive programs.

use std::collections::BTreeSet;
use std::rc::Rc;

use pdfapp_desk::{
    Changes, PageChooser, PageCommand, PageId, PageLayout, PageSet, PageTile, PageView,
    PreviewRequest, Stage, counted, preview_pixels,
};

use super::Home;
use super::commands::Command;
use super::desk::paper;
use crate::ui::{
    Align, ButtonKind, Dragging, Grid, Icon, Id, Keys, Length, Mood, Moved, Node, Page, Picture,
    Shared, Sheets, ShortcutKey, Sight, Slider, Slot, Surface, Sweep, Task, TextStyle,
};

/// The grid with the pages.
pub const PAGES: &str = "desk.pages";
/// Before the number of the page after a cut.
const CUT: &str = "page.cut.";
/// Before the name of a button of the panel.
const ACTION: &str = "pages.do.";

/// How much larger or smaller at each press of a key, and at each step of the wheel.
const BY_KEY: f64 = 1.25;
const BY_WHEEL: f64 = 1.1;

/// The buttons of the panel: those that go in pairs, and those with a line for each.
const PAIRED: usize = 4;
const ACTIONS: [(&str, Command, Icon); 6] = [
    ("rotate-left", Command::RotateLeft, Icon::TurnLeft),
    ("rotate-right", Command::RotateRight, Icon::TurnRight),
    ("duplicate", Command::Duplicate, Icon::Copy),
    ("delete", Command::DeletePages, Icon::Bin),
    ("insert", Command::InsertPages, Icon::Add),
    ("reset", Command::ResetPages, Icon::Reset),
];

/// What the grid of the pages shows now.
#[derive(Default)]
pub struct Pages {
    set: Option<PageSet>,
    tiles: Vec<PageTile>,
    keys: Rc<Keys>,
    selected: Rc<BTreeSet<u32>>,
    /// Height for width of the tallest one.
    tallest: Option<f64>,
    sight: Sight,
    /// Files are being opened, to take their pages.
    is_inserting: bool,
}

impl Pages {
    fn place_of(&self, id: &Id) -> Option<usize> {
        let (grid, key) = id.as_cell()?;
        (grid.as_str() == PAGES)
            .then(|| self.keys.position(key))
            .flatten()
    }

    /// Where those selected are.
    fn places(&self) -> Vec<usize> {
        let keys = self.selected.iter();
        let mut places: Vec<usize> = keys.filter_map(|key| self.keys.position(*key)).collect();
        places.sort_unstable();
        places
    }

    fn request(&self, tile: PageTile) -> PreviewRequest {
        PreviewRequest {
            file: tile.file,
            page: tile.page,
            pixels: preview_pixels(self.sight.pixels),
        }
    }
}

impl Home {
    // What the grid shows.

    /// The pages of a document are being moved, turned, taken away.
    pub(super) fn arranges(&self) -> bool {
        self.desk.stage() == Stage::Options && self.desk.page_editor().is_some()
    }

    pub(super) fn selected_pages(&self) -> BTreeSet<PageId> {
        self.pages.selected.iter().map(|key| PageId(*key)).collect()
    }

    pub(super) fn has_selected_pages(&self) -> bool {
        !self.pages.selected.is_empty()
    }

    /// After every change on the desk.
    pub(super) fn take_pages(&mut self, changes: Changes) {
        let on_pages =
            Changes::PAGES | Changes::FILES | Changes::DETAILS | Changes::OPTIONS | Changes::STAGE;
        if !changes.intersects(on_pages) {
            return;
        }
        let tiles = self.desk.page_tiles();
        let set = self.desk.page_set();
        if set.is_some() && set != self.pages.set {
            // The keys start again with another document: they are of other pages.
            self.pages.set = set;
            self.tasks.push(Task::StartAgain(PAGES.into()));
            if std::mem::take(&mut self.awaits_pages) && self.arranges() {
                self.tasks.push(Task::Enter);
            }
        }
        let before = self.pages.places();
        let list: Vec<u32> = tiles.iter().map(|tile| tile.id.0).collect();
        if self.pages.keys.list() != list {
            self.pages.keys = Keys::new(list);
        }
        self.pages.tallest = self.desk.tallest_page();

        self.pages.tiles = tiles;
        self.follow_the_selection();

        let places = self.pages.places();
        // A range that is being typed does not move the view.
        let has_moved = self.desk.page_chooser().is_none() && places != before;
        let to_show = places.first().copied().filter(|_| has_moved);
        if let Some(key) = to_show.and_then(|place| self.pages.keys.at(place)) {
            let id = Id::of_cell(&PAGES.into(), key);
            self.tasks.push(Task::Show(id));
        }
        self.tell_inserted();
    }

    fn follow_the_selection(&mut self) {
        let selected = self.desk.pages_to_select().into_iter();
        let selected: BTreeSet<u32> = selected.map(|page| page.0).collect();
        if *self.pages.selected != selected {
            self.pages.selected = Rc::new(selected);
        }
    }

    /// Says that the pages of other files are here: it may take some time, and nothing else says
    /// it to who listens.
    fn tell_inserted(&mut self) {
        let is_inserting = self.desk.is_inserting();
        let was_inserting = std::mem::replace(&mut self.pages.is_inserting, is_inserting);
        let editor = self.desk.page_editor().filter(|_| was_inserting);
        let is_new = |name: &&str| *name == "app.pages.insert";
        if let Some(editor) = editor.filter(|_| !is_inserting)
            && editor.undo_name().as_ref().is_some_and(is_new)
        {
            let count = counted(self.lang, "app.pages", editor.touched().len());
            let what = self.text("app.pages.insert").trim_end_matches('…');
            self.tasks.push(Task::Say(format!("{what}, {count}")));
        }
    }

    pub(super) fn pages_view(&self) -> Node {
        if self.pages.keys.is_empty() {
            let none = self.text("app.pages.none");
            let none = Node::text("pages.none", none, TextStyle::Body).secondary();
            return Node::column(vec![none.text_align(Align::Center)])
                .align(Align::Center, Align::Center)
                .width(Length::Fill)
                .height(Length::Fill);
        }
        let chooser = self.desk.page_chooser();
        let splits = chooser.is_some_and(PageChooser::is_splitting);
        let grid = Grid {
            keys: Rc::clone(&self.pages.keys),
            selected: Rc::clone(&self.pages.selected),
            sheets: Sheets::Pages {
                width: self.desk.page_width(),
                tallest: self.pages.tallest,
                has_details: self.has_details(),
            },
            dragging: match chooser {
                None if self.arranges() => Dragging::MovesOrCopies,
                Some(chooser) if chooser.is_open() => Dragging::Selects,
                _ => Dragging::Nothing,
            },
            // The pages of each file are seen, and not which are selected: an arrow would change
            // them in secret.
            plain_selects: !splits,
        };
        let grid = Node::grid(PAGES, self.text("app.group.pages"), grid);
        // After a job the keyboard goes back to the button that started it.
        if chooser.is_none() && !(self.is_back_from_job && self.desk.can_run()) {
            grid.entrance()
        } else {
            grid
        }
    }

    /// Where they come from, or in which file they go: of all the pages or of none, so that every
    /// row is as high as the others.
    fn has_details(&self) -> bool {
        self.desk
            .page_chooser()
            .is_none_or(PageChooser::is_splitting)
    }

    pub(super) fn page_view(&self, grid: &Id, index: usize) -> Option<Node> {
        let view = self.desk.page(index)?;
        let id = Id::of_cell(grid, view.tile.id.0);
        let picture = self.desk.preview(self.pages.request(view.tile));
        let symbol = view.has_no_preview.then_some(Icon::Question);
        let page = Page {
            sheet: paper(view.size, picture.map(Shared), view.angle, symbol),
            number: view.number.to_string(),
            tint: view.tint.filter(|_| view.detail.is_some()),
            detail: view.detail.clone(),
            has_details: self.has_details(),
            is_selected: self.pages.selected.contains(&view.tile.id.0),
            hides_selection: self
                .desk
                .page_chooser()
                .is_some_and(PageChooser::is_splitting),
            is_left_out: view.is_left_out,
        };
        let cut = self.cut_view(&view);
        let node = Node::page(id, view.label.clone(), page, cut.into_iter().collect());
        Some(if view.has_no_preview {
            node.tip(view.label)
        } else {
            node
        })
    }

    fn cut_view(&self, view: &PageView) -> Option<(Slot, Node)> {
        let cut = view.cut?;
        let name = self.text(if cut.is_made {
            "app.pages.join"
        } else {
            "app.pages.cut"
        });
        let cut = Node::cut(format!("{CUT}{}", view.tile.page), name, cut.is_made)
            .tip(self.with_keys(name, Command::CutPages))
            .keys(self.keys_of(Command::CutPages))
            .enabled(cut.can_change);
        Some((Slot::Before, cut))
    }

    /// The pictures of what can be seen, and then of what comes next. Returns whether they are of
    /// another size than those drawn until now.
    pub(super) fn pages_in_sight(&mut self, sight: &Sight) -> bool {
        let before = preview_pixels(self.pages.sight.pixels);
        self.pages.sight = sight.clone();
        let (seen, near) = (&sight.seen, &sight.near);
        let after = seen.end..near.end.max(seen.end);
        let above = near.start.min(seen.start)..seen.start;
        let wanted = seen.clone().chain(after).chain(above.rev());
        let tiles = wanted.filter_map(|index| self.pages.tiles.get(index));
        let wanted: Vec<PreviewRequest> = tiles.map(|tile| self.pages.request(*tile)).collect();
        self.desk.want_previews(&wanted);
        before != preview_pixels(sight.pixels)
    }

    // Around the grid.

    /// Under the pages: how many there are and are selected, and how large they are.
    pub(super) fn pages_bar(&self) -> Node {
        let line = Node::column(Vec::new())
            .on(Surface::Separator)
            .width(Length::Fill)
            .height(Length::Fixed(1.0));
        let chooser = self.desk.page_chooser();
        let count = self.pages.keys.len();
        let selected = self.pages.selected.len();
        // When nothing is chosen page by page, all of them are in some file.
        let is_closed = chooser.is_some_and(|chooser| !chooser.is_open());
        let words = if selected == 0 || is_closed {
            counted(self.lang, "app.pages", count)
        } else {
            let key = if selected == 1 {
                "app.pages.chosen.one"
            } else {
                "app.pages.chosen.many"
            };
            let number = |number| pdfapp_desk::number(self.lang, number);
            self.format(key, &[&number(selected), &number(count)])
        };
        let mut all = words.clone();
        let file = chooser.and_then(|chooser| self.desk.file(chooser.file()));
        let can_remove = file.is_some() && self.desk.can_edit_files();
        if let Some(file) = file {
            // The numbers first: where there is little room the name is cut.
            all = format!("{words} · {}", file.name);
        }
        let desk = self.room.size.width - self.panel_width();
        // With large texts not even the numbers have a line of their own.
        let is_tight = desk < 300.0 * self.room.text_scale;
        // Where there is little room the numbers count more than the slider.
        let is_narrow = desk < 480.0 * self.room.text_scale;
        let (size, pages) = if is_narrow {
            (90.0, 0.0)
        } else {
            (130.0, 42.0)
        };
        let button = if can_remove {
            20.0 * self.room.text_scale + 18.0
        } else {
            0.0
        };
        let room = desk - 48.0 - size - pages - button;
        let mut children = vec![
            if is_tight {
                Node::text("pages.count", all.clone(), TextStyle::Caption).written(words)
            } else {
                Node::text("pages.count", all.clone(), TextStyle::Caption).one_line()
            }
            .secondary()
            .max_width(room.max(60.0))
            .tip(all),
        ];
        if can_remove {
            // The only document has no place of its own from which to remove it.
            let name = self.text("app.pages.remove-file");
            children.push(Node::symbol("pages.remove-file", name, Icon::Close));
        }
        let widths = PageLayout::WIDTHS;
        let slider = Slider {
            value: self.desk.page_width() as f32,
            least: *widths.start() as f32,
            most: *widths.end() as f32,
        };
        let page = |side| Node::picture(Picture::Icon(Icon::Page, Mood::Quiet), side, side);
        let name = self.text("app.pages.zoom");
        children.push(Node::space(0.0, 0.0).width(Length::Fill));
        children.extend((!is_narrow).then(|| page(12.0)));
        let slider = Node::slider("pages.size", name, slider).tip(name);
        children.push(slider.width(Length::Fixed(size)));
        children.extend((!is_narrow).then(|| page(18.0)));
        let bar = Node::line(children)
            .spacing(6.0)
            .align(Align::Start, Align::Center)
            .padding([20.0, 4.0, 16.0, 4.0])
            .width(Length::Fill);
        Node::column(vec![line, bar]).width(Length::Fill)
    }

    /// In the panel, in the place of the option with the list of the pages.
    pub(super) fn page_actions(&self) -> Node {
        let hint = self.text("app.pages.hint");
        // Who hears it does not drag.
        let spoken = self.text("app.pages.hint.keys");
        let hint = Node::text("pages.hint", spoken, TextStyle::Caption)
            .written(hint)
            .secondary();
        let mut rows = vec![hint.width(Length::Fill), Node::space(0.0, 4.0)];
        let buttons = ACTIONS.map(|(id, command, icon)| {
            let name = self.text(command.name_key());
            Node::button(format!("{ACTION}{id}"), name, ButtonKind::Secondary)
                .icon(icon)
                .tip(self.with_keys(name, command))
                .keys(self.keys_of(command))
                .width(Length::Fill)
                .enabled(self.can(command))
        });
        let (paired, others) = buttons.split_at(PAIRED);
        rows.push(Node::pairs(paired.to_vec()).spacing(8.0));
        rows.extend(others.iter().cloned());
        Node::column(rows).spacing(8.0).width(Length::Fill)
    }

    // What the person does.

    /// Whether a button was one of the pages.
    pub(super) fn page_button_pressed(&mut self, id: &str) -> bool {
        if let Some(page) = id.strip_prefix(CUT) {
            if let Ok(page) = page.parse() {
                self.toggle_cut(page);
            }
        } else if let Some(name) = id.strip_prefix(ACTION) {
            let found = ACTIONS.into_iter().find(|(id, ..)| *id == name);
            if let Some((_, command, _)) = found {
                self.run(command);
            }
        } else if id == "pages.remove-file" {
            let files = self.desk.shown().iter().copied().collect();
            self.desk.remove(&files);
        } else {
            return false;
        }
        true
    }

    /// For the tools that take a range, what is selected is the option.
    pub(super) fn pages_chosen(&mut self, keys: BTreeSet<u32>) {
        if self.desk.page_chooser().is_some() {
            // What cannot be chosen now stays as it was.
            self.desk.choose_pages(|pages| pages.choose(&keys));
        } else {
            self.desk
                .select_pages(keys.into_iter().map(PageId).collect());
        }
        self.follow_the_selection();
    }

    pub(super) fn pages_swept(&mut self, sweep: Sweep) {
        let chooses = self.desk.page_chooser().is_some();
        match sweep {
            Sweep::Goes(keys) if chooses => self.desk.sweep_pages(|pages| pages.choose(&keys)),
            Sweep::GivenUp(_) if chooses => self.desk.give_up_sweep(),
            Sweep::Goes(keys) | Sweep::GivenUp(keys) => return self.pages_chosen(keys),
            Sweep::Ends => self.desk.end_sweep(),
        }
        self.follow_the_selection();
    }

    pub(super) fn select_all_pages(&mut self) {
        let all = self.pages.keys.list().iter().copied().collect();
        self.pages_chosen(all);
    }

    pub(super) fn pages_moved(&mut self, moved: &Moved) {
        let ids: BTreeSet<PageId> = moved.keys.iter().map(|key| PageId(*key)).collect();
        if !self.arranges() {
            return;
        }
        let told = if moved.is_copy {
            let to = Some(moved.to);
            self.desk.edit_pages(|editor| editor.duplicate(&ids, to));
            let count = counted(self.lang, "app.pages", ids.len());
            Some(format!("{}, {count}", self.text("app.pages.duplicate")))
        } else {
            self.desk.move_pages(&ids, moved.to)
        };
        self.tasks.extend(told.map(Task::Say));
    }

    pub(super) fn do_with_pages(&mut self, command: PageCommand) {
        let told = self.desk.do_with_pages(command, &self.selected_pages());
        self.tasks.extend(told.map(Task::Say));
    }

    /// How many places later the pages go with the keys that move them, or earlier when it is
    /// negative.
    pub(super) fn step_of(&self, key: ShortcutKey) -> Option<isize> {
        let row = self.pages.sight.columns.max(1) as isize;
        let screen = row * self.pages.sight.rows.max(1) as isize;
        let count = self.pages.keys.len() as isize;
        Some(match key {
            ShortcutKey::Left => -1,
            ShortcutKey::Right => 1,
            ShortcutKey::Up => -row,
            ShortcutKey::Down => row,
            ShortcutKey::PageUp => -screen,
            ShortcutKey::PageDown => screen,
            ShortcutKey::Home => -count,
            ShortcutKey::End => count,
            _ => return None,
        })
    }

    pub(super) fn shift_pages(&mut self, by: isize) {
        let told = self.desk.shift_pages(&self.selected_pages(), by);
        self.tasks.extend(told.map(Task::Say));
    }

    /// The page with the keyboard, when the document can be cut.
    pub(super) fn page_to_cut(&self) -> Option<u32> {
        let place = self.pages.place_of(self.keyboard.as_ref()?);
        let place = place.filter(|_| self.desk.can_cut())?;
        self.pages.tiles.get(place).map(|tile| tile.page)
    }

    /// Cuts the document before a page, or joins it again there.
    pub(super) fn toggle_cut(&mut self, page: u32) {
        let is_made = |home: &Home| home.desk.page(page as usize)?.cut.map(|cut| cut.is_made);
        let before = is_made(self);
        let told = self.desk.toggle_cut(page);
        let now = is_made(self);
        // What was done, and in which file the page is now. Where nothing can be cut, only that.
        let told = told.map(|told| match now {
            _ if now == before => told,
            Some(true) => self.format("app.announce.cut", &[&told]),
            _ => self.format("app.announce.join", &[&told]),
        });
        self.tasks.extend(told.map(Task::Say));
    }

    /// Some steps larger, or smaller when it is negative.
    pub(super) fn zoom_by_key(&mut self, steps: i32) {
        self.set_page_width(f64::from(self.desk.page_width()) * BY_KEY.powi(steps));
    }

    pub(super) fn zoom_by_wheel(&mut self, steps: f32) {
        let width = f64::from(self.desk.page_width());
        let wanted = width * BY_WHEEL.powf(f64::from(steps));
        // A touchpad sends so little at a time that it could stay where it is.
        let least = if steps > 0.0 {
            width + 1.0
        } else {
            width - 1.0
        };
        let is_enough = (wanted - width).abs() >= 1.0;
        self.set_page_width(if is_enough { wanted } else { least });
    }

    pub(super) fn set_page_width(&mut self, width: f64) {
        let widths = PageLayout::WIDTHS;
        let width = (width.round() as u32).clamp(*widths.start(), *widths.end());
        self.desk.set_page_width(width);
    }
}
