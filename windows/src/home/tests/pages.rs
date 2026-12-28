//! The pages one by one, with the keyboard and with the mouse.

use pdfapp_core::{OptionValue, PageRef};

use super::bench::{ALT_SHIFT, CTRL, NONE, SHIFT, Window, place};
use super::*;
use crate::ui::{Moved, Point, point};

impl Window {
    /// The numbers that the pages had in their files, in the order of now.
    pub fn order(&self) -> Vec<u32> {
        let tiles = self.home.desk.page_tiles().into_iter();
        tiles.map(|tile| tile.page + 1).collect()
    }

    /// Where the selected pages are, from 1.
    pub fn chosen(&self) -> Vec<usize> {
        let selected = self.view.chosen_ids(&PAGES.into());
        let places = selected.iter().map(|id| self.view.place_in_grid(id));
        places.map(|place| place.unwrap().1 + 1).collect()
    }

    /// Where the page with the keyboard is, from 1.
    pub fn page_with_keyboard(&self) -> Option<usize> {
        let (grid, at) = self.view.place_in_grid(self.view.focus()?)?;
        (grid.as_str() == PAGES).then_some(at + 1)
    }

    pub fn page(&self, number: usize) -> &str {
        self.element_of(number).name()
    }

    pub fn element_of(&self, number: usize) -> &Element {
        let id = self.home.pages_key(number - 1);
        self.element(id.as_str()).expect("a page in sight")
    }

    pub fn middle_of(&self, number: usize) -> Point {
        let id = self.home.pages_key(number - 1);
        self.view.item(&id).unwrap().rect.center()
    }

    pub fn click_page(&mut self, number: usize, held: Held) {
        let at = self.middle_of(number);
        self.view.pointer_down(at, held);
        self.view.pointer_up(at, held);
        self.settle();
    }

    pub fn range(&self) -> String {
        let options = self.home.desk.options();
        let range = options
            .iter()
            .find(|option| option.key == "pages" || option.key == "ranges");
        match &range.expect("a range").value {
            OptionValue::Text(text) => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    pub fn is_said(&self, words: &str) -> bool {
        let is_it = |task: &Task| matches!(task, Task::Say(said) if said == words);
        self.tasks.iter().any(is_it)
    }
}

impl Home {
    pub fn pages_key(&self, place: usize) -> Id {
        let tile = self.desk.page_tiles()[place];
        Id::of_cell(&PAGES.into(), tile.id.0)
    }
}

/// Some texts are not the same on every system.
pub fn text(key: &str) -> &'static str {
    texts::get(Lang::En, key)
}

/// With the keyboard on the button, as after a click.
pub fn use_button(window: &mut Window, id: &str) {
    window.view.set_focus(&id.into());
    window.press(id);
}

pub fn organize(name: &str) -> Window {
    let mut window = Window::new(&[name]);
    use_button(&mut window, "tool.organize");
    window
}

#[test]
fn the_keyboard_is_enough_to_put_pages_in_order() {
    let mut window = organize("9 a.pdf");
    // It is among the pages at once, and arriving selects nothing.
    assert_eq!(window.page_with_keyboard(), Some(1));
    assert!(window.chosen().is_empty());
    assert!(!window.element("start").unwrap().is_enabled());
    window.key(Key::Home);
    window.key_with(Key::Right, SHIFT);
    assert_eq!(window.chosen(), [1, 2]);
    window.pressing(ShortcutKey::Right, ALT_SHIFT);
    assert_eq!(window.order(), [3, 1, 2, 4, 5, 6, 7, 8, 9]);
    assert_eq!(window.chosen(), [2, 3]);
    assert!(window.is_said("Position 2 of 9"));
    assert_eq!(window.page(2), "Page 2, was 1");
    // A row below, and the keyboard is still on one of them.
    let columns = window
        .view
        .item(&PAGES.into())
        .unwrap()
        .plan
        .unwrap()
        .columns;
    window.pressing(ShortcutKey::Down, ALT_SHIFT);
    assert_eq!(window.chosen(), [2 + columns, 3 + columns]);
    assert_eq!(window.page_with_keyboard(), Some(3 + columns));
    window.pressing(ShortcutKey::Home, ALT_SHIFT);
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6, 7, 8, 9]);

    window.pressing(ShortcutKey::Letter('R'), CTRL);
    assert_eq!(window.page(1), "Page 1, rotated by 90°");
    assert!(window.is_said(&format!("{}, 2 pages", text("app.pages.rotate-right"))));
    window.key(Key::End);
    window.pressing(ShortcutKey::Delete, NONE);
    // Going on deleting needs no new selection.
    assert_eq!(
        (window.chosen(), window.page_with_keyboard()),
        (vec![8], Some(8))
    );
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6, 7]);
    window.pressing(ShortcutKey::Letter('D'), CTRL);
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6, 7, 7]);
    assert_eq!(
        (window.chosen(), window.page_with_keyboard()),
        (vec![8], Some(8))
    );

    window.pressing(ShortcutKey::Enter, CTRL);
    let (job, _) = window.engine.job.lock().unwrap().take().expect("a job");
    let OptionValue::Pages(pages) = job.options.get("pages").unwrap() else {
        panic!("{:?}", job.options);
    };
    let what = |page: &PageRef| (page.page, page.rotate);
    let made: Vec<_> = pages.iter().map(what).collect();
    assert_eq!(made[..3], [(0, 90), (1, 90), (2, 0)]);
    assert_eq!(made.len(), 8);
}

