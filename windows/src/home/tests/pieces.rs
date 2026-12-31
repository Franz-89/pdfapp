//! The lines and the images that were already in the document, in the window.

use pdfapp_desk::editor::{self, Command as Edit, Cursor, Over};
use pdfapp_page::{Change as Edited, Piece, Rect as Place, To};

use super::bench::{CTRL, Engine, NONE, Window, fixed_line, image, line, place};
use super::pages::text;
use super::*;
use crate::home::editor::BOARD;
use crate::ui::{Change, Element, News, Point, Role, Typed};

const LINE: &str = "editor.object.9223372036854775808";
const FIXED: &str = "editor.object.9223372036854775809";
const PICTURE: &str = "editor.object.9223372036854775810";

fn editing_with(pieces: Vec<Piece>) -> Window {
    let engine = Engine::default();
    *engine.pieces.lock().unwrap() = pieces;
    let mut window = Window::over(engine, &["a.pdf"], size(1000.0, 700.0), 1.0, Lang::En);
    window.press("tool.edit");
    assert!(window.has(BOARD));
    window
}

/// A line, one in which nobody can write, and an image, all in sight.
fn some() -> Window {
    editing_with(vec![
        line(0, "total 100", 100.0, 100.0),
        fixed_line(1, "secret", 100.0, 140.0),
        image(2, Place::new(300.0, 200.0, 400.0, 260.0)),
    ])
}

impl Window {
    fn at(&self, x: f64, y: f64) -> Point {
        self.home.on_page(x, y)
    }

    fn cursor(&self, x: f64, y: f64) -> Cursor {
        self.home.board_cursor(self.at(x, y))
    }

    fn told(&self) -> &str {
        self.view.told_focus().unwrap().as_str()
    }

    fn enabled_in_menu(&mut self) -> Vec<String> {
        let menu = self.menu().into_iter();
        menu.filter(|(.., is_enabled)| *is_enabled)
            .map(|(_, name, _)| name)
            .collect()
    }
}

#[test]
fn a_screen_reader_finds_the_lines_and_the_images() {
    let mut window = some();
    let names: Vec<&str> = window.objects().into_iter().map(Element::name).collect();
    assert_eq!(
        names,
        [
            "Line: total 100, page 1",
            "Line: secret, page 1",
            "Image of the document, page 1"
        ]
    );
    for id in [LINE, FIXED, PICTURE] {
        assert_eq!(window.view.parent(&id.into()), Some("editor.page.1".into()));
        assert_eq!(window.element(id).unwrap().is_selected(), Some(false));
    }
    let on_page = |window: &Window| {
        let found = window.view.item(&PICTURE.into()).unwrap().rect;
        let (corner, end) = (window.at(300.0, 200.0), window.at(400.0, 260.0));
        let far = [
            found.x - corner.x,
            found.y - corner.y,
            found.right() - end.x,
            found.bottom() - end.y,
        ];
        assert!(far.iter().all(|far| far.abs() < 1.0), "{far:?}");
    };
    on_page(&window);
    window.edit(|editor| editor.scroll_by(0.0, 60.0));
    on_page(&window);
    window.does(Event::Pressed("editor.zoom-in".into()));
    on_page(&window);

    // Reached as who listens does.
    assert!(window.view.set_focus(&PICTURE.into()));
    window.settle();
    assert_eq!(window.told(), PICTURE);
    assert_eq!(window.element(PICTURE).unwrap().is_selected(), Some(true));
    assert_eq!(
        window.name("property.title"),
        "Image of the document, page 1"
    );
}

#[test]
fn a_click_on_a_line_writes_in_it_and_on_another_says_why_not() {
    let mut window = some();
    assert_eq!(window.cursor(110.0, 107.0), Cursor::Text);
    assert_eq!(window.cursor(110.0, 147.0), Cursor::Move);
    assert_eq!(window.cursor(350.0, 230.0), Cursor::Move);
    assert_eq!(window.cursor(500.0, 600.0), Cursor::Arrow);
    // After the last letter.
    window.click_page_at(153.5, 107.0);
    assert!(window.editor().is_writing());
    assert_eq!(window.told(), LINE);
    assert_eq!(window.element(LINE).unwrap().role(), Role::Edit);
    window.does(Event::Typed(Typed::Letters("0 euro".to_owned())));
    assert_eq!(window.written(), "total 1000 euro");
    window.on_board(editor::Key::Enter, NONE);
    assert!(!window.editor().is_writing());
    assert_eq!(window.name(LINE), "Line: total 1000 euro, page 1");
    assert_eq!(window.element(LINE).unwrap().role(), Role::ListItem);

    window.click_page_at(110.0, 147.0);
    assert!(!window.editor().is_writing());
    let said = window.name("desk.toast");
    assert!(said.contains("cannot be rewritten"), "{said}");
    assert!(
        window
            .name("property.note.0")
            .contains("cannot be rewritten")
    );
}

