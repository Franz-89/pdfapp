//! What was already on the pages, as an app shows it and changes it.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use pdfapp_core::{ErrorCode, FileOutcome, JobEvent, Layer};
use pdfapp_desk::editor::*;
use pdfapp_page::{
    Color, Line, PageKey, Picture, Piece, PieceId, PieceKind, Point, Quad, Rect, Refusal, To,
    WhyNot,
};

use crate::bench::*;
use crate::editor::{NONE, open_with};

pub const PLAIN: [u8; 4] = [200; 4];

fn id(page: u32, index: u32) -> PieceId {
    let page = PageKey(page);
    PieceId { page, index }
}

pub fn image(index: u32, place: Rect) -> Piece {
    let is_page = place.size().width > 500.0;
    Piece {
        id: id(0, index),
        quad: place.into(),
        kind: PieceKind::Picture(Picture {
            pixels: (300, 200),
            whole: place.into(),
            is_page,
            is_shaped: false,
        }),
        refused: Vec::new(),
    }
}

pub fn line(index: u32, words: &str, left: f64, top: f64) -> Piece {
    let place = Rect::new(left, top, left + 8.0 * words.len() as f64, top + 14.0);
    Piece {
        id: id(0, index),
        quad: Quad::from(place),
        kind: PieceKind::Line(Line {
            text: words.into(),
            size: 12.0,
            is_one_size: true,
            color: Some(Color::BLACK),
            is_one_color: true,
            is_cut: false,
            start: Point::new(left, top + 11.0),
            angle: 0.0,
        }),
        refused: Vec::new(),
    }
}

/// A line above, an image in the middle of the page, both in sight.
pub fn pieces() -> Vec<Piece> {
    vec![
        line(0, "Total 100", 100.0, 100.0),
        image(1, Rect::new(300.0, 200.0, 400.0, 260.0)),
    ]
}

pub fn open_on(pieces: Vec<Piece>) -> Bench {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    service.says().pieces.insert(0, pieces);
    open_with(service)
}

/// The second page has just come into the window, and nothing has been said of it yet. A click on its image
/// follows.
fn click_early() -> Bench {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    let of_page = |mut piece: Piece| {
        piece.id.page = PageKey(1);
        piece
    };
    let pieces = pieces().into_iter().map(of_page).collect();
    service.says().pieces.insert(1, pieces);
    let mut bench = open_with(service);
    bench.desk.edit(|editor| editor.go_to(PageKey(1)));
    let to_window = bench.editor().view().to_window(PageKey(1));
    let at = to_window.apply(Point::new(350.0, 230.0));
    let pointer = Pointer::new(at.x, at.y);
    bench.desk.edit(|editor| editor.press(pointer));
    bench.desk.edit(|editor| editor.release(pointer));
    assert_eq!(bench.outlines(), 0);
    bench
}

impl Bench {
    /// What of the page itself is painted at a point of the first page.
    pub fn seen(&self, x: f64, y: f64) -> [u8; 4] {
        self.seen_of(Layer::Page, x, y)
    }

