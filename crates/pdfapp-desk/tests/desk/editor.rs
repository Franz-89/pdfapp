//! The editor of the pages, as an app uses it: through a desk, with a false engine.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pdfapp_core::{
    ErrorCode, FileOutcome, JobEvent, Layer, PageBoxes, PageLayers, PageText, PdfError, TextLine,
    ToolId,
};
use pdfapp_desk::editor::*;
use pdfapp_desk::{Changes, DeskEvent, LeaveAnswer, Stage};
use pdfapp_page::{
    Color, Content, Draw, EditList, Family, Handle, Motion, ObjectId, PageKey, Point, Quad, Rect,
    Segment, Signature,
};

use crate::bench::*;

pub const SCREEN: Screen = Screen {
    width: 1000.0,
    height: 800.0,
    pixels: 2.0,
    per_point: 1.0,
};

/// An editor open on a document of A4 pages, at 100%, with the first page from its top.
pub fn open(pages: usize) -> Bench {
    open_with(FakeService::with(&[("a.pdf", document(pages))]))
}

pub fn open_with(service: FakeService) -> Bench {
    let mut bench = Bench::on(service, ToolId::Edit, &["a.pdf"]);
    bench.edit(|editor| {
        editor.set_screen(SCREEN);
        editor.zoom_to(1.0, Point::new(0.0, 0.0));
        editor.go_to(PageKey(0));
        editor.take_events();
    });
    bench
}

pub const SHIFT: Modifiers = Modifiers {
    shift: true,
    primary: false,
    alt: false,
};
pub const PRIMARY: Modifiers = Modifiers {
    shift: false,
    primary: true,
    alt: false,
};
pub const NONE: Modifiers = Modifiers {
    shift: false,
    primary: false,
    alt: false,
};

impl Bench {
    /// What an app does with a command, until there is nothing more to do.
    pub fn edit<T>(&mut self, work: impl FnOnce(&mut Editor) -> T) -> T {
        let answer = self.desk.edit(work).expect("a document in the editor");
        self.settle();
        answer
    }

    pub fn editor(&self) -> &Editor {
        self.desk.editor().expect("a document in the editor")
    }

    /// Where a point of the first page is in the window.
    pub fn at(&self, x: f64, y: f64) -> Point {
        let to_window = self.editor().view().to_window(PageKey(0));
        to_window.apply(Point::new(x, y))
    }

    pub fn pointer(&self, x: f64, y: f64, held: Modifiers, clicks: u32) -> Pointer {
        Pointer {
            at: self.at(x, y),
            held,
            clicks,
        }
    }

    pub fn click(&mut self, x: f64, y: f64) {
        self.click_with(x, y, NONE);
    }

    pub fn click_with(&mut self, x: f64, y: f64, held: Modifiers) {
        let pointer = self.pointer(x, y, held, 1);
        self.edit(|editor| editor.press(pointer));
        self.edit(|editor| editor.release(pointer));
    }

    pub fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.drag_with(from, to, NONE);
    }

    pub fn drag_with(&mut self, from: (f64, f64), to: (f64, f64), held: Modifiers) {
        let start = self.pointer(from.0, from.1, held, 1);
        let middle = self.pointer((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0, held, 1);
        let end = self.pointer(to.0, to.1, held, 1);
        self.edit(|editor| editor.press(start));
        self.edit(|editor| editor.moved(middle));
        self.edit(|editor| editor.moved(end));
        self.edit(|editor| editor.release(end));
    }

    pub fn tool(&mut self, tool: Tool) {
        self.edit(|editor| editor.choose_tool(tool));
    }

    pub fn run(&mut self, command: Command) -> bool {
        self.edit(|editor| editor.run(command)).is_for_us()
    }

    /// A rectangle between two corners, which stays selected.
    pub fn rectangle(&mut self, from: (f64, f64), to: (f64, f64)) -> ObjectId {
        self.tool(Tool::Rectangle);
        self.edit(|editor| editor.change(Change::Fill(Some(Color::BLACK))));
        self.drag_with(from, to, PRIMARY);
        self.editor().selected()[0]
    }

    pub fn bounds(&self, id: ObjectId) -> [f64; 4] {
        let bounds = self.editor().object(id).unwrap().bounds();
        let sides = [bounds.left, bounds.top, bounds.right, bounds.bottom];
        sides.map(|side| (side * 10.0).round() / 10.0)
    }

    pub fn added(&self) -> Vec<String> {
        let objects = self.editor().objects().into_iter();
        objects.map(|object| object.name).collect()
    }

    pub fn write(&mut self, x: f64, y: f64, words: &str) {
        self.tool(Tool::Text);
        self.click(x, y);
        for letter in words.chars() {
            self.edit(|editor| editor.type_text(&letter.to_string()));
        }
    }

    pub fn said(&mut self) -> Vec<Event> {
        self.edit(|editor| editor.take_events())
    }

    /// The list given to the engine by the last job.
    pub fn saved(&self) -> EditList {
        let says = self.service.says();
        says.job.as_ref().unwrap().options.edits("edits").clone()
    }
}

// ----------------------------------------------------------------------- opening and the pages

#[test]
fn the_tool_opens_one_document() {
    let mut bench = Bench::with(FakeService::default());
    bench.choose(ToolId::Edit);
    assert!(bench.desk.editor().is_none());
    assert!(!bench.desk.can_run());
    bench.add(&["a.pdf"]);
    assert!(bench.desk.editor().is_some());
    // Another document has no place.
    bench.add(&["b.pdf"]);
    assert_eq!(bench.skipped(), [text("app.editor.one-file", &[])]);
    assert_eq!(bench.desk.shown().len(), 1);

    // Many at once: the first.
    let mut bench = Bench::with(FakeService::default());
    bench.choose(ToolId::Edit);
    bench.add(&["a.pdf", "b.pdf"]);
    assert_eq!(bench.desk.shown().len(), 1);
    assert_eq!(bench.skipped(), [text("app.editor.one-file", &[])]);

    let mut bench = Bench::with(FakeService::default());
    bench.add(&["a.pdf", "b.pdf"]);
    bench.choose(ToolId::Edit);
    assert_eq!(bench.desk.stage(), Stage::Tools);
    assert_eq!(bench.skipped(), [text("app.editor.one-file", &[])]);
}

#[test]
fn only_an_app_with_a_canvas_offers_it() {
    let mut bench = Bench::with(FakeService::default());
    assert!(!bench.offered().contains(&ToolId::Edit));
    bench.desk.offer_editor();
    assert_eq!(bench.offered()[0], ToolId::Edit);
    bench.add(&["a.pdf", "b.pdf"]);
    assert!(!bench.offered().contains(&ToolId::Edit));
}

#[test]
fn a_document_with_a_password_opens_after_it() {
    let service = FakeService::with(&[("a.pdf", encrypted())]).lock(&[("a.pdf", "x")]);
    let mut bench = Bench::on(service, ToolId::Edit, &["a.pdf"]);
    assert!(bench.desk.editor().is_none());
    let file = bench.desk.shown()[0];
    bench.desk.unlock(file, pdfapp_core::Secret::new("x"));
    bench.settle();
    assert!(bench.desk.editor().is_some());
}

#[test]
fn what_is_in_sight_is_drawn_from_the_middle_and_the_rest_near_it_after() {
    let mut bench = open(1000);
    let frame = bench.editor().frame();
    assert_eq!(frame.pages.len(), 1);
    assert_eq!(frame.pages[0].sheet, SheetState::Drawn);
    // Only what is near: not a thousand pages.
    let areas = std::mem::take(&mut bench.service.says().areas);
    assert!(areas.iter().all(|area| area.page < 3), "{areas:?}");
    assert!(areas.iter().all(|area| area.layer == Layer::Page));
    // Every point of the sheet in sight is covered once.
    let covered: f64 = frame.pages[0]
        .marks
        .iter()
        .map(|mark| match mark {
            Mark::Piece(piece) => {
                let size = piece.to.size();
                assert_eq!(piece.from.size().width, size.width * 2.0, "sharp");
                size.width * size.height
            }
            _ => panic!("{mark:?}"),
        })
        .sum();
    assert!(covered >= 595.0 * (800.0 - 16.0));

    // Nothing is asked for again.
    bench.edit(|editor| editor.scroll_by(0.0, 1.0));
    bench.edit(|editor| editor.scroll_by(0.0, -1.0));
    assert!(bench.service.says().areas.is_empty());
}