/// The element is the same, and what can be done in it is not.
#[test]
fn who_listens_hears_that_a_line_is_now_a_field_and_that_it_no_longer_is() {
    let mut window = some();
    window.view.set_focus(&LINE.into());
    window.settle();
    window.view.take_changes();
    let is_told = |window: &mut Window| {
        let changes = window.view.take_changes();
        changes.contains(&Change::Focus(Some(LINE.into())))
    };
    window.on_board(editor::Key::Enter, NONE);
    assert_eq!(window.element(LINE).unwrap().role(), Role::Edit);
    assert!(is_told(&mut window), "it is a field");
    window.does(Event::Typed(Typed::Letters("a".to_owned())));
    assert!(!is_told(&mut window), "nothing is different for a letter");
    window.on_board(editor::Key::Enter, NONE);
    assert!(is_told(&mut window), "it is a line again");
}

/// The letters of the line come from the engine a moment after the click.
#[test]
fn until_its_letters_come_a_line_is_not_a_field() {
    let mut window = some();
    let at = window.at(110.0, 107.0);
    window.view.pointer_down(at, NONE);
    window.view.pointer_up(at, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    window.show();
    let editor = window.editor();
    assert!(editor.is_writing() && editor.typing().is_none());
    assert_eq!(window.element(LINE).unwrap().role(), Role::ListItem);
    assert_eq!(window.told(), LINE);
    window
        .home
        .handle(Event::Typed(Typed::Letters("x".to_owned())));
    window.settle();
    assert_eq!(window.element(LINE).unwrap().role(), Role::Edit);
    assert!(window.written().contains('x'));
}

/// What takes long is not always an image.
#[test]
fn a_text_that_waits_for_its_line_is_told_as_a_text() {
    let mut window = some();
    let at = window.at(110.0, 107.0);
    window.view.pointer_down(at, NONE);
    window.view.pointer_up(at, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    window
        .home
        .handle(Event::Typed(Typed::Letters("x".to_owned())));
    assert!(window.editor().is_loading());
    window.home.handle(Event::StillReading);
    let words = text("app.editor.adding-text").to_owned();
    assert!(window.home.take_tasks().contains(&Task::Say(words)));
}

/// Who writes quickly and saves at once has what they wrote in the file.
#[test]
fn a_save_waits_for_the_line_that_is_being_written() {
    let mut window = some();
    let at = window.at(110.0, 107.0);
    window.view.pointer_down(at, NONE);
    window.view.pointer_up(at, NONE);
    for event in window.view.take_events() {
        window.home.handle(event);
    }
    window
        .home
        .handle(Event::Typed(Typed::Letters("abc".to_owned())));
    let save = Shortcut {
        key: ShortcutKey::Letter('S'),
        held: CTRL,
        in_field: false,
    };
    assert!(window.home.takes(save));
    window.home.handle(Event::Pressing(save));
    assert!(window.engine.job.lock().unwrap().is_none(), "not yet");
    window.settle();
    let (job, _) = window.engine.job.lock().unwrap().take().expect("a job");
    let changes = &job.options.edits("edits").changes;
    let [
        Edited {
            to: To::Line(line), ..
        },
    ] = &changes[..]
    else {
        panic!("{changes:?}");
    };
    assert_eq!(line.text.as_deref(), Some("toabctal 100"));
    assert!(window.has("progress"), "and it is shown");
}

#[test]
fn letters_in_a_line_and_a_drag_of_it_ask_only_for_the_pages() {
    let mut window = some();
    window.click_page_at(110.0, 107.0);
    // The first one also makes something to save.
    window.does(Event::Typed(Typed::Letters("a".into())));
    for _ in 0..3 {
        window.home.handle(Event::Typed(Typed::Letters("a".into())));
        assert_eq!(window.home.take_news(), News::Board);
    }
    window.settle();
    window.on_board(editor::Key::Escape, NONE);
    let from = window.at(350.0, 230.0);
    window.view.pointer_down(from, NONE);
    window.settle();
    for step in 1..5 {
        window
            .view
            .pointer_moved(point(from.x + 9.0 * step as f32, from.y), NONE);
        for event in window.view.take_events() {
            window.home.handle(event);
        }
        assert_eq!(window.home.take_news(), News::Board);
    }
}

#[test]
fn an_image_is_moved_and_its_place_is_told() {
    let mut window = some();
    let before = window.view.item(&PICTURE.into()).unwrap().rect;
    window.drag_on_page((350.0, 230.0), (390.0, 330.0));
    let after = window.view.item(&PICTURE.into()).unwrap().rect;
    let scale = window.at(1.0, 0.0).x - window.at(0.0, 0.0).x;
    let (right, down) = ((after.x - before.x) / scale, (after.y - before.y) / scale);
    assert!(
        (right - 40.0).abs() < 6.0 && (down - 100.0).abs() < 6.0,
        "{right} {down}"
    );
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.view.item(&PICTURE.into()).unwrap().rect, before);
}

#[test]
fn the_menu_of_a_piece_and_the_button_that_replaces_an_image() {
    // Each system writes it in its own way.
    let replace = text("app.editor.command.replace-image");
    let mut window = some();
    let at = window.at(350.0, 230.0);
    window.view.menu_at(at);
    window.settle();
    let menu = window.enabled_in_menu();
    for wanted in [text("app.menu.remove"), replace] {
        assert!(menu.iter().any(|name| name == wanted), "{wanted}: {menu:?}");
    }
    assert_eq!(window.told(), PICTURE);
    let at = window.at(110.0, 147.0);
    window.view.menu_at(at);
    window.settle();
    let menu = window.enabled_in_menu();
    assert!(!menu.iter().any(|name| name == replace), "{menu:?}");

    window.click_page_at(350.0, 230.0);
    window.tasks.clear();
    window.press(&format!("property.do.{:?}", Edit::ReplaceImage));
    let asks = |task: &Task| matches!(task, Task::ChooseFiles(kinds) if kinds.images && !kinds.pdf);
    assert!(window.tasks.iter().any(asks));
    assert_eq!(window.view.focus(), Some(&BOARD.into()));
    let logo = place(&window.folder, "logo.png");
    window.does(Event::FilesChosen(vec![logo.clone()]));
    assert_eq!(window.objects().len(), 3, "in the place of the old one");
    assert!(window.home.desk.has_unsaved_edits());
    window.press("start");
    let (job, _) = window.engine.job.lock().unwrap().take().expect("a job");
    let words = format!("{job:?}");
    assert!(words.contains("logo.png"), "{words}");
}

#[test]
fn an_image_left_on_the_one_that_is_selected_takes_its_place() {
    let mut window = some();
    let paths: Vec<_> = ["one.png", "two.png"]
        .map(|name| place(&window.folder, name))
        .into();
    let at = window.at(350.0, 230.0);
    let signs = |window: &Window| {
        let over = &window.view.seen().unwrap().frame.over;
        let is_sign = |over: &&Over| matches!(over, Over::Sweep(_));
        over.iter().filter(is_sign).count()
    };
    let hold = |window: &mut Window, files: usize| {
        window.home.dragged_over(true);
        window.home.dragged_to(&paths[..files], Some(at));
        window.show();
    };
    // Not selected: one more image.
    hold(&mut window, 1);
    assert_eq!(signs(&window), 0);
    window.click_page_at(350.0, 230.0);
    hold(&mut window, 2);
    assert_eq!(signs(&window), 0, "two cannot take the place of one");
    hold(&mut window, 1);
    assert_eq!(signs(&window), 1);
    assert!(!window.home.dragged_to(&paths[..1], Some(at)), "as before");
    window.home.dragged_over(false);
    window.show();
    assert_eq!(signs(&window), 0, "it has gone elsewhere");

    window.does(Event::DroppedAt(paths[..1].to_vec(), at));
    assert_eq!(window.objects().len(), 3, "in the place of the old one");
    window.does(Event::DroppedAt(paths.clone(), at));
    assert_eq!(window.objects().len(), 5);
}

#[test]
fn what_is_in_the_document_is_copied_and_cut() {
    let mut window = some();
    window.click_page_at(110.0, 147.0);
    window.on_board(editor::Key::Character('c'), CTRL);
    assert_eq!(window.copied.as_ref().unwrap().text, "secret");
    window.click_page_at(350.0, 230.0);
    window.on_board(editor::Key::Character('x'), CTRL);
    assert!(window.copied.as_ref().unwrap().picture.is_some());
    assert_eq!(window.objects().len(), 2, "it was cut");
    window.on_board(editor::Key::Character('v'), CTRL);
    assert_eq!(window.objects().len(), 3);
}

/// The pixels of an image come later than the key. What is copied meanwhile is newer, and the image stays.
#[test]
fn a_paste_waits_for_the_image_that_is_on_its_way() {
    let mut window = some();
    window.click_page_at(350.0, 230.0);
    assert!(window.home.board_key(editor::Key::Character('c'), CTRL));
    window.perform();
    for _ in 0..2 {
        assert!(window.home.board_key(editor::Key::Character('v'), CTRL));
        window.perform();
    }
    assert_eq!(window.objects().len(), 3, "not what was there before");
    window.settle();
    assert_eq!(window.objects().len(), 4, "once");
}

#[test]
fn an_image_that_comes_late_does_not_take_the_place_of_what_is_newer() {
    for key in ['c', 'x'] {
        let mut window = some();
        window.click_page_at(350.0, 230.0);
        assert!(window.home.board_key(editor::Key::Character(key), CTRL));
        window.perform();
        assert!(window.copied.is_none(), "it is on its way");
        window.copy_elsewhere("newer");
        window.settle();
        assert_eq!(window.copied.as_ref().unwrap().text, "newer", "{key}");
        assert_eq!(
            window.name("desk.toast"),
            text("app.editor.image-not-copied-meanwhile")
        );
        assert_eq!(window.objects().len(), 3, "nothing is taken away");
        // Nobody else copies: it is there, and what was cut is gone.
        window.on_board(editor::Key::Character(key), CTRL);
        assert!(window.copied.as_ref().unwrap().picture.is_some());
        assert_eq!(window.objects().len(), if key == 'x' { 2 } else { 3 });
    }
}

/// The page of a scan is an image as large as it: what was added over it is found first, as it is seen first.
#[test]
fn what_was_added_is_found_over_a_scan() {
    let whole = Place::new(0.0, 0.0, 595.0, 842.0);
    let mut window = editing_with(vec![image(0, whole), line(1, "words", 100.0, 300.0)]);
    let id = window.add_rectangle();
    let added = format!("editor.object.{}", id.0);
    let found = |window: &Window, x: f64, y: f64| {
        let at = window.at(x, y);
        window.view.element_at(at).unwrap().as_str().to_owned()
    };
    assert_eq!(found(&window, 150.0, 125.0), added);
    assert_eq!(
        found(&window, 105.0, 307.0),
        FIXED,
        "the line is over the scan"
    );
    assert_eq!(found(&window, 400.0, 400.0), LINE, "the scan");
}

#[test]
fn a_line_half_written_is_something_to_save() {
    let mut window = some();
    window.click_page_at(110.0, 107.0);
    window.does(Event::Typed(Typed::Letters("abc".to_owned())));
    assert!(!App::close(&mut window.home));
    window.settle();
    assert!(window.has("dialog"), "it asks");
    window.press("dialog.save");
    let (job, _) = window.engine.job.lock().unwrap().take().expect("a job");
    let changes = &job.options.edits("edits").changes;
    let [
        Edited {
            to: To::Line(line), ..
        },
    ] = &changes[..]
    else {
        panic!("{changes:?}");
    };
    // The click was ten points from the start, and a letter is six wide.
    assert_eq!(line.text.as_deref(), Some("toabctal 100"));
}

#[test]
fn two_thousand_lines_are_all_there() {
    let many = (0..2000).map(|at| {
        let (column, row) = (f64::from(at % 20), f64::from(at / 20));
        line(at, &at.to_string(), 10.0 + 28.0 * column, 10.0 + 8.0 * row)
    });
    let mut window = editing_with(many.collect());
    assert_eq!(window.objects().len(), 2000);
    window.view.take_changes();
    // A letter and a drag do not make them again: see the test about the news.
    window.click_page_at(12.0, 57.0);
    assert!(window.editor().is_writing());
    let changes = window.view.take_changes();
    assert!(changes.len() < 12, "{} things are told", changes.len());
}
