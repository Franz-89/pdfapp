//! The document being edited, with the mouse and with the keyboard.

use pdfapp_desk::editor::{self, Command as Edit, Fit, Tool};
use pdfapp_page::{Content as Added, ObjectId, PageKey, ShapeKind};

use super::bench::{CTRL, NONE, SHIFT, Window, place};
use super::pages::text;
use super::*;
use crate::home::editor::BOARD;
use crate::ui::{Change, Hand, Pasted, Pen, Point, Typed};

/// The document "a.pdf" being edited, in a window this wide.
fn editing(width: f32) -> Window {
    let mut window = Window::sized(&["a.pdf"], size(width, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    assert!(window.has(BOARD));
    window
}

impl Window {
    fn editor(&self) -> &editor::Editor {
        self.home.desk.editor().expect("a document is being edited")
    }

    /// The keyboard is on the pages, and gets this.
    fn on_board(&mut self, key: editor::Key, held: Held) -> bool {
        assert_eq!(self.view.focus(), Some(&BOARD.into()));
        let is_used = self.home.board_key(key, held);
        self.settle();
        is_used
    }

    /// From one point of the first page to another.
    fn drag_on_page(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (from, to) = (
            self.home.on_page(from.0, from.1),
            self.home.on_page(to.0, to.1),
        );
        self.drag(from, to);
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.view.pointer_down(from, NONE);
        self.settle();
        let middle = point((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
        for at in [middle, to] {
            self.view.pointer_moved(at, NONE);
            self.settle();
        }
        self.view.pointer_up(to, NONE);
        self.settle();
    }

    fn click_page_at(&mut self, x: f64, y: f64) {
        let at = self.home.on_page(x, y);
        self.click(at, false);
    }

    /// A rectangle on the first page, which is left selected.
    fn add_rectangle(&mut self) -> ObjectId {
        self.choose_shape("Rectangle");
        self.drag_on_page((100.0, 100.0), (200.0, 150.0));
        let &[only] = self.editor().selected() else {
            panic!("the new one is selected");
        };
        only
    }

    fn choose_shape(&mut self, name: &str) {
        self.press("editor.shapes");
        self.pick(name);
    }

    fn pick(&mut self, name: &str) {
        let menu = self.menu();
        let line = menu.iter().find(|(_, line, _)| line == name);
        let (number, _, is_enabled) = line.unwrap_or_else(|| panic!("no {name}: {menu:?}"));
        assert!(is_enabled, "{name}");
        self.does(Event::MenuPicked(*number));
    }

    /// In points of the page: left, top, width, height.
    fn box_of(&self, id: ObjectId) -> [i32; 4] {
        let placement = self.editor().object(id).expect("it is there").placement;
        let (center, size) = (placement.center, placement.size);
        [
            center.x - size.width / 2.0,
            center.y - size.height / 2.0,
            size.width,
            size.height,
        ]
        .map(|value| value.round() as i32)
    }

    fn objects(&self) -> Vec<&Element> {
        let elements = self.view.items().iter().filter_map(|item| item.element());
        elements
            .filter(|element| matches!(element.content(), Content::Object { .. }))
            .collect()
    }

    fn write(&mut self, id: &str, text: &str) {
        self.view.set_focus(&id.into());
        self.does(Event::Edited(id.into(), text.to_owned()));
    }
}

#[test]
fn the_document_takes_the_whole_window_and_the_pages_the_keyboard() {
    let mut window = Window::new(&["a.pdf"]);
    window.view.set_focus(&"tool.edit".into());
    window.key(Key::Enter);
    assert_eq!(window.view.focus(), Some(&BOARD.into()));
    assert_eq!(window.name(BOARD), "a.pdf");
    assert!(!window.has("search") && !window.has(FILES));
    assert_eq!(window.home.title(), format!("a.pdf - {APP_NAME}"));
    // The pages in sight are there for who listens, also the empty ones.
    assert_eq!(window.name("editor.page.1"), "Page 1 of 3");
    let place = window.view.board_place().unwrap();
    let screen = window.editor().view().screen();
    assert_eq!(
        (screen.width, screen.height),
        (place.width.into(), place.height.into())
    );
    window.press("back");
    assert!(window.has("search") && window.has(FILES));
    assert_eq!(window.home.title(), APP_NAME);
}

#[test]
fn a_shape_is_drawn_moved_and_changed_with_the_mouse() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    assert_eq!(window.box_of(id), [100, 100, 100, 50]);
    assert_eq!(window.editor().tool(), Tool::Select, "and back to select");
    let object = window.editor().object(id).unwrap();
    assert!(matches!(&object.content, Added::Shape(shape) if shape.kind == ShapeKind::Rectangle));
    assert_eq!(
        window.home.title(),
        format!("*a.pdf - {APP_NAME}"),
        "it is in no file"
    );

    // On its side: with no fill there is nothing inside to take.
    window.drag_on_page((130.0, 100.0), (230.0, 300.0));
    let moved = window.box_of(id);
    // What it is near draws it a little.
    let is_near = |value: i32, wanted: i32| (value - wanted).abs() <= 5;
    assert!(
        is_near(moved[0], 200) && is_near(moved[1], 300),
        "{moved:?}"
    );
    assert_eq!(moved[2..], [100, 50]);
    // From a corner.
    let corner = (f64::from(moved[0] + 100), f64::from(moved[1] + 50));
    window.drag_on_page(corner, (corner.0 + 40.0, corner.1 + 40.0));
    let larger = window.box_of(id);
    assert!(
        is_near(larger[2], 140) && is_near(larger[3], 90),
        "{larger:?}"
    );
    window.press("desk.undo");
    assert_eq!(window.box_of(id), moved);

    window.drag_on_page((400.0, 600.0), (420.0, 620.0));
    assert!(window.editor().selected().is_empty());
}

#[test]
fn while_something_is_dragged_only_the_pages_are_asked_for() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let from = window.home.on_page(130.0, 100.0);
    window.view.pointer_down(from, NONE);
    window.settle();
    window
        .view
        .pointer_moved(point(from.x + 40.0, from.y + 10.0), NONE);
    let events = window.view.take_events();
    assert!(matches!(events[..], [Event::Traced(_)]));
    for event in events {
        window.home.handle(event);
    }
    assert!(App::has_only_board_news(&mut window.home));
    window.view.take_damage();
    window.view.take_redraw();
    window.view.see(window.home.board());
    assert!(!window.view.take_redraw());
    let damage = window.view.take_damage();
    let board = window.view.board_place().unwrap();
    let area = |place: &Rect| place.width * place.height;
    let all: f32 = damage.iter().map(area).sum();
    assert!(all > 0.0 && all < area(&board) / 2.0, "{damage:?}");

    // Escape puts it back, and the button that goes up later says nothing.
    assert!(window.view.pointer_cancelled());
    window.settle();
    assert!(!window.editor().is_dragging());
    window.view.pointer_up(from, NONE);
    assert!(window.view.take_events().is_empty());
}

#[test]
fn a_click_again_and_again_is_counted_and_a_far_one_starts_again() {
    let mut window = editing(1000.0);
    let at = window.home.on_page(300.0, 300.0);
    let mut clicks = Vec::new();
    let mut count = |window: &mut Window| {
        for event in window.view.take_events() {
            if let Event::Board(Hand::Press(pointer)) = &event {
                clicks.push(pointer.clicks);
            }
            window.home.handle(event);
        }
        window.view.pointer_up(at, NONE);
        window.settle();
    };
    window.view.pointer_down(at, NONE);
    count(&mut window);
    window.view.pointer_twice(at, NONE);
    count(&mut window);
    window.view.pointer_again(point(at.x + 1.0, at.y), NONE);
    count(&mut window);
    window.view.pointer_again(point(at.x + 15.0, at.y), NONE);
    count(&mut window);
    window.view.pointer_down(point(at.x + 15.0, at.y), NONE);
    count(&mut window);
    assert_eq!(clicks, [1, 2, 3, 1, 1]);
}

#[test]
fn an_impatient_click_on_the_tool_does_nothing_on_the_pages() {
    let mut window = Window::new(&["a.pdf"]);
    let at = window.middle("tool.edit");
    window.click(at, false);
    assert!(window.has(BOARD));
    window.click(at, true);
    window.click_again(at);
    assert!(window.has(BOARD));
    assert_eq!(window.editor().tool(), Tool::Select);
    assert!(window.editor().is_empty());
}

#[test]
fn everything_is_done_with_the_keyboard() {
    let mut window = Window::new(&["a.pdf"]);
    window.view.set_focus(&"tool.edit".into());
    window.key(Key::Enter);
    window.key(Key::Tab);
    // From the pages to what is around them, and round to the tools.
    let mut order = Vec::new();
    while window.view.focus() != Some(&BOARD.into()) {
        let id = window.view.focus().unwrap().as_str().to_owned();
        assert!(!order.contains(&id), "{order:?}");
        order.push(id);
        window.key(Key::Tab);
    }
    let wanted = [
        "editor.zoom-out",
        "editor.zoom",
        "editor.zoom-in",
        "destination.choose",
        "back",
        "editor.tool.select",
        "editor.tool.text",
        "editor.tool.image",
        "editor.tool.highlight",
        "editor.shapes",
        "editor.tool.ink",
        "editor.tool.signature",
        "desk.menu",
    ];
    assert_eq!(order[..wanted.len()], wanted, "{order:?}");

    window.view.set_focus(&"editor.shapes".into());
    window.key(Key::Enter);
    window.pick("Ellipse");
    assert_eq!(window.view.focus(), Some(&BOARD.into()), "where it is used");
    window.press("property.do.Insert");
    let &[id] = window.editor().selected() else {
        panic!("it is selected");
    };
    let before = window.box_of(id);
    assert!(window.on_board(editor::Key::Right, NONE));
    assert!(window.on_board(editor::Key::Down, SHIFT));
    let after = window.box_of(id);
    assert_eq!((after[0] - before[0], after[1] - before[1]), (1, 10));
    assert!(window.on_board(editor::Key::Character('d'), CTRL));
    assert_eq!(window.objects().len(), 2);

    // Tab goes over what was added, and then out.
    assert!(window.on_board(editor::Key::Escape, NONE));
    assert!(window.on_board(editor::Key::Tab, NONE));
    let first = window.view.told_focus().unwrap().clone();
    assert!(first.as_str().starts_with("editor.object."));
    assert!(window.on_board(editor::Key::Tab, NONE));
    assert_ne!(window.view.told_focus(), Some(&first));
    assert!(!window.on_board(editor::Key::Tab, NONE), "for the window");
    assert!(window.on_board(editor::Key::Tab, SHIFT));
    assert!(window.on_board(editor::Key::Delete, NONE));
    assert_eq!(window.objects().len(), 1);
}

#[test]
fn a_screen_reader_finds_what_was_added_and_goes_to_it() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let object: Id = format!("editor.object.{}", id.0).into();
    let element = window.element(object.as_str()).unwrap();
    assert_eq!(element.name(), "Rectangle, page 1");
    assert_eq!(element.is_selected(), Some(true));
    assert_eq!(window.view.parent(&object), Some("editor.page.1".into()));
    assert_eq!(window.view.place_in_group(&object), Some((0, 1)));
    let place = window.view.item(&object).unwrap().rect;
    let corner = window.home.on_page(100.0, 100.0);
    assert!((place.x - corner.x).abs() < 2.0 && (place.y - corner.y).abs() < 2.0);
    // The keyboard is on it, for who listens.
    assert_eq!(window.view.told_focus(), Some(&object));

    window.on_board(editor::Key::Escape, NONE);
    assert_eq!(window.view.told_focus(), Some(&BOARD.into()));
    window.view.set_focus(&"desk.menu".into());
    window.settle();
    window.view.take_changes();
    assert!(window.view.set_focus(&object));
    window.settle();
    assert_eq!(window.view.focus(), Some(&BOARD.into()));
    assert_eq!(window.editor().selected(), [id]);
    let changes = window.view.take_changes();
    assert!(
        changes.contains(&Change::Focus(Some(object))),
        "{changes:?}"
    );
}

#[test]
fn the_wheel_scrolls_and_with_ctrl_it_zooms() {
    let mut window = editing(1000.0);
    let at = window.home.on_page(300.0, 100.0);
    assert_eq!(window.name("editor.page"), "Page 1 of 3");
    let start = window.editor().view().scroll().y;
    assert!(window.view.wheel_on_board(at, 0.0, 120.0, NONE));
    window.settle();
    assert_eq!(window.editor().view().scroll().y - start, 120.0);
    let before = window.editor().view().zoom();
    assert!(window.view.wheel_on_board(at, 0.0, -60.0, CTRL));
    window.settle();
    assert!(window.editor().view().zoom() > before);
    assert_eq!(
        window.name("editor.zoom"),
        window.editor().zoom_words(),
        "what is written follows"
    );
    // Not over the panel.
    let beside = window.middle("destination.choose");
    assert!(!window.view.wheel_on_board(beside, 0.0, 120.0, NONE));
}

#[test]
fn the_bars_of_the_pages_are_dragged() {
    let mut window = editing(1000.0);
    let bars = window.view.board_bars();
    let [(crate::ui::view::Along::Down, bar, _)] = bars[..] else {
        panic!("only down: {bars:?}");
    };
    let from = bar.thumb.center();
    window.drag(from, point(from.x, bar.track.bottom() + 50.0));
    let (now, range, _) = window.view.board_scroll(crate::ui::view::Along::Down);
    assert!((now - range).abs() < 1.0, "{now} of {range}");
    assert_eq!(window.name("editor.page"), "Page 3 of 3");
    let above = window.view.board_bars()[0].1.track;
    window.click(point(above.x + 4.0, above.y + 4.0), false);
    let (after, ..) = window.view.board_scroll(crate::ui::view::Along::Down);
    assert!(after < now);
    assert!(window.editor().is_empty(), "nothing was pressed on a page");
}

#[test]
fn a_small_page_shows_the_large_one() {
    let mut window = editing(1000.0);
    let grid: Id = SHEETS.into();
    let last = Id::of_cell(&grid, 2);
    let at = window.view.item(&last).unwrap().visible().center();
    window.view.pointer_down(at, NONE);
    window.view.pointer_up(at, NONE);
    window.settle();
    assert_eq!(window.name("editor.page"), "Page 3 of 3");
    assert_eq!(window.view.chosen_ids(&grid), [last]);
    // And the other way round.
    window.edit(|editor| editor.go_to(PageKey(0)));
    assert_eq!(window.view.chosen_ids(&grid), [Id::of_cell(&grid, 0)]);
    // What is added is on the small page too.
    window.add_rectangle();
    let first = window.view.element(&Id::of_cell(&grid, 0)).unwrap();
    assert!(first.as_sheet().unwrap().marks.is_some());
}

impl Window {
    fn edit(&mut self, work: impl FnOnce(&mut editor::Editor)) {
        self.home.desk.edit(work);
        self.settle();
    }
}

#[test]
fn a_page_is_reached_by_its_number() {
    let mut window = Window::sized(&["12 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    window.press("editor.page");
    assert_eq!(window.view.focus(), Some(&"editor.page-number".into()));
    window.write("editor.page-number", "9");
    window.does(Event::Submitted("editor.page-number".into()));
    assert_eq!(window.name("editor.page"), "Page 9 of 12");
    assert_eq!(window.view.focus(), Some(&BOARD.into()));
    // What is not a page changes nothing, and Escape neither.
    for (typed, ends) in [("40", true), ("2", false)] {
        window.press("editor.page");
        window.write("editor.page-number", typed);
        if ends {
            window.does(Event::Submitted("editor.page-number".into()));
        } else {
            window.pressing(ShortcutKey::Escape, NONE);
        }
        assert_eq!(window.name("editor.page"), "Page 9 of 12", "{typed}");
    }
}

#[test]
fn a_number_is_used_with_enter_and_when_the_field_is_left() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let width = |window: &Window| {
        let object = window.editor().object(id).unwrap();
        match &object.content {
            Added::Shape(shape) => shape.stroke.expect("a border").width,
            other => panic!("{other:?}"),
        }
    };
    window.write("property.width", "7,5 pt");
    assert_ne!(width(&window), 7.5, "not while it is being written");
    window.does(Event::Submitted("property.width".into()));
    assert_eq!(width(&window), 7.5);
    assert_eq!(window.view.focus(), Some(&BOARD.into()));

    window.write("property.width", "3");
    window.key(Key::Tab);
    assert_eq!(width(&window), 3.0);
    window.write("property.width", "much");
    window.key(Key::Tab);
    assert_eq!(width(&window), 3.0, "what is not a number changes nothing");
    let Content::Edit { text, .. } = window.element("property.width").unwrap().content() else {
        panic!("a field");
    };
    assert_eq!(text, "3 pt");

    // A click on the pages leaves the field before it does anything else.
    window.write("property.width", "4");
    window.click_page_at(400.0, 600.0);
    assert_eq!(width(&window), 4.0);

    window.click_page_at(130.0, 100.0);
    window.does(Event::Stepped("property.width".into(), true));
    assert_eq!(width(&window), 4.5);
    window.press("property.width.usual");
    window.pick("12 pt");
    assert_eq!(width(&window), 12.0);
    assert!(window.is_said("12 pt"));
}

#[test]
fn a_colour_is_chosen_and_the_keyboard_stays_with_the_pages() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let fill = |window: &Window| match &window.editor().object(id).unwrap().content {
        Added::Shape(shape) => shape.fill,
        other => panic!("{other:?}"),
    };
    let red = window
        .view
        .items()
        .iter()
        .filter_map(|item| item.element())
        .find(|element| {
            element.name() == "Red" && element.id().as_str().starts_with("property.fill")
        })
        .unwrap()
        .id()
        .clone();
    window.view.show_element(&red);
    let at = window.middle(red.as_str());
    window.click(at, false);
    assert_eq!(fill(&window), Some(pdfapp_page::Color(0xd6, 0x2b, 0x2b)));
    assert_eq!(window.view.focus(), Some(&BOARD.into()));

    window.press("property.fill.other");
    let asked = window
        .tasks
        .iter()
        .any(|task| matches!(task, Task::ChooseColor(Some(color)) if color.red == 0xd6));
    assert!(asked);
    window.does(Event::ColorChosen(crate::ui::Color {
        red: 1,
        green: 2,
        blue: 3,
    }));
    assert_eq!(fill(&window), Some(pdfapp_page::Color(1, 2, 3)));
    // It is none of the usual ones, and it is seen on the button.
    let button = window.element("property.fill.other").unwrap();
    assert!(button.as_button().unwrap().sample.is_some());
}

#[test]
fn the_menus_do_what_they_say() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let at = window.home.on_page(130.0, 100.0);
    window.view.menu_at(at);
    window.settle();
    window.pick("Copy");
    window.pressing(ShortcutKey::Letter('V'), CTRL);
    assert_eq!(window.objects().len(), 2);
    // The key of the menus is about what is selected.
    window.does(Event::MenuAsked(
        Some(BOARD.into()),
        MenuPlace::At(BOARD.into()),
    ));
    let is_at_point =
        |task: &Task| matches!(task, Task::Menu(_, MenuPlace::Point(at)) if at.x > 0.0);
    assert!(window.tasks.iter().any(is_at_point));
    window.pick("Delete");
    assert_eq!(window.objects().len(), 1);
    window.press("desk.menu");
    window.pick(text("app.editor.command.fit-page"));
    assert_eq!(window.editor().view().fit(), Some(Fit::Page));
    window.press("editor.zoom");
    window.pick("150%");
    assert_eq!(window.name("editor.zoom"), "150%");
    let _ = id;
}

