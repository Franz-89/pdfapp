//! Moving, resizing, turning and replacing what was already on the pages.

use std::path::PathBuf;
use std::time::Duration;

use pdfapp_core::{ErrorCode, Layer};
use pdfapp_desk::editor::*;
use pdfapp_page::{
    Change, Draw, Handle, ObjectId, PageKey, Piece, Point, Rect, Refusal, To, WhyNot,
};

use crate::bench::*;
use crate::editor::{NONE, PRIMARY, SHIFT};
use crate::editor_existing::{PLAIN, image, line, open_on, pieces};

/// The image of [`pieces`], from (300, 200) to (400, 260).
const IMAGE: (f64, f64) = (350.0, 230.0);

impl Bench {
    /// What is in hand, as it is painted now: the number of its look and the box around it.
    fn in_hand(&self) -> Vec<(u64, Rect)> {
        let frame = self.editor().frame();
        let marks = frame.pages.iter().flat_map(|page| &page.marks);
        let hands = marks.filter_map(|mark| match mark {
            Mark::Object { id, look, by } if *id > ObjectId(u64::MAX / 2) => {
                Some((look.id, look.bounds.unwrap().moved(*by)))
            }
            _ => None,
        });
        hands.collect()
    }

    /// Like a hand that moves while the engine works: nothing is waited for.
    fn press_at(&mut self, (x, y): (f64, f64)) {
        let pointer = self.pointer(x, y, NONE, 1);
        self.desk.edit(|editor| editor.press(pointer));
    }

    fn move_to(&mut self, (x, y): (f64, f64)) {
        // Without the guides.
        let pointer = self.pointer(x, y, PRIMARY, 1);
        self.desk.edit(|editor| editor.moved(pointer));
    }

    fn release_at(&mut self, (x, y): (f64, f64)) {
        let pointer = self.pointer(x, y, PRIMARY, 1);
        self.desk.edit(|editor| editor.release(pointer));
    }

    fn handle(&self, wanted: Handle) -> (f64, f64) {
        let frame = self.editor().frame();
        let mut found = frame.over.iter().filter_map(|over| match over {
            Over::Handle { handle, at } if *handle == wanted => Some(*at),
            _ => None,
        });
        let at = found.next().expect("the handle");
        let at = self.editor().view().to_page(PageKey(0), at);
        (at.x, at.y)
    }

    fn drag_quietly(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.press_at(from);
        self.settle();
        self.move_to(to);
        self.release_at(to);
        self.settle();
    }

    fn changes(&mut self) -> Vec<Change> {
        if self.editor().is_empty() {
            return Vec::new();
        }
        self.save();
        self.saved().changes
    }
}

fn near(a: Rect, b: Rect) -> bool {
    let sides = [
        a.left - b.left,
        a.top - b.top,
        a.right - b.right,
        a.bottom - b.bottom,
    ];
    sides.iter().all(|by| by.abs() < 0.01)
}

fn there() -> [u8; 4] {
    color_of(&pieces()[1])
}

#[test]
fn an_image_follows_the_hand_and_the_page_takes_it_when_it_stops() {
    let mut bench = open_on(pieces());
    bench.click(500.0, 500.0);
    let before = bench.editor().frame().pages;
    bench.press_at(IMAGE);
    bench.settle();
    // Pressed, and the page without it is there: nothing is seen to happen.
    assert_eq!(bench.editor().frame().pages, before);
    assert!(!bench.service.says().changed_areas.is_empty());

    bench.move_to((360.0, 240.0));
    assert_eq!(bench.seen(302.0, 202.0), PLAIN);
    let [(look, place)] = bench.in_hand()[..] else {
        panic!()
    };
    assert!(
        near(place, Rect::new(310.0, 210.0, 410.0, 270.0)),
        "{place:?}"
    );
    // From here on it is only the look that moves.
    bench.settle();
    let asked = bench.service.says().areas.len();
    for x in 0..50 {
        bench.move_to((360.0 + f64::from(x), 300.0));
        bench.settle();
        assert_eq!(bench.in_hand()[0].0, look);
    }
    assert_eq!(bench.service.says().areas.len(), asked);
    assert_eq!(bench.outlines(), 1);

    bench.release_at((410.0, 330.0));
    // The page is on its way: it is seen where it was left.
    assert!(near(
        bench.in_hand()[0].1,
        Rect::new(360.0, 300.0, 460.0, 360.0)
    ));
    assert_eq!(
        (bench.seen(410.0, 330.0), bench.seen(302.0, 202.0)),
        (PLAIN, PLAIN)
    );
    let mut steps = 0;
    while !bench.in_hand().is_empty() {
        assert_eq!(bench.seen(410.0, 330.0), PLAIN, "not twice");
        assert!(bench.step());
        steps += 1;
    }
    assert!(steps > 0);
    assert_eq!(bench.seen(410.0, 330.0), there());
    bench.settle();
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(moved) = &change.to else {
        panic!()
    };
    assert_eq!(moved.placement.center, Point::new(410.0, 330.0));
    assert_eq!(moved.image, None);
}