#[test]
fn zooming_shows_what_there_is_until_the_sharp_pieces_come() {
    let mut bench = open(3);
    bench.service.says().areas.clear();
    let at = Point::new(500.0, 400.0);
    for _ in 0..10 {
        bench.desk.edit(|editor| editor.zoom_by(1.1, at));
        while bench.background.run_next() {}
        bench.desk.pump();
        let frame = bench.editor().frame();
        assert_eq!(frame.pages[0].sheet, SheetState::Drawn, "never blank");
    }
    let small = |area: &pdfapp_core::Area| area.scale < 1.0;
    assert!(
        bench.service.says().areas.iter().all(small),
        "no sharp piece while it changes"
    );
    bench.background.advance(Duration::from_millis(60));
    bench.settle();
    let scale = bench.editor().view().scale() * 2.0;
    let says = bench.service.says();
    let sharp = says.areas.iter().filter(|area| area.scale == scale);
    assert!(sharp.count() > 8);
}

#[test]
fn pieces_scrolled_away_are_given_up() {
    let mut bench = open(100);
    bench.desk.edit(|editor| editor.go_to(PageKey(50)));
    bench.desk.edit(|editor| editor.go_to(PageKey(80)));
    bench.settle();
    assert!(bench.service.says().given_up > 0);
    let says = bench.service.says();
    assert!(says.areas.iter().any(|area| area.page == 80));
}

#[test]
fn a_page_that_cannot_be_drawn_can_still_be_written_on() {
    let service = FakeService::with(&[("a.pdf", document(2))]);
    service.says().dead_pages.insert(0);
    let mut bench = open_with(service);
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Failed);
    bench.write(100.0, 100.0, "ok");
    bench.run(Command::Escape);
    assert_eq!(bench.added(), ["Text: ok, page 1"]);
    bench.service.says().dead_pages.clear();
    bench.edit(|editor| editor.try_page_again(PageKey(0)));
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Drawn);
}

#[test]
fn annotations_are_painted_over_what_is_added() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    let layers = PageLayers {
        multiply: true,
        above: true,
        exact: true,
    };
    service.says().layers.insert(0, layers);
    let mut bench = open_with(service);
    bench.rectangle((100.0, 100.0), (200.0, 200.0));
    let frame = bench.editor().frame();
    let shade = |piece: &Piece| piece.picture.bitmap.rgba[1];
    let order: Vec<u8> = frame.pages[0]
        .marks
        .iter()
        .map(|mark| match mark {
            Mark::Object { .. } => 0,
            Mark::Multiply(piece) => shade(piece),
            Mark::Piece(piece) => shade(piece),
            _ => panic!("{mark:?}"),
        })
        .collect();
    let mut kinds = order.clone();
    kinds.dedup();
    assert_eq!(kinds, [200, 0, 100, 50]);
}

// ------------------------------------------------------------------------------- objects

#[test]
fn a_shape_is_made_by_dragging_and_the_tool_goes_back() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    assert_eq!(bench.editor().tool(), Tool::Select);
    assert_eq!(bench.bounds(id), [100.0, 100.0, 200.0, 150.0]);
    assert_eq!(bench.editor().selected(), [id]);
    // Only a click: one as large as is usual.
    bench.tool(Tool::Ellipse);
    bench.click(300.0, 400.0);
    let id = bench.editor().selected()[0];
    assert_eq!(bench.bounds(id), [240.0, 360.0, 360.0, 440.0]);
    // Shift: a circle.
    bench.tool(Tool::Ellipse);
    bench.drag_with((300.0, 500.0), (350.0, 520.0), SHIFT);
    let id = bench.editor().selected()[0];
    assert_eq!(bench.bounds(id), [300.0, 500.0, 350.0, 550.0]);
    // Out of the page there is nothing to draw on.
    bench.tool(Tool::Rectangle);
    bench.click(-50.0, 100.0);
    assert_eq!(bench.added().len(), 3);
    // A line from its first end to the other.
    bench.click(-50.0, 100.0);
    bench.tool(Tool::Arrow);
    bench.drag((400.0, 300.0), (500.0, 200.0));
    let arrow = bench.editor().object(bench.editor().selected()[0]).unwrap();
    assert!((arrow.placement.angle - 315.0).abs() < 1e-6);
    assert_eq!(
        bench.added(),
        [
            "Rectangle, page 1",
            "Arrow, page 1",
            "Ellipse 1, page 1",
            "Ellipse 2, page 1"
        ]
    );
}

#[test]
fn a_drag_is_one_step_and_can_be_given_up() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.drag_with((150.0, 125.0), (170.0, 225.0), PRIMARY);
    assert_eq!(bench.bounds(id), [120.0, 200.0, 220.0, 250.0]);
    assert_eq!(bench.desk.undo_name().as_deref(), Some("Move"));

    // Escape, and the focus lost, in the middle of another.
    type GiveUp = fn(&mut Editor);
    let ways: [GiveUp; 3] = [
        |editor| assert_eq!(editor.run(Command::Escape), Answer::Done),
        |editor| editor.give_up(),
        |editor| assert_eq!(editor.key(Key::Escape, NONE), Answer::Done),
    ];
    for give_up in ways {
        let (start, end) = (
            bench.pointer(150.0, 225.0, PRIMARY, 1),
            bench.pointer(400.0, 500.0, PRIMARY, 1),
        );
        bench.edit(|editor| editor.press(start));
        bench.edit(|editor| editor.moved(end));
        assert_eq!(bench.bounds(id), [370.0, 475.0, 470.0, 525.0]);
        bench.edit(give_up);
        assert_eq!(bench.bounds(id), [120.0, 200.0, 220.0, 250.0]);
        // The release that comes after means nothing.
        bench.edit(|editor| editor.release(end));
        assert_eq!(bench.bounds(id), [120.0, 200.0, 220.0, 250.0]);
    }
    bench.desk.undo();
    assert_eq!(bench.bounds(id), [100.0, 100.0, 200.0, 150.0]);
    bench.desk.redo();
    assert_eq!(bench.bounds(id), [120.0, 200.0, 220.0, 250.0]);
    assert!(bench.desk.redo_name().is_none());
}

#[test]
fn a_hand_that_is_not_still_does_not_move_anything() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.drag((150.0, 125.0), (151.0, 126.0));
    assert_eq!(bench.bounds(id), [100.0, 100.0, 200.0, 150.0]);
}

#[test]
fn guides_align_and_a_key_suspends_them() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let id = bench.rectangle((300.0, 300.0), (400.0, 350.0));
    let start = bench.pointer(350.0, 325.0, NONE, 1);
    let end = bench.pointer(152.0, 425.0, NONE, 1);
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(end));
    let guides = |bench: &Bench| {
        let over = bench.editor().frame().over.into_iter();
        over.filter(|over| matches!(over, Over::Guide { .. }))
            .count()
    };
    assert!(guides(&bench) > 0);
    assert_eq!(bench.bounds(id)[0], 100.0, "on the side of the other one");
    let free = Pointer {
        held: PRIMARY,
        ..end
    };
    bench.edit(|editor| editor.moved(free));
    assert_eq!((guides(&bench), bench.bounds(id)[0]), (0, 102.0));
    bench.edit(|editor| editor.release(end));
    assert_eq!((guides(&bench), bench.bounds(id)[0]), (0, 100.0));
}

#[test]
fn nothing_is_lost_out_of_the_page() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let start = bench.pointer(150.0, 125.0, PRIMARY, 1);
    let away = bench.pointer(-5000.0, 125.0, PRIMARY, 1);
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(away));
    assert_eq!(bench.bounds(id), [-90.0, 100.0, 10.0, 150.0]);
    // The page is all in the window across: there is nothing to go and see.
    assert_eq!(bench.editor().drag_scroll().x, 0.0);
    bench.edit(|editor| editor.release(away));
    assert_eq!(bench.bounds(id), [-90.0, 100.0, 10.0, 150.0]);
    // A part can be out.
    bench.drag_with((1.0, 112.0), (41.0, 112.0), PRIMARY);
    assert_eq!(bench.bounds(id), [-50.0, 100.0, 50.0, 150.0]);
}

#[test]
fn handles_resize_and_rotate() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.drag_with((200.0, 150.0), (250.0, 250.0), PRIMARY);
    assert_eq!(bench.bounds(id), [100.0, 100.0, 250.0, 250.0]);
    bench.drag_with((250.0, 250.0), (150.0, 200.0), SHIFT);
    let [.., right, bottom] = bench.bounds(id);
    assert_eq!(right - 100.0, bottom - 100.0, "Shift keeps the proportions");
    bench.desk.undo();

    let handle = |bench: &Bench, wanted: Handle| {
        let over = bench.editor().frame().over.into_iter();
        let mut places = over.filter_map(|over| match over {
            Over::Handle { handle, at } if handle == wanted => Some(at),
            _ => None,
        });
        places.next().unwrap()
    };
    let grip = handle(&bench, Handle::Rotate);
    assert_eq!(bench.editor().cursor(grip), Cursor::Rotate);
    let start = Pointer::new(grip.x, grip.y);
    let end = Pointer {
        at: bench.at(400.0, 176.0),
        ..start
    };
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.release(end));
    let object = bench.editor().object(id).unwrap();
    assert_eq!(object.placement.angle, 90.0, "attracted by the right angle");
    let side = handle(&bench, Handle::Right);
    assert_eq!(bench.editor().cursor(side), Cursor::Resize(90.0));
}