#[test]
fn what_was_added_is_saved_and_the_results_go_away() {
    let mut window = editing(1000.0);
    assert!(!window.element("start").unwrap().is_enabled());
    window.pressing(ShortcutKey::Letter('S'), CTRL);
    assert!(window.engine.job.lock().unwrap().is_none());
    window.add_rectangle();
    window.pressing(ShortcutKey::Letter('S'), CTRL);
    assert!(window.has("progress") && window.has("stop") && window.has(BOARD));
    assert_eq!(
        window.engine.job.lock().unwrap().as_ref().unwrap().0.tool,
        ToolId::Edit
    );
    window.finish_job();
    assert!(window.has(BOARD));
    assert_eq!(window.name("result.title"), "Done");
    assert_eq!(window.home.title(), format!("a.pdf - {APP_NAME}"));
    window.press("result.show");
    let shows = |task: &Task| matches!(task, Task::ShowInFolder(files) if files.len() == 1);
    assert!(window.tasks.iter().any(shows));
    assert!(
        window.element("start").unwrap().is_enabled(),
        "another file"
    );
    window.press("result.close");
    assert!(!window.has("result.title") && window.has(BOARD));
    // From beside the results the way back is one.
    window.press("start");
    window.finish_job();
    window.press("back");
    assert!(window.has("search"));
}