    /// Every part of the first page that is in the window has something to show.
    pub fn check_painted(&self) {
        let frame = self.editor().frame();
        let page = &frame.pages[0];
        let tiles: Vec<Rect> = page
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Tile(tile) => Some(tile.to),
                _ => None,
            })
            .collect();
        let screen = frame.screen;
        for y in 0..20 {
            for x in 0..20 {
                let at = |along: u32, of: f64| (f64::from(along) + 0.5) / 20.0 * of;
                let at = Point::new(at(x, screen.width), at(y, screen.height));
                if page.place.contains(at) {
                    assert!(
                        tiles.iter().any(|tile| tile.contains(at)),
                        "nothing at {at:?}"
                    );
                }
            }
        }
    }

    fn seen_of(&self, layer: Layer, x: f64, y: f64) -> [u8; 4] {
        self.seen_in(&self.editor().frame(), layer, x, y)
    }

    pub fn seen_in(&self, frame: &Frame, layer: Layer, x: f64, y: f64) -> [u8; 4] {
        let at = self.at(x, y);
        let page = frame.pages.iter().find(|page| page.page == PageKey(0));
        let mut tiles = page.unwrap().marks.iter().filter_map(|mark| match mark {
            // Where two meet it is of the second.
            Mark::Tile(tile)
                if tile.to.contains(at) && at.x < tile.to.right && at.y < tile.to.bottom =>
            {
                Some(tile)
            }
            _ => None,
        });
        // The page is under what is over it.
        let tile = match layer {
            Layer::Page => tiles.next(),
            _ => tiles.next_back(),
        };
        let tile = tile.expect("the page is drawn there");
        let part = (at - Point::new(tile.to.left, tile.to.top), tile.to.size());
        let along = |at: f64, of: f64, from: f64, to: f64| (from + at / of * (to - from)) as u32;
        let bitmap = &tile.picture.bitmap;
        let x = along(part.0.x, part.1.width, tile.from.left, tile.from.right);
        let y = along(part.0.y, part.1.height, tile.from.top, tile.from.bottom);
        let first = ((y * bitmap.width + x) * 4) as usize;
        bitmap.rgba[first..first + 4].try_into().unwrap()
    }

    pub fn press_and_release(&mut self, x: f64, y: f64, clicks: u32) {
        let pointer = self.pointer(x, y, NONE, clicks);
        self.desk.edit(|editor| editor.press(pointer));
        self.desk.edit(|editor| editor.release(pointer));
    }

    /// A click on a line writes in it: this only selects it.
    pub fn select_line(&mut self, x: f64, y: f64) {
        self.click(x, y);
        assert!(self.editor().is_writing());
        self.run(Command::Escape);
    }

    pub fn outlines(&self) -> usize {
        let over = self.editor().frame().over;
        let is_outline = |over: &&Over| matches!(over, Over::Outline(_));
        over.iter().filter(is_outline).count()
    }

    pub fn save(&mut self) {
        self.start();
        let outcome = FileOutcome {
            outputs: vec![at("a-edited.pdf")],
            ..outcome(&at("a.pdf"), &[])
        };
        self.tell(JobEvent::File(outcome));
        self.finish(false);
    }
}

#[test]
fn a_click_selects_what_was_already_there() {
    let mut bench = open_on(pieces());
    bench.said();
    bench.click(350.0, 230.0);
    assert_eq!(bench.outlines(), 1);
    let number = bench.editor().selected()[0];
    assert!(
        bench.editor().object(number).is_none(),
        "it is not an object"
    );
    let said = bench.said();
    let name = "Image of the document, page 1";
    assert_eq!(
        said,
        [Event::Say(text("app.editor.said.selected", &[name]))]
    );
    assert_eq!(bench.editor().panel().title, name);
    // A line too, in the place of the image.
    bench.click(120.0, 107.0);
    assert_eq!(bench.outlines(), 1);
    assert_eq!(bench.editor().panel().title, "Line: Total 100, page 1");
    bench.click(500.0, 500.0);
    assert_eq!(bench.outlines(), 0);
    bench.select_line(120.0, 107.0);
    assert!(bench.run(Command::Escape));
    assert_eq!(bench.outlines(), 0);
    assert!(!bench.run(Command::Escape));
}

#[test]
fn an_object_goes_before_what_was_there() {
    let mut bench = open_on(pieces());
    let object = bench.rectangle((290.0, 190.0), (410.0, 270.0));
    bench.click(500.0, 500.0);
    bench.click(350.0, 230.0);
    assert_eq!(bench.editor().selected(), [object]);
    bench.click(120.0, 107.0);
    assert_ne!(bench.editor().selected(), [object]);
    assert_eq!(bench.outlines(), 1);
}