#[test]
fn every_change_can_be_undone_and_done_again() {
    let mut window = organize("6 a.pdf");
    assert!(!window.element("desk.undo").unwrap().is_enabled());
    window.key(Key::Home);
    window.key_with(Key::Right, SHIFT);
    window.pressing(ShortcutKey::Delete, NONE);
    window.pressing(ShortcutKey::End, ALT_SHIFT);
    assert_eq!(window.order(), [4, 5, 6, 3]);
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(
        (window.order(), window.chosen()),
        (vec![3, 4, 5, 6], vec![1])
    );
    assert!(window.is_said("Undo: move pages"));
    use_button(&mut window, "desk.undo");
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(window.chosen(), [1, 2]);
    // The button that has nothing more to do gives the keyboard to the pages.
    assert!(window.page_with_keyboard().is_some());
    window.press("desk.redo");
    window.press("desk.redo");
    assert_eq!(window.order(), [4, 5, 6, 3]);
    window.press("pages.do.reset");
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6]);
    assert!(!window.element("pages.do.reset").unwrap().is_enabled());
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.order(), [4, 5, 6, 3]);
}

#[test]
fn pages_are_moved_and_copied_with_the_mouse() {
    let mut window = organize("6 a.pdf");
    window.click_page(1, NONE);
    window.click_page(2, CTRL);
    let to = |window: &mut Window, held| {
        let (from, place) = (window.middle_of(1), window.middle_of(4));
        window.view.pointer_down(from, NONE);
        window
            .view
            .pointer_moved(point(place.x + 30.0, place.y), held);
        window.view.pointer_up(point(place.x + 30.0, place.y), held);
        window.settle();
    };
    to(&mut window, NONE);
    assert_eq!(window.order(), [3, 4, 1, 2, 5, 6]);
    assert_eq!(window.chosen(), [3, 4]);
    // One that is not among those selected goes alone.
    to(&mut window, CTRL);
    assert_eq!(window.order(), [3, 4, 1, 2, 3, 5, 6]);
    assert!(window.is_said("Duplicate, 1 page"));
}

#[test]
fn pages_of_other_files_go_where_they_are_left() {
    let mut window = organize("3 a.pdf");
    let other = place(&window.folder, "2 b.pdf");
    assert_eq!(
        window.home.could_drop(std::slice::from_ref(&other)),
        Some(DropKind::Between)
    );
    window.does(Event::Dropped(vec![other.clone()], Some(1)));
    assert_eq!(window.order(), [1, 1, 2, 2, 3]);
    assert_eq!(window.chosen(), [2, 3]);
    assert_eq!(window.page(2), "Page 2, page 1 of 2 b.pdf");
    assert!(window.is_said(&format!(
        "{}, 2 pages",
        text("app.pages.insert").trim_end_matches('…')
    )));
    let Content::Page(page) = window.element_of(2).content() else {
        panic!("a page")
    };
    assert_eq!(page.detail.as_deref(), Some("2 b · 1"));
    assert!(page.tint.is_some());
    // From the dialog they go after those selected.
    window.press("pages.do.insert");
    assert!(matches!(window.tasks.last(), Some(Task::ChooseFiles(_))));
    window.does(Event::FilesChosen(vec![other]));
    assert_eq!(window.order(), [1, 1, 2, 1, 2, 2, 3]);
    assert_eq!(window.chosen(), [4, 5]);
}