#[test]
fn several_are_selected_and_changed_together() {
    let mut bench = open(1);
    let one = bench.rectangle((100.0, 100.0), (150.0, 150.0));
    let two = bench.rectangle((200.0, 100.0), (250.0, 150.0));
    let three = bench.rectangle((400.0, 600.0), (450.0, 650.0));
    bench.click(300.0, 400.0);
    assert!(bench.editor().selected().is_empty());
    bench.click(125.0, 125.0);
    bench.click_with(225.0, 125.0, SHIFT);
    assert_eq!(bench.editor().selected(), [one, two]);
    // A click that adds takes away what was there, but only if nothing is dragged.
    bench.click_with(225.0, 125.0, PRIMARY);
    assert_eq!(bench.editor().selected(), [one]);
    // With a rectangle.
    bench.drag((80.0, 80.0), (300.0, 200.0));
    assert_eq!(bench.editor().selected(), [one, two]);
    bench.drag_with((125.0, 125.0), (125.0, 225.0), PRIMARY);
    assert_eq!(bench.bounds(one), [100.0, 200.0, 150.0, 250.0]);
    assert_eq!(bench.bounds(two), [200.0, 200.0, 250.0, 250.0]);
    // One of them, without a movement: only that one.
    bench.click(225.0, 225.0);
    assert_eq!(bench.editor().selected(), [two]);
    bench.run(Command::SelectAll);
    assert_eq!(bench.editor().selected(), [one, two, three]);
    bench.said();
    bench.run(Command::Delete);
    assert!(bench.editor().objects().is_empty());
    assert_eq!(bench.said(), [Event::Say("3 objects deleted".into())]);
    bench.desk.undo();
    assert_eq!(bench.editor().selected(), [one, two, three]);
}

#[test]
fn a_sweep_given_up_gives_back_the_selection() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (150.0, 150.0));
    let two = bench.rectangle((200.0, 100.0), (250.0, 150.0));
    let (start, end) = (
        bench.pointer(80.0, 80.0, SHIFT, 1),
        bench.pointer(300.0, 200.0, SHIFT, 1),
    );
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(end));
    assert_eq!(bench.editor().selected().len(), 2);
    bench.edit(|editor| editor.give_up());
    assert_eq!(bench.editor().selected(), [two]);
}

#[test]
fn the_arrows_move_and_all_of_it_is_one_step() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let key = |bench: &mut Bench, key, held| bench.edit(|editor| editor.key(key, held));
    for _ in 0..3 {
        assert_eq!(key(&mut bench, Key::Right, NONE), Answer::Done);
    }
    key(&mut bench, Key::Down, SHIFT);
    assert_eq!(bench.bounds(id), [103.0, 110.0, 203.0, 160.0]);
    key(&mut bench, Key::Right, PRIMARY);
    assert_eq!(bench.bounds(id), [103.0, 110.0, 204.0, 160.0]);
    let steps = std::iter::from_fn(|| {
        let name = bench.desk.undo_name()?;
        bench.desk.undo();
        Some(name)
    });
    assert_eq!(steps.collect::<Vec<_>>(), ["Resize", "Move", "Add"]);
}

#[test]
fn front_and_back() {
    let mut bench = open(1);
    let ids: Vec<ObjectId> = (0..4)
        .map(|i| {
            let x = 100.0 + f64::from(i);
            bench.rectangle((x, 100.0), (x + 100.0, 200.0))
        })
        .collect();
    let order = |bench: &Bench| {
        let marks = bench.editor().marks_on(PageKey(0)).into_iter();
        let place = |mark| match mark {
            Mark::Object { id, .. } => ids.iter().position(|other| *other == id).unwrap(),
            _ => panic!(),
        };
        marks.map(place).collect::<Vec<usize>>()
    };
    bench.edit(|editor| editor.focus(ids[1]));
    for (command, expected) in [
        (Order::Forward, [0, 2, 1, 3]),
        (Order::Front, [0, 2, 3, 1]),
        (Order::Backward, [0, 2, 1, 3]),
        (Order::Back, [1, 0, 2, 3]),
    ] {
        bench.run(Command::Arrange(command));
        assert_eq!(order(&bench), expected);
    }
}

#[test]
fn copies_go_to_other_pages_and_documents() {
    let mut bench = open(3);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.run(Command::Duplicate);
    let copy = bench.editor().selected()[0];
    assert_ne!(copy, id);
    assert_eq!(bench.bounds(copy), [112.0, 112.0, 212.0, 162.0]);

    let clip = bench.edit(|editor| editor.copy()).unwrap();
    let mut places = Vec::new();
    for _ in 0..2 {
        bench.edit(|editor| editor.paste(&clip, None));
        places.push(bench.bounds(bench.editor().selected()[0])[0]);
    }
    assert_eq!(places, [124.0, 136.0], "both can be seen");
    // On another page it is in the same place.
    bench.edit(|editor| editor.go_to(PageKey(2)));
    bench.edit(|editor| editor.paste(&clip, None));
    let pasted = bench.editor().object(bench.editor().selected()[0]).unwrap();
    assert_eq!(pasted.page, PageKey(2));
    assert_eq!(bench.bounds(pasted.id)[0], 112.0);

    // As bytes, in another window.
    let bytes = clip.to_bytes().unwrap();
    let mut other = open(1);
    other.edit(|editor| editor.paste_bytes(bytes.clone(), None));
    assert_eq!(other.added(), ["Rectangle, page 1"]);
    other.said();
    for broken in [&bytes[..bytes.len() - 3], b"nothing", &[]] {
        other.edit(|editor| editor.paste_bytes(broken.to_vec(), None));
        let words = text("app.editor.cannot-paste", &[]);
        assert_eq!(other.said(), [Event::Tell(words)]);
    }
    bench.run(Command::SelectAll);
    bench.edit(|editor| editor.cut());
    assert_eq!(bench.desk.undo_name().as_deref(), Some("Cut"));
}

// ---------------------------------------------------------------------------------- text

#[test]
fn a_click_writes_and_all_of_it_is_one_step_outside() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "Mario Rossi");
    assert!(bench.editor().is_writing() && bench.desk.has_unsaved_edits());
    let caret = |bench: &Bench| {
        let marks = bench.editor().frame().pages.remove(0).marks;
        marks.iter().any(|mark| matches!(mark, Mark::Caret { .. }))
    };
    assert!(caret(&bench));
    // Inside, a word at a time.
    bench.desk.undo();
    assert_eq!(bench.editor().typing().unwrap().text(), "Mario ");
    bench.desk.redo();
    // A click elsewhere ends it.
    bench.click(400.0, 600.0);
    assert!(!bench.editor().is_writing() && !caret(&bench));
    assert_eq!(bench.added(), ["Text: Mario Rossi, page 1"]);
    bench.desk.undo();
    assert!(bench.added().is_empty());
    assert!(!bench.desk.has_unsaved_edits());
    bench.desk.redo();

    // The first click selects it, the second goes inside.
    let id = bench.editor().objects()[0].id;
    bench.click(110.0, 100.0);
    assert_eq!(
        (bench.editor().selected(), bench.editor().is_writing()),
        (&[id][..], false)
    );
    bench.click(110.0, 100.0);
    assert!(bench.editor().is_writing());
    bench.edit(|editor| editor.select_text(0, 5));
    bench.edit(|editor| editor.type_text("Luigi"));
    bench.run(Command::Escape);
    assert_eq!(bench.added(), ["Text: Luigi Rossi, page 1"]);
    // Nothing written, nothing to undo.
    let name = bench.desk.undo_name();
    let twice = bench.pointer(110.0, 100.0, NONE, 2);
    bench.edit(|editor| editor.press(twice));
    assert!(bench.editor().is_writing());
    bench.edit(|editor| editor.release(twice));
    bench.run(Command::Escape);
    assert_eq!(bench.desk.undo_name(), name);
    bench.desk.undo();
    assert_eq!(bench.added(), ["Text: Mario Rossi, page 1"]);
}