#[test]
fn an_image_as_large_as_the_page_needs_two_clicks() {
    let mut all = pieces();
    all.insert(0, image(9, Rect::new(0.0, 0.0, 595.0, 842.0)));
    (all[0].id.index, all[1].id.index, all[2].id.index) = (0, 1, 2);
    let mut bench = open_on(all);
    bench.click(500.0, 500.0);
    assert_eq!(bench.outlines(), 0);
    bench.press_and_release(500.0, 500.0, 2);
    assert_eq!(bench.outlines(), 1);
    // What is on it is taken with one.
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    assert_eq!(bench.seen(350.0, 230.0), [20, 0, 0, 255], "the scan");
}

#[test]
fn a_piece_that_is_deleted_goes_away_from_the_page_and_comes_back() {
    let mut bench = open_on(pieces());
    let there = color_of(&pieces()[1]);
    assert_eq!(bench.seen(350.0, 230.0), there);
    bench.click(350.0, 230.0);
    bench.said();
    assert!(bench.run(Command::Delete));
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
    assert_eq!(bench.seen(120.0, 107.0), color_of(&pieces()[0]));
    assert_eq!(bench.outlines(), 0);
    let name = "Image of the document, page 1";
    assert_eq!(
        bench.said(),
        [Event::Say(text("app.editor.said.deleted", &[name]))]
    );
    assert!(bench.editor().is_unsaved());
    // It is not there to be taken.
    bench.click(350.0, 230.0);
    assert_eq!(bench.outlines(), 0);

    assert!(bench.run(Command::Undo));
    assert_eq!(bench.seen(350.0, 230.0), there);
    assert!(bench.run(Command::Redo));
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
    bench.save();
    let saved = bench.saved();
    let [change] = &saved.changes[..] else {
        panic!()
    };
    assert_eq!((change.piece, &change.to), (id(0, 1), &To::Gone));
    assert!(change.is_about(&pieces()[1]));
    assert!(!bench.editor().is_unsaved());
}

#[test]
fn undo_shows_at_once_what_was_drawn_before() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    // Nothing is done in the background from here on.
    bench.desk.edit(|editor| editor.run(Command::Undo));
    assert_eq!(bench.seen(350.0, 230.0), color_of(&pieces()[1]));
    bench.desk.edit(|editor| editor.run(Command::Redo));
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
}

/// Two pieces far from each other, both deleted at once by one change: never one with and one without.
#[test]
fn a_page_is_never_seen_half_changed() {
    let mut bench = open_on(vec![
        line(0, "Total 100", 20.0, 40.0),
        image(1, Rect::new(200.0, 20.0, 560.0, 700.0)),
    ]);
    // At once: the page without it is asked for already when it is pressed.
    bench.press_and_release(350.0, 230.0, 1);
    bench.desk.edit(|editor| editor.run(Command::Delete));
    let there = color_of(&image(1, Rect::default()));
    let corners = [(210.0, 30.0), (550.0, 30.0), (210.0, 690.0), (550.0, 690.0)];
    let mut steps = 0;
    loop {
        let seen = corners.map(|(x, y)| bench.seen(x, y));
        assert!(seen == [there; 4] || seen == [PLAIN; 4], "{seen:?}");
        if seen == [PLAIN; 4] {
            break;
        }
        assert!(bench.step(), "it must come");
        steps += 1;
    }
    assert!(steps > 3, "many tiles");
    // What is not different is not waited for, but at rest it is all of the page as it is now.
    let (drawn, frame) = (
        bench.service.says().changed_areas.len(),
        bench.editor().frame(),
    );
    bench.settle();
    assert!(bench.service.says().changed_areas.len() > drawn);
    assert_eq!(bench.editor().frame().changes_from(&frame), Damage::Nothing);
    assert_eq!(corners.map(|(x, y)| bench.seen(x, y)), [PLAIN; 4]);
}