#[test]
fn without_pages_there_is_nothing_to_save() {
    let mut window = organize("2 a.pdf");
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    assert_eq!(window.name("pages.count"), "2 of 2 pages selected");
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(window.name("pages.none"), "There are no pages left.");
    assert!(!window.element("start").unwrap().is_enabled());
    window.press("desk.undo");
    assert_eq!(window.order(), [1, 2]);
}

#[test]
fn the_menu_of_the_pages_does_what_it_says() {
    let mut window = organize("3 a.pdf");
    let at = window.middle_of(2);
    window.view.menu_at(at);
    window.settle();
    assert_eq!(window.chosen(), [2]);
    let menu = window.menu();
    let later = menu
        .iter()
        .find(|(_, name, _)| name == text("app.action.later"));
    window.does(Event::MenuPicked(later.expect("in the menu").0));
    assert_eq!(window.order(), [1, 3, 2]);
}

#[test]
fn only_what_is_near_is_drawn_and_as_large_as_it_is_seen() {
    let mut window = organize("1000 a.pdf");
    let drawn = |window: &Window| std::mem::take(&mut *window.engine.drawn.lock().unwrap());
    let first = drawn(&window);
    assert!(first.len() < 60, "{}", first.len());
    window.pressing(ShortcutKey::Plus, CTRL);
    window.pressing(ShortcutKey::Plus, CTRL);
    assert_eq!(window.home.desk.page_width(), 191);
    assert!(drawn(&window).iter().all(|(_, pixels)| *pixels == 256));
    window.does(Event::Slid("pages.size".into(), 420.0));
    let large = drawn(&window);
    assert!(!large.is_empty());
    assert!(large.iter().all(|(_, pixels)| *pixels >= 512), "{large:?}");
    let slider = window.element("pages.size").unwrap().as_slider().copied();
    assert_eq!(slider.unwrap().value, 420.0);
    window.does(Event::Zoomed(PAGES.into(), -1.0));
    assert_eq!(window.home.desk.page_width(), 382);
}

#[test]
fn a_page_that_cannot_be_drawn_says_it() {
    let mut window = Window::new(&["3 a.pdf"]);
    window.engine.cannot_draw.lock().unwrap().push(1);
    window.press("tool.organize");
    assert_eq!(window.page(2), "Page 2, no preview");
    let sheet = window.element_of(2).as_sheet().unwrap();
    assert_eq!(sheet.symbol, Some(crate::ui::Icon::Question));
    assert!(window.element_of(2).tip().is_some());
    assert!(window.element_of(1).as_sheet().unwrap().symbol.is_none());
}

#[test]
fn moving_what_is_not_there_does_nothing() {
    let mut window = organize("3 a.pdf");
    let moved = Moved {
        keys: [99].into(),
        to: 0,
        is_copy: false,
    };
    window.does(Event::Moved(PAGES.into(), moved.clone()));
    window.does(Event::Moved(
        PAGES.into(),
        Moved {
            is_copy: true,
            ..moved
        },
    ));
    assert_eq!(window.order(), [1, 2, 3]);
}

#[test]
fn another_document_has_nothing_of_the_one_before() {
    let mut window = organize("900 a.pdf");
    window.key(Key::End);
    window.pressing(ShortcutKey::Letter('R'), CTRL);
    assert_eq!(window.chosen(), [900]);
    // The results take the place of the pages, which are found again as they were.
    window.press("start");
    window.finish_job();
    window.press("back");
    assert_eq!((window.chosen(), window.order().len()), (vec![900], 900));
    assert!(window.view.scrolled(&PAGES.into()) > 0.0);
    window
        .home
        .desk
        .remove(&window.home.desk.shown().iter().copied().collect());
    let other = place(&window.folder, "901 b.pdf");
    window.does(Event::Dropped(vec![other], None));
    assert!(window.chosen().is_empty());
    assert_eq!(window.view.scrolled(&PAGES.into()), 0.0);
}