#[test]
fn a_text_with_nothing_in_it_goes_away() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "  ");
    bench.run(Command::Escape);
    assert!(bench.added().is_empty() && bench.desk.undo_name().is_none());
    bench.write(100.0, 100.0, "ciao");
    bench.run(Command::Escape);
    bench.run(Command::EditText);
    bench.run(Command::SelectAll);
    bench.edit(|editor| editor.key(Key::Backspace, NONE));
    bench.run(Command::Escape);
    assert!(bench.added().is_empty());
    bench.desk.undo();
    assert_eq!(bench.added(), ["Text: ciao, page 1"]);
}

#[test]
fn undo_after_the_first_word_goes_on_with_what_came_before() {
    let mut bench = open(1);
    bench.rectangle((300.0, 300.0), (400.0, 400.0));
    bench.write(100.0, 100.0, "ciao");
    bench.desk.undo();
    assert!(bench.editor().is_writing());
    bench.desk.undo();
    assert!(!bench.editor().is_writing(), "the empty box goes away");
    assert_eq!(bench.added().len(), 1);
    bench.desk.undo();
    assert!(bench.added().is_empty());
}

#[test]
fn the_box_grows_down_and_stays_where_it_starts() {
    let mut bench = open(1);
    bench.tool(Tool::Text);
    bench.drag((100.0, 100.0), (180.0, 110.0));
    bench.edit(|editor| editor.type_text("una riga lunga che va a capo più volte"));
    bench.run(Command::Escape);
    let id = bench.editor().selected()[0];
    let [left, top, right, bottom] = bench.bounds(id);
    assert_eq!([left, top, right], [100.0, 100.0, 180.0]);
    assert!(bottom > 130.0);
    bench.edit(|editor| editor.change(Change::TextSize(24.0)));
    let larger = bench.bounds(id);
    assert_eq!(larger[..3], [100.0, 100.0, 180.0]);
    assert!(larger[3] > bottom + 30.0);
    // The next text is as large.
    bench.write(300.0, 300.0, "x");
    let properties = bench.editor().properties();
    assert_eq!(properties.text_size, Shared::Same(24.0));
}

#[test]
fn letters_that_the_fonts_lack_are_seen_while_composing_and_then_left_out() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "a ");
    bench.edit(|editor| editor.compose("日本x", 7..7, None));
    let letters = |bench: &Bench| {
        let marks = bench.editor().frame().pages.remove(0).marks.into_iter();
        let found = marks.filter_map(|mark| match mark {
            Mark::Letters(letters) => Some(letters.text),
            _ => None,
        });
        found.collect::<Vec<String>>()
    };
    assert_eq!(letters(&bench), ["日本"]);
    assert_eq!(bench.editor().warning(), None);
    bench.said();
    bench.edit(|editor| editor.type_text("日本x"));
    let words = text("app.editor.missing", &["日 本"]);
    assert_eq!(bench.editor().typing().unwrap().text(), "a x");
    assert_eq!(bench.editor().warning(), Some(&*words));
    assert_eq!(bench.said(), [Event::Say(words)]);
    assert!(letters(&bench).is_empty());
    // The next letter takes the message away.
    bench.edit(|editor| editor.type_text("b"));
    assert_eq!(bench.editor().warning(), None);
    bench.edit(|editor| editor.type_text("👩‍👧"));
    assert_eq!(bench.editor().typing().unwrap().text(), "a xb");
    assert!(bench.editor().warning().is_some());
}

/// The one rule of the input methods, whatever ended the composition.
#[test]
fn an_input_method_is_told_to_finish_and_its_answers_are_dropped() {
    type End = fn(&mut Bench);
    let ends: [End; 7] = [
        |bench| bench.click(400.0, 600.0),
        |bench| bench.click(102.0, 100.0),
        |bench| bench.edit(|editor| editor.go(Motion::Left, false)),
        |bench| bench.edit(|editor| editor.confirm()),
        |bench| bench.edit(|editor| editor.paste_text("incollato")),
        |bench| {
            bench.edit(|editor| editor.key(Key::Enter, NONE));
        },
        |bench| bench.desk.start(),
    ];
    for (number, end) in ends.into_iter().enumerate() {
        let mut bench = open(1);
        bench.write(100.0, 100.0, "ab ");
        bench.edit(|editor| editor.compose("日n'i", 6..6, None));
        assert!(!bench.editor().must_finish_input_method());
        end(&mut bench);
        assert!(bench.editor().must_finish_input_method(), "{number}");
        let before = bench.added();
        assert!(before[0].starts_with("Text: ab n'i"), "{number} {before:?}");
        bench.edit(|editor| editor.type_text("ni"));
        bench.edit(|editor| editor.compose("", 0..0, None));
        assert_eq!(bench.added(), before, "{number}");
        bench.edit(|editor| editor.input_method_finished());
        assert!(!bench.editor().must_finish_input_method());
    }
}

#[test]
fn text_pasted_without_writing_is_a_new_one() {
    let mut bench = open(1);
    bench.edit(|editor| editor.paste_text("dagli appunti"));
    assert!(bench.editor().is_writing());
    bench.edit(|editor| editor.select_text(0, 5));
    assert_eq!(
        bench.edit(|editor| editor.copy_text()).as_deref(),
        Some("dagli")
    );
    bench.edit(|editor| editor.cut());
    bench.run(Command::Escape);
    assert_eq!(bench.added(), ["Text: appunti, page 1"]);
}

// --------------------------------------------------------------------- highlights and drawings

pub fn line_of_text(text: &str, left: f64, top: f64) -> TextLine {
    let count = text.chars().count();
    let place = |from: usize, to: usize| {
        let x = |at: usize| left + at as f64 * 10.0;
        Quad::from(Rect::new(x(from), top, x(to), top + 12.0))
    };
    TextLine {
        quad: place(0, count),
        text: text.to_owned(),
        chars: (0..count).map(|i| place(i, i + 1)).collect(),
    }
}

#[test]
fn a_highlight_follows_the_words_and_is_a_rectangle_elsewhere() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    let lines = vec![
        line_of_text("the first line", 100.0, 100.0),
        line_of_text("the second", 100.0, 120.0),
    ];
    let page = PageText {
        lines,
        complete: true,
    };
    service.says().texts.insert(0, page);
    let mut bench = open_with(service);
    bench.tool(Tool::Highlight);
    bench.drag((141.0, 105.0), (129.0, 125.0));
    let quads = |bench: &Bench| {
        let id = bench.editor().objects().last().unwrap().id;
        let object = bench.editor().object(id).unwrap();
        match &object.content {
            Content::Highlight(highlight) => highlight.quads.len(),
            _ => panic!(),
        }
    };
    assert_eq!(quads(&bench), 2);
    assert_eq!(bench.editor().tool(), Tool::Highlight, "for the next one");
    assert!(bench.editor().selected().is_empty());
    bench.drag((100.0, 500.0), (300.0, 540.0));
    assert_eq!(quads(&bench), 1);
    let id = bench.editor().objects().last().unwrap().id;
    assert_eq!(bench.bounds(id), [100.0, 500.0, 300.0, 540.0]);
    // A click takes nothing.
    bench.click(105.0, 105.0);
    assert_eq!(bench.added().len(), 2);
}

#[test]
fn lines_drawn_by_hand_are_one_step_each() {
    let mut bench = open(1);
    bench.tool(Tool::Ink);
    bench.edit(|editor| editor.change(Change::Width(5.0)));
    for y in [100.0, 200.0] {
        bench.drag((100.0, y), (300.0, y + 20.0));
    }
    // Only a press is a dot.
    bench.click(50.0, 50.0);
    assert_eq!(bench.editor().tool(), Tool::Ink);
    assert_eq!(bench.added().len(), 3);
    assert_eq!(bench.added()[2], "Drawing 3, page 1");
    bench.desk.undo();
    bench.desk.undo();
    assert_eq!(bench.added().len(), 1);
    assert_eq!(bench.editor().properties().width, Shared::Same(5.0));
}

/// A hand that scribbles, in points of the page.
fn scribble(i: usize) -> (f64, f64) {
    let t = i as f64 / 40.0;
    let shake = |k: f64| (i as f64 * k).sin() * 0.4;
    (
        300.0 + 200.0 * (t * 0.37).sin() + 40.0 * (t * 2.1).cos() + shake(1.7),
        400.0 + 300.0 * (t * 0.23).cos() + 40.0 * (t * 1.9).sin() + shake(2.3),
    )
}

/// The curves that these draws make, one after the other.
fn curves_of<'a>(draws: impl IntoIterator<Item = &'a Draw>) -> Vec<Segment> {
    let mut curves = Vec::new();
    for draw in draws {
        match draw {
            Draw::Stroke { path, .. } => {
                let moves = |segment: &&Segment| !matches!(segment, Segment::Move(_));
                curves.extend(path.segments.iter().filter(moves).copied());
            }
            Draw::Group { draws, .. } => curves.extend(curves_of(draws)),
            _ => panic!("another kind of draw"),
        }
    }
    curves
}