#[test]
fn only_the_tiles_of_a_small_piece_are_waited_for() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.desk.edit(|editor| editor.run(Command::Delete));
    let mut steps = 0;
    while bench.seen(350.0, 230.0) != PLAIN {
        assert!(bench.step());
        steps += 1;
    }
    assert!(steps <= 3, "{steps}");
}

#[test]
fn a_change_of_mind_is_what_counts() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.desk.edit(|editor| editor.run(Command::Delete));
    bench.step();
    bench.desk.edit(|editor| editor.run(Command::Undo));
    // The answers about the page without it come now.
    while bench.step() {
        assert_eq!(bench.seen(350.0, 230.0), color_of(&pieces()[1]));
    }
    bench.settle();
    assert_eq!(bench.seen(350.0, 230.0), color_of(&pieces()[1]));
}

#[test]
fn a_changed_page_is_right_at_every_zoom_and_after_scrolling() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    for zoom in [2.0, 0.5, 4.0, 1.0] {
        let at = bench.at(350.0, 230.0);
        bench.desk.edit(|editor| editor.zoom_to(zoom, at));
        assert_eq!(bench.seen(350.0, 230.0), PLAIN, "before the sharp ones");
        bench.settle();
        assert_eq!(bench.seen(350.0, 230.0), PLAIN);
    }
    bench.edit(|editor| editor.go_to(PageKey(2)));
    bench.edit(|editor| editor.go_to(PageKey(0)));
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
}

#[test]
fn a_page_that_cannot_be_drawn_with_a_change_stays_as_it_was_and_it_is_told() {
    let mut bench = open_on(pieces());
    bench.service.says().refuses_changes = Some(ErrorCode::RenderFailed);
    bench.click(350.0, 230.0);
    bench.said();
    bench.edit(|editor| editor.run(Command::Delete));
    bench.rest();
    let there = color_of(&pieces()[1]);
    assert_eq!(bench.seen(350.0, 230.0), there);
    let told = Event::Tell(text("app.editor.change-not-drawn", &[]));
    assert_eq!(
        bench.said().iter().filter(|event| **event == told).count(),
        1
    );
    // Once, whatever else is done.
    for _ in 0..3 {
        bench.edit(|editor| editor.scroll_by(0.0, 1.0));
        bench.rest();
    }
    assert!(!bench.said().contains(&told));
    bench.edit(|editor| editor.go_to(PageKey(0)));
    // Without the change it is drawn as always, and another change is tried.
    bench.service.says().refuses_changes = None;
    bench.run(Command::Undo);
    bench.select_line(120.0, 107.0);
    bench.run(Command::Delete);
    assert_eq!(bench.seen(120.0, 107.0), PLAIN);
}

#[test]
fn what_cannot_be_deleted_stays() {
    let mut all = pieces();
    all[1].refused = vec![Refusal {
        action: pdfapp_page::Action::Delete,
        why: WhyNot::SharedMask,
    }];
    let mut bench = open_on(all);
    bench.click(350.0, 230.0);
    assert!(!bench.editor().can(Command::Delete));
    assert!(!bench.run(Command::Delete));
    assert_eq!(bench.seen(350.0, 230.0), color_of(&pieces()[1]));
    assert!(!bench.editor().is_unsaved());
}

#[test]
fn a_click_waits_for_the_pieces_of_its_page() {
    let mut bench = click_early();
    bench.settle();
    assert_eq!(bench.outlines(), 1);
}

#[test]
fn a_click_that_waits_is_forgotten_when_something_else_is_done() {
    let mut bench = click_early();
    bench.edit(|editor| editor.scroll_by(0.0, 5.0));
    bench.rest();
    assert!(bench.service.says().pieces_asked.contains(&1));
    assert_eq!(bench.outlines(), 0);
}