#[test]
fn until_the_page_without_it_comes_the_original_stays_under_it() {
    let mut bench = open_on(pieces());
    bench.press_at(IMAGE);
    bench.move_to((360.0, 330.0));
    assert_eq!(bench.seen(350.0, 230.0), there());
    assert_eq!(bench.in_hand(), [], "nothing to draw it with yet");
    assert_eq!(bench.outlines(), 1, "where it goes is seen");
    while bench.step() {}
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
    assert_eq!(bench.in_hand().len(), 1);
}

#[test]
fn a_click_changes_nothing() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    let before = bench.editor().frame().pages;
    for _ in 0..3 {
        bench.click(350.0, 230.0);
        assert_eq!(bench.editor().frame().pages, before);
    }
    // Nor does a drag that ends where it began, or is given up.
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((400.0, 300.0));
    bench.move_to(IMAGE);
    bench.release_at(IMAGE);
    assert_eq!(bench.editor().frame().pages, before, "at once");
    bench.settle();
    bench.press_at(IMAGE);
    bench.move_to((400.0, 300.0));
    bench.settle();
    bench.edit(Editor::give_up);
    assert_eq!(bench.editor().frame().pages, before);
    assert!(!bench.editor().is_unsaved());
    assert!(!bench.editor().can(Command::Undo));
}

#[test]
fn undo_while_the_page_is_on_its_way() {
    let mut bench = open_on(pieces());
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((360.0, 430.0));
    bench.release_at((360.0, 430.0));
    bench.step();
    bench.desk.edit(|editor| editor.run(Command::Undo));
    loop {
        // Once, and where it was.
        let place = Rect::new(300.0, 200.0, 400.0, 260.0);
        let hands = bench.in_hand();
        let in_page = bench.seen(350.0, 230.0) == there();
        assert!(in_page == hands.is_empty());
        assert!(hands.iter().all(|(_, one)| near(*one, place)));
        assert_eq!(bench.seen(360.0, 430.0), PLAIN);
        if !bench.step() {
            break;
        }
    }
    assert_eq!(bench.in_hand(), []);
    bench.edit(|editor| editor.run(Command::Redo));
    assert_eq!(bench.seen(360.0, 430.0), there());
}

#[test]
fn an_image_has_the_handles_of_one_that_was_added() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    let corner = bench.handle(Handle::BottomRight);
    assert_eq!(corner, (400.0, 260.0));
    assert!(matches!(
        bench.editor().cursor(bench.at(400.0, 260.0)),
        Cursor::Resize(_)
    ));
    bench.drag_quietly(corner, (500.0, 320.0));
    assert_eq!(bench.seen(495.0, 315.0), there());
    let top = bench.handle(Handle::Rotate);
    // Down to the right of its middle: a quarter of a turn.
    bench.drag_quietly(top, (550.0, 260.0));
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    assert_eq!(now.placement.center, Point::new(400.0, 260.0));
    let size = now.placement.size;
    assert!((size.width - 200.0).abs() < 1e-6 && (size.height - 120.0).abs() < 1e-6);
    assert_eq!(now.placement.angle, 90.0);
    // Three gestures would be three steps: here two.
    assert!(bench.run(Command::Undo) && bench.run(Command::Undo));
    assert!(!bench.editor().can(Command::Undo));
}

#[test]
fn a_line_is_moved_and_scaled_with_its_own_letters() {
    let mut bench = open_on(pieces());
    bench.press_at((120.0, 107.0));
    bench.settle();
    assert_eq!(bench.service.says().letters_asked.len(), 1);
    assert!(bench.service.says().alone.is_empty());
    bench.move_to((150.0, 157.0));
    let [(_, place)] = bench.in_hand()[..] else {
        panic!()
    };
    // The first letter: a square on the baseline.
    assert!((place.left - 130.0).abs() < 0.01 && (place.bottom - 161.0).abs() < 0.01);
    let frame = bench.editor().frame();
    let is_line = |mark: &Mark| {
        matches!(mark, Mark::Object { look, .. }
            if look.draws.len() == 8 && look.draws.iter().all(|d| matches!(d, Draw::Fill { .. })))
    };
    assert!(frame.pages[0].marks.iter().any(is_line));
    bench.release_at((150.0, 157.0));
    bench.settle();

    let corner = bench.handle(Handle::BottomRight);
    let start = Point::new(130.0, 161.0);
    let to = start + (Point::new(corner.0, corner.1) - start) * 2.0;
    bench.drag_quietly(corner, (to.x, to.y));
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Line(now) = &change.to else { panic!() };
    assert_eq!(now.moved, Point::new(30.0, 50.0));
    assert!((now.scale - 2.0).abs() < 1e-6);
    assert_eq!((now.text.as_ref(), now.color), (None, None));
}