/// However long the line is, a movement makes and paints only its end, and what is on the page when the
/// pen goes up is what was seen.
#[test]
fn a_long_line_is_drawn_little_by_little() {
    for opacity in [1.0, 0.5] {
        let mut bench = open(1);
        bench.tool(Tool::Ink);
        bench.edit(|editor| {
            editor.change(Change::Width(0.5));
            editor.change(Change::Opacity(opacity));
        });
        let pointer = |bench: &Bench, i: usize| {
            // A spiral, where no turn is tight for the width: then the curves are there to be compared.
            let turns = (i as f64 / 12.0).sqrt() * 2.0;
            let (x, y) = (
                300.0 + 8.0 * turns * turns.cos(),
                420.0 + 8.0 * turns * turns.sin(),
            );
            bench.pointer(x, y, NONE, 1)
        };
        let start = pointer(&bench, 0);
        bench.desk.edit(|editor| editor.press(start));
        let mut before = bench.editor().frame();
        let mut known: HashSet<u64> = HashSet::new();
        let looks = |frame: &Frame| -> Vec<Arc<Look>> {
            let marks = frame.pages[0].marks.iter();
            let looks = marks.filter_map(|mark| match mark {
                Mark::Object { look, .. } => Some(look.clone()),
                _ => None,
            });
            looks.collect()
        };
        for i in 1..3000 {
            let to = pointer(&bench, i);
            bench.desk.edit(|editor| editor.moved(to));
            let now = bench.editor().frame();
            let Damage::Parts(parts) = now.changes_from(&before) else {
                panic!("{i}")
            };
            // The last points only, and not the whole page.
            let changed = parts.into_iter().reduce(Rect::and).unwrap().size();
            assert!(
                changed.width < 330.0 && changed.height < 330.0,
                "{i}: {changed:?}"
            );
            let seen = looks(&now);
            let new = seen.iter().filter(|look| known.insert(look.id)).count();
            assert!(new <= 3, "{i}: {new}");
            assert!(
                seen.len() <= if opacity < 1.0 { 1 } else { 20 },
                "{i}: {}",
                seen.len()
            );
            before = now;
        }
        let seen = looks(&before);
        let drawn = curves_of(seen.iter().flat_map(|look| &look.draws));
        let end = pointer(&bench, 2999);
        bench.edit(|editor| editor.release(end));
        let after = looks(&bench.editor().frame());
        assert_eq!(after.len(), 1);
        let made = curves_of(&after[0].draws);
        assert_eq!(made.len(), drawn.len());
        for (one, other) in made.iter().zip(&drawn) {
            let (Segment::Curve(a, b, c), Segment::Curve(d, e, f)) = (one, other) else {
                panic!("{one:?}")
            };
            let far = [(a, d), (b, e), (c, f)].map(|(p, q)| (*p - *q).length());
            assert!(far.iter().all(|far| *far < 1e-4), "{one:?}, {other:?}");
        }
        assert_eq!(bench.added(), ["Drawing, page 1"]);
        bench.desk.undo();
        assert!(bench.added().is_empty());
    }
}

/// A system can give many movements at once.
#[test]
fn a_line_goes_through_all_the_points_that_come_together() {
    let line = |together: usize| {
        let mut bench = open(1);
        bench.tool(Tool::Ink);
        let pointers: Vec<Pointer> = (0..700)
            .map(|i| {
                let (x, y) = scribble(i);
                bench.pointer(x, y, NONE, 1)
            })
            .collect();
        bench.edit(|editor| {
            editor.press(pointers[0]);
            for some in pointers[1..].chunks(together) {
                editor.moved_through(some);
            }
            editor.moved_through(&[]);
            editor.release(pointers[699]);
        });
        let id = bench.editor().objects()[0].id;
        bench.editor().object(id).unwrap().content.clone()
    };
    let one = line(1);
    assert_eq!(line(7), one);
    assert_eq!(line(1000), one);
    // For anything else only the last one counts.
    let mut bench = open(1);
    bench.tool(Tool::Rectangle);
    let at = |x, y| bench.pointer(x, y, PRIMARY, 1);
    let (start, far, end) = (at(100.0, 100.0), at(400.0, 500.0), at(200.0, 150.0));
    bench.edit(|editor| {
        editor.press(start);
        editor.moved_through(&[far, end]);
        editor.release(end);
    });
    let id = bench.editor().selected()[0];
    assert_eq!(bench.bounds(id), [100.0, 100.0, 200.0, 150.0]);
}

/// However long somebody draws without lifting the pen, it is one thing.
#[test]
fn a_line_that_never_ends_is_one_line() {
    let mut bench = open(1);
    bench.tool(Tool::Ink);
    let mut state = 12345_u64;
    let mut chance = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % 1000) as f64 / 1000.0
    };
    // A quick mouse that gives a thousand points in a second, for some minutes; and then jumps that no hand
    // can make, where every point is a corner.
    for (count, step) in [(260_000, 3.0), (120_000, 1000.0)] {
        let (mut x, mut y) = (300.0, 400.0);
        let mut pointers = Vec::with_capacity(count);
        for _ in 0..count {
            x = (x + (chance() - 0.5) * step).clamp(50.0, 530.0);
            y = (y + (chance() - 0.5) * step).clamp(50.0, 750.0);
            pointers.push(bench.pointer(x, y, NONE, 1));
        }
        bench.edit(|editor| {
            editor.press(pointers[0]);
            editor.moved_through(&pointers[1..]);
            editor.release(pointers[count - 1]);
        });
        assert_eq!(bench.added(), ["Drawing, page 1"]);
        let id = bench.editor().objects()[0].id;
        let object = bench.editor().object(id).unwrap();
        assert!(object.validate().is_ok());
        let Content::Ink(ink) = &object.content else {
            panic!()
        };
        let left = ink.strokes[0].len();
        assert!(ink.strokes.len() == 1 && left > 20_000, "{left}");
        bench.desk.undo();
        assert!(bench.added().is_empty());
    }
}

/// The pen went down on the page, and what it drew stays where it drew it.
#[test]
fn a_line_that_goes_out_of_the_page_stays_where_it_was_drawn() {
    for opacity in [1.0, 0.5] {
        let mut bench = open(2);
        bench.tool(Tool::Ink);
        bench.edit(|editor| editor.change(Change::Opacity(opacity)));
        bench.drag((593.0, 300.0), (620.0, 310.0));
        let id = bench.editor().objects()[0].id;
        assert_eq!(bench.bounds(id)[0], 593.0);
        // Another colour moves nothing either.
        bench.edit(|editor| editor.focus(id));
        bench.edit(|editor| editor.change(Change::Color(Color::BLACK)));
        assert_eq!(bench.bounds(id)[0], 593.0);
        // It does not go on for ever out there.
        bench.tool(Tool::Ink);
        bench.drag((300.0, 800.0), (300.0, 5000.0));
        let last = bench.editor().objects().last().unwrap().id;
        assert!(bench.bounds(last)[3] < 900.0);
    }
}

/// What is made or resized stays on the page where it began, and nothing scrolls away from that page.
#[test]
fn what_is_dragged_stays_on_its_page() {
    let mut bench = open(3);
    for tool in [Tool::Rectangle, Tool::Ellipse, Tool::Arrow, Tool::Highlight] {
        bench.tool(tool);
        let (start, end) = (
            bench.pointer(300.0, 700.0, PRIMARY, 1),
            bench.pointer(400.0, 2500.0, PRIMARY, 1),
        );
        bench.edit(|editor| editor.press(start));
        let below = Pointer {
            at: Point::new(end.at.x, SCREEN.height + 50.0),
            ..end
        };
        bench.edit(|editor| editor.moved(below));
        // As an app does at every frame, for a long time.
        for _ in 0..2000 {
            bench.edit(|editor| {
                let by = editor.drag_scroll();
                editor.scroll_by(by.x, by.y);
            });
        }
        let page = bench.editor().view().place(PageKey(0));
        assert!(page.bottom > SCREEN.height - 60.0, "{tool:?}: {page:?}");
        bench.edit(|editor| editor.release(below));
        let id = bench.editor().objects().last().unwrap().id;
        let bounds = bench.bounds(id);
        assert!(
            bounds[3] <= 842.0 && bounds[3] > 760.0,
            "{tool:?}: {bounds:?}"
        );
        assert_eq!(
            bench.added().last().unwrap().split(", ").last(),
            Some("page 1")
        );
        bench.edit(|editor| editor.scroll_to(0.0, 0.0));
        bench.desk.undo();
    }
    // The corner of one that is there.
    let id = bench.rectangle((300.0, 600.0), (400.0, 700.0));
    bench.drag_with((400.0, 700.0), (450.0, 3000.0), PRIMARY);
    assert_eq!(bench.bounds(id), [300.0, 600.0, 450.0, 842.0]);
    // What is out already is not pulled in when it is taken again.
    bench.drag_with((375.0, 700.0), (375.0, 900.0), PRIMARY);
    let out = bench.bounds(id);
    assert!(out[3] > 900.0, "{out:?}");
}