#[test]
fn pieces_are_asked_for_only_of_the_pages_in_sight_and_to_choose_them() {
    let service = FakeService::with(&[("a.pdf", document(50))]);
    let mut bench = open_with(service);
    assert_eq!(bench.service.says().pieces_asked, [0]);
    bench.edit(|editor| editor.choose_tool(Tool::Ink));
    bench.edit(|editor| editor.go_to(PageKey(30)));
    assert_eq!(bench.service.says().pieces_asked, [0]);
    bench.edit(|editor| editor.choose_tool(Tool::Select));
    assert!(bench.service.says().pieces_asked.contains(&30));
    let asked = bench.service.says().pieces_asked.len();
    bench.edit(|editor| editor.go_to(PageKey(0)));
    assert_eq!(
        bench.service.says().pieces_asked.len(),
        asked,
        "known already"
    );
}

#[test]
fn fields_and_annotations_stay_over_a_changed_page() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().pieces.insert(0, pieces());
    let layers = pdfapp_core::PageLayers {
        multiply: true,
        above: true,
        exact: true,
    };
    service.says().layers.insert(0, layers);
    let mut bench = open_with(service);
    bench.service.says().areas.clear();
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    // What the annotations tint is not drawn again. What is over the page is: a link goes with its line.
    let says = bench.service.says();
    assert!(says.areas.iter().all(|area| area.layer != Layer::Multiply));
    let above =
        |(area, _): &&(pdfapp_core::Area, Vec<pdfapp_page::Change>)| area.layer == Layer::Above;
    assert!(says.changed_areas.iter().any(|one| above(&one)));
}

/// What is over the page changes in the same frame as the page.
#[test]
fn what_is_over_the_page_changes_with_it() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().pieces.insert(0, pieces());
    let layers = pdfapp_core::PageLayers {
        multiply: false,
        above: true,
        exact: true,
    };
    service.says().layers.insert(0, layers);
    let mut bench = open_with(service);
    bench.press_and_release(350.0, 230.0, 1);
    bench.service.says().changed_areas.clear();
    bench.desk.edit(|editor| editor.run(Command::Delete));
    while bench.seen_of(Layer::Page, 350.0, 230.0) != PLAIN {
        assert!(bench.step());
    }
    let says = bench.service.says();
    let drawn = |layer| {
        let mut areas = says.changed_areas.iter();
        areas.any(|(area, _)| area.layer == layer)
    };
    assert!(drawn(Layer::Page) && drawn(Layer::Above));
}

#[test]
fn changes_of_a_document_that_is_another_one_stay_where_they_fit() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    bench.select_line(120.0, 107.0);
    bench.run(Command::Delete);
    bench.said();
    // The line says something else now, the image is the same.
    let mut others = pieces();
    others[0] = line(0, "Total 200", 100.0, 100.0);
    bench.service.says().pieces.insert(0, others);
    bench.service.says().is_changed = true;
    bench.edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
    bench.rest();
    assert!(bench.editor().is_outdated());
    bench.service.says().is_changed = false;
    bench.desk.accept_new_document();
    bench.settle();
    bench.rest();
    assert!(!bench.editor().is_outdated());
    let told = Event::Tell(text("app.editor.changes-lost", &[]));
    assert!(bench.said().contains(&told));
    bench.edit(|editor| editor.zoom_to(1.0, Point::new(0.0, 0.0)));
    bench.edit(|editor| editor.go_to(PageKey(0)));
    assert_eq!(bench.seen(350.0, 230.0), PLAIN);
    assert_eq!(bench.seen(120.0, 107.0), color_of(&pieces()[0]));
    // Nor does undo bring back what does not fit.
    assert!(bench.run(Command::Undo) && bench.run(Command::Redo));
    bench.save();
    assert_eq!(bench.saved().changes.len(), 1);
}