#[test]
fn letters_without_outlines_are_a_picture() {
    let mut bench = open_on(pieces());
    bench.service.says().has_no_outlines = true;
    bench.press_at((120.0, 107.0));
    bench.settle();
    let says = bench.service.says().alone.clone();
    assert_eq!(says, [(pieces()[0].id, 2.0)], "as sharp as the window");
    bench.move_to((120.0, 207.0));
    let frame = bench.editor().frame();
    let image = frame.pages[0].marks.iter().find_map(|mark| match mark {
        Mark::Object { look, .. } => match look.draws[..] {
            [Draw::Image { image, .. }] => Some(image),
            _ => None,
        },
        _ => None,
    });
    // An app asks for its pixels as for those of any other image.
    let picture = bench.editor().picture(image.unwrap()).unwrap();
    assert_eq!(picture.bitmap.rgba[..4], color_of(&pieces()[0]));
}

#[test]
fn a_piece_that_cannot_be_drawn_alone_is_still_moved() {
    let mut bench = open_on(pieces());
    bench.service.says().loses_alone = true;
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((350.0, 330.0));
    bench.settle();
    assert_eq!(bench.in_hand(), []);
    // It is seen where it was, and where it goes is an outline.
    assert_eq!(bench.seen(350.0, 230.0), there());
    assert_eq!(bench.outlines(), 1);
    bench.release_at((350.0, 330.0));
    bench.settle();
    assert_eq!(bench.seen(350.0, 330.0), there());
}

#[test]
fn the_page_waits_for_the_last_key() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.service.says().changed_areas.clear();
    for _ in 0..5 {
        bench
            .desk
            .edit(|editor| editor.run(Command::Nudge(10.0, 0.0)));
        while bench.step() {}
    }
    assert!(near(
        bench.in_hand()[0].1,
        Rect::new(350.0, 200.0, 450.0, 260.0)
    ));
    let is_gone = |changes: &[Change]| changes.iter().all(|change| change.to == To::Gone);
    let says = bench.service.says().changed_areas.clone();
    assert!(says.iter().all(|(_, changes)| is_gone(changes)));
    bench.rest();
    assert_eq!(bench.in_hand(), []);
    assert_eq!(bench.seen(440.0, 230.0), there());
    // One step for all of them.
    assert!(bench.run(Command::Undo));
    assert_eq!(bench.seen(302.0, 230.0), there());
    assert!(!bench.editor().can(Command::Undo));

    bench.edit(|editor| editor.run(Command::Grow(10.0, 0.0)));
    bench.edit(|editor| editor.run(Command::Turn(90.0)));
    bench.rest();
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    assert_eq!(now.placement.angle, 90.0);
    assert!((now.placement.size.width - 110.0).abs() < 1e-6);
    assert!((now.placement.size.height - 66.0).abs() < 1e-6);
}

#[test]
fn a_zoom_beside_the_keys_still_ends() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench
        .desk
        .edit(|editor| editor.zoom_to(2.0, Point::new(0.0, 0.0)));
    bench.edit(|editor| editor.run(Command::Nudge(1.0, 0.0)));
    bench.rest();
    let sharp = 2.0 * SCREEN_SCALE;
    let says = bench.service.says();
    assert!(says.areas.iter().any(|area| area.scale == sharp));
}

const SCREEN_SCALE: f64 = 2.0;

#[test]
fn a_page_zoomed_in_the_middle_of_a_drag_becomes_sharp() {
    let mut bench = open_on(pieces());
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((350.0, 330.0));
    bench.edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
    bench.rest();
    let frame = bench.editor().frame();
    let mut tiles = frame.pages[0].marks.iter().filter_map(|mark| match mark {
        Mark::Tile(tile) => Some(tile),
        _ => None,
    });
    // As many pixels as on the screen.
    let is_sharp =
        |tile: &Tile| tile.from.size().width >= tile.to.size().width * SCREEN_SCALE - 0.1;
    assert!(tiles.all(is_sharp));
}

#[test]
fn nothing_goes_out_of_the_page_for_good() {
    let mut bench = open_on(pieces());
    bench.drag_quietly(IMAGE, (2000.0, 230.0));
    bench.edit(|editor| editor.run(Command::Nudge(500.0, 0.0)));
    bench.rest();
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    assert!(now.placement.bounds().left <= 585.0 + 1e-6);
}

#[test]
fn what_cannot_be_moved_is_only_selected() {
    let mut all = pieces();
    all[1].refused = [
        pdfapp_page::Action::Move,
        pdfapp_page::Action::Resize,
        pdfapp_page::Action::Turn,
        pdfapp_page::Action::Replace,
    ]
    .map(|action| Refusal {
        action,
        why: WhyNot::SharedMask,
    })
    .into();
    let mut bench = open_on(all);
    bench.drag_quietly(IMAGE, (400.0, 400.0));
    assert_eq!(bench.outlines(), 1);
    assert!(!bench.editor().is_unsaved());
    let over = bench.editor().frame().over;
    assert!(!over.iter().any(|over| matches!(over, Over::Handle { .. })));
    for command in [
        Command::Nudge(1.0, 0.0),
        Command::Grow(1.0, 0.0),
        Command::Turn(90.0),
        Command::ReplaceImage,
    ] {
        assert!(!bench.run(command), "{command:?}");
    }
    let buttons = bench.editor().panel().buttons;
    let commands: Vec<Command> = buttons.iter().map(|item| item.command).collect();
    assert_eq!(commands, [Command::Delete]);
}