#[test]
fn the_keyboard_is_on_the_pages_however_the_tool_is_chosen() {
    let mut window = Window::new(&["6 a.pdf"]);
    window.view.set_focus(&"search".into());
    window.does(Event::Edited("search".into(), "organize".into()));
    window.does(Event::Submitted("search".into()));
    assert_eq!(window.page_with_keyboard(), Some(1));
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    assert_eq!(window.chosen().len(), 6);

    // Also when the file is still being read, unless the person goes elsewhere.
    for goes in [false, true] {
        let mut window = Window::new(&[]);
        let file = place(&window.folder, "6 a.pdf");
        window.view.set_focus(&"tool.organize".into());
        window.home.handle(Event::Dropped(vec![file], None));
        window.home.handle(Event::Pressed("tool.organize".into()));
        window.show();
        assert!(!window.has(PAGES));
        if goes {
            window.view.set_focus(&"search".into());
            window
                .home
                .handle(Event::Edited("search".into(), "a".into()));
        }
        window.settle();
        assert_eq!(window.page_with_keyboard().is_none(), goes);
    }
}

#[test]
fn the_keyboard_comes_back_with_the_pages() {
    let mut window = organize("3 a.pdf");
    window.pressing(ShortcutKey::Letter('A'), CTRL);
    window.pressing(ShortcutKey::Delete, NONE);
    assert!(window.has("pages.none"));
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    assert_eq!(window.page_with_keyboard(), Some(1));
    assert_eq!(window.chosen(), [1, 2, 3]);
}

#[test]
fn the_same_keys_do_the_same_from_the_panel() {
    let mut window = organize("6 a.pdf");
    window.click_page(2, NONE);
    use_button(&mut window, "pages.do.rotate-right");
    window.pressing(ShortcutKey::Right, ALT_SHIFT);
    assert_eq!(window.order(), [1, 3, 2, 4, 5, 6]);
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(window.order(), [1, 3, 4, 5, 6]);
    assert_eq!(window.home.desk.shown().len(), 1, "the file is still there");
}

#[test]
fn every_page_has_its_own_picture() {
    let mut window = organize("9 a.pdf");
    let pictures = |window: &Window| {
        let sheet = |number| window.element_of(number).as_sheet().unwrap().clone();
        let picture = |number| sheet(number).picture.expect("drawn").0.rgba[0];
        (1..=4).map(picture).collect::<Vec<u8>>()
    };
    assert_eq!(pictures(&window), [0, 1, 2, 3]);
    window.click_page(1, NONE);
    window.pressing(ShortcutKey::Right, ALT_SHIFT);
    assert_eq!(pictures(&window), [1, 0, 2, 3]);
    window.pressing(ShortcutKey::Delete, NONE);
    assert_eq!(pictures(&window), [1, 2, 3, 4]);
}

/// Twice on the tool, Space must not choose a page that nobody has seen; after a page is deleted
/// it does what it always does there.
#[test]
fn space_on_a_page_right_after_a_change() {
    let mut window = organize("6 a.pdf");
    window.key_at_once(Key::Space, NONE);
    assert!(window.chosen().is_empty());
    window.key(Key::Home);
    window.pressing(ShortcutKey::Delete, NONE);
    window.key_at_once(Key::Space, CTRL);
    assert!(window.chosen().is_empty(), "the next one was selected");
    window.pressing(ShortcutKey::Letter('Z'), CTRL);
    window.key_at_once(Key::Space, NONE);
    assert_eq!(window.chosen(), [1]);
}

#[test]
fn a_page_has_nothing_to_open() {
    for tool in ["organize", "extract", "rotate", "split"] {
        let mut window = Window::new(&["6 a.pdf"]);
        use_button(&mut window, &format!("tool.{tool}"));
        window.tasks.clear();
        for number in 1..=4 {
            let id = window.home.pages_key(number - 1);
            window.view.set_focus(&id);
            window.key(Key::Enter);
            window.does(Event::Opened(id));
        }
        let opens = |task: &Task| matches!(task, Task::Open(_));
        assert!(!window.tasks.iter().any(opens), "{tool}");
    }
}