// ----------------------------------------------------------------------- images and signatures

pub fn image(bench: &Bench, name: &str) -> PathBuf {
    let path = bench.folder.path().join(name);
    std::fs::write(&path, b"\x89PNG").unwrap();
    path
}

#[test]
fn images_are_read_in_the_background_and_what_cannot_be_used_is_told() {
    let service = FakeService::with(&[("a.pdf", document(1))]).breaks(&["bad.png"]);
    let mut bench = open_with(service);
    let files = vec![
        image(&bench, "logo.png"),
        image(&bench, "bad.png"),
        image(&bench, "words.txt"),
    ];
    let at = bench.at(200.0, 300.0);
    bench.desk.edit(|editor| editor.add_images(files, Some(at)));
    assert!(bench.editor().is_loading());
    assert!(!bench.desk.can_run());
    bench.settle();
    assert!(!bench.editor().is_loading());
    assert_eq!(bench.added(), ["Image, page 1"]);
    let told: Vec<Event> = bench.said();
    let tells = told.iter().filter(|event| matches!(event, Event::Tell(_)));
    assert_eq!(tells.count(), 2, "{told:?}");
    let id = bench.editor().selected()[0];
    let object = bench.editor().object(id).unwrap();
    // The false engine says that every image is an A4 page: it is made to fit.
    assert!(object.placement.size.width <= 595.0 * 0.6);
    let Content::Image(picture) = object.content else {
        panic!()
    };
    assert_eq!(bench.editor().picture(picture).unwrap().bitmap.width, 400);
    // The proportions stay, unless Shift is held.
    let [left, top, right, bottom] = bench.bounds(id);
    let shape = (right - left) / (bottom - top);
    bench.drag_with((right, bottom), (left + 50.0, top + 200.0), PRIMARY);
    let [left, top, right, bottom] = bench.bounds(id);
    assert!(((right - left) / (bottom - top) - shape).abs() < 0.01);
}

#[test]
fn an_image_dropped_on_the_window_goes_on_the_page() {
    let mut bench = open(1);
    let path = image(&bench, "logo.png");
    bench.desk.add(vec![path], None);
    bench.settle();
    assert_eq!(bench.added(), ["Image, page 1"]);
    assert_eq!(bench.desk.shown().len(), 1);
}

#[test]
fn the_same_image_is_saved_once_and_those_not_used_are_not() {
    let mut bench = open(1);
    let first = image(&bench, "first.png");
    let second = image(&bench, "second.png");
    bench.edit(|editor| editor.add_images(vec![first], None));
    bench.run(Command::Delete);
    bench.edit(|editor| editor.add_images(vec![second], None));
    bench.run(Command::Duplicate);
    bench.start();
    let says = bench.service.says();
    let inputs = &says.job.as_ref().unwrap().inputs;
    let names: Vec<_> = inputs
        .iter()
        .map(|input| input.path.file_name().unwrap())
        .collect();
    assert_eq!(names, ["a.pdf", "second.png"]);
    assert!(inputs[1].path.is_file(), "a copy of ours");
    drop(says);
    let list = bench.saved();
    assert_eq!(list.objects.len(), 2);
    list.validate_images(1).unwrap();
}

pub fn a_signature() -> SignatureSource {
    let mut signing = Signing::default();
    signing.press(10.0, 10.0);
    signing.moved(100.0, 60.0);
    signing.moved(200.0, 20.0);
    signing.release();
    assert!(!signing.is_empty() && signing.look().bounds.is_some());
    SignatureSource::Drawn(signing)
}

/// As a line on the page: what is done stays, however long it is, and what is on the page is what was seen.
#[test]
fn a_signature_is_drawn_little_by_little() {
    let mut signing = Signing::default();
    assert!(signing.looks().is_empty());
    let mut known: HashSet<u64> = HashSet::new();
    for line in 0..3 {
        let hand = |i: usize| {
            let turns = (i as f64 / 12.0).sqrt() * 2.0;
            let (x, y) = (4.0 * turns * turns.cos(), 3.0 * turns * turns.sin());
            (100.0 + 100.0 * line as f64 + x, 90.0 + y)
        };
        let (x, y) = hand(0);
        signing.press(x, y);
        for i in 1..2000 {
            let (x, y) = hand(i);
            signing.moved(x, y);
            let looks = signing.looks();
            let new = looks.iter().filter(|look| known.insert(look.id)).count();
            assert!(new <= 3, "{line}, {i}: {new}");
        }
        let before: Vec<u64> = signing.looks().iter().map(|look| look.id).collect();
        signing.release();
        signing.moved(1.0, 1.0);
        let after: Vec<u64> = signing.looks().iter().map(|look| look.id).collect();
        assert_eq!(before, after, "nothing changes when the pen goes up");
    }
    let seen: Vec<_> = signing.looks();
    let seen = curves_of(seen.iter().flat_map(|look| &look.draws));
    let whole = curves_of(&signing.look().draws);
    assert_eq!(seen.len(), whole.len());
    for (one, other) in seen.iter().zip(&whole) {
        let (Segment::Curve(_, _, a), Segment::Curve(_, _, b)) = (one, other) else {
            panic!("{one:?}")
        };
        assert!((*a - *b).length() < 1e-4);
    }
    let count = signing.looks().len();
    signing.undo();
    assert!(signing.looks().len() < count);
    // What is not a place is not a line, and a press alone is a dot.
    signing.clear();
    signing.press(f64::NAN, 1.0);
    signing.release();
    assert!(signing.is_empty() && signing.looks().iter().all(|look| look.bounds.is_none()));
    signing.press(10.0, 10.0);
    signing.release();
    assert!(!signing.is_empty() && signing.looks()[0].bounds.is_some());
}

#[test]
fn a_signature_is_asked_for_once_and_kept_only_if_wanted() {
    let mut bench = open(1);
    bench.tool(Tool::Signature);
    assert_eq!(bench.said(), [Event::MakeSignature]);
    bench.edit(|editor| editor.sign_with(a_signature(), false));
    assert_eq!(bench.added(), ["Signature, page 1"]);
    bench.tool(Tool::Signature);
    bench.click(200.0, 700.0);
    assert_eq!(bench.added().len(), 2);
    let object = bench.editor().object(bench.editor().selected()[0]).unwrap();
    assert!(matches!(
        object.content,
        Content::Signature(Signature::Drawn(_))
    ));
    assert_eq!(object.placement.center, Point::new(200.0, 700.0));
    let kept = bench.folder.path().join("signature");
    bench.preferences.flush();
    assert!(!kept.exists());

    bench.edit(|editor| editor.sign_with(a_signature(), true));
    bench.preferences.flush();
    assert!(kept.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = kept.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Another one takes its place, also in the file.
    let before = std::fs::read(&kept).unwrap();
    let mut signing = Signing::default();
    signing.press(20.0, 20.0);
    signing.moved(150.0, 30.0);
    signing.release();
    bench.edit(|editor| editor.sign_with(SignatureSource::Drawn(signing), true));
    bench.preferences.flush();
    assert_ne!(std::fs::read(&kept).unwrap(), before);
    // Another window finds it.
    let mut other = Bench::with(FakeService::default());
    std::fs::copy(&kept, other.folder.path().join("signature")).unwrap();
    other.add(&["a.pdf"]);
    other.choose(ToolId::Edit);
    assert!(other.editor().has_signature());
    assert!(other.editor().signature_look().is_some());

    // Without the box nothing is kept, and the one of before goes. The new one is there for now.
    bench.edit(|editor| editor.sign_with(a_signature(), false));
    bench.preferences.flush();
    assert!(!kept.exists() && bench.editor().has_signature());

    bench.edit(|editor| editor.sign_with(a_signature(), true));
    bench.preferences.flush();
    assert!(kept.exists());
    bench.edit(|editor| editor.forget_signature());
    bench.preferences.flush();
    assert!(!kept.exists() && !bench.editor().has_signature());
    assert_eq!(bench.added().len(), 6, "those on the page stay");
}

// ------------------------------------------------------------------------------------- saving

pub fn made(name: &str) -> JobEvent {
    JobEvent::File(outcome(&at("a.pdf"), &[name]))
}

#[test]
fn saving_leaves_everything_as_it_is_and_can_be_done_again() {
    let mut bench = open(1);
    assert!(!bench.desk.can_run(), "nothing to save");
    bench.write(100.0, 100.0, "ciao");
    assert!(bench.desk.can_run());
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Running);
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.saved().objects.len(), 1);
    // Something is changed meanwhile.
    bench.rectangle((300.0, 300.0), (400.0, 400.0));
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    assert_eq!(bench.desk.summary().unwrap().created().len(), 1);
    assert_eq!(bench.added().len(), 2);
    assert!(
        bench.desk.has_unsaved_edits(),
        "the rectangle is in no file"
    );

    // From beside the results.
    assert!(bench.desk.can_run());
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Running);
    assert_eq!(bench.saved().objects.len(), 2);
    bench.tell(made("a-edited (1).pdf"));
    bench.finish(false);
    assert!(!bench.desk.has_unsaved_edits());
    // What is undone is no longer what was saved, and done again it is.
    bench.desk.undo();
    assert!(bench.desk.has_unsaved_edits());
    bench.desk.redo();
    assert!(!bench.desk.has_unsaved_edits());
    // The list of what was written is not kept among the habits.
    bench.preferences.flush();
    let settings = std::fs::read_to_string(bench.folder.path().join("settings.json")).unwrap();
    assert!(!settings.contains("ciao"));
}