#[test]
fn an_image_is_replaced_by_one_the_person_chooses() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.said();
    let panel = bench.editor().panel();
    let first = &panel.buttons[0];
    assert_eq!(first.command, Command::ReplaceImage);
    assert!(bench.run(Command::ReplaceImage));
    assert_eq!(bench.said(), [Event::ChooseImages]);
    let new = bench.real_image("new.png");
    bench.edit(|editor| editor.add_images(vec![new], None));
    assert_eq!(bench.added().len(), 2, "nothing is added");
    let name = "Image of the document, page 1";
    let said = Event::Say(text("app.editor.said.replaced", &[name]));
    assert!(bench.said().contains(&said));
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    // As a page of the false engine, whole in a box of 100 by 60.
    assert_eq!(now.image, Some(pdfapp_page::ImageRef(0)));
    let size = now.placement.size;
    let expected = 60.0 * 595.0 / 842.0;
    assert!((size.width - expected).abs() < 0.1 && (size.height - 60.0).abs() < 0.1);
    assert_eq!(now.placement.center, Point::new(350.0, 230.0));
    let says = bench.service.says();
    assert_eq!(
        says.job.as_ref().unwrap().inputs.len(),
        2,
        "the image goes too"
    );
}

#[test]
fn an_image_dropped_or_chosen_later_does_not_replace() {
    let mut bench = open_on(pieces());
    let new = bench.real_image("new.png");
    bench.click(350.0, 230.0);
    bench.run(Command::ReplaceImage);
    // The person closed the chooser and went on with something else.
    bench.click(500.0, 500.0);
    bench.click(350.0, 230.0);
    bench.edit(|editor| editor.add_images(vec![new.clone()], None));
    assert_eq!(bench.added().len(), 3);
    bench.click(350.0, 230.0);
    bench.run(Command::ReplaceImage);
    let at = bench.at(100.0, 500.0);
    bench.edit(|editor| editor.add_images(vec![new], Some(at)));
    assert_eq!(bench.added().len(), 4);
}

#[test]
fn a_piece_taken_while_another_settles_loses_neither() {
    let mut all = pieces();
    all.push(image(2, Rect::new(100.0, 400.0, 200.0, 460.0)));
    let mut bench = open_on(all.clone());
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((350.0, 330.0));
    bench.release_at((350.0, 330.0));
    bench.press_at((150.0, 430.0));
    bench.move_to((150.0, 530.0));
    let mut hands = bench.in_hand().len();
    loop {
        let first = bench.seen(350.0, 330.0) == color_of(&all[1]);
        let place = Rect::new(300.0, 300.0, 400.0, 360.0);
        let is_held = bench.in_hand().iter().any(|(_, one)| near(*one, place));
        assert!(first != is_held, "once");
        if !bench.step() {
            break;
        }
        hands = bench.in_hand().len();
    }
    assert_eq!(hands, 1);
    bench.release_at((150.0, 530.0));
    bench.settle();
    assert_eq!(bench.seen(350.0, 330.0), color_of(&all[1]));
    assert_eq!(bench.seen(150.0, 530.0), color_of(&all[2]));
}

#[test]
fn a_page_that_is_lost_leaves_the_piece_where_it_was_put() {
    let mut bench = open_on(pieces());
    bench.press_at(IMAGE);
    bench.settle();
    let told = Event::Tell(text("app.editor.change-not-drawn", &[]));
    bench.service.says().refuses_changes = Some(ErrorCode::RenderFailed);
    bench.press_at((120.0, 107.0));
    bench.move_to((120.0, 507.0));
    bench.rest();
    assert!(!bench.said().contains(&told), "not in the middle of it");
    bench.edit(Editor::give_up);
    bench.press_at(IMAGE);
    bench.move_to((350.0, 330.0));
    bench.release_at((350.0, 330.0));
    bench.rest();
    let [(_, place)] = bench.in_hand()[..] else {
        panic!()
    };
    assert!(near(place, Rect::new(300.0, 300.0, 400.0, 360.0)));
    assert!(bench.said().contains(&told));
    assert_eq!(bench.changes().len(), 1);
}

/// The answers come in any order: the piece is seen after each of them.
#[test]
fn a_piece_is_seen_from_the_press_to_the_end_whatever_comes_first() {
    for (index, from) in [(1, IMAGE), (0, (120.0, 107.0))] {
        for (is_last_first, is_lost) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut bench = open_on(pieces());
            let color = color_of(&pieces()[index]);
            bench.service.says().loses_alone = is_lost;
            bench.press_at(from);
            bench.move_to((from.0, from.1 + 200.0));
            let mut has_been_in_hand = false;
            loop {
                let is_in_page = bench.seen(from.0, from.1) == color;
                has_been_in_hand |= !bench.in_hand().is_empty();
                assert!(is_in_page || !bench.in_hand().is_empty());
                let last = bench.background.waiting().saturating_sub(1);
                if !bench.step_at(if is_last_first { last } else { 0 }) {
                    break;
                }
            }
            assert_eq!(has_been_in_hand, !is_lost);
            assert_eq!(bench.seen(from.0, from.1) == color, is_lost);
        }
    }
}