#[test]
fn closing_asks_once_and_does_what_is_answered() {
    let closes = |window: &Window| window.tasks.contains(&Task::Leave);
    let close = |window: &mut Window| {
        assert!(!App::close(&mut window.home));
        window.settle();
    };
    let mut window = editing(1000.0);
    window.add_rectangle();
    close(&mut window);
    assert!(window.has("dialog") && !closes(&window));
    assert_eq!(window.view.focus(), Some(&"dialog.save".into()));
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(!window.has("dialog") && !closes(&window));
    assert!(window.home.takes_files());
    assert_eq!(window.view.focus(), Some(&BOARD.into()));

    close(&mut window);
    window.press("dialog.save");
    assert!(!window.has("dialog") && window.has("progress"));
    window.finish_job();
    assert!(closes(&window));

    let mut window = editing(1000.0);
    window.add_rectangle();
    let Ending::Busy(why) = window.home.ending() else {
        panic!("it would be lost");
    };
    assert!(why.contains("a.pdf"), "{why}");
    window.settle();
    window.press("dialog.discard");
    assert!(closes(&window));

    // When Windows closes everything nobody can answer.
    let mut window = editing(1000.0);
    window.add_rectangle();
    assert!(window.home.stop_now());
}

#[test]
fn with_little_room_the_panel_and_the_small_pages_come_when_asked() {
    let mut window = editing(880.0);
    assert!(!window.has("panel") && window.has(SHEETS));
    let before = window.view.board_place().unwrap();
    window.press("editor.show-panel");
    assert!(window.has("panel"));
    assert_eq!(
        window.view.board_place().unwrap(),
        before,
        "it is over the pages"
    );
    // Under it there is no page to press.
    let at = window.middle("destination.choose");
    assert!(!window.view.wheel_on_board(at, 0.0, 10.0, NONE));
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(!window.has("panel"));

    let mut window = Window::sized(&["a.pdf"], size(720.0, 540.0), 1.5, Lang::It);
    window.press("tool.edit");
    assert!(!window.has(SHEETS));
    window.press("editor.show-sheets");
    assert!(window.has(SHEETS) && !window.has("panel"));
    window.press("editor.show-panel");
    assert!(!window.has(SHEETS) && window.has("panel"));
}

#[test]
fn a_page_that_cannot_be_drawn_says_it_and_can_be_tried_again() {
    let mut window = Window::new(&["a.pdf"]);
    window.engine.cannot_draw.lock().unwrap().push(0);
    window.press("tool.edit");
    // It is asked for again after a pause, before it is given up.
    assert!(!window.has("editor.failed.1"));
    window.background.advance(std::time::Duration::from_secs(1));
    window.settle();
    assert!(window.name("editor.failed.1").contains("cannot be shown"));
    window.engine.cannot_draw.lock().unwrap().clear();
    let at = window.middle("editor.again.0");
    window.click(at, false);
    assert!(!window.has("editor.failed.1"));
}

#[test]
fn a_document_that_changes_on_the_disk_is_told_and_accepted() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    std::fs::write(window.folder.path().join("a.pdf"), "count:5").unwrap();
    window.does(Event::CameToFront);
    window.settle();
    assert!(window.name("editor.outdated").contains("has changed"));
    assert!(!window.element("start").unwrap().is_enabled());
    window.press("editor.accept");
    window.settle();
    assert!(!window.has("editor.outdated"));
    assert_eq!(window.name("editor.page"), "Page 1 of 5");
    assert_eq!(window.objects().len(), 1);
}

#[test]
fn every_tool_is_offered() {
    let window = editing(1000.0);
    let has = |tool: Tool| {
        let word = format!("editor.tool.{}", format!("{tool:?}").to_lowercase());
        window.has(&word)
    };
    let shapes = [Tool::Rectangle, Tool::Ellipse, Tool::Line, Tool::Arrow];
    for tool in Tool::ALL {
        assert_ne!(has(tool), shapes.contains(&tool), "{tool:?}");
    }
    assert!(window.has("editor.shapes") && window.editor().can(Edit::ZoomIn));
}

#[test]
fn one_finger_draws_two_move_the_pages_and_a_still_one_opens_the_menu() {
    let mut window = editing(1000.0);
    window.choose_shape("Rectangle");
    let (from, to) = (
        window.home.on_page(100.0, 100.0),
        window.home.on_page(200.0, 150.0),
    );
    assert!(window.view.finger_down(7, from, NONE, (false, false)));
    window.settle();
    assert!(window.view.finger_moved(7, to, NONE));
    window.settle();
    assert!(!window.view.is_finger_still());
    assert!(window.view.finger_up(7, to, NONE));
    window.settle();
    assert_eq!(window.objects().len(), 1);

    // The second finger gives up what the first was doing.
    let id = window.editor().selected()[0];
    let before = window.box_of(id);
    let start = window.editor().view().scroll();
    let zoom = window.editor().view().zoom();
    let (one, other) = (
        window.home.on_page(130.0, 100.0),
        window.home.on_page(330.0, 100.0),
    );
    let down = |at: Point, by: f32| point(at.x, at.y + by);
    window.view.finger_down(1, one, NONE, (false, false));
    window.view.finger_moved(1, down(one, 30.0), NONE);
    window.view.finger_moved(1, one, NONE);
    window.view.finger_down(2, other, NONE, (false, false));
    window.settle();
    for by in [-20.0, -40.0] {
        window.view.finger_moved(1, down(one, by), NONE);
        window.view.finger_moved(2, down(other, by), NONE);
    }
    window.settle();
    assert_eq!(window.box_of(id), before);
    let now = window.editor().view().scroll();
    assert!((now.y - start.y - 40.0).abs() < 2.0, "{start:?} {now:?}");
    let far = point(other.x + 200.0, other.y - 40.0);
    window.view.finger_moved(2, far, NONE);
    window.settle();
    assert!((window.editor().view().zoom() / zoom - 2.0).abs() < 0.4);
    window.view.finger_up(1, one, NONE);
    window.view.finger_moved(2, other, NONE);
    window.view.finger_up(2, other, NONE);
    window.settle();
    assert_eq!(window.box_of(id), before);

    let at = window.view.board_place().unwrap().center();
    window.view.finger_down(3, at, NONE, (false, false));
    window.settle();
    assert!(window.view.is_finger_still());
    window.view.finger_stays();
    window.settle();
    assert!(!window.menu().is_empty());
    window.view.finger_up(3, at, NONE);
    window.settle();
    assert!(!window.editor().is_dragging());
    // Twice in the same place.
    let zoom = window.editor().view().zoom();
    for is_soon in [false, true] {
        window.view.finger_down(5, at, NONE, (is_soon, false));
        window.settle();
        window.view.finger_up(5, at, NONE);
        window.settle();
    }
    assert_ne!(window.editor().view().zoom(), zoom);
    // Beside the pages a finger is a mouse.
    let beside = window.middle("destination.choose");
    assert!(!window.view.finger_down(4, beside, NONE, (false, false)));
}

#[test]
fn the_bar_writes_the_names_when_there_is_room() {
    let is_named = |width: f32, scale: f32| {
        let size = size(width, 700.0);
        let mut window = Window::sized(&["a.pdf"], size, scale, Lang::It);
        window.press("tool.edit");
        let tool = window.element("editor.tool.select").unwrap();
        tool.as_button().unwrap().is_named
    };
    assert!(is_named(1000.0, 1.0));
    assert!(!is_named(480.0, 1.0));
}

#[test]
fn a_document_opens_at_its_top() {
    for width in [1000.0, 1400.0, 880.0] {
        assert_eq!(editing(width).editor().view().scroll().y, 0.0, "{width}");
    }
}

impl Window {
    /// A new text on the first page, being written.
    fn write_on_page(&mut self, words: &str) {
        self.press("editor.tool.text");
        self.click_page_at(100.0, 100.0);
        assert!(self.editor().is_writing());
        self.does(Event::Typed(Typed::Letters(words.to_owned())));
    }

    fn written(&self) -> &str {
        self.editor().typing().expect("a text").text()
    }
}

#[test]
fn a_text_is_written_and_read_as_a_text() {
    let mut window = editing(1000.0);
    window.write_on_page("Così è 😀");
    assert_eq!(window.written(), "Così è ", "without what cannot be saved");
    let warning = window.name("editor.warning");
    assert!(warning.contains('😀'), "{warning}");
    let place = window.view.item(&"editor.warning".into()).unwrap().rect;
    let board = window.view.board_place().unwrap();
    assert!(place.height > 10.0 && place.bottom() <= board.bottom());

    // For who listens it is a field, and has the keyboard.
    let told = window.view.told_focus().unwrap().clone();
    let text = window.view.element(&told).unwrap();
    assert!(text.is_writing() && text.role() == crate::ui::Role::Edit);
    assert_eq!(text.name(), "Text");

    // Letters are not keys.
    assert!(!window.on_board(editor::Key::Character('a'), NONE));
    assert!(window.on_board(editor::Key::Enter, NONE));
    window.does(Event::Typed(Typed::Letters("ok".to_owned())));
    assert_eq!(window.written(), "Così è \nok");
    assert!(
        !window.has("editor.warning"),
        "it was about the letters of before"
    );
    assert!(window.on_board(editor::Key::Escape, NONE));
    assert!(!window.editor().is_writing());
    let [only] = window.objects()[..] else {
        panic!("one text");
    };
    assert_eq!(only.name(), "Text: Così è ok, page 1");
}