#[test]
fn a_job_that_fails_or_is_stopped_saves_nothing_and_loses_nothing() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "ciao");
    bench.start();
    bench.desk.stop();
    bench.finish(true);
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert!(bench.desk.has_unsaved_edits() && bench.added().len() == 1);

    bench.start();
    bench.tell(JobEvent::File(FileOutcome {
        error: Some(PdfError::new(ErrorCode::Internal, "the worker died")),
        ..outcome(&at("a.pdf"), &[])
    }));
    bench.finish(false);
    assert!(bench.desk.has_unsaved_edits() && bench.added().len() == 1);
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Running);
}

#[test]
fn a_file_that_changes_does_not_take_away_the_edits() {
    let mut bench = Bench::with(FakeService::with(&[("a.pdf", document(2))]));
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    std::fs::write(&path, "another one").unwrap();
    // The engine notices it first.
    bench.service.says().is_changed = true;
    bench.edit(|editor| editor.go_to(PageKey(1)));
    bench.settle();
    assert!(bench.editor().is_outdated());
    assert_eq!(bench.added().len(), 1);
    assert!(!bench.desk.can_run());
    let words = text("app.editor.outdated", &[]);
    assert_eq!(bench.desk.what_is_missing(), Some(words));
    bench.service.says().is_changed = false;
    bench.desk.accept_new_document();
    bench.settle();
    assert!(!bench.editor().is_outdated() && bench.desk.can_run());
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Drawn);
}

/// Another program has put a form that only Adobe Acrobat shows in the place of the document.
#[test]
fn a_document_that_becomes_a_form_for_adobe_is_not_taken() {
    let mut bench = Bench::with(FakeService::with(&[("a.pdf", document(2))]));
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.said();
    std::fs::write(&path, "another one").unwrap();
    let mut says = bench.service.says();
    says.documents.insert("a.pdf".into(), only_for_adobe());
    drop(says);
    bench.desk.look_again();
    bench.settle();
    assert!(bench.editor().is_outdated() && !bench.desk.can_run());
    bench.desk.accept_new_document();
    bench.settle();
    // What was done is still here, and why the new one is not.
    let words = text(&format!("error.{}", ErrorCode::UnsupportedForm), &[]);
    assert!(bench.said().contains(&Event::Tell(words)));
    assert!(bench.editor().is_outdated());
    assert_eq!(bench.added().len(), 1);
}

/// The files are not looked at beside the results: the editor must not ask for ever.
#[test]
fn a_file_that_changes_beside_the_results_is_noticed_too() {
    let mut bench = Bench::with(FakeService::with(&[("a.pdf", document(9))]));
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.start();
    bench.tell(JobEvent::File(outcome(&path, &["a-edited.pdf"])));
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    std::fs::write(&path, "another one").unwrap();
    bench.service.says().is_changed = true;
    bench.edit(|editor| editor.go_to(PageKey(7)));
    assert!(bench.editor().is_outdated());
    bench.service.says().is_changed = false;
    bench.desk.accept_new_document();
    bench.settle();
    assert!(!bench.editor().is_outdated());
    assert_eq!(bench.desk.stage(), Stage::Options);
}

#[test]
fn going_back_to_the_tools_keeps_the_edits_and_another_file_does_not() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.edit(|editor| editor.change(Change::Color(Color(1, 2, 3))));
    bench.tool(Tool::Line);
    bench.edit(|editor| editor.change(Change::Color(Color(1, 2, 3))));
    bench.desk.go_back();
    bench.settle();
    assert!(bench.desk.editor().is_none() && bench.desk.has_unsaved_edits());
    bench.choose(ToolId::Edit);
    assert_eq!(bench.added().len(), 1);
    let id = bench.desk.shown()[0];
    bench.desk.remove(&[id].into());
    bench.desk.answer_leaving(LeaveAnswer::Discard);
    bench.settle();
    assert!(!bench.desk.has_unsaved_edits());
    // The colours are those used last.
    bench.add(&["b.pdf"]);
    assert!(bench.added().is_empty());
    bench.tool(Tool::Line);
    let color = bench.editor().properties().color;
    assert_eq!(color, Shared::Same(Color(1, 2, 3)));
}

// ----------------------------------------------------------- screen readers, warnings, painting

#[test]
fn what_goes_under_a_field_is_told_once() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().boxes = vec![PageBoxes {
        page: 0,
        boxes: vec![Rect::new(100.0, 100.0, 200.0, 120.0)],
    }];
    let mut bench = open_with(service);
    let words = Event::Tell(text("app.editor.covered", &[]));
    let id = bench.rectangle((300.0, 300.0), (400.0, 400.0));
    assert!(!bench.said().contains(&words));
    bench.drag_with((350.0, 350.0), (150.0, 150.0), PRIMARY);
    assert_eq!(
        bench.said().iter().filter(|event| **event == words).count(),
        1
    );
    assert_eq!(bench.editor().covered(), [id]);
    assert!(bench.editor().objects()[0].is_covered);
    bench.run(Command::Nudge(1.0, 0.0));
    assert!(!bench.said().contains(&words));
    bench.run(Command::Nudge(300.0, 300.0));
    assert!(bench.editor().covered().is_empty());
}

#[test]
fn everything_can_be_reached_and_done_with_the_keys() {
    let mut bench = open(2);
    let tab = |bench: &mut Bench, held| bench.edit(|editor| editor.key(Key::Tab, held));
    assert_eq!(tab(&mut bench, NONE), Answer::Ignored, "nothing here");
    bench.tool(Tool::Text);
    assert!(bench.run(Command::Insert));
    bench.edit(|editor| editor.type_text("in the middle"));
    bench.run(Command::Escape);
    for tool in [Tool::Rectangle, Tool::Arrow, Tool::Highlight] {
        bench.tool(tool);
        assert!(bench.run(Command::Insert), "{tool:?}");
    }
    bench.tool(Tool::Select);
    let order: Vec<ObjectId> = bench.editor().objects().iter().map(|one| one.id).collect();
    assert_eq!(order.len(), 4);
    bench.run(Command::Escape);
    bench.said();
    for id in &order {
        assert_eq!(tab(&mut bench, NONE), Answer::Done);
        assert_eq!(bench.editor().selected(), [*id]);
        assert!(matches!(&bench.said()[..], [Event::Say(words)] if words.ends_with("selected")));
    }
    assert_eq!(tab(&mut bench, NONE), Answer::Ignored, "the focus goes on");
    // To the panel, which is about the object still selected. The key that comes back to the pages is
    // of the window, so the focus is on that object again, and the next key goes to the one before.
    assert_eq!(bench.editor().selected(), [order[3]]);
    assert!(!bench.editor().properties().opacity.is_absent());
    assert_eq!(tab(&mut bench, SHIFT), Answer::Done);
    assert_eq!(bench.editor().selected(), [order[2]]);
    bench.run(Command::Previous);
    bench.run(Command::Previous);
    assert_eq!(tab(&mut bench, SHIFT), Answer::Ignored, "before the first");
    assert_eq!(bench.editor().selected(), [order[0]]);
    // It has gone meanwhile: from the page in sight again.
    bench.run(Command::Delete);
    assert_eq!(tab(&mut bench, NONE), Answer::Done);
    assert_eq!(bench.editor().selected(), [order[1]]);
    bench.run(Command::Escape);
    assert!(bench.editor().selected().is_empty());
    tab(&mut bench, NONE);
    // Its place is said, in millimeters.
    bench.said();
    bench.edit(|editor| editor.key(Key::Right, SHIFT));
    assert!(
        matches!(&bench.said()[..], [Event::Say(words)] if words.contains(" mm from the left"))
    );
}