/// Four images, each in a row of its own and as wide as no other, so that each is known wherever it is.
#[test]
fn no_piece_is_ever_out_of_sight_whatever_is_done() {
    let mut seed = 0x51_u64;
    let mut below = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let widths = [30.0, 40.0, 50.0, 60.0];
    let row = |i: usize| 50.0 + 150.0 * i as f64;
    let is_it = |i: usize, (_, place): &(u64, Rect)| (place.size().width - widths[i]).abs() < 0.1;
    let all: Vec<Piece> = (0..4)
        .map(|i| {
            let place = Rect::new(60.0, row(i), 60.0 + widths[i], row(i) + 40.0);
            image(i as u32, place)
        })
        .collect();
    for session in 0..60 {
        let mut bench = open_on(all.clone());
        let mut held: Option<usize> = None;
        let mut gestures = 0;
        let mut log = Vec::new();
        for _ in 0..40 {
            let x = 60.0 + below(400) as f64;
            log.push(format!("held {held:?} x {x}"));
            match (below(8), held) {
                (0..=2, None) => {
                    // Wherever it is now.
                    let i = below(4) as usize;
                    let hands = bench.in_hand();
                    let hand = hands.iter().find(|one| is_it(i, one));
                    let frame = bench.editor().frame();
                    let y = row(i) + 20.0;
                    let mut along = (30..290).map(|x| f64::from(x) * 2.0);
                    let color = color_of(&all[i]);
                    let is_there = |x: &f64| bench.seen_in(&frame, Layer::Page, *x, y) == color;
                    let x = match hand {
                        Some((_, place)) => Some(place.center().x),
                        None => along.find(is_there).map(|x| x + widths[i] / 2.0),
                    };
                    bench.press_at((x.expect("it is somewhere"), y));
                    held = Some(i);
                }
                (0..=4, Some(i)) => bench.move_to((x, row(i) + 20.0)),
                (5 | 6, Some(i)) => {
                    bench.release_at((x, row(i) + 20.0));
                    held = None;
                }
                (7, None) => {
                    let all = [Command::Undo, Command::Redo, Command::Nudge(5.0, 0.0)];
                    let command = all[below(3) as usize];
                    bench.desk.edit(|editor| editor.run(command));
                }
                _ => {}
            }
            gestures += 1;
            for _ in 0..below(4) {
                let number = below(8) as usize;
                bench.step_at(number);
                log.push(format!("answer {number}"));
                bench.check_painted();
                let (frame, hands) = (bench.editor().frame(), bench.in_hand());
                for (i, piece) in all.iter().enumerate() {
                    let y = row(i) + 20.0;
                    let mut along = (30..290).map(|x| f64::from(x) * 2.0);
                    let color = color_of(piece);
                    let is_in_page =
                        along.any(|x| bench.seen_in(&frame, Layer::Page, x, y) == color);
                    let is_in_hand = hands.iter().any(|one| is_it(i, one));
                    assert!(
                        is_in_page || is_in_hand,
                        "{i} in session {session} {hands:?} {log:?}"
                    );
                }
            }
        }
        // One picture for each piece: nothing is asked twice.
        assert!(gestures >= 40 && bench.service.says().alone.len() <= all.len());
    }
}

#[test]
fn an_image_that_comes_in_the_middle_of_a_drag_stays() {
    let mut bench = open_on(pieces());
    let new = bench.real_image("new.png");
    bench.click(350.0, 230.0);
    bench.run(Command::ReplaceImage);
    bench.desk.edit(|editor| editor.add_images(vec![new], None));
    bench.press_at(IMAGE);
    bench.move_to((350.0, 300.0));
    bench.settle();
    // It is seen at once, where the hand has it.
    let [(_, place)] = bench.in_hand()[..] else {
        panic!()
    };
    assert_eq!(place.center().y, 300.0);
    assert!((place.size().height - 60.0).abs() < 0.1 && place.size().width < 50.0);
    bench.move_to((350.0, 330.0));
    bench.release_at((350.0, 330.0));
    bench.rest();
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    assert!(now.image.is_some());
    assert_eq!(now.placement.center, Point::new(350.0, 330.0));
    assert!(now.placement.size.width < 50.0);
    // Two steps: the place, and then the image.
    bench.run(Command::Undo);
    let image = |change: &Change| match &change.to {
        To::Picture(now) => (now.image.is_some(), now.placement.center),
        _ => panic!(),
    };
    assert_eq!(image(&bench.changes()[0]), (true, Point::new(350.0, 230.0)));
    bench.run(Command::Undo);
    assert!(bench.editor().is_empty());
}