#[test]
fn what_an_input_method_composes_is_decided_or_given_up() {
    let mut window = editing(1000.0);
    window.write_on_page("a ");
    let compose = |window: &mut Window, letters: &str, caret: usize| {
        window.does(Event::Typed(Typed::Composing(letters.to_owned(), caret)));
    };
    compose(&mut window, "にほ", 2);
    assert_eq!(window.written(), "a にほ");
    compose(&mut window, "nihon", 3);
    assert_eq!(window.editor().typing().unwrap().head().index, 5);
    window.does(Event::Typed(Typed::Letters("Nihon".to_owned())));
    assert_eq!(window.written(), "a Nihon");
    compose(&mut window, "x", 1);
    window.does(Event::Typed(Typed::GivenUp));
    assert_eq!(window.written(), "a Nihon");
    // When the keyboard goes elsewhere it stays, and the input method has to be told.
    compose(&mut window, "y", 1);
    window.does(Event::Typed(Typed::Kept));
    assert_eq!(window.written(), "a Nihony");
    assert!(window.editor().must_finish_input_method());
    App::input_has_finished(&mut window.home);
    assert!(!window.editor().must_finish_input_method());
}

#[test]
fn the_style_of_a_text_has_its_signs() {
    let mut window = editing(1000.0);
    window.write_on_page("Mario");
    assert!(window.on_board(editor::Key::Character('a'), CTRL));
    let style = |window: &Window| window.editor().typing().unwrap().text_box().clone();
    window.press("property.bold");
    window.press("property.align.2");
    assert_eq!(window.name("property.font"), "Font: Sans serif");
    window.press("property.font");
    window.pick(text("app.editor.font.serif"));
    assert_eq!(window.name("property.font"), "Font: Serif");
    let now = style(&window);
    assert!(now.bold && !now.italic);
    assert_eq!(now.align, pdfapp_page::Align::Right);
    assert_eq!(now.font, pdfapp_page::Family::Serif);
    let is_on = |window: &Window, id: &str| {
        let button = window.element(id).unwrap().as_button().copied().unwrap();
        assert!(button.toggles);
        button.is_on
    };
    assert_eq!(is_on(&window, "property.bold"), Some(true));
    assert_eq!(is_on(&window, "property.align.2"), Some(true));
    assert_eq!(is_on(&window, "property.align.0"), Some(false));
    assert!(window.editor().is_writing(), "it goes on");
}

#[test]
fn texts_and_things_are_copied_each_in_its_way() {
    let mut window = editing(1000.0);
    window.write_on_page("Mario Rossi");
    window.on_board(editor::Key::Character('a'), CTRL);
    window.on_board(editor::Key::Character('c'), CTRL);
    let copied = window.copied.clone().unwrap();
    assert_eq!(copied.text, "Mario Rossi");
    assert!(copied.clip.is_none());
    window.on_board(editor::Key::End, NONE);
    window.on_board(editor::Key::Character('v'), CTRL);
    assert_eq!(window.written(), "Mario RossiMario Rossi");
    window.on_board(editor::Key::Escape, NONE);
    window.on_board(editor::Key::Character('x'), CTRL);
    assert!(window.objects().is_empty());
    let copied = window.copied.clone().unwrap();
    assert!(copied.clip.is_some());
    assert_eq!(
        copied.text, "Mario RossiMario Rossi",
        "for the other programs"
    );
    window.on_board(editor::Key::Character('v'), CTRL);
    assert_eq!(window.objects().len(), 1);

    // A text from elsewhere is a new one.
    window.on_board(editor::Key::Escape, NONE);
    window.does(Event::Pasted(Pasted::Text("Dublin".to_owned())));
    assert_eq!(window.written(), "Dublin");
}

#[test]
fn images_come_from_files_from_other_windows_and_from_the_clipboard() {
    let mut window = editing(1000.0);
    window.press("editor.tool.image");
    let asks = |task: &Task| matches!(task, Task::ChooseFiles(kinds) if kinds.images && !kinds.pdf);
    assert!(window.tasks.iter().any(asks));
    let logo = place(&window.folder, "logo.png");
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 2);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[90; 24]).unwrap();
    writer.finish().unwrap();
    std::fs::write(&logo, &bytes).unwrap();
    window.does(Event::FilesChosen(vec![logo.clone()]));
    assert_eq!(window.objects().len(), 1);
    assert_eq!(window.objects()[0].name(), "Image, page 1");
    assert!(!window.view.seen().unwrap().images.is_empty());

    // Where it is left.
    let at = window.home.on_page(400.0, 500.0);
    window.does(Event::DroppedAt(vec![logo], at));
    assert_eq!(window.objects().len(), 2);
    let id = window.editor().selected()[0];
    let center = window.editor().object(id).unwrap().placement.center;
    assert!((center.x - 400.0).abs() < 2.0 && (center.y - 500.0).abs() < 2.0);
    // Alone it is an image for the other programs too.
    window.on_board(editor::Key::Character('c'), CTRL);
    assert!(window.copied.as_ref().unwrap().picture.is_some());

    window.does(Event::Pasted(Pasted::Image(bytes)));
    assert_eq!(window.objects().len(), 3);
    // Another document has no place here.
    let other = place(&window.folder, "b.pdf");
    window.does(Event::DroppedAt(vec![other], at));
    assert!(window.name("desk.toast").contains("One document"));
}

#[test]
fn a_space_on_the_pages_is_for_the_text() {
    let mut window = editing(1000.0);
    window.write_on_page("a");
    window.view.rested();
    // From the first key on.
    window.view.uses_keys();
    window.view.take_redraw();
    assert!(!window.view.key_down(Key::Space, NONE));
    assert!(!window.view.take_redraw());
}

#[test]
fn lines_are_drawn_by_hand_one_after_the_other() {
    let mut window = editing(1000.0);
    window.press("editor.tool.ink");
    window.drag_on_page((100.0, 100.0), (200.0, 150.0));
    window.drag_on_page((100.0, 200.0), (200.0, 250.0));
    assert_eq!(window.editor().tool(), Tool::Ink, "it stays");
    let drawings = window.objects();
    assert!(!drawings.is_empty());
    assert!(drawings.iter().all(|one| one.name().starts_with("Drawing")));
    window.on_board(editor::Key::Escape, NONE);
    window.press("editor.tool.highlight");
    window.drag_on_page((100.0, 400.0), (250.0, 430.0));
    let has_highlight = |window: &Window| {
        let mut objects = window.objects().into_iter();
        objects.any(|object| object.name().starts_with("Highlight"))
    };
    assert!(has_highlight(&window));
}

#[test]
fn no_movement_of_a_hand_that_draws_is_lost() {
    let mut window = editing(1000.0);
    window.press("editor.tool.ink");
    let from = window.home.on_page(100.0, 100.0);
    window.view.pointer_down(from, NONE);
    for step in 1..=5 {
        window
            .view
            .pointer_moved(point(from.x + step as f32, from.y), NONE);
    }
    // Together, and in order: the line goes through all of them and is drawn once.
    let events = window.view.take_events();
    let traced: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Traced(places) => Some(places.iter().map(|place| place.at.x)),
            _ => None,
        })
        .collect();
    let [places] = &traced[..] else {
        panic!("{events:?}");
    };
    let places: Vec<f64> = places.clone().collect();
    assert_eq!(places.len(), 5);
    assert!(places.is_sorted_by(|one, next| one < next), "{places:?}");
}

impl Window {
    fn sign_on_pad(&mut self) {
        let place = self.view.item(&"dialog.pad".into()).unwrap().rect;
        let at = |x: f32, y: f32| point(place.x + x, place.y + y);
        self.drag(at(60.0, 90.0), at(200.0, 60.0));
        self.drag(at(220.0, 80.0), at(300.0, 110.0));
    }
}

#[test]
fn a_signature_is_drawn_once_and_put_with_a_click() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    assert!(window.name("dialog").contains("signature"));
    assert!(!window.element("dialog.sign").unwrap().is_enabled());
    // Who does not draw has another way, and starts from there.
    assert_eq!(window.view.focus(), Some(&"dialog.image".into()));
    window.sign_on_pad();
    let has_marks = |window: &Window| {
        let pad = window.element("dialog.pad").unwrap().content();
        matches!(pad, Content::Pad { marks: Some(_) })
    };
    assert!(has_marks(&window));
    window.press("dialog.undo");
    assert!(has_marks(&window), "only the last line");
    window.press("dialog.clear");
    assert!(!has_marks(&window));
    window.sign_on_pad();
    window.press("dialog.sign");
    assert!(!window.has("dialog"));
    let [only] = window.objects()[..] else {
        panic!("one signature");
    };
    assert_eq!(only.name(), "Signature, page 1");
    assert_eq!(window.view.focus(), Some(&BOARD.into()));

    // From now on a click is enough.
    window.on_board(editor::Key::Escape, NONE);
    window.press("editor.tool.signature");
    assert!(!window.has("dialog"));
    window.click_page_at(400.0, 600.0);
    assert_eq!(window.objects().len(), 2);
    // The panel shows it, and can forget it.
    let drawn = |window: &Window| {
        let items = window.view.items().iter();
        items
            .filter(|item| matches!(item.drawn, crate::ui::Drawn::Drawing(_)))
            .count()
    };
    assert_eq!(drawn(&window), 1);
    window.press("property.do.ForgetSignature");
    assert_eq!(window.objects().len(), 2, "those on the pages stay");
}

#[test]
fn a_signature_is_kept_only_when_it_is_asked_for() {
    for remembers in [false, true] {
        let mut window = editing(1000.0);
        window.press("editor.tool.signature");
        assert!(matches!(
            window.element("dialog.remember").unwrap().content(),
            Content::CheckBox { checked: false }
        ));
        if remembers {
            window.press("dialog.remember");
        }
        window.sign_on_pad();
        window.press("dialog.sign");
        window.home.preferences.flush();
        let kept = window.folder.path().join("signature");
        assert_eq!(kept.exists(), remembers);
    }
}

#[test]
fn a_signature_can_be_an_image_and_can_be_given_up() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    window.press("dialog.image");
    let asks = |task: &Task| matches!(task, Task::ChooseFiles(kinds) if kinds.images && !kinds.pdf);
    assert!(window.tasks.iter().any(asks));
    let logo = place(&window.folder, "signature.png");
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 2);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[90; 24]).unwrap();
    writer.finish().unwrap();
    std::fs::write(&logo, &bytes).unwrap();
    window.does(Event::FilesChosen(vec![logo]));
    assert!(!window.has("dialog"));
    assert_eq!(window.objects()[0].name(), "Signature, page 1");

    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    window.pressing(ShortcutKey::Escape, NONE);
    assert!(!window.has("dialog") && window.objects().is_empty());
}