/// More changes than anybody could look back at, faster than the engine: no part of the page goes away.
#[test]
fn a_page_is_always_all_there_however_many_changes() {
    let far = Rect::new(20.0, 20.0, 60.0, 50.0);
    let mut all = vec![image(0, far)];
    for i in 0..40 {
        let (x, y) = (
            f64::from(i % 10) * 50.0 + 40.0,
            f64::from(i / 10) * 40.0 + 500.0,
        );
        all.push(image(i + 1, Rect::new(x, y, x + 30.0, y + 20.0)));
    }
    let mut bench = open_on(all.clone());
    bench.click(40.0, 35.0);
    bench.run(Command::Delete);
    for piece in &all[1..] {
        let center = piece.placement().unwrap().center;
        bench.press_and_release(center.x, center.y, 1);
        bench.desk.edit(|editor| editor.run(Command::Delete));
        bench.check_painted();
        for _ in 0..3 {
            bench.step();
            bench.check_painted();
            assert_eq!(bench.seen(40.0, 35.0), PLAIN);
        }
    }
    while bench.step() {
        bench.check_painted();
    }
    for _ in 0..40 {
        bench.desk.edit(|editor| editor.run(Command::Undo));
        bench.step();
        bench.check_painted();
        assert_eq!(bench.seen(40.0, 35.0), PLAIN);
    }
}

#[test]
fn a_page_changed_out_of_sight_is_all_there_when_the_person_comes_back() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    bench.edit(|editor| editor.go_to(PageKey(2)));
    // As a command that acts there without going there.
    bench.desk.edit(|editor| editor.run(Command::Undo));
    bench.desk.edit(|editor| editor.go_to(PageKey(2)));
    bench.desk.edit(|editor| editor.go_to(PageKey(0)));
    loop {
        bench.check_painted();
        if !bench.step() {
            break;
        }
    }
    assert_eq!(bench.seen(350.0, 230.0), color_of(&pieces()[1]));
}

/// The tail of a letter goes out of its box: near enough to a tile, it is drawn again too.
#[test]
fn what_is_beside_a_piece_is_drawn_again_with_it() {
    // A tile is 256 points wide and high.
    let mut bench = open_on(vec![image(0, Rect::new(200.0, 200.0, 254.0, 240.0))]);
    bench.press_and_release(220.0, 220.0, 1);
    bench.service.says().changed_areas.clear();
    bench.desk.edit(|editor| editor.run(Command::Delete));
    while bench.seen(220.0, 220.0) != PLAIN {
        assert!(bench.step());
    }
    let says = bench.service.says();
    let columns: HashSet<u32> = says.changed_areas.iter().map(|(area, _)| area.x).collect();
    assert_eq!(columns, [0, 512].into());
}

#[test]
fn what_makes_no_sense_of_a_page_is_not_taken() {
    let mut of_another = pieces();
    for piece in &mut of_another {
        piece.id.page = PageKey(1);
    }
    let mut out_of_order = pieces();
    out_of_order.reverse();
    for wrong in [of_another, out_of_order] {
        let mut bench = open_on(wrong);
        bench.rest();
        for (x, y) in [(350.0, 230.0), (120.0, 107.0)] {
            bench.click(x, y);
            assert_eq!(bench.outlines(), 0);
        }
        assert!(bench.service.says().pieces_asked.len() < 5, "not for ever");
    }
}

/// The document has changed, and undo goes back to when something else of it was changed.
#[test]
fn undo_does_not_bring_back_what_no_longer_fits() {
    let mut bench = open_on(pieces());
    for (x, y) in [(120.0, 107.0), (350.0, 230.0)] {
        bench.click(x, y);
        bench.run(Command::Delete);
    }
    let mut others = pieces();
    others[0] = line(0, "Total 200", 100.0, 100.0);
    bench.service.says().pieces.insert(0, others);
    bench.service.says().is_changed = true;
    bench.edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
    bench.rest();
    bench.service.says().is_changed = false;
    bench.desk.accept_new_document();
    bench.settle();
    bench.rest();
    // Before the image, only the line was deleted, which is another one now.
    assert!(bench.run(Command::Undo));
    assert!(bench.editor().is_empty());
}