/// It may be the fault of something else that the worker has died.
#[test]
fn what_a_dead_worker_did_not_draw_is_asked_for_when_the_piece_is_taken_again() {
    let mut bench = open_on(pieces());
    bench.click(500.0, 500.0);
    bench.press_at(IMAGE);
    bench.service.says().loses = 1;
    bench.settle();
    bench.move_to((350.0, 330.0));
    bench.rest();
    assert_eq!(bench.in_hand(), []);
    assert!(bench.service.says().alone.is_empty(), "not in the meantime");
    bench.release_at(IMAGE);
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((350.0, 330.0));
    bench.settle();
    assert_eq!(bench.in_hand().len(), 1);
}

#[test]
fn a_sharper_picture_is_asked_for_once() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.rest();
    let at = Point::new(300.0, 230.0);
    bench.edit(|editor| editor.zoom_to(4.0, at));
    bench.rest();
    let before = bench.service.says().alone.len();
    for _ in 0..40 {
        bench
            .desk
            .edit(|editor| editor.run(Command::Nudge(1.0, 0.0)));
        bench.desk.pump();
    }
    bench.rest();
    let says = bench.service.says();
    let new = &says.alone[before..];
    assert_eq!(new, [(pieces()[1].id, 8.0)]);
}

#[test]
fn the_picture_of_a_large_piece_has_a_limit() {
    let mut bench = open_on(vec![image(0, Rect::new(20.0, 20.0, 520.0, 420.0))]);
    bench.edit(|editor| editor.zoom_to(8.0, Point::new(0.0, 0.0)));
    bench.press_at((100.0, 100.0));
    bench.rest();
    let scale = bench.service.says().alone.last().unwrap().1;
    assert!(scale * 500.0 <= 2048.0 && scale * 500.0 > 2040.0, "{scale}");
}

/// While one settles and another is moved, an app has nothing to paint again.
#[test]
fn looks_do_not_change_while_two_pieces_are_in_hand() {
    let mut all = pieces();
    all.push(image(2, Rect::new(100.0, 400.0, 200.0, 460.0)));
    let mut bench = open_on(all);
    bench.press_at(IMAGE);
    bench.settle();
    bench.service.says().refuses_changes = Some(ErrorCode::RenderFailed);
    bench.move_to((350.0, 330.0));
    bench.release_at((350.0, 330.0));
    bench.press_at((150.0, 430.0));
    bench.settle();
    let looks = |bench: &mut Bench, x: f64| {
        bench.move_to((x, 530.0));
        let looks = bench.in_hand().into_iter().map(|(look, _)| look);
        looks.collect::<Vec<u64>>()
    };
    let first = looks(&mut bench, 160.0);
    assert_eq!(first.len(), 2);
    for x in 0..5 {
        assert_eq!(looks(&mut bench, 170.0 + f64::from(x)), first);
    }
}

#[test]
fn all_that_is_moved_is_seen_on_a_page_that_cannot_be_drawn() {
    let row = |i: u32| 20.0 + 60.0 * f64::from(i);
    let all = (0..12).map(|i| image(i, Rect::new(60.0, row(i), 100.0, row(i) + 20.0)));
    let mut bench = open_on(all.collect());
    bench.service.says().refuses_changes = Some(ErrorCode::RenderFailed);
    for i in 0..12 {
        bench.drag_quietly((80.0, row(i) + 10.0), (300.0, row(i) + 10.0));
        bench.rest();
    }
    assert_eq!(bench.in_hand().len(), 12);
    let numbers: std::collections::HashSet<u64> =
        bench.in_hand().iter().map(|(look, _)| *look).collect();
    assert_eq!(numbers.len(), 12);
}

#[test]
fn what_may_not_be_deleted_is_never_taken_out_of_the_page() {
    let mut all = pieces();
    all[1].refused = vec![Refusal {
        action: pdfapp_page::Action::Delete,
        why: WhyNot::SharedMask,
    }];
    let mut bench = open_on(all);
    bench.press_at(IMAGE);
    bench.settle();
    bench.move_to((350.0, 430.0));
    bench.settle();
    assert_eq!(bench.in_hand().len(), 1);
    assert_eq!(bench.seen(350.0, 230.0), there());
    let says = bench.service.says();
    let mut changes = says.changed_areas.iter().flat_map(|(_, changes)| changes);
    assert!(changes.all(|change| change.to != To::Gone));
}

/// The end of the wait after one key is not that after the next.
#[test]
fn the_wait_after_a_key_is_its_own() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    let nudge = |bench: &mut Bench| {
        bench
            .desk
            .edit(|editor| editor.run(Command::Nudge(1.0, 0.0)));
        bench.background.advance(Duration::from_millis(100));
        for _ in 0..30 {
            bench.step();
        }
    };
    // The first wait ends in the middle of the second.
    nudge(&mut bench);
    nudge(&mut bench);
    assert_eq!(bench.in_hand().len(), 1, "it may be pressed again");
    bench.rest();
    assert_eq!(bench.in_hand(), []);
}