#[test]
fn the_keys_move_the_pages_by_a_page_a_row_and_a_screen() {
    let mut window = organize("90 a.pdf");
    let step = |window: &Window, key| window.home.step_of(key).unwrap() as usize;
    let row = step(&window, ShortcutKey::Down);
    let screen = step(&window, ShortcutKey::PageDown);
    assert!(row > 1 && screen > row);
    window.click_page(1, NONE);
    let mut place = 1;
    for (key, to) in [
        (ShortcutKey::Down, 1 + row),
        (ShortcutKey::Right, 2 + row),
        (ShortcutKey::Up, 2),
        (ShortcutKey::PageDown, 2 + screen),
        (ShortcutKey::Left, 1 + screen),
        (ShortcutKey::PageUp, 1),
        (ShortcutKey::End, 90),
        (ShortcutKey::Up, 90 - row),
        (ShortcutKey::Home, 1),
    ] {
        window.pressing(key, ALT_SHIFT);
        assert_eq!(window.chosen(), [to], "{key:?} from {place}");
        assert_eq!(window.order()[to - 1], 1);
        place = to;
    }
}

#[test]
fn a_document_that_changes_ends_what_was_being_dragged() {
    let mut window = organize("8 a.pdf");
    window.click_page(1, NONE);
    window.pressing(ShortcutKey::Delete, NONE);
    let (from, to) = (window.middle_of(1), window.middle_of(4));
    window.view.pointer_down(from, NONE);
    window.settle();
    window.view.pointer_moved(point(to.x + 30.0, to.y), NONE);
    window.settle();
    assert!(window.view.is_dragging());
    std::fs::write(window.folder.path().join("8 a.pdf"), "count:7").unwrap();
    window.does(Event::CameToFront);
    assert!(!window.view.is_dragging());
    window.view.pointer_up(to, NONE);
    window.settle();
    assert_eq!(window.order(), [1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn after_a_click_the_keyboard_answers_at_once() {
    let mut window = organize("6 a.pdf");
    assert!(window.view.is_sudden(), "it has just come here by itself");
    window.click_page(3, NONE);
    window.key_at_once(Key::Space, CTRL);
    assert!(window.chosen().is_empty());
}

/// A quick hand means every one of its clicks, as long as what is under it stays the same.
#[test]
fn quick_clicks_among_the_pages_all_count() {
    let mut window = organize("9 a.pdf");
    let quick = |window: &mut Window, at: Point, held: Held| {
        window.view.pointer_again(at, held);
        window.view.pointer_up(at, held);
        window.settle();
    };
    window.click_page(1, NONE);
    for number in [2, 3, 4] {
        let at = window.middle_of(number);
        quick(&mut window, at, CTRL);
    }
    assert_eq!(window.chosen(), [1, 2, 3, 4]);

    // One page after the other from the same place, which another takes each time.
    let mut window = organize("9 a.pdf");
    let (from, to) = (window.middle_of(1), window.middle_of(6));
    for _ in 0..3 {
        window.view.pointer_again(from, NONE);
        window.settle();
        window.view.pointer_moved(point(to.x + 30.0, to.y), NONE);
        window.settle();
        window.view.pointer_up(point(to.x + 30.0, to.y), NONE);
        window.settle();
    }
    assert_eq!(window.order(), [4, 5, 6, 1, 2, 3, 7, 8, 9]);

    let mut window = organize("9 a.pdf");
    window.click_page(1, NONE);
    for number in [2, 3, 4] {
        window.click_page(number, CTRL);
    }
    let turn = window.middle("pages.do.rotate-right");
    window.click(turn, false);
    for by in [0.0, 3.0, -2.0, 1.0] {
        quick(&mut window, point(turn.x + by, turn.y), NONE);
    }
    assert_eq!(
        window.page(1),
        "Page 1, rotated by 90°",
        "five turns are one"
    );
    let delete = window.middle("pages.do.delete");
    window.click(delete, false);
    quick(&mut window, delete, NONE);
    quick(&mut window, delete, NONE);
    assert_eq!(window.order(), [7, 8, 9]);

    let mut window = Window::new(&["9 a.pdf"]);
    use_button(&mut window, "tool.split");
    for page in [1, 2, 3] {
        let cut = window.middle(&format!("page.cut.{page}"));
        quick(&mut window, cut, NONE);
    }
    let cut = window.middle("page.cut.2");
    quick(&mut window, cut, NONE);
    let options = window.home.desk.options();
    let ranges = options.iter().find(|option| option.key == "ranges");
    assert_eq!(ranges.unwrap().value, "1, 2-3, 4-9".into());
}