#[test]
fn moving_paints_only_what_moves_and_keeps_its_look() {
    let mut bench = open(1);
    bench.rectangle((300.0, 300.0), (400.0, 400.0));
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let start = bench.pointer(150.0, 125.0, PRIMARY, 1);
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(bench_pointer(start, 10.0)));
    let before = bench.editor().frame();
    assert_eq!(before.changes_from(&before), Damage::Nothing);
    bench.edit(|editor| editor.moved(bench_pointer(start, 20.0)));
    let after = bench.editor().frame();
    let look = |frame: &Frame| {
        let marks = &frame.pages[0].marks;
        match marks.last().unwrap() {
            Mark::Object { look, by, .. } => (look.id, *by),
            mark => panic!("{mark:?}"),
        }
    };
    assert_eq!(look(&before).0, look(&after).0);
    assert_eq!(look(&after).1 - look(&before).1, Point::new(10.0, 0.0));
    let Damage::Parts(parts) = after.changes_from(&before) else {
        panic!()
    };
    let whole = parts.into_iter().reduce(Rect::and).unwrap();
    let size = whole.size();
    assert!(size.width < 130.0 && size.height < 70.0, "{whole:?}");
    let scrolled = {
        bench.edit(|editor| editor.scroll_by(0.0, 5.0));
        bench.editor().frame()
    };
    assert_eq!(scrolled.changes_from(&after), Damage::Everything);
    // The page scrolled under a pointer that is still: the object follows the pointer.
    assert_eq!(look(&scrolled).1.y, 5.0);
}

fn bench_pointer(start: Pointer, right: f64) -> Pointer {
    Pointer {
        at: start.at + Point::new(right, 0.0),
        ..start
    }
}

#[test]
fn the_app_is_told_when_there_is_something_to_paint() {
    let mut bench = open(1);
    bench.desk.take_changes();
    bench.desk.edit(|editor| editor.objects());
    assert!(bench.desk.take_changes().is_empty());
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    assert!(bench.desk.take_changes().contains(Changes::EDITOR));
    assert!(!bench.events.contains(&DeskEvent::CanClose));
}

#[test]
fn properties_of_many_are_shared_or_mixed() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "uno");
    bench.run(Command::Bold);
    bench.run(Command::Escape);
    bench.write(100.0, 200.0, "due");
    assert_eq!(
        bench.editor().properties().bold,
        Shared::Same(true),
        "as the last"
    );
    bench.run(Command::Bold);
    bench.run(Command::Escape);
    bench.rectangle((300.0, 300.0), (400.0, 400.0));
    bench.run(Command::SelectAll);
    let found = bench.editor().properties();
    assert_eq!(found.bold, Shared::Mixed);
    assert_eq!(found.font, Shared::Same(Family::Sans));
    assert_eq!(found.fill, Shared::Same(Some(Color::BLACK)));
    bench.edit(|editor| editor.change(Change::Font(Family::Mono)));
    // A colour being chosen is one step.
    for shade in 0..20 {
        bench.edit(|editor| editor.change(Change::Color(Color(shade, 0, 0))));
    }
    bench.edit(|editor| editor.change(Change::Opacity(f32::NAN)));
    bench.desk.undo();
    let found = bench.editor().properties();
    assert_eq!(found.color, Shared::Same(Color::BLACK));
    assert_eq!(found.font, Shared::Same(Family::Mono));
    // A rectangle keeps a border or a fill.
    bench.click(350.0, 350.0);
    bench.edit(|editor| editor.change(Change::Border(None)));
    bench.edit(|editor| editor.change(Change::Fill(None)));
    let found = bench.editor().properties();
    assert_eq!(
        (found.border, found.fill),
        (Shared::Same(None), Shared::Same(Some(Color::BLACK)))
    );
}

#[test]
fn a_photo_goes_through_the_system_and_is_saved_as_a_jpeg() {
    let service = FakeService {
        photos: Some(crate::photos::FakePhotos::default()),
        ..FakeService::with(&[("a.pdf", document(1))])
    };
    let mut bench = open_with(service);
    let photos = ["one.heic", "bad.heic", "late.heic"];
    let photos = photos.map(|name| image(&bench, name)).to_vec();
    bench.edit(|editor| editor.add_images(photos, None));
    assert_eq!(bench.added(), ["Image 1, page 1", "Image 2, page 1"]);
    bench.start();
    let says = bench.service.says();
    let photo = &says.job.as_ref().unwrap().inputs[1].path;
    assert_eq!(photo.extension().unwrap(), "jpg");
    drop(says);
    // Without a system that reads them they are told as what cannot be used.
    let mut bench = open(1);
    let photo = image(&bench, "one.heic");
    bench.edit(|editor| editor.add_images(vec![photo], None));
    assert!(bench.added().is_empty());
    assert!(matches!(&bench.said()[..], [Event::Tell(words)] if words.starts_with("one.heic: ")));
}

/// A worker that dies takes away a piece, and not the page nor what was added.
#[test]
fn a_piece_that_fails_once_is_asked_for_again() {
    let mut bench = open(20);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.service.says().dead_pages.insert(10);
    bench.desk.edit(|editor| editor.go_to(PageKey(10)));
    bench.background.run_next();
    bench.background.run_next();
    bench.service.says().dead_pages.clear();
    bench.rest();
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Drawn);
    assert_eq!(bench.added().len(), 1);
}

/// The button that saves is enabled beside the results too, and not when something is missing.
#[test]
fn beside_the_results_it_can_be_saved_again() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    for number in 1..4 {
        assert!(bench.desk.can_run(), "{number}");
        bench.start();
        assert_eq!(bench.desk.stage(), Stage::Running, "{number}");
        assert!(!bench.desk.can_run());
        bench.tell(made(&format!("a-edited ({number}).pdf")));
        bench.finish(false);
        assert_eq!(bench.desk.stage(), Stage::Results);
        bench.rectangle((100.0, 300.0), (200.0, 350.0));
    }
    assert_eq!(bench.saved().objects.len(), 3);
    bench.run(Command::SelectAll);
    bench.run(Command::Delete);
    assert!(!bench.desk.can_run(), "there is nothing to save");
}

#[test]
fn the_title_is_the_document_and_its_pages() {
    let mut bench = open(3);
    let title = ("a.pdf".to_owned(), Some("3 pages".to_owned()));
    assert_eq!(bench.desk.title(), title);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.start();
    assert_eq!(bench.desk.title(), title, "while it is saved");
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    assert_eq!(
        bench.desk.title(),
        title,
        "beside the results it is still on screen"
    );
    bench.desk.go_back();
    bench.desk.go_back();
    assert_eq!(
        bench.desk.title().0,
        text("app.files.one", &["1"]),
        "at the tools"
    );
}

/// The outline of something without height would only cover it.
#[test]
fn a_line_has_handles_and_no_outline() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    for tool in [Tool::Line, Tool::Arrow] {
        bench.tool(tool);
        bench.drag((100.0, 300.0), (300.0, 350.0));
        let over = bench.editor().frame().over;
        let handles = over
            .iter()
            .filter(|over| matches!(over, Over::Handle { .. }));
        assert_eq!((over.len(), handles.count()), (2, 2), "{over:?}");
    }
    bench.run(Command::SelectAll);
    let over = bench.editor().frame().over;
    let count = |is: fn(&Over) -> bool| over.iter().filter(|over| is(over)).count();
    assert_eq!(
        count(|over| matches!(over, Over::Outline(_))),
        1,
        "the rectangle"
    );
    assert_eq!(count(|over| matches!(over, Over::Around(_))), 1);
}

#[test]
fn without_its_fonts_the_editor_does_not_open_and_says_why() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().lacks_fonts = true;
    let mut bench = Bench::on(service, ToolId::Edit, &["a.pdf"]);
    assert!(bench.desk.editor().is_none());
    assert_eq!(bench.failure(), Some(error(ErrorCode::FontsUnavailable)));
    // The other tools do not write.
    bench.choose(ToolId::Rotate);
    assert_eq!(bench.failure(), None);
    bench.choose(ToolId::Edit);
    assert_eq!(bench.failure(), Some(error(ErrorCode::FontsUnavailable)));
}