#[test]
fn an_image_grows_from_its_corner_and_turns_round_and_round() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.edit(|editor| editor.run(Command::Grow(10.0, 0.0)));
    bench.rest();
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    let bounds = now.placement.bounds();
    assert!((bounds.left - 300.0).abs() < 1e-6 && (bounds.top - 200.0).abs() < 1e-6);
    for _ in 0..9 {
        bench.edit(|editor| editor.run(Command::Turn(90.0)));
    }
    bench.rest();
    let To::Picture(now) = bench.changes()[0].to.clone() else {
        panic!()
    };
    assert_eq!(now.placement.angle, 90.0);
}

#[test]
fn the_letters_of_another_line_are_not_taken() {
    let mut bench = open_on(pieces());
    bench.service.says().letters_say = Some("Total 999".to_owned());
    bench.press_at((120.0, 107.0));
    bench.settle();
    bench.move_to((120.0, 207.0));
    // It is a picture then.
    let frame = bench.editor().frame();
    let is_picture = |mark: &Mark| matches!(mark, Mark::Object { look, .. } if matches!(look.draws[..], [Draw::Image { .. }]));
    assert!(frame.pages[0].marks.iter().any(is_picture));
}

/// The images of what is added and of what is replaced are in one list, without those not used any more.
#[test]
fn each_image_is_saved_with_its_own_number() {
    let mut all = pieces();
    all.push(image(2, Rect::new(100.0, 400.0, 200.0, 460.0)));
    let mut bench = open_on(all);
    let names = ["one.png", "two.png", "three.png", "four.png"];
    let [one, two, three, four] = names.map(|name| bench.real_image(name));
    let replace = |bench: &mut Bench, new: PathBuf| {
        bench.click(350.0, 230.0);
        bench.run(Command::ReplaceImage);
        bench.edit(|editor| editor.add_images(vec![new], None));
        bench.rest();
    };
    // The first two are not used in the end.
    replace(&mut bench, one.clone());
    replace(&mut bench, one);
    replace(&mut bench, two.clone());
    bench.click(150.0, 430.0);
    bench.run(Command::ReplaceImage);
    bench.edit(|editor| editor.add_images(vec![four.clone()], None));
    bench.rest();
    let at = bench.at(300.0, 600.0);
    bench.edit(|editor| editor.add_images(vec![three.clone()], Some(at)));
    let changes = bench.changes();
    let saved = bench.saved();
    let pdfapp_page::Content::Image(added) = &saved.objects[0].content else {
        panic!()
    };
    let says = bench.service.says();
    let files: Vec<PathBuf> = says.job.as_ref().unwrap().inputs[1..]
        .iter()
        .map(|input| input.path.clone())
        .collect();
    let file = |number: pdfapp_page::ImageRef| files[number.0 as usize].file_name().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(file(*added), "three.png");
    let new = changes.iter().map(|change| file(change.image().unwrap()));
    assert_eq!(new.collect::<Vec<_>>(), ["two.png", "four.png"]);
    // And the pages were drawn with these files.
    let drawn = says.new_images.iter().map(String::as_str);
    assert_eq!(
        drawn.collect::<Vec<_>>(),
        ["four.png", "one.png", "two.png"]
    );
}

/// It goes back up there while the person looks at where it had been brought, and down again.
#[test]
fn undo_scrolls_to_where_a_piece_goes() {
    let mut bench = open_on(pieces());
    bench.drag_quietly(IMAGE, (350.0, 700.0));
    bench.edit(|editor| editor.zoom_to(2.0, Point::new(350.0, 700.0)));
    let is_in_sight = |bench: &Bench, y: f64| {
        let at = bench.at(350.0, y);
        (0.0..800.0).contains(&at.y)
    };
    // The window does not show both.
    bench.edit(|editor| editor.go_to(PageKey(0)));
    bench.edit(|editor| editor.scroll_by(0.0, 900.0));
    assert!(is_in_sight(&bench, 700.0) && !is_in_sight(&bench, 230.0));
    bench.run(Command::Undo);
    assert!(is_in_sight(&bench, 230.0));
}

/// What was on its way to its place is only in the page of the new document: nothing is drawn alone for it.
#[test]
fn nothing_is_in_hand_when_the_document_is_another_one() {
    let mut bench = open_on(pieces());
    bench.press_at(IMAGE);
    bench.settle();
    bench.service.says().is_changed = true;
    bench.move_to((350.0, 330.0));
    bench.release_at((350.0, 330.0));
    assert_eq!(bench.in_hand().len(), 1);
    bench.settle();
    assert!(bench.editor().is_outdated());
    bench.service.says().is_changed = false;
    bench.service.says().alone.clear();
    bench.desk.accept_new_document();
    bench.settle();
    bench.rest();
    assert_eq!(bench.seen(350.0, 330.0), there());
    assert!(bench.service.says().alone.is_empty());
}