#[test]
fn undo_goes_where_the_piece_is() {
    let mut bench = open_on(pieces());
    bench.click(350.0, 230.0);
    bench.run(Command::Delete);
    bench.edit(|editor| editor.go_to(PageKey(2)));
    assert!(bench.run(Command::Undo));
    let place = Rect::around([bench.at(300.0, 200.0), bench.at(400.0, 260.0)]).unwrap();
    assert!(place.top >= 0.0 && place.bottom <= 800.0, "{place:?}");
}

#[test]
fn a_change_that_does_not_fit_the_list_is_told_and_not_made() {
    let long = "a".repeat(99_000);
    let all: Vec<Piece> = (0..12)
        .map(|i| {
            let mut one = line(i, "a", 100.0, 60.0 + 40.0 * f64::from(i));
            let PieceKind::Line(line) = &mut one.kind else {
                unreachable!()
            };
            line.text = long.clone();
            one
        })
        .collect();
    let mut bench = open_on(all);
    for i in 0..12 {
        bench.click(104.0, 67.0 + 40.0 * f64::from(i));
        bench.run(Command::Delete);
    }
    let full = Event::Tell(text("app.editor.full", &[]));
    assert!(bench.said().contains(&full));
    bench.save();
    let saved = bench.saved();
    assert_eq!((saved.changes.len(), saved.validate()), (10, Ok(())));
}

/// The person goes back and forth while the answers come in their own time.
#[test]
fn at_rest_the_page_is_what_the_person_did() {
    let mut seed = 0x5eed_u64;
    let mut below = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let all = vec![
        line(0, "Total 100", 100.0, 100.0),
        image(1, Rect::new(300.0, 200.0, 400.0, 260.0)),
        image(2, Rect::new(100.0, 300.0, 200.0, 380.0)),
        line(3, "Mario Rossi", 400.0, 60.0),
    ];
    let middles = [
        (120.0, 107.0),
        (350.0, 230.0),
        (150.0, 340.0),
        (420.0, 67.0),
    ];
    for _ in 0..40 {
        let mut bench = open_on(all.clone());
        for _ in 0..25 {
            let (x, y) = middles[below(4) as usize];
            match below(9) {
                0..=2 => {
                    bench.press_and_release(x, y, 1);
                    if below(2) == 0 {
                        // Out of the line, if it is one.
                        bench.desk.edit(|editor| editor.run(Command::Escape));
                    }
                }
                3 | 4 => {
                    bench.desk.edit(|editor| editor.run(Command::Delete));
                }
                5 => {
                    bench.desk.edit(|editor| editor.run(Command::Undo));
                }
                6 => {
                    bench.desk.edit(|editor| editor.run(Command::Redo));
                }
                7 => {
                    let zoom = [0.6, 1.0, 1.7][below(3) as usize];
                    bench
                        .desk
                        .edit(|editor| editor.zoom_to(zoom, Point::new(0.0, 0.0)));
                }
                _ => {
                    if below(3) == 0 {
                        bench.service.says().loses = 1;
                    }
                }
            }
            for _ in 0..below(4) {
                let number = below(8) as usize;
                bench.step_at(number);
            }
        }
        bench.settle();
        bench.rest();
        bench.edit(|editor| editor.zoom_to(1.0, Point::new(0.0, 0.0)));
        bench.edit(|editor| editor.go_to(PageKey(0)));
        let seen: Vec<bool> = middles
            .iter()
            .zip(&all)
            .map(|(&(x, y), piece)| bench.seen(x, y) == color_of(piece))
            .collect();
        assert_eq!(bench.wakes.load(Ordering::SeqCst), 0);
        let gone: Vec<PieceId> = if bench.editor().is_empty() {
            Vec::new()
        } else {
            bench.save();
            let saved = bench.saved().changes;
            saved.iter().map(|change| change.piece).collect()
        };
        let expected: Vec<bool> = all.iter().map(|piece| !gone.contains(&piece.id)).collect();
        assert_eq!(seen, expected);
    }
}