#[test]
fn where_one_signs_fits_in_the_smallest_window() {
    for (scale, lang) in [(1.0, Lang::En), (1.5, Lang::It), (2.25, Lang::It)] {
        let mut window = Window::sized(&["a.pdf"], LEAST_WINDOW, scale, lang);
        window.press("tool.edit");
        window.press("editor.tool.signature");
        check_places(&window, &format!("signing at {scale}"));
        let pad = window.view.item(&"dialog.pad".into()).unwrap().rect;
        assert_eq!((pad.width, pad.height), (480.0, 180.0));
        let seen = window.view.item(&"dialog.pad".into()).unwrap().visible();
        assert_eq!(seen.width, 480.0, "at {scale}");
        // What is on the sides cannot be reached by scrolling.
        let dialog = window.view.item(&"dialog".into()).unwrap().rect;
        for id in ["dialog.image", "dialog.undo", "dialog.clear"] {
            let item = window.view.item(&id.into()).unwrap();
            let (place, seen) = (item.rect, item.visible());
            // One further down is not seen at all yet.
            assert!(
                seen.is_empty() || seen.width == place.width,
                "{id} at {scale}: {place:?} {seen:?}"
            );
            assert!(
                place.x >= dialog.x + 16.0 && place.right() <= dialog.right() - 16.0,
                "{id} at {scale}: {place:?} {dialog:?}"
            );
        }
    }
}

#[test]
fn where_one_signs_goes_with_the_document() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    assert!(window.has("dialog.pad"));
    let file = window.editor().file();
    window.home.desk.remove(&[file].into());
    window.settle();
    assert!(!window.has(BOARD) && !window.has("dialog"));
    let takes = |window: &Window| {
        window.home.takes(Shortcut {
            key: ShortcutKey::Function(1),
            held: NONE,
            in_field: false,
        })
    };
    assert!(takes(&window), "no dialog is left waiting");
}

/// A person who clicks beside the pages, and then uses the keys, means what is on the pages.
#[test]
fn a_click_beside_the_pages_leaves_them_the_keyboard() {
    let clickable = |window: &Window| -> Vec<Id> {
        let items = window.view.items().iter().filter(|item| {
            let element = item.element();
            let is_used = element.is_some_and(|element| {
                element.is_control()
                    && element.is_enabled()
                    && !element.is_native()
                    && element.as_board().is_none()
            });
            is_used && !item.visible().is_empty() && item.visible() == item.rect
        });
        let ids = items.filter_map(|item| Some(item.element()?.id().clone()));
        ids.collect()
    };
    let start = || {
        let mut window = editing(1400.0);
        window.add_rectangle();
        window
    };
    let ids = clickable(&start());
    assert!(ids.len() > 20, "{ids:?}");
    for id in ids {
        let mut window = start();
        let at = window.middle(id.as_str());
        window.click(at, false);
        // The way out, and what must be answered first.
        if !window.has(BOARD) || window.has("dialog") {
            continue;
        }
        // This one opens a field, to write the number of a page in.
        let expected = match id.as_str() {
            "editor.page" => "editor.page-number",
            _ => BOARD,
        };
        assert_eq!(window.view.focus(), Some(&expected.into()), "after {id:?}");
    }
}

#[test]
fn after_a_small_page_is_clicked_the_keys_are_for_what_is_selected() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let grid: Id = SHEETS.into();
    let second = window.view.item(&Id::of_cell(&grid, 1)).unwrap();
    let at = second.visible().center();
    window.click(at, false);
    assert!(window.on_board(editor::Key::Character('d'), CTRL));
    assert_eq!(window.objects().len(), 2);
    assert!(window.on_board(editor::Key::Delete, NONE));
    assert_eq!(window.objects().len(), 1);
}

#[test]
fn what_is_told_of_a_place_follows_a_scroll() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let object: Id = format!("editor.object.{}", id.0).into();
    let place = |window: &Window| window.view.item(&object).unwrap().rect;
    let before = place(&window);
    let at = window.view.board_place().unwrap().center();
    window.view.wheel_on_board(at, 0.0, 50.0, NONE);
    window.settle();
    let after = place(&window);
    assert!(
        (before.y - after.y - 50.0).abs() < 1.5,
        "{before:?} {after:?}"
    );
}

/// How thick the border of this thing is.
fn width_of(window: &Window, id: ObjectId) -> f64 {
    let object = window.editor().object(id).unwrap();
    match &object.content {
        pdfapp_page::Content::Shape(shape) => shape.stroke.as_ref().unwrap().width,
        other => panic!("a shape, not {other:?}"),
    }
}

/// A person who writes a number and then does something else has said how thick it is.
#[test]
fn a_number_that_is_written_counts_before_what_comes_next() {
    type Act = fn(&mut Window);
    let acts: [(&str, Act); 9] = [
        ("Ctrl+S", |window| {
            window.pressing(ShortcutKey::Letter('S'), CTRL);
        }),
        ("Save", |window| window.press("start")),
        ("a menu", |window| window.press("editor.shapes")),
        ("a tool", |window| window.press("editor.tool.select")),
        ("a small page", |window| {
            window.does(Event::Chosen(SHEETS.into(), [1].into()));
        }),
        ("another thing", |window| {
            let at = window.home.on_page(300.0, 300.0);
            window.click(at, false);
        }),
        ("a key on the pages", |window| {
            window.view.set_focus(&BOARD.into());
            window.on_board(editor::Key::Right, NONE);
        }),
        ("the way out", |window| window.press("back")),
        ("closing", |window| {
            window.home.close();
            window.settle();
        }),
    ];
    for (name, act) in acts {
        let mut window = editing(1400.0);
        let id = window.add_rectangle();
        window.view.set_focus(&"property.width".into());
        window.does(Event::Edited("property.width".into(), "9".to_owned()));
        assert_ne!(width_of(&window, id), 9.0, "it is still being written");
        act(&mut window);
        if window.home.desk.editor().is_none() {
            window.press("tool.edit");
        }
        assert_eq!(width_of(&window, id), 9.0, "{name}");
    }
}

/// With the keyboard on a button that goes away once it is used, the pages have it.
#[test]
fn the_pages_have_the_keyboard_after_a_button_that_goes_away() {
    let use_it = |window: &mut Window, id: &str| {
        window.view.set_focus(&id.into());
        assert_eq!(window.view.focus(), Some(&id.into()));
        window.key(Key::Enter);
        assert!(!window.has(id), "{id} goes away");
        assert_eq!(window.view.focus(), Some(&BOARD.into()), "after {id}");
    };
    let mut window = editing(1400.0);
    window.add_rectangle();
    use_it(&mut window, "property.do.Delete");
    window.add_rectangle();
    window.press("start");
    window.finish_job();
    assert!(window.has("result.close"));
    use_it(&mut window, "result.close");

    std::fs::write(window.folder.path().join("a.pdf"), "count:5").unwrap();
    window.does(Event::CameToFront);
    window.settle();
    use_it(&mut window, "editor.accept");
}

#[test]
fn a_finger_that_is_gone_ends_where_it_was() {
    let mut window = editing(1000.0);
    window.choose_shape("Rectangle");
    let (from, to) = (
        window.home.on_page(100.0, 100.0),
        window.home.on_page(200.0, 150.0),
    );
    assert!(!window.view.finger_gone(7, NONE), "it was never there");
    window.view.finger_down(7, from, NONE, (false, false));
    window.settle();
    window.view.finger_moved(7, to, NONE);
    window.settle();
    assert!(window.view.finger_gone(7, NONE));
    window.settle();
    assert_eq!(window.objects().len(), 1);
    let id = window.editor().selected()[0];
    let size = window.editor().object(id).unwrap().placement.size;
    assert!((size.width - 100.0).abs() < 1.0 && (size.height - 50.0).abs() < 1.0);
    // And another can begin.
    assert!(!window.view.finger_gone(7, NONE));
    assert!(window.view.finger_down(8, to, NONE, (false, false)));
}

/// Saved, and then a number is written: it is seen at once that there is something to save again.
#[test]
fn a_number_being_written_is_something_to_save() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    window.pressing(ShortcutKey::Letter('S'), CTRL);
    window.finish_job();
    assert!(!window.home.title().starts_with('*'));
    window.write("property.width", "1.5");
    assert!(!window.home.title().starts_with('*'), "it is as it was");
    window.write("property.width", "12");
    assert!(window.home.title().starts_with('*'));
    App::close(&mut window.home);
    window.settle();
    assert!(window.has("dialog") && !window.tasks.contains(&Task::Leave));
    assert_eq!(width_of(&window, id), 12.0);
}

#[test]
fn near_the_edge_the_pages_scroll_also_from_the_inside() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let place = window.view.board_place().unwrap();
    let from = window.home.on_page(150.0, 100.0);
    for (from_edge, scrolls) in [(-2.0, true), (2.0, true), (-200.0, false)] {
        window.view.pointer_down(from, NONE);
        window.settle();
        for y in [from.y + 40.0, place.bottom() + from_edge] {
            window.view.pointer_moved(point(from.x, y), NONE);
            window.settle();
        }
        let before = window.editor().view().scroll();
        for _ in 0..20 {
            window.view.drag_further(NONE);
            window.settle();
        }
        let after = window.editor().view().scroll();
        assert_eq!(after.y > before.y, scrolls, "{from_edge} from the edge");
        window.view.pointer_cancelled();
        window.edit(|editor| editor.scroll_to(before.x, before.y));
    }
}