/// An app keeps what it made of a picture by its number.
#[test]
fn another_document_has_nothing_in_hand_and_its_pictures_have_other_numbers() {
    let mut bench = open_on(pieces());
    let number = |bench: &mut Bench| {
        bench.press_at(IMAGE);
        bench.settle();
        bench.move_to((350.0, 330.0));
        let frame = bench.editor().frame();
        let mut found = frame.pages[0].marks.iter().filter_map(|mark| match mark {
            Mark::Object { look, .. } => match look.draws[..] {
                [Draw::Image { image, .. }] => Some(image),
                _ => None,
            },
            _ => None,
        });
        found.next().expect("in hand")
    };
    let first = number(&mut bench);
    bench.service.says().is_changed = true;
    bench.edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
    bench.rest();
    assert!(bench.editor().is_outdated());
    bench.service.says().is_changed = false;
    bench.desk.accept_new_document();
    bench.settle();
    bench.rest();
    bench.edit(|editor| editor.zoom_to(1.0, Point::new(0.0, 0.0)));
    bench.edit(|editor| editor.go_to(PageKey(0)));
    bench.rest();
    assert_eq!(bench.in_hand(), []);
    assert_ne!(number(&mut bench), first);
}

/// Pieces are taken, moved, given up and deleted while the answers come in their own time.
#[test]
fn every_piece_is_seen_where_it_is() {
    let mut seed = 0xa11_u64;
    let mut below = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let all: Vec<Piece> = vec![
        line(0, "Total 100", 60.0, 60.0),
        image(1, Rect::new(300.0, 200.0, 360.0, 240.0)),
        image(2, Rect::new(100.0, 300.0, 160.0, 340.0)),
    ];
    for _ in 0..60 {
        let mut bench = open_on(all.clone());
        let mut is_pressed = false;
        for _ in 0..40 {
            let at = (40.0 + below(400) as f64, 40.0 + below(600) as f64);
            match below(10) {
                0..=2 if !is_pressed => {
                    // On a piece, wherever it is now.
                    let index = below(3) as usize;
                    if let Some(place) = bench.place_of(&all[index]) {
                        let center = place.center();
                        bench.press_at((center.x, center.y));
                        is_pressed = true;
                    }
                }
                0..=4 if is_pressed => bench.move_to(at),
                5 | 6 if is_pressed => {
                    bench.release_at(at);
                    is_pressed = false;
                }
                7 => {
                    bench.desk.edit(Editor::give_up);
                    is_pressed = false;
                }
                8 if !is_pressed => {
                    let command = [
                        Command::Undo,
                        Command::Redo,
                        Command::Nudge(10.0, 0.0),
                        Command::Delete,
                    ][below(4) as usize];
                    bench.desk.edit(|editor| editor.run(command));
                }
                _ => {}
            }
            for _ in 0..below(4) {
                bench.step();
            }
        }
        if is_pressed {
            bench.desk.edit(Editor::give_up);
        }
        bench.settle();
        bench.rest();
        assert_eq!(bench.in_hand(), []);
        let changes = bench.changes();
        for piece in &all {
            let change = changes.iter().find(|change| change.piece == piece.id);
            let spot = piece.spot(change.map(|change| &change.to), None);
            let Some(place) = spot.and_then(|spot| Rect::around(spot.quad.0)) else {
                continue;
            };
            // Those that are painted later can be over it.
            let over = all.iter().filter(|other| other.id.index > piece.id.index);
            let is_under = over.into_iter().any(|other| {
                let change = changes.iter().find(|change| change.piece == other.id);
                let spot = other.spot(change.map(|change| &change.to), None);
                let around = spot.and_then(|spot| Rect::around(spot.quad.0));
                around.is_some_and(|around| around.contains(place.center()))
            });
            if !is_under {
                let center = place.center();
                assert_eq!(bench.seen(center.x, center.y), color_of(piece));
            }
        }
    }
}

impl Bench {
    /// Where the test can press to take a piece: `None` when it is gone, or not on top.
    fn place_of(&self, piece: &Piece) -> Option<Rect> {
        let color = color_of(piece);
        let (step, frame) = (10.0, self.editor().frame());
        for y in 0..84 {
            for x in 0..59 {
                let at = (f64::from(x) * step + 5.0, f64::from(y) * step + 5.0);
                if self.seen_in(&frame, Layer::Page, at.0, at.1) == color {
                    let point = Point::new(at.0 + 1.0, at.1 + 1.0);
                    return Rect::around([point]);
                }
            }
        }
        None
    }

    fn real_image(&mut self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        std::fs::write(&path, "an image").unwrap();
        path
    }
}

#[test]
fn with_shift_it_goes_straight() {
    let mut bench = open_on(pieces());
    // Without it being selected first, Shift is for what was added.
    bench.drag_with(IMAGE, (450.0, 240.0), SHIFT);
    assert!(!bench.editor().is_unsaved());
    bench.click(350.0, 230.0);
    bench.drag_with(IMAGE, (450.0, 240.0), SHIFT);
    let [change] = &bench.changes()[..] else {
        panic!()
    };
    let To::Picture(now) = &change.to else {
        panic!()
    };
    assert_eq!(now.placement.center.y, 230.0);
}