#[test]
fn the_words_on_a_page_that_cannot_be_drawn_scroll_with_it() {
    let mut window = Window::sized(&["100 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.engine.cannot_draw.lock().unwrap().push(0);
    window.press("tool.edit");
    let wait = |window: &mut Window| {
        window.background.advance(std::time::Duration::from_secs(1));
        window.settle();
    };
    wait(&mut window);
    wait(&mut window);
    assert!(window.has("editor.failed.1"));
    let at = window.view.board_place().unwrap().center();
    window.view.wheel_on_board(at, 0.0, 60.0, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    assert!(!App::has_only_board_news(&mut window.home));
    // Where all of them can be drawn, only the pages are different.
    let mut window = editing(1000.0);
    let at = window.view.board_place().unwrap().center();
    window.view.wheel_on_board(at, 0.0, 60.0, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    assert!(App::has_only_board_news(&mut window.home));
}

#[test]
fn how_to_save_is_among_the_keys_of_a_document() {
    let keys = |window: &mut Window| -> Vec<String> {
        window.pressing(ShortcutKey::Function(1), NONE);
        let all = (0..99).map(|number| format!("shortcut.{number}.keys"));
        all.filter(|id| window.has(id))
            .map(|id| window.name(&id).to_owned())
            .collect()
    };
    assert!(keys(&mut editing(1000.0)).contains(&"Ctrl+S".to_owned()));
    let mut window = Window::new(&["a.pdf"]);
    assert!(!keys(&mut window).contains(&"Ctrl+S".to_owned()));
}

/// Another program can have the clipboard, for as long as it likes.
#[test]
fn what_cannot_be_copied_is_not_removed() {
    let mut window = editing(1000.0);
    window.add_rectangle();
    let cannot = text("app.editor.cannot-copy");
    window.is_clipboard_held = true;
    window.on_board(editor::Key::Character('x'), CTRL);
    assert_eq!(window.objects().len(), 1);
    assert_eq!(window.name("desk.toast"), cannot);
    window.is_clipboard_held = false;
    window.on_board(editor::Key::Character('x'), CTRL);
    assert!(window.objects().is_empty() && window.copied.is_some());

    // The same with a part of a text.
    window.write_on_page("Mario");
    window.on_board(editor::Key::Character('a'), CTRL);
    window.is_clipboard_held = true;
    window.on_board(editor::Key::Character('x'), CTRL);
    assert_eq!(window.written(), "Mario");
    window.on_board(editor::Key::Character('c'), CTRL);
    assert_eq!(window.name("desk.toast"), cannot);
    window.is_clipboard_held = false;
    window.on_board(editor::Key::Character('x'), CTRL);
    assert_eq!(window.written(), "");
}

#[test]
fn a_signature_that_is_being_drawn_waits_under_a_question() {
    let signing = || {
        let mut window = editing(1000.0);
        window.add_rectangle();
        window.press("editor.tool.signature");
        window.sign_on_pad();
        window.press("dialog.remember");
        App::close(&mut window.home);
        window.settle();
        assert!(window.has("dialog.save") && !window.has("dialog.pad"));
        window
    };
    let mut window = signing();
    // Asked twice, there is still one question.
    App::close(&mut window.home);
    window.settle();
    window.press("dialog.cancel");
    let pad = window.element("dialog.pad").expect("it is back").content();
    assert!(matches!(pad, Content::Pad { marks: Some(_) }));
    window.press("dialog.sign");
    assert!(!window.has("dialog"));
    let is_signed = |element: &&Element| element.name().starts_with("Signature");
    assert!(window.objects().iter().any(is_signed));

    let mut window = signing();
    window.press("dialog.save");
    assert!(!window.has("dialog.pad"), "nobody signs while it is saved");
    window.finish_job();
    assert!(window.tasks.contains(&Task::Leave));

    let mut window = signing();
    window.press("dialog.discard");
    assert!(window.tasks.contains(&Task::Leave) && !window.has("dialog"));
}

/// Turning something and going back have the same keys: on the pages they are only of the pages.
#[test]
fn alt_and_an_arrow_do_not_leave_the_document() {
    let mut window = editing(1000.0);
    let id = window.add_rectangle();
    let alt = Held { alt: true, ..NONE };
    assert!(window.on_board(editor::Key::Left, alt));
    let angle = window.editor().object(id).unwrap().placement.angle;
    assert_ne!(angle, 0.0);
    window.edit(|editor| {
        editor.key(editor::Key::Escape, editor::Modifiers::default());
    });
    assert!(window.editor().selected().is_empty());
    // The editor knows on what system it is, and on a Mac the arrows do not go back.
    #[cfg(windows)]
    assert!(
        window.on_board(editor::Key::Left, alt),
        "nobody else gets it"
    );
    assert!(window.has(BOARD));
}

#[test]
fn the_keys_of_the_editor_are_listed_with_and_without_a_document() {
    let listed = |window: &mut Window| -> Vec<String> {
        window.pressing(ShortcutKey::Function(1), NONE);
        let all = (0..200).map(|number| format!("shortcut.{number}"));
        all.filter(|id| window.has(id))
            .map(|id| window.name(&id).to_owned())
            .collect()
    };
    let window = editing(1000.0);
    let groups = window.home.desk.editor_shortcuts();
    let rows: Vec<_> = groups.iter().flat_map(|group| &group.rows).collect();
    assert!(rows.len() > 20);
    for mut window in [window, Window::new(&[])] {
        let lines = listed(&mut window);
        for row in &rows {
            let line = format!("{}: {}", row.label, row.keys.join(", "));
            assert!(lines.contains(&line), "{line}");
        }
        assert!(lines.iter().any(|line| line.ends_with(": Ctrl+O")));
    }
}

/// Whatever is above the pages, and at every scale of the screen.
#[test]
fn the_pages_and_what_is_told_of_them_are_on_whole_pixels() {
    let mut moved = 0;
    for (scale, text_scale) in [(1.0, 1.0), (1.25, 1.1), (1.5, 1.0), (1.5, 1.3), (1.75, 1.2)] {
        let size = size(1000.0, 700.0);
        let mut window = Window::sized(&["a.pdf"], size, text_scale, Lang::En);
        window.press("tool.edit");
        let before = window.view.board_place().unwrap();
        window.scale = scale;
        window.settle();
        let board = window.view.board_place().unwrap();
        moved += u32::from(before != board);
        let is_whole = |value: f32| {
            let pixels = value * scale;
            (pixels - pixels.round()).abs() < 0.01
        };
        let page = window.view.item(&"editor.page.1".into()).unwrap();
        for place in [board, page.rect] {
            let sides = [place.x, place.y];
            assert!(sides.into_iter().all(is_whole), "at {scale}: {place:?}");
        }
        assert_eq!(page.clip.intersect(&board), page.clip, "inside the board");
    }
    assert!(moved > 0, "in some of these it would not have been");
}

/// Nothing else happens on the pages, and where to sign is there at once.
#[test]
fn a_new_signature_is_asked_for_at_once() {
    let mut window = editing(1400.0);
    window.press("editor.tool.signature");
    window.sign_on_pad();
    window.press("dialog.sign");
    assert_eq!(window.objects().len(), 1);
    window.press("editor.tool.signature");
    assert!(!window.has("dialog"), "there is one to put already");
    window.press("property.do.NewSignature");
    assert!(window.has("dialog.pad"));
    // Without having drawn, the one of before is still there.
    window.press("dialog.cancel");
    assert!(!window.has("dialog"));
    window.click_page_at(450.0, 80.0);
    assert_eq!(window.objects().len(), 2);
}

/// Also just above the height from which on nothing scrolls.
#[test]
fn where_one_signs_fits_at_every_height() {
    for lang in [Lang::En, Lang::It] {
        for text_scale in [1.0, 1.25] {
            for height in (540..=860).step_by(10) {
                let size = size(LEAST_WINDOW.width, height as f32);
                let mut window = Window::sized(&["a.pdf"], size, text_scale, lang);
                window.press("tool.edit");
                window.press("editor.tool.signature");
                let what = format!("signing in {height} at {text_scale}");
                check_places(&window, &what);
                let fits = |window: &Window, what: &str| {
                    check_places(window, what);
                    let dialog = window.view.item(&"dialog".into()).unwrap().rect;
                    assert!(dialog.height <= height as f32 - 16.0, "{what}: {dialog:?}");
                };
                fits(&window, &what);
                // With one line more, after having tried to close the window.
                window.does(Event::Pen(
                    "dialog.pad".into(),
                    Pen::Down(point(60.0, 90.0)),
                ));
                window.does(Event::Pen(
                    "dialog.pad".into(),
                    Pen::Moves(point(200.0, 60.0)),
                ));
                window.does(Event::Pen("dialog.pad".into(), Pen::Up));
                App::close(&mut window.home);
                window.settle();
                assert!(window.has("dialog.warning"));
                fits(&window, &format!("{what}, and closing"));
            }
        }
    }
}

/// Left, top, width and height of the only thing there is.
fn only_box(window: &Window) -> [i32; 4] {
    let all = window.editor().objects();
    assert_eq!(all.len(), 1);
    window.box_of(all[0].id)
}

/// A mouse lies on the page while a pen draws, and a hand lies beside it.
#[test]
fn what_a_pen_draws_is_only_of_the_pen() {
    let mut window = editing(1000.0);
    window.choose_shape("Rectangle");
    let on = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
    let (from, middle, to) = (
        on(&window, 100.0, 100.0),
        on(&window, 150.0, 120.0),
        on(&window, 200.0, 150.0),
    );
    let far = on(&window, 400.0, 400.0);
    window.view.finger_down(7, from, NONE, (false, true));
    window.settle();
    window.view.finger_moved(7, middle, NONE);
    window.settle();
    // The mouse: all that it can do.
    window.view.moved_under_pointer(far);
    window.view.pointer_moved(far, NONE);
    window.view.pointer_down(far, NONE);
    window.view.pointer_up(far, NONE);
    window.view.pointer_twice(far, NONE);
    window.view.pointer_left();
    window.view.mouse_is_taken();
    window.settle();
    // And the hand, whose fingers are followed, for nothing, until they go.
    assert!(window.view.finger_down(8, far, NONE, (false, false)));
    assert!(window.view.finger_moved(8, middle, NONE));
    window.settle();
    assert!(window.view.is_on_board(), "the pen goes on");
    window.view.finger_moved(7, to, NONE);
    window.settle();
    assert!(window.view.finger_up(8, far, NONE));
    window.settle();
    window.view.finger_up(7, to, NONE);
    window.settle();
    assert_eq!(only_box(&window), [100, 100, 100, 50]);
    // Then the mouse has the window again.
    window.click(far, false);
    assert!(window.editor().selected().is_empty());
}

#[test]
fn what_a_mouse_or_a_finger_drags_is_only_of_that_one() {
    // A finger and a pen while the mouse draws.
    let mut window = editing(1000.0);
    window.choose_shape("Rectangle");
    let on = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
    let (from, to) = (on(&window, 100.0, 100.0), on(&window, 200.0, 150.0));
    let far = on(&window, 400.0, 400.0);
    window.view.pointer_down(from, NONE);
    window.settle();
    window.view.pointer_moved(to, NONE);
    window.settle();
    for (number, is_pen) in [(1, false), (2, true)] {
        assert!(window.view.finger_down(number, far, NONE, (false, is_pen)));
        assert!(window.view.finger_moved(number, from, NONE));
        window.settle();
    }
    assert!(window.view.finger_up(1, from, NONE));
    window.settle();
    window.view.pointer_up(to, NONE);
    window.settle();
    assert_eq!(only_box(&window), [100, 100, 100, 50]);
    // The one that is still down begins nothing.
    assert!(window.view.finger_moved(2, far, NONE));
    assert!(window.view.finger_up(2, far, NONE));
    window.settle();
    assert_eq!(window.objects().len(), 1);

    // A pen while a finger draws.
    let mut window = editing(1000.0);
    window.choose_shape("Rectangle");
    window.view.finger_down(1, from, NONE, (false, false));
    window.settle();
    window.view.finger_moved(1, to, NONE);
    window.settle();
    assert!(window.view.finger_down(2, far, NONE, (false, true)));
    assert!(window.view.finger_moved(2, from, NONE));
    window.settle();
    window.view.finger_up(1, to, NONE);
    window.settle();
    assert_eq!(only_box(&window), [100, 100, 100, 50]);
}

/// Where the window does not follow the fingers Windows makes a mouse of them, beside the real one.
#[test]
fn a_mouse_made_of_a_finger_is_another_mouse() {
    use crate::ui::Source;
    let mut window = Window::sized(&["100 a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    let place = window.view.board_place().unwrap();
    let bar = point(place.right() - 4.0, place.y + 20.0);
    let far = place.center();
    let scroll = |window: &Window| window.editor().view().scroll().y;
    window.view.comes_from(Source::MadeOfFinger);
    window.view.pointer_down(bar, NONE);
    window.view.pointer_moved(point(bar.x, bar.y + 40.0), NONE);
    window.settle();
    let now = scroll(&window);
    assert!(now > 0.0);
    window.view.comes_from(Source::Mouse);
    assert!(window.view.is_of_another());
    window.view.pointer_moved(far, NONE);
    window.view.pointer_down(far, NONE);
    window.view.pointer_up(far, NONE);
    window.settle();
    assert_eq!(scroll(&window), now);
    window.view.comes_from(Source::MadeOfFinger);
    window.view.pointer_moved(point(bar.x, bar.y + 80.0), NONE);
    window.settle();
    assert!(scroll(&window) > now, "it still has the bar");
    // It has gone without a word: who presses then is not kept out for ever.
    window
        .view
        .hears_nothing_for(std::time::Duration::from_secs(2));
    let now = scroll(&window);
    window.view.comes_from(Source::Mouse);
    window.view.pointer_down(far, NONE);
    window.view.pointer_moved(point(far.x, far.y + 30.0), NONE);
    window.view.pointer_up(far, NONE);
    window.settle();
    assert_eq!(scroll(&window), now);
    window.view.comes_from(Source::MadeOfFinger);
    assert!(!window.view.is_of_another());
}

#[test]
fn several_images_that_cannot_be_read_are_all_told() {
    let mut window = editing(1000.0);
    // They are there no more.
    let paths = ["one.png", "two.png", "three.png"].map(|name| window.folder.path().join(name));
    let at = window.home.on_page(200.0, 200.0);
    window.does(Event::DroppedAt(paths.to_vec(), at));
    let toast = window.name("desk.toast").to_owned();
    for name in ["one", "two", "three"] {
        assert!(toast.contains(name), "{name} is not in {toast:?}");
    }
    check_places(&window, "three messages");
    // Once they have gone, they do not come back with the next one.
    window.does(Event::TimeIsUp);
    assert!(!window.has("desk.toast"));
    window.does(Event::DroppedAt(vec![paths[1].clone()], at));
    let toast = window.name("desk.toast");
    assert!(
        toast.contains("two") && !toast.contains("one.png"),
        "{toast:?}"
    );
}

#[test]
fn a_drawn_signature_is_not_lost_by_closing_the_window() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    App::close(&mut window.home);
    window.settle();
    assert!(window.tasks.contains(&Task::Leave), "nothing was drawn");

    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    window.sign_on_pad();
    App::close(&mut window.home);
    window.settle();
    assert!(!window.tasks.contains(&Task::Leave) && window.has("dialog.pad"));
    assert_eq!(window.view.focus(), Some(&"dialog.sign".into()));
    // It is seen why, and heard, also the second time.
    let why = text("app.editor.unsaved.detail");
    assert_eq!(window.name("dialog.warning"), why);
    App::close(&mut window.home);
    window.settle();
    assert!(window.tasks.contains(&Task::Say(why.to_owned())));
    // Given up on purpose, the window closes.
    window.press("dialog.cancel");
    App::close(&mut window.home);
    window.settle();
    assert!(window.tasks.contains(&Task::Leave));
}

/// The sheet to sign on is as the pages: a mouse that lies there does not touch what a pen draws.
#[test]
fn a_mouse_does_not_touch_a_signature_that_a_pen_draws() {
    let lines = |with_mouse: bool| {
        let mut window = editing(1000.0);
        window.press("editor.tool.signature");
        let place = window.view.item(&"dialog.pad".into()).unwrap().rect;
        let at = |x: f32, y: f32| point(place.x + x, place.y + y);
        window
            .view
            .finger_down(3, at(40.0, 90.0), NONE, (false, true));
        for step in 1..=20 {
            window
                .view
                .finger_moved(3, at(40.0 + step as f32 * 10.0, 90.0), NONE);
            if with_mouse {
                window.view.pointer_moved(at(400.0, 20.0), NONE);
                window.view.pointer_down(at(400.0, 20.0), NONE);
                window.view.pointer_up(at(400.0, 20.0), NONE);
            }
            window.settle();
        }
        window.view.finger_up(3, at(240.0, 90.0), NONE);
        window.settle();
        let pad = window.element("dialog.pad").unwrap();
        let Content::Pad { marks: Some(marks) } = pad.content() else {
            panic!("nothing is drawn");
        };
        // Without the numbers, which every drawing has of its own.
        let draws = marks.marks.iter().filter_map(|mark| match mark {
            editor::Mark::Object { look, .. } => Some(format!("{:?}", look.draws)),
            _ => None,
        });
        draws.collect::<Vec<String>>()
    };
    assert_eq!(lines(false), lines(true));
}

#[test]
fn an_image_that_takes_long_is_told() {
    let mut window = editing(1000.0);
    window.does(Event::StillReading);
    let words = text("app.editor.loading").to_owned();
    assert!(window.tasks.contains(&Task::Say(words)));
    assert!(!window.has("desk.toast"), "it takes no place on the pages");
}

/// A quick zigzag of which the window hears at once.
#[test]
fn a_line_goes_through_all_the_places_that_come_together() {
    let mut window = editing(1000.0);
    window.press("editor.tool.ink");
    let at = |window: &Window, x: f64, y: f64| window.home.on_page(x, y);
    window.view.pointer_down(at(&window, 100.0, 200.0), NONE);
    window.settle();
    for (x, y) in [(150.0, 100.0), (200.0, 300.0), (250.0, 200.0)] {
        window.view.pointer_moved(at(&window, x, y), NONE);
    }
    window.view.pointer_up(at(&window, 250.0, 200.0), NONE);
    window.settle();
    let [left, top, width, height] = only_box(&window);
    assert!(
        top <= 105 && top + height >= 295,
        "{left} {top} {width} {height}"
    );
}

/// On a French keyboard the row of the digits writes & é " and so on.
#[test]
fn the_digits_count_by_their_place_when_what_is_there_has_no_meaning() {
    let mut window = editing(1000.0);
    let zoom = |window: &Window| window.editor().view().zoom();
    window.click_page_at(450.0, 80.0);
    window.on_board(editor::Key::Character('+'), CTRL);
    let larger = zoom(&window);
    assert!(App::board_digit(&mut window.home, '&', 1, CTRL));
    window.settle();
    let whole = zoom(&window);
    assert_ne!(larger, whole);
    // As with a keyboard that writes the digit there.
    window.on_board(editor::Key::Character('+'), CTRL);
    window.on_board(editor::Key::Character('1'), CTRL);
    assert_eq!(zoom(&window), whole);
    // What is there has a meaning of its own: + is not 1.
    assert!(App::board_digit(&mut window.home, '+', 1, CTRL));
    window.settle();
    assert!(zoom(&window) > whole);
}

/// However much was drawn, a movement makes only the end of the signature again.
#[test]
fn a_movement_on_the_sheet_changes_only_the_end_of_the_line() {
    let mut window = editing(1000.0);
    window.press("editor.tool.signature");
    let place = window.view.item(&"dialog.pad".into()).unwrap().rect;
    let at = |step: usize| {
        let turn = step as f32 * 0.1;
        let far = 20.0 + step as f32 * 0.02;
        let middle = place.center();
        point(middle.x + turn.cos() * far, middle.y + turn.sin() * far)
    };
    let looks = |window: &Window| -> Vec<u64> {
        let drawn = window.element("dialog.pad").unwrap();
        let Content::Pad { marks: Some(marks) } = drawn.content() else {
            panic!("nothing is drawn");
        };
        let looks = marks.marks.iter().filter_map(|mark| match mark {
            editor::Mark::Object { look, .. } => Some(look.id),
            _ => None,
        });
        looks.collect()
    };
    window.view.pointer_down(at(0), NONE);
    for step in 1..2_000 {
        window.view.pointer_moved(at(step), NONE);
    }
    window.settle();
    let before = looks(&window);
    window.view.pointer_moved(at(2_000), NONE);
    window.settle();
    let after = looks(&window);
    let new = after.iter().filter(|look| !before.contains(look)).count();
    assert!(before.len() > 3 && new <= 3, "{new} new of {}", after.len());
}

/// In a long text what is around the pages waits for a pause, but not why a letter has not appeared.
#[test]
fn a_letter_that_cannot_be_written_is_told_at_once() {
    let mut window = editing(1000.0);
    window.press("editor.tool.text");
    window.click_page_at(300.0, 60.0);
    window.does(Event::Typed(Typed::Letters("Mario Rossi ".repeat(1_000))));
    let mut waits = |letters: &str| {
        window
            .home
            .handle(Event::Typed(Typed::Letters(letters.to_owned())));
        let is_only_board = App::has_only_board_news(&mut window.home);
        App::take_tasks(&mut window.home);
        is_only_board
    };
    assert!(waits("a") && waits("b"));
    assert!(!waits("😀"), "it is told");
    assert!(!waits("a"), "and it goes away");
    assert!(waits("b"));
}

/// While a hand is still, with the button down, time passes many times in a second: that must cost nothing.
#[test]
fn a_hand_that_is_still_changes_nothing() {
    let kinds = [
        "a shape",
        "a line",
        "a highlight",
        "moving",
        "resizing",
        "selecting",
    ];
    for what in kinds {
        let mut window = editing(1000.0);
        window.choose_shape("Rectangle");
        window.drag_on_page((100.0, 100.0), (200.0, 160.0));
        let from = match what {
            "moving" => (100.0, 130.0),
            "resizing" => (200.0, 160.0),
            _ => (300.0, 300.0),
        };
        match what {
            "a shape" => window.choose_shape("Ellipse"),
            "a line" => window.press("editor.tool.ink"),
            "a highlight" => window.press("editor.tool.highlight"),
            "selecting" => window.click_page_at(450.0, 600.0),
            _ => {}
        }
        let at = |window: &Window, far: f64| window.home.on_page(from.0 + far, from.1 + far);
        let place = at(&window, 0.0);
        window.view.pointer_down(place, NONE);
        window.settle();
        for step in 1..5 {
            let place = at(&window, f64::from(step) * 9.0);
            window.view.pointer_moved(place, NONE);
            window.settle();
        }
        window.view.take_redraw();
        window.view.take_damage();
        for _ in 0..3 {
            window.home.handle(Event::Board(Hand::Wait));
            assert!(App::has_only_board_news(&mut window.home), "{what}");
            let seen = window.home.board();
            window.view.see(seen);
            assert!(!window.view.take_redraw(), "{what}");
            assert!(window.view.take_damage().is_empty(), "{what}");
        }
    }
}

/// Whatever comes before the window shows it: what is owed to it does not get lost behind something small.
#[test]
fn what_is_to_be_shown_waits_for_the_window() {
    let mut window = editing(1000.0);
    // Nothing at all, and then a button.
    window.home.pump();
    window.home.handle(Event::Pressed("editor.shapes".into()));
    assert!(!App::has_only_board_news(&mut window.home));
    // A button, and then nothing at all.
    window.home.handle(Event::Pressed("editor.tool.ink".into()));
    window.home.pump();
    window.home.handle(Event::Board(Hand::Wait));
    assert!(!App::has_only_board_news(&mut window.home));
    // It was shown.
    window.home.take_tasks();
    window.home.pump();
    assert!(App::has_only_board_news(&mut window.home));
}

/// Without a document that is edited there is no board, and everything is to be shown always.
#[test]
fn without_a_board_all_is_shown() {
    let mut window = Window::new(&["a.pdf"]);
    for _ in 0..3 {
        window.home.pump();
        assert!(!App::has_only_board_news(&mut window.home));
    }
}

// Tries of a reviewer, never to be merged.

/// What is outside the pages in the window as it is laid out now.
fn outside(window: &Window) -> std::collections::BTreeMap<String, String> {
    let mut all = std::collections::BTreeMap::new();
    let items = window.view.items();
    for (index, item) in items.iter().enumerate() {
        let mut up = Some(index);
        let mut on = String::new();
        let mut is_inside = false;
        while let Some(at) = up {
            if let Some(element) = items[at].element() {
                let id = element.id().as_str().to_owned();
                let is_leaf = id.starts_with("editor.object.")
                    || (id.starts_with("editor.page.") && id.matches('.').count() == 2);
                is_inside |= is_leaf && on.is_empty();
                if on.is_empty() {
                    on = id;
                }
            }
            up = items[at].parent;
        }
        if !is_inside && on != BOARD {
            if on.starts_with("editor.page.") || on.contains("warning") {
                let on = format!("on the page: {on}");
                all.entry(on)
                    .or_insert_with(String::new)
                    .push_str(&format!("{:?}", item.rect));
                continue;
            }
            let said = format!("{:?} {:?} {:?}", item.drawn, item.rect, item.is_covered);
            all.entry(on).or_insert_with(String::new).push_str(&said);
        }
    }
    all
}

struct Shown {
    little: usize,
    all: usize,
    waits: std::collections::BTreeMap<(String, String), usize>,
}

impl Window {
    /// As `Shell::follow`, but what is left for later is looked at.
    fn follows(&mut self, what: &str, shown: &mut Shown) {
        let is_little = App::has_only_board_news(&mut self.home);
        if !is_little || self.view.is_stale() {
            shown.all += 1;
            self.show();
            let tasks = self.home.take_tasks();
            for task in tasks {
                match task {
                    Task::Focus(id) => {
                        self.view.set_focus(&id);
                    }
                    Task::Show(id) => self.view.show_cell(&id),
                    _ => {}
                }
            }
            if self.view.is_stale() {
                self.show();
            }
            return;
        }
        shown.little += 1;

        let before = outside(self);
        self.view.see(self.home.board());
        // What would be there if all were asked for: it is what waits.
        self.view.show(
            &self.home,
            self.home.room.size,
            &mut crate::ui::layout::tests::Typewriter,
        );
        let now = outside(self);
        let is_held = if self.view.is_on_board() {
            "held"
        } else {
            "free"
        };
        for (id, look) in &now {
            if before.get(id) != Some(look) {
                *shown
                    .waits
                    .entry((format!("{is_held} {what}"), id.clone()))
                    .or_default() += 1;
            }
        }
        for id in before.keys().filter(|id| !now.contains_key(*id)) {
            *shown
                .waits
                .entry((format!("{is_held} {what}"), format!("gone {id}")))
                .or_default() += 1;
        }
    }

    fn settles(&mut self, what: &str, shown: &mut Shown) {
        let events = self.view.take_events();
        if events.is_empty() && !self.view.is_stale() {
            return;
        }
        for event in events {
            self.home.keyboard_on(self.view.focus().cloned());
            self.home.handle(event);
        }
        self.follows(what, shown);
    }

    fn wakes(&mut self, what: &str, shown: &mut Shown) {
        self.background.run_all();
        if self.home.pump() {
            self.follows(what, shown);
        } else if self.home.owes() {
            println!("OWED AND NOT ASKED FOR after {what}");
        }
    }
}

#[test]
fn z1_what_waits_outside_the_pages() {
    let mut shown = Shown {
        little: 0,
        all: 0,
        waits: Default::default(),
    };
    for seed in 1..40_u64 {
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut below = |most: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % most
        };
        let mut window = editing([1000.0, 1400.0, 1200.0][below(3) as usize]);
        for _ in 0..40 {
            match below(10) {
                0 => window.choose_shape(["Rectangle", "Ellipse", "Arrow"][below(3) as usize]),
                1 => window.press("editor.tool.ink"),
                2 => window.press("editor.tool.highlight"),
                3 => {
                    window.press("editor.tool.text");
                    window.click_page_at(60.0 + below(300) as f64, 60.0 + below(300) as f64);
                    for letters in [
                        "Mario",
                        " ",
                        "\u{1F600}",
                        "a",
                        "b",
                        "\u{1F600}",
                        "one two three four five six seven eight nine ten eleven twelve",
                    ] {
                        window
                            .home
                            .handle(Event::Typed(Typed::Letters(letters.to_owned())));
                        window.follows("typed", &mut shown);
                        if below(3) == 0 {
                            window.home.handle(Event::Board(Hand::Wheel {
                                x: 0.0,
                                y: -40.0,
                                at: pdfapp_page::Point::new(200.0, 200.0),
                                held: NONE,
                            }));
                            window.follows("wheel while writing", &mut shown);
                        }
                    }
                }
                4 => {
                    let y = [-60.0, 60.0, -500.0, 500.0][below(4) as usize];
                    window.home.handle(Event::Board(Hand::Wheel {
                        x: 0.0,
                        y,
                        at: pdfapp_page::Point::new(200.0, 200.0),
                        held: NONE,
                    }));
                    window.follows("wheel", &mut shown);
                    window.wakes("news after the wheel", &mut shown);
                }
                5 => {
                    window.home.handle(Event::Board(Hand::Pinch {
                        factor: 1.1,
                        at: pdfapp_page::Point::new(200.0, 200.0),
                        x: 0.0,
                        y: 0.0,
                    }));
                    window.follows("pinch", &mut shown);
                    window.wakes("news after the pinch", &mut shown);
                }
                6 => {
                    let mut cannot = window.engine.cannot_draw.lock().unwrap();
                    if below(2) == 0 {
                        cannot.extend([0, 1, 2])
                    } else {
                        cannot.clear()
                    }
                }
                _ => {
                    window.view.set_focus(&BOARD.into());
                    let at = |window: &Window, by: f64| window.home.on_page(80.0 + by, 90.0 + by);
                    let place = at(&window, below(200) as f64);
                    window.view.pointer_down(place, NONE);
                    window.settles("down", &mut shown);
                    let long = below(2) == 0;
                    for step in 1..12 {
                        let place = point(
                            place.x + step as f32 * 9.0,
                            place.y + step as f32 * if long { 60.0 } else { 7.0 },
                        );
                        window.view.pointer_moved(place, NONE);
                        window.settles("moved", &mut shown);
                        window.wakes("news in a drag", &mut shown);
                        window.home.handle(Event::Board(Hand::Wait));
                        window.follows("wait", &mut shown);
                        if step == 6 && below(6) == 0 {
                            window.home.handle(Event::TimeIsUp);
                            window.show();
                        }
                    }
                    if below(4) == 0 {
                        window.view.pointer_cancelled();
                        window.settles("given up", &mut shown);
                    } else {
                        window.view.pointer_up(place, NONE);
                        window.settles("up", &mut shown);
                    }
                    window.wakes("news after a drag", &mut shown);
                }
            }
        }
    }
    println!("{} little, {} all", shown.little, shown.all);
    for ((what, id), count) in &shown.waits {
        println!("{count:6} {what}: {id}");
    }
}
