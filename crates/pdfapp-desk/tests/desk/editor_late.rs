//! The editor when things come late, or not at all, or when the document becomes another one: the
//! person goes on with what they are doing.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use pdfapp_core::ToolId;
use pdfapp_core::{ErrorCode, FileOutcome, JobEvent, PageBoxes, PageLayers, PageText, PdfError};
use pdfapp_desk::editor::*;
use pdfapp_desk::{LeaveAnswer, PreviewRequest, Stage};
use pdfapp_page::{Color, Content, Family, MAX_OBJECTS, Motion, ObjectId, PageKey, Point, Rect};

use crate::bench::*;
use crate::editor::*;
use crate::editor_random::Random;

const ALL_LAYERS: PageLayers = PageLayers {
    multiply: true,
    above: true,
    exact: true,
};

fn has_layer_above(bench: &Bench) -> bool {
    let frame = bench.editor().frame();
    let mut marks = frame.pages[0].marks.iter();
    marks.any(|mark| matches!(mark, Mark::Multiply(_)))
}

// ------------------------------------------------------------------- what is asked of the engine

#[test]
fn what_the_worker_loses_is_asked_again() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().layers.insert(0, ALL_LAYERS);
    service.says().boxes = vec![PageBoxes {
        page: 0,
        boxes: vec![Rect::new(100.0, 100.0, 200.0, 120.0)],
    }];
    // Both the layers and the boxes, twice each.
    service.says().loses = 4;
    let mut bench = open_with(service);
    bench.rest();
    assert!(has_layer_above(&bench));
    let id = bench.rectangle((100.0, 100.0), (150.0, 150.0));
    assert_eq!(bench.editor().covered(), [id]);

    // The words for the highlighter too.
    let page = PageText {
        lines: vec![line_of_text("the first line", 100.0, 300.0)],
        complete: true,
    };
    bench.service.says().texts.insert(0, page);
    bench.service.says().loses = 2;
    bench.tool(Tool::Highlight);
    bench.rest();
    bench.drag((100.0, 305.0), (300.0, 390.0));
    let id = bench.editor().objects().last().unwrap().id;
    assert_eq!(bench.bounds(id), [100.0, 300.0, 240.0, 312.0]);
}

#[test]
fn a_page_that_always_kills_the_worker_is_not_asked_for_ever() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().loses = usize::MAX;
    let mut bench = open_with(service);
    bench.rest();
    assert_eq!(bench.service.says().layers_asked.len(), 4);
    assert_eq!(bench.editor().frame().pages[0].sheet, SheetState::Drawn);
}

/// A worker that dies a few times while a page is being drawn is no reason to give the page up. One
/// that dies every time is, and the others are drawn meanwhile.
#[test]
fn a_page_is_given_up_only_when_the_worker_dies_every_time() {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    service.says().kills = Some((0, 3));
    let mut bench = open_with(service);
    let state = |bench: &Bench, page: usize| bench.editor().frame().pages[page].sheet;
    assert_ne!(state(&bench, 0), SheetState::Failed, "a pause, and again");
    bench.rest();
    assert_eq!(state(&bench, 0), SheetState::Drawn);

    let service = FakeService::with(&[("a.pdf", document(3))]);
    service.says().kills = Some((0, usize::MAX));
    let mut bench = open_with(service);
    let zoom = |editor: &mut Editor| editor.zoom_to(0.4, Point::default());
    bench.edit(zoom);
    assert_eq!(state(&bench, 1), SheetState::Drawn, "it does not wait");
    bench.rest();
    assert_eq!(state(&bench, 0), SheetState::Failed);
    assert_eq!(state(&bench, 1), SheetState::Drawn);
    let killed = usize::MAX - bench.service.says().kills.unwrap().1;
    assert!(killed <= 5, "{killed}");
    // The person can ask for it again.
    bench.service.says().kills = None;
    bench.edit(|editor| editor.try_page_again(PageKey(0)));
    bench.rest();
    assert_eq!(state(&bench, 0), SheetState::Drawn);
}

#[test]
fn a_fast_scroll_asks_only_about_where_it_stops() {
    let service = FakeService::with(&[("a.pdf", document(1000))]);
    service.says().layers.insert(999, ALL_LAYERS);
    let mut bench = open_with(service);
    bench.service.says().layers_asked.clear();
    bench.service.says().areas.clear();
    // Nothing has time to be answered.
    for page in 0..1000 {
        bench.desk.edit(|editor| editor.go_to(PageKey(page)));
    }
    bench.settle();
    let says = bench.service.says();
    assert!(says.layers_asked.len() <= 4, "{:?}", says.layers_asked);
    let elsewhere = says.areas.iter().filter(|area| area.page < 990);
    assert!(elsewhere.count() <= 2);
    drop(says);
    assert!(has_layer_above(&bench));
}

#[test]
fn the_words_that_arrive_during_a_highlight_change_it() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    let page = PageText {
        lines: vec![line_of_text("the first line", 100.0, 100.0)],
        complete: true,
    };
    service.says().texts.insert(0, page);
    let mut bench = open_with(service);
    bench
        .desk
        .edit(|editor| editor.choose_tool(Tool::Highlight));
    let (start, end) = (
        bench.pointer(100.0, 106.0, NONE, 1),
        bench.pointer(300.0, 190.0, NONE, 1),
    );
    bench.desk.edit(|editor| editor.press(start));
    bench.desk.edit(|editor| editor.moved(end));
    let height = |bench: &Bench| {
        let marks = bench.editor().marks_on(PageKey(0));
        let Some(Mark::Object { look, .. }) = marks.last() else {
            panic!()
        };
        look.bounds.unwrap().size().height
    };
    assert!(
        (height(&bench) - 84.0).abs() < 1.0,
        "a rectangle until then"
    );
    bench.settle();
    assert!(
        (height(&bench) - 12.0).abs() < 1.0,
        "without moving the pointer"
    );
}

// ------------------------------------------------------------------- an image on its way

/// Adds an image that is still being read.
fn words(top: f64) -> PageText {
    PageText {
        lines: vec![line_of_text("the first line", 100.0, top)],
        complete: true,
    }
}

/// A highlight over the line at 300, when nothing is known of the words yet.
fn early_highlight() -> Bench {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    service.says().texts.insert(0, words(300.0));
    let mut bench = open_with(service);
    let editor = |bench: &mut Bench, work: &dyn Fn(&mut Editor)| {
        bench.desk.edit(|editor| work(editor));
    };
    editor(&mut bench, &|editor| editor.choose_tool(Tool::Highlight));
    let (start, end) = (
        bench.pointer(100.0, 306.0, NONE, 1),
        bench.pointer(200.0, 306.0, NONE, 1),
    );
    editor(&mut bench, &|editor| editor.press(start));
    editor(&mut bench, &|editor| editor.moved(end));
    // Straight, and there is something to see.
    let marks = bench.editor().marks_on(PageKey(0));
    let Some(Mark::Object { look, .. }) = marks.last() else {
        panic!()
    };
    assert_eq!(look.bounds.unwrap().size().height, 16.0);
    editor(&mut bench, &|editor| editor.release(end));
    let id = bench.editor().objects()[0].id;
    assert_eq!(bench.bounds(id), [100.0, 298.0, 200.0, 314.0]);
    bench
}

#[test]
fn a_highlight_made_before_the_words_follows_them_when_they_come() {
    let on_words = [100.0, 300.0, 200.0, 312.0];
    let mut bench = early_highlight();
    let id = bench.editor().objects()[0].id;
    bench.settle();
    assert_eq!(bench.bounds(id), on_words);
    // It is one thing done, and it is right wherever it comes back.
    bench.desk.undo();
    assert!(bench.added().is_empty());
    assert_eq!(bench.desk.undo_name(), None);
    bench.desk.redo();
    assert_eq!(bench.bounds(id), on_words);

    // Also when the tool is put away and the page leaves the window, and other things are done: it
    // is right in all their steps, in the colour that it had.
    let mut bench = early_highlight();
    let color = bench.editor().properties().color;
    bench.desk.edit(|editor| {
        editor.change(Change::Color(Color::BLACK));
        editor.go_to(PageKey(1));
        editor.choose_tool(Tool::Rectangle);
        editor.run(Command::Insert);
        editor.run(Command::Duplicate);
        editor.run(Command::Undo);
    });
    bench.settle();
    for command in [Command::Redo, Command::Undo, Command::Undo] {
        assert_eq!(bench.bounds(id), on_words);
        assert!(bench.run(command));
    }
    assert_eq!(bench.bounds(id), on_words);
    bench.edit(|editor| editor.focus(id));
    assert_eq!(bench.editor().properties().color, color);
}

const BAND: [f64; 4] = [100.0, 298.0, 200.0, 314.0];

/// Nothing changes by itself when the person is already doing something else.
#[test]
fn an_early_highlight_waits_three_seconds() {
    for (waits, is_followed) in [(2900, true), (3000, false), (300_000, false)] {
        let mut bench = early_highlight();
        let id = bench.editor().objects()[0].id;
        // The time goes by, and the worker has not answered.
        bench.background.advance(Duration::from_millis(waits));
        bench.desk.pump();
        bench.settle();
        let on_words = [100.0, 300.0, 200.0, 312.0];
        let expected = if is_followed { on_words } else { BAND };
        assert_eq!(bench.bounds(id), expected, "{waits}");
    }
    // Each has its own time.
    let mut bench = early_highlight();
    bench.background.advance(Duration::from_millis(2000));
    bench.desk.pump();
    let (start, end) = (
        bench.pointer(100.0, 306.0, NONE, 1),
        bench.pointer(150.0, 306.0, NONE, 1),
    );
    bench.desk.edit(|editor| {
        editor.press(start);
        editor.moved(end);
        editor.release(end);
    });
    bench.background.advance(Duration::from_millis(1500));
    bench.desk.pump();
    bench.settle();
    let made: Vec<ObjectId> = bench.editor().objects().iter().map(|one| one.id).collect();
    let (first, second) = (made[0].min(made[1]), made[0].max(made[1]));
    assert_eq!(bench.bounds(first), BAND);
    assert_eq!(bench.bounds(second), [100.0, 300.0, 150.0, 312.0]);
}

/// What the person does to it is done to what they see, and so it stays: also in a copy, and going
/// back and forward.
#[test]
fn an_early_highlight_that_is_touched_stays_as_it_is_seen() {
    type Touch = fn(&mut Editor);
    let touches: [(&str, Touch); 8] = [
        ("move", |editor| {
            editor.run(Command::Nudge(50.0, 0.0));
        }),
        ("resize", |editor| {
            editor.run(Command::Grow(10.0, 0.0));
        }),
        ("copy", |editor| {
            editor.run(Command::Duplicate);
        }),
        ("cut", |editor| {
            editor.run(Command::Cut);
            editor.cut();
        }),
        ("colour", |editor| {
            editor.change(Change::Color(Color::BLACK))
        }),
        ("order", |editor| {
            editor.run(Command::Arrange(Order::Back));
        }),
        ("delete", |editor| {
            editor.run(Command::Delete);
        }),
        ("undo", |editor| {
            editor.run(Command::Escape);
            editor.run(Command::Undo);
            editor.run(Command::Redo);
        }),
    ];
    for (name, touch) in touches {
        let mut bench = early_highlight();
        let id = bench.editor().objects()[0].id;
        bench.desk.edit(|editor| {
            if name != "undo" {
                editor.focus(id);
            }
            touch(editor);
            editor.run(Command::Escape);
        });
        let seen = |bench: &Bench| {
            let objects = bench.editor().objects().into_iter();
            let bounds = objects.map(|one| bench.bounds(one.id));
            bounds.collect::<Vec<_>>()
        };
        let before = seen(&bench);
        bench.settle();
        assert_eq!(seen(&bench), before, "{name}");
        while bench.run(Command::Undo) && !bench.added().is_empty() {
            if name != "cut" && name != "delete" {
                assert_eq!(bench.bounds(id), BAND, "{name}");
            }
        }
        while bench.run(Command::Redo) {}
        assert_eq!(seen(&bench), before, "{name}");
    }
}

#[test]
fn the_words_that_arrive_during_a_drag_of_an_early_highlight_change_nothing() {
    let mut bench = early_highlight();
    let id = bench.editor().objects()[0].id;
    let (start, end) = (
        bench.pointer(150.0, 306.0, PRIMARY, 1),
        bench.pointer(150.0, 406.0, PRIMARY, 1),
    );
    bench.desk.edit(|editor| {
        editor.choose_tool(Tool::Select);
        editor.press(Pointer {
            held: NONE,
            ..start
        });
        editor.moved(end);
    });
    let height = |bench: &Bench| {
        let marks = bench.editor().marks_on(PageKey(0));
        let mut looks = marks.into_iter().filter_map(|mark| match mark {
            Mark::Object { look, .. } => look.bounds,
            _ => None,
        });
        looks.next().unwrap().size().height
    };
    assert_eq!(height(&bench), 16.0);
    bench.settle();
    assert_eq!(height(&bench), 16.0);
    bench.edit(|editor| editor.release(end));
    assert_eq!(bench.bounds(id), [100.0, 398.0, 200.0, 414.0]);
}

/// Lost with a worker, when nothing else needs them any more.
#[test]
fn the_words_for_an_early_highlight_are_asked_again() {
    let mut bench = early_highlight();
    let id = bench.editor().objects()[0].id;
    bench.desk.edit(|editor| {
        editor.choose_tool(Tool::Select);
        editor.go_to(PageKey(2));
    });
    bench.service.says().loses = usize::MAX;
    bench.settle();
    assert_eq!(bench.bounds(id), [100.0, 298.0, 200.0, 314.0]);
    bench.service.says().loses = 0;
    bench.rest();
    assert_eq!(bench.bounds(id), [100.0, 300.0, 200.0, 312.0]);
}

#[test]
fn a_highlight_without_words_is_as_high_as_a_line() {
    // They never come.
    let mut bench = early_highlight();
    let id = bench.editor().objects()[0].id;
    bench.service.says().loses = usize::MAX;
    bench.rest();
    assert_eq!(bench.bounds(id), [100.0, 298.0, 200.0, 314.0]);

    // There are none under it, and at the edges of the page it stays inside.
    let mut bench = open(1);
    bench.tool(Tool::Highlight);
    for (from, to, made) in [
        ((50.0, 500.0), (150.0, 500.0), [50.0, 492.0, 150.0, 508.0]),
        ((50.0, 1.0), (150.0, 1.0), [50.0, 0.0, 150.0, 16.0]),
        ((50.0, 841.0), (150.0, 841.0), [50.0, 826.0, 150.0, 842.0]),
        ((400.0, 100.0), (400.0, 300.0), [392.0, 100.0, 408.0, 300.0]),
        ((50.0, 600.0), (90.0, 640.0), [50.0, 600.0, 90.0, 640.0]),
        // As it was drawn, unless the hand only wanted to go straight.
        ((50.0, 700.0), (150.0, 708.0), [50.0, 700.0, 150.0, 708.0]),
        ((50.0, 720.0), (150.0, 724.0), [50.0, 720.0, 150.0, 724.0]),
        ((50.0, 750.0), (150.0, 753.0), [50.0, 743.5, 150.0, 759.5]),
    ] {
        bench.drag(from, to);
        let id = bench.editor().objects().last().unwrap().id;
        let last = bench.editor().objects().iter().map(|one| one.id).max();
        assert_eq!(bench.bounds(last.unwrap_or(id)), made);
    }
}

/// What is saved is what is seen: it does not change after it.
#[test]
fn a_highlight_saved_before_the_words_stays_as_it_was_saved() {
    let mut bench = early_highlight();
    let id = bench.editor().objects()[0].id;
    bench.desk.start();
    bench.settle();
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert_eq!(bench.bounds(id), BAND);
    assert!(!bench.desk.has_unsaved_edits());

    // Also when nothing was made after all.
    let mut bench = early_highlight();
    bench.desk.start();
    bench.settle();
    bench.finish(true);
    assert_eq!(bench.bounds(id), BAND);
}

#[test]
fn the_words_are_asked_when_the_tool_is_chosen() {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    service.says().texts.insert(0, words(300.0));
    let mut bench = open_with(service);
    bench.tool(Tool::Highlight);
    // From now on nothing more is answered.
    bench.service.says().loses = usize::MAX;
    bench.drag((100.0, 306.0), (200.0, 306.0));
    let id = bench.editor().objects()[0].id;
    assert_eq!(bench.bounds(id), [100.0, 300.0, 200.0, 312.0]);
}

fn image_on_its_way(bench: &mut Bench) {
    let path = image(bench, "logo.png");
    bench
        .desk
        .edit(|editor| editor.add_images(vec![path], None));
}

fn has_image(bench: &Bench) -> bool {
    bench.added().contains(&"Image, page 1".to_owned())
}

#[test]
fn an_image_that_arrives_does_not_touch_the_text_being_written() {
    let mut bench = open(1);
    image_on_its_way(&mut bench);
    bench.desk.edit(|editor| editor.choose_tool(Tool::Text));
    let place = bench.pointer(100.0, 100.0, NONE, 1);
    bench.desk.edit(|editor| editor.press(place));
    bench.desk.edit(|editor| editor.release(place));
    bench.desk.edit(|editor| editor.type_text("Mario Ro"));
    bench.settle();
    assert!(has_image(&bench) && bench.editor().is_writing());
    assert!(bench.editor().selected().is_empty());
    bench.edit(|editor| editor.type_text("ssi"));
    bench.edit(|editor| editor.key(Key::Backspace, NONE));
    bench.run(Command::Escape);
    assert!(
        bench
            .added()
            .contains(&"Text: Mario Ross, page 1".to_owned())
    );
    assert!(has_image(&bench));
    bench.desk.undo();
    bench.desk.undo();
    assert!(bench.added().is_empty());
}

#[test]
fn an_image_that_arrives_does_not_touch_a_drag() {
    let mut bench = open(1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    image_on_its_way(&mut bench);
    let (start, end) = (
        bench.pointer(150.0, 125.0, PRIMARY, 1),
        bench.pointer(250.0, 225.0, PRIMARY, 1),
    );
    // The guides are off with this key, which also adds to the selection when it is pressed.
    let start = Pointer {
        held: NONE,
        ..start
    };
    bench.desk.edit(|editor| editor.press(start));
    bench.desk.edit(|editor| editor.moved(end));
    bench.settle();
    assert!(has_image(&bench));
    assert_eq!(bench.editor().selected(), [id]);
    assert_eq!(bench.bounds(id), [200.0, 200.0, 300.0, 250.0]);
    bench.edit(|editor| editor.release(end));
    assert_eq!(bench.bounds(id), [200.0, 200.0, 300.0, 250.0]);
    bench.desk.undo();
    assert_eq!(bench.bounds(id), [100.0, 100.0, 200.0, 150.0]);
    assert!(has_image(&bench), "it was added before the end of the drag");
}

#[test]
fn an_image_that_arrives_does_not_touch_what_is_being_drawn() {
    for tool in [Tool::Rectangle, Tool::Highlight, Tool::Ink] {
        let mut bench = open(1);
        image_on_its_way(&mut bench);
        bench.desk.edit(|editor| editor.choose_tool(tool));
        let (start, end) = (
            bench.pointer(100.0, 100.0, PRIMARY, 1),
            bench.pointer(200.0, 150.0, PRIMARY, 1),
        );
        bench.desk.edit(|editor| editor.press(start));
        bench.desk.edit(|editor| editor.moved(end));
        bench.settle();
        assert_eq!(bench.editor().tool(), tool);
        bench.edit(|editor| editor.release(end));
        assert_eq!(bench.added().len(), 2, "{tool:?}");
    }
}

#[test]
fn an_image_that_arrives_is_selected_only_if_nothing_was_touched() {
    let mut bench = open(1);
    image_on_its_way(&mut bench);
    bench.settle();
    assert_eq!(bench.editor().selected().len(), 1);
    let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let copied = bench
        .edit(|editor| editor.copy())
        .unwrap()
        .to_bytes()
        .unwrap();
    bench.run(Command::Escape);
    bench.desk.edit(|editor| editor.paste_bytes(copied, None));
    bench.desk.edit(|editor| editor.focus(id));
    bench.settle();
    assert_eq!(bench.editor().selected(), [id], "chosen meanwhile");
    assert_eq!(bench.added().len(), 3);
}

/// The app looks in the clipboard in another thread: what it finds can come when the person already
/// does something else.
#[test]
fn what_is_pasted_can_come_when_the_person_is_writing() {
    let png = || b"\x89PNG".to_vec();
    for comes_later in [false, true] {
        for is_image in [true, false] {
            let mut bench = open(1);
            let id = bench.rectangle((100.0, 100.0), (200.0, 150.0));
            let clip = bench.edit(|editor| editor.copy()).unwrap();
            bench.edit(|editor| editor.focus(id));
            let answer = bench.edit(|editor| editor.run(Command::Paste));
            assert_eq!(answer, Answer::Paste);
            if comes_later {
                bench.write(300.0, 300.0, "Mario");
            }
            bench.edit(|editor| match is_image {
                true => editor.add_image_bytes(png(), None),
                false => editor.paste(&clip, None),
            });
            assert_eq!(bench.added().len(), if comes_later { 3 } else { 2 });
            let added = "Added";
            let said = bench.said();
            let is_told = said.iter().any(|event| {
                matches!(event, Event::Say(words) if words.contains(added) || words.contains("added"))
            });
            assert!(is_told, "{said:?}");
            if comes_later {
                assert!(bench.editor().is_writing() && bench.editor().selected().is_empty());
                bench.edit(|editor| editor.type_text(" Rossi"));
                bench.run(Command::Escape);
                let words = "Text: Mario Rossi, page 1".to_owned();
                assert!(bench.added().contains(&words), "{:?}", bench.added());
                // Each is a step: the text, what was pasted, the rectangle.
                bench.desk.undo();
                assert_eq!(bench.added().len(), 2);
                bench.desk.undo();
                assert_eq!(bench.added(), ["Rectangle, page 1"]);
            } else {
                assert_eq!(bench.editor().selected().len(), 1);
                assert_ne!(bench.editor().selected(), [id]);
            }
        }
    }
}

/// A press, a key or another tool are enough, also when they change nothing.
#[test]
fn an_image_is_not_selected_after_anything_was_done() {
    type Act = fn(&mut Editor);
    let acts: [(&str, Act, bool); 12] = [
        ("nothing", |_| {}, true),
        ("not scrolling", |editor| editor.scroll_by(0.0, 0.0), true),
        (
            "the wheel",
            |editor| editor.wheel(0.0, 60.0, Point::default(), NONE),
            false,
        ),
        ("the bar", |editor| editor.scroll_to(0.0, 100.0), false),
        ("a small picture", |editor| editor.go_to(PageKey(5)), false),
        (
            "two fingers",
            |editor| editor.zoom_by(1.3, Point::new(300.0, 300.0)),
            false,
        ),
        (
            "a double tap",
            |editor| editor.smart_zoom(Point::new(300.0, 300.0)),
            false,
        ),
        ("a fit", |editor| editor.fit(Fit::Page), false),
        (
            "a key",
            |editor| {
                editor.key(Key::F2, NONE);
            },
            false,
        ),
        ("a tool", |editor| editor.choose_tool(Tool::Select), false),
        (
            "a press",
            |editor| {
                let pointer = Pointer {
                    at: Point::new(500.0, 500.0),
                    held: NONE,
                    clicks: 1,
                };
                editor.press(pointer);
                editor.release(pointer);
            },
            false,
        ),
        ("a style", |editor| editor.change(Change::Width(3.0)), false),
    ];
    for (name, act, is_selected) in acts {
        let mut bench = open(9);
        image_on_its_way(&mut bench);
        bench.desk.edit(act);
        let place = |bench: &Bench| {
            let view = bench.editor().view();
            (view.scroll(), view.zoom())
        };
        let before = place(&bench);
        bench.settle();
        assert_eq!(place(&bench), before, "{name}: nobody is taken anywhere");
        assert!(has_image(&bench));
        assert_eq!(
            bench.editor().selected().len(),
            usize::from(is_selected),
            "{name}"
        );
    }
}

/// The clipboard had nothing to paste, and later something is dropped or chosen.
#[test]
fn a_paste_of_nothing_leaves_no_mark() {
    for way in 0..3 {
        let mut bench = open(1);
        assert_eq!(
            bench.edit(|editor| editor.run(Command::Paste)),
            Answer::Paste
        );
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        bench.run(Command::Escape);
        let (path, at) = (image(&bench, "logo.png"), bench.at(300.0, 300.0));
        match way {
            0 => bench.edit(|editor| editor.add_images(vec![path], Some(at))),
            1 => bench.desk.add(vec![path], None),
            _ => {
                bench.tool(Tool::Image);
                bench.edit(|editor| editor.add_images(vec![path], None));
            }
        }
        bench.settle();
        assert_eq!(bench.editor().selected().len(), 1, "{way}");
    }
}

/// The first takes long to be read, and the second is ready at once.
#[test]
fn images_go_on_the_page_in_the_order_in_which_they_were_asked_for() {
    let mut bench = open(1);
    let path = image(&bench, "logo.png");
    let (begun, has_begun) = mpsc::channel();
    let (go_on, goes_on) = mpsc::channel();
    bench.service.says().image_waits = Some((begun, goes_on));
    let add = |bench: &mut Bench, y| {
        let (path, at) = (path.clone(), bench.at(300.0, y));
        bench
            .desk
            .edit(|editor| editor.add_images(vec![path], Some(at)));
    };
    add(&mut bench, 200.0);
    let background = bench.background.clone();
    let slow = std::thread::spawn(move || background.run_all());
    let limit = Duration::from_secs(20);
    has_begun.recv_timeout(limit).expect("the first is read");
    add(&mut bench, 500.0);
    bench.settle();
    assert!(bench.added().is_empty() && bench.editor().is_loading());
    assert!(!bench.desk.can_run(), "it waits for both");
    go_on.send(()).unwrap();
    slow.join().unwrap();
    bench.settle();
    assert_eq!(bench.added().len(), 2);
    assert!(!bench.editor().is_loading());
    bench.desk.undo();
    let left = bench.editor().objects()[0].id;
    let bounds = bench.bounds(left);
    assert!(
        bounds[1] < 200.0 && bounds[3] > 200.0,
        "the first one: {bounds:?}"
    );
}

/// Whatever the person does, images that arrive at any moment change nothing of it.
#[test]
fn images_arrive_at_every_moment() {
    let sessions = std::env::var("PDFAPP_STRESS").ok();
    let sessions = sessions.and_then(|count| count.parse().ok()).unwrap_or(60);
    for seed in 1..=sessions {
        let mut random = seed * 0x9e37_79b9_u64 + 7;
        let mut below = |most: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % most
        };
        let mut bench = open(6);
        let path = image(&bench, "logo.png");
        bench.settle();
        // Whether something was done since the last image was asked for, and since the keys to paste.
        let (mut asked, mut is_touched) = (0, false);
        let mut since_paste: Option<bool> = None;
        for step in 0..80 {
            let said = format!("{seed}, step {step}");
            let place = (100.0 + below(400) as f64, 100.0 + below(400) as f64);
            let pointer = bench.pointer(place.0, place.1, NONE, 1);
            let what = below(18);
            let path = path.clone();
            let at = Point::new(place.0, place.1);
            let by = below(900) as f64 - 450.0;
            let place_now = |bench: &Bench| {
                let view = bench.editor().view();
                (view.scroll(), view.zoom())
            };
            let place_before = place_now(&bench);
            bench.desk.edit(|editor| match what {
                12 => editor.scroll_by(0.0, by),
                13 => editor.go_to(PageKey(below(6) as u32)),
                14 => editor.zoom_by(0.6 + below(9) as f64 / 10.0, at),
                15 => editor.wheel(0.0, by / 4.0, at, NONE),
                16 => editor.fit(Fit::Width),
                0 => editor.press(pointer),
                1 | 2 => editor.moved(pointer),
                3 => editor.release(pointer),
                4 => {
                    editor.choose_tool([Tool::Text, Tool::Rectangle, Tool::Ink][below(3) as usize])
                }
                5 | 6 => editor.type_text("x"),
                7 => {
                    editor.key(Key::Escape, NONE);
                }
                8 => assert_eq!(editor.run(Command::Paste), Answer::Paste),
                9 => {
                    editor.add_images(vec![path], None);
                    asked += 1;
                }
                10 => {
                    editor.add_image_bytes(b"\x89PNG".to_vec(), None);
                    asked += 1;
                }
                _ => {}
            });
            match what {
                0 | 4..=7 | 13 | 16 => {
                    is_touched = true;
                    since_paste = since_paste.map(|_| true);
                }
                12 | 14 | 15 if place_now(&bench) != place_before => {
                    is_touched = true;
                    since_paste = since_paste.map(|_| true);
                }
                8 => (is_touched, since_paste) = (true, Some(false)),
                // The first one that is given is what was pasted.
                9 | 10 => is_touched = since_paste.take().unwrap_or(false),
                _ => {}
            }
            if below(3) > 0 {
                continue;
            }
            // Some of what was asked for comes now.
            for _ in 0..below(4) {
                bench.background.run_next();
            }
            let seen = |bench: &Bench| {
                let editor = bench.editor();
                let words = editor.typing().map(|typing| {
                    (
                        typing.text().to_owned(),
                        typing.selection(),
                        typing.marked(),
                    )
                });
                (words, editor.is_dragging(), editor.is_writing())
            };
            let selected = bench.editor().selected().to_vec();
            let (before, tool) = (seen(&bench), bench.editor().tool());
            let view = place_now(&bench);
            bench.desk.pump();
            assert_eq!(seen(&bench), before, "{said}");
            let now = bench.editor().selected().to_vec();
            if now != selected {
                assert!(
                    !is_touched && !before.1 && !before.2,
                    "{said}: {selected:?}, {now:?}"
                );
            } else {
                assert_eq!(bench.editor().tool(), tool, "{said}");
                assert_eq!(place_now(&bench), view, "{said}");
            }
        }
        bench.run(Command::Escape);
        bench.run(Command::Escape);
        bench.settle();
        let images = |bench: &Bench| {
            let names = bench.added().into_iter();
            names.filter(|name| name.starts_with("Image")).count()
        };
        // All of them, and each is a step that can be taken back alone.
        assert!(images(&bench) <= asked);
        let mut left = images(&bench);
        while bench.run(Command::Undo) {
            let now = images(&bench);
            assert!(left.abs_diff(now) <= 1, "{seed}: {left}, {now}");
            left = now;
        }
        assert!(bench.added().is_empty(), "{seed}");
    }
}

// ----------------------------------------------------------------------- cutting in two halves

#[test]
fn nothing_is_taken_away_before_it_is_in_the_clipboard() {
    let mut bench = open(1);
    assert!(bench.edit(|editor| editor.begin_cut()).is_none(), "nothing");
    let first = bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.write(100.0, 300.0, "Mario");
    bench.run(Command::Escape);
    bench.edit(|editor| editor.focus(first));
    assert_eq!(bench.edit(|editor| editor.run(Command::Cut)), Answer::Cut);
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    assert!(cut.clip().is_some() && cut.text().is_none());
    // The clipboard is busy: it is forgotten, and nothing has happened.
    assert_eq!(bench.added().len(), 2);
    let name = bench.desk.undo_name();
    drop(cut);
    assert_eq!(bench.desk.undo_name(), name);

    // It is not, but meanwhile the person has chosen something else, which stays.
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.run(Command::Next);
    let other = bench.editor().selected().to_vec();
    assert_ne!(other, [first]);
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(bench.added(), ["Text: Mario, page 1"]);
    assert_eq!(bench.editor().selected(), other);
    let cutting = text("app.editor.did.cut", &[]);
    assert_eq!(bench.desk.undo_name(), Some(cutting));
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)), "only once");
    bench.desk.undo();
    assert_eq!(bench.added().len(), 2);

    // What was changed after the copy is not what is in the clipboard.
    bench.edit(|editor| editor.focus(first));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.run(Command::Nudge(5.0, 0.0));
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(bench.added().len(), 2);
    // Nor what is being written in, or is in another document.
    bench.run(Command::Next);
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.run(Command::EditText);
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)));
    assert!(bench.editor().is_writing());
    bench.run(Command::Escape);
    // Two windows with the same in them, done in the same way.
    let window = || {
        let mut bench = open(1);
        bench.write(100.0, 300.0, "Mario");
        bench.run(Command::Escape);
        bench
    };
    let (mut bench, mut other) = (window(), window());
    let cut = bench.edit(|editor| {
        let id = editor.objects()[0].id;
        editor.focus(id);
        editor.begin_cut()
    });
    assert!(!other.edit(|editor| editor.finish_cut(&cut.unwrap())));
    assert_eq!(other.added().len(), 1);
}

#[test]
fn a_text_being_written_is_cut_in_two_halves() {
    let mut bench = open(1);
    bench.write(100.0, 300.0, "Mario Rossi");
    assert!(
        bench.edit(|editor| editor.begin_cut()).is_none(),
        "nothing is selected"
    );
    let words = |bench: &Bench| {
        let editor = bench.editor();
        let typing = editor.typing().unwrap();
        (typing.text().to_owned(), typing.selection())
    };
    bench.edit(|editor| editor.select_text(0, 6));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    assert_eq!((cut.text(), cut.clip().is_none()), (Some("Mario "), true));
    assert_eq!(words(&bench), ("Mario Rossi".into(), 0..6), "nothing yet");
    // The person goes on writing at the end.
    bench.edit(|editor| editor.go(Motion::TextEnd, false));
    bench.edit(|editor| editor.type_text("ni"));
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(
        words(&bench),
        ("Rossini".into(), 7..7),
        "the caret stays there"
    );
    bench.desk.undo();
    assert_eq!(words(&bench).0, "Mario Rossini", "one step");
    // With the selection as it was the caret is where it was cut.
    bench.edit(|editor| editor.select_text(6, 13));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(words(&bench), ("Mario ".into(), 6..6));
    // Letters that are being composed are not ended: it waits for them.
    bench.edit(|editor| editor.type_text("Rossi"));
    bench.edit(|editor| editor.select_text(0, 6));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.edit(|editor| editor.go(Motion::TextEnd, false));
    bench.edit(|editor| editor.compose("n", 1..1, None));
    bench.edit(|editor| editor.compose("ni", 2..2, None));
    assert!(bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(words(&bench).0, "Mario Rossini");
    let is_composing = |bench: &Bench| bench.editor().typing().unwrap().marked().is_some();
    assert!(is_composing(&bench) && !bench.editor().must_finish_input_method());
    bench.edit(|editor| editor.compose("nì", 3..3, None));
    assert!(is_composing(&bench));
    bench.edit(|editor| editor.type_text("nì"));
    assert_eq!(words(&bench).0, "Rossinì");
    assert!(!is_composing(&bench) && !bench.editor().must_finish_input_method());
    bench.edit(|editor| editor.select_text(0, 8));
    bench.edit(|editor| editor.type_text("Mario "));
    // Changed since, or no longer being written.
    bench.edit(|editor| editor.select_text(0, 5));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.edit(|editor| editor.type_text("Luigi"));
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(words(&bench).0, "Luigi ");
    bench.edit(|editor| editor.select_text(0, 5));
    let cut = bench.edit(|editor| editor.begin_cut()).unwrap();
    bench.run(Command::Escape);
    assert!(!bench.edit(|editor| editor.finish_cut(&cut)));
    assert_eq!(bench.added(), ["Text: Luigi, page 1"]);
}

// ------------------------------------------------------------------- letters that a font lacks

#[test]
fn no_way_lets_in_letters_that_cannot_be_saved() {
    let mut bench = open(1);
    // Sans has these two, Mono does not.
    bench.write(100.0, 100.0, "norma ‖x‖ ♃");
    bench.run(Command::Escape);
    assert_eq!(bench.added(), ["Text: norma ‖x‖ ♃, page 1"]);
    bench.said();
    let id = bench.editor().selected()[0];
    bench.edit(|editor| editor.change(Change::Font(Family::Mono)));
    assert_eq!(bench.added(), ["Text: norma x, page 1"]);
    let told = bench.said();
    let words = text("app.editor.missing", &["‖ ♃"]);
    assert!(told.contains(&Event::Tell(words.clone())), "{told:?}");
    // With one step both the font and the letters come back.
    bench.desk.undo();
    assert_eq!(bench.added(), ["Text: norma ‖x‖ ♃, page 1"]);

    // The same while writing.
    bench.edit(|editor| editor.focus(id));
    bench.run(Command::EditText);
    bench.edit(|editor| editor.change(Change::Font(Family::Mono)));
    assert_eq!(bench.editor().typing().unwrap().text(), "norma x ");
    assert_eq!(bench.editor().warning(), Some(&*words));
    bench.run(Command::Escape);

    // And from another program, which can have written anything.
    let clip = bench
        .edit(|editor| editor.copy())
        .unwrap()
        .to_bytes()
        .unwrap();
    let place = clip.windows(5).position(|part| part == b"norma").unwrap();
    let mut other = clip.clone();
    // As many bytes as before.
    other.splice(place..place + 5, "日ab".bytes());
    bench.said();
    bench.edit(|editor| editor.paste_bytes(other, None));
    assert_eq!(bench.added().len(), 2);
    let told = bench.said();
    assert!(
        told.contains(&Event::Tell(text("app.editor.missing", &["日"]))),
        "{told:?}"
    );
    bench.start();
    let list = bench.saved();
    for object in &list.objects {
        let Content::Text(text) = &object.content else {
            panic!()
        };
        assert_eq!(fonts().missing(text.font_id(), &text.text), []);
    }
}

/// The zoom of the keys and of the menu is about what is being written, and that of the wheel and of the
/// fingers about the pointer.
#[test]
fn zooming_while_writing_keeps_the_caret_in_sight() {
    let commands = [
        Command::ZoomIn,
        Command::ZoomOut,
        Command::Zoom(8.0),
        Command::Zoom(0.25),
        Command::ActualSize,
        Command::Zoom(6.0),
        Command::FitPage,
        Command::FitWidth,
        Command::Zoom(3.0),
        Command::ZoomIn,
    ];
    // At the corners of the page, and with the text scrolled away before.
    for (x, y) in [(20.0, 20.0), (500.0, 60.0), (30.0, 780.0), (480.0, 800.0)] {
        for is_away in [false, true] {
            let mut bench = open(3);
            bench.write(x, y, "ciao");
            for command in commands {
                if is_away {
                    bench.edit(|editor| editor.scroll_by(0.0, 3000.0));
                }
                assert!(bench.run(command), "{command:?}");
                let editor = bench.editor();
                assert!(editor.is_writing());
                let head = editor.typing().unwrap().head().index;
                let caret = Rect::around(editor.text_quads(head..head)[0].0).unwrap();
                let screen = editor.view().screen();
                assert!(
                    caret.left >= -1.0
                        && caret.right <= screen.width + 1.0
                        && caret.top >= -1.0
                        && caret.bottom <= screen.height + 1.0,
                    "{x}, {y}, {command:?}: {caret:?}"
                );
            }
        }
    }
    // Around the pointer, whatever is being written.
    let mut bench = open(3);
    bench.write(100.0, 100.0, "ciao");
    let at = Point::new(700.0, 500.0);
    let there = |bench: &Bench| bench.editor().view().to_page(PageKey(0), at);
    // Large enough for the edges of the pages not to matter.
    bench.edit(|editor| editor.zoom_by(3.0, at));
    let before = there(&bench);
    bench.edit(|editor| editor.zoom_by(1.5, at));
    let after = there(&bench);
    assert!((after - before).length() < 1.0, "{before:?}, {after:?}");
}

/// Why letters are not there is said until the person changes the text, whatever the system sends.
#[test]
fn the_reason_stays_until_the_text_changes() {
    type Act = fn(&mut Editor);
    let mut bench = open(1);
    bench.write(100.0, 300.0, "a");
    let told = |bench: &Bench| bench.editor().warning().map(str::to_owned);
    // As an input method does: the letters composed, confirmed, and then an empty composition.
    bench.edit(|editor| editor.compose("にほん", 9..9, None));
    bench.edit(|editor| editor.compose("日本", 6..6, None));
    assert_eq!(told(&bench), None);
    bench.edit(|editor| editor.type_text("日本"));
    let words = told(&bench).expect("the fonts do not have them");
    assert!(words.contains('日'), "{words}");
    let nothings: [(&str, Act); 7] = [
        ("compose", |editor| editor.compose("", 0..0, None)),
        ("type", |editor| editor.type_text("")),
        ("delete", |editor| editor.delete_to(Motion::Right)),
        ("caret", |editor| editor.go(Motion::Right, false)),
        ("select", |editor| editor.select_text(0, 0)),
        ("finished", |editor| editor.input_method_finished()),
        ("confirm", |editor| editor.confirm()),
    ];
    for (name, nothing) in nothings {
        bench.edit(nothing);
        assert_eq!(told(&bench), Some(words.clone()), "{name}");
        assert_eq!(bench.added(), ["Text: a, page 1"], "{name}");
        bench.edit(|editor| editor.go(Motion::TextEnd, false));
    }
    // A change of the person is another matter, and other letters have their own words.
    bench.edit(|editor| editor.type_text("語"));
    assert!(told(&bench).is_some_and(|now| now.contains('語') && now != words));
    let changes: [(&str, Act); 5] = [
        ("type", |editor| editor.type_text("b")),
        ("compose", |editor| editor.compose("n", 1..1, None)),
        ("delete", |editor| editor.delete_to(Motion::Left)),
        ("undo", |editor| {
            assert!(editor.run(Command::Undo).is_for_us())
        }),
        ("range", |editor| editor.replace_text("c", Some(0..1))),
    ];
    for (name, change) in changes {
        bench.edit(|editor| editor.type_text("日本"));
        assert!(told(&bench).is_some(), "{name}");
        bench.edit(change);
        assert_eq!(told(&bench), None, "{name}");
        bench.edit(|editor| editor.compose("", 0..0, None));
        bench.edit(|editor| editor.type_text("d"));
    }
}

#[test]
fn a_font_that_has_none_of_the_letters_is_not_taken() {
    let mut bench = open(1);
    bench.write(100.0, 100.0, "‖");
    bench.edit(|editor| editor.change(Change::Font(Family::Mono)));
    let typing = bench.editor().typing().unwrap();
    assert_eq!((typing.text(), typing.text_box().font), ("‖", Family::Sans));
    bench.run(Command::Escape);
    bench.edit(|editor| editor.change(Change::Font(Family::Mono)));
    assert_eq!(bench.added(), ["Text: ‖, page 1"]);
    assert_eq!(bench.editor().properties().font, Shared::Same(Family::Sans));
}

// ------------------------------------------------------------------- another document

/// Open on a real file, which another program can write again.
pub fn real(pages: usize) -> (Bench, std::path::PathBuf) {
    let mut bench = Bench::with(FakeService::with(&[("a.pdf", document(pages))]));
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    (bench, path)
}

pub fn write_again(bench: &mut Bench, path: &std::path::Path, pages: usize) {
    let documents = &mut bench.service.says().documents;
    documents.insert("a.pdf".into(), document(pages));
    let length = std::fs::read(path).unwrap().len();
    std::fs::write(path, "x".repeat(length + 1)).unwrap();
}

#[test]
fn what_was_on_a_page_that_is_gone_is_told_and_can_be_brought_back() {
    let (mut bench, path) = real(9);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.edit(|editor| editor.go_to(PageKey(7)));
    bench.edit(|editor| editor.paste_text("sulla ottava"));
    write_again(&mut bench, &path, 2);
    bench.desk.look_again();
    bench.settle();
    assert!(bench.editor().is_outdated());
    bench.said();
    // The text was still being written.
    bench.desk.accept_new_document();
    bench.settle();
    assert!(!bench.editor().is_outdated() && !bench.editor().is_writing());
    let words = text("app.editor.lost.one", &["1"]);
    assert!(bench.said().contains(&Event::Tell(words.clone())));
    assert_eq!(bench.added(), ["Rectangle, page 1"]);
    assert!(bench.editor().panel().notes.contains(&words));

    // It is not saved, nothing is stopped, and closing asks.
    bench.start();
    assert_eq!(bench.saved().objects.len(), 1);
    assert!(bench.said().contains(&Event::Tell(words)));
    bench.tell(JobEvent::File(outcome(&path, &["a-edited.pdf"])));
    bench.finish(false);
    assert!(bench.desk.has_unsaved_edits());
    bench.desk.close();
    assert!(bench.desk.leave_question().is_some());
    bench.desk.answer_leaving(LeaveAnswer::Stay);

    assert!(bench.run(Command::BringBack));
    assert_eq!(
        bench.added(),
        ["Rectangle, page 1", "Text: sulla ottava, page 2"]
    );
    assert!(!bench.editor().can(Command::BringBack));
    bench.start();
    assert_eq!(bench.saved().objects.len(), 2);
    bench.desk.undo();
    assert_eq!(bench.added().len(), 1);
    assert!(bench.editor().lost_text().is_some());
}

/// There is nothing to start in the editor.
#[test]
fn a_changed_document_is_told_in_the_words_of_the_editor() {
    let (mut bench, path) = real(2);
    write_again(&mut bench, &path, 3);
    bench.desk.look_again();
    bench.settle();
    let told = text("app.changed.edit", &["a.pdf"]);
    assert_eq!(bench.failure(), Some(told), "nothing had been added");
    assert!(!bench.editor().is_outdated());
    // With something added there are the words beside the pages, and only them.
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    write_again(&mut bench, &path, 2);
    bench.desk.look_again();
    bench.settle();
    assert!(bench.editor().is_outdated());
    assert!(!bench.failure().is_some_and(|words| words.contains("start")));
}

/// The answer to a question about the document of before comes when the person already goes on with
/// the new one.
#[test]
fn a_late_answer_about_the_document_of_before_is_nobodys() {
    let (mut bench, path) = real(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let (begun, has_begun) = mpsc::channel();
    let (go_on, goes_on) = mpsc::channel();
    bench.service.says().waits = Some((begun, goes_on));
    bench.edit(|editor| editor.run(Command::Zoom(3.0)));
    bench.background.advance(Duration::from_millis(100));
    bench.desk.pump();
    let background = bench.background.clone();
    let slow = std::thread::spawn(move || background.run_all());
    let limit = Duration::from_secs(20);
    has_begun.recv_timeout(limit).expect("a piece is asked for");

    write_again(&mut bench, &path, 2);
    bench.desk.look_again();
    bench.settle();
    assert!(bench.editor().is_outdated());
    bench.desk.accept_new_document();
    bench.settle();
    assert!(!bench.editor().is_outdated());
    go_on.send(()).unwrap();
    slow.join().unwrap();
    bench.settle();
    assert!(!bench.editor().is_outdated(), "it was about another one");
    assert!(bench.desk.can_run());
}

#[test]
fn a_document_accepted_that_has_another_password() {
    // Already found to be another one, or not yet.
    for is_known in [true, false] {
        let (mut bench, path) = real(1);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        write_again(&mut bench, &path, 2);
        bench.desk.look_again();
        bench.settle();
        assert!(bench.editor().is_outdated());
        let passwords = |bench: &Bench| {
            let mut says = bench.service.says();
            says.passwords.insert("a.pdf".into(), "nuova".into());
        };
        write_again(&mut bench, &path, 3);
        passwords(&bench);
        if is_known {
            bench.desk.look_again();
            bench.settle();
        }
        bench.desk.accept_new_document();
        bench.settle();
        // The window comes to the front again, with the question about the password.
        bench.desk.look_again();
        bench.settle();
        bench.unlock("a.pdf", "nuova");
        assert_eq!(bench.editor().page_count(), 3, "{is_known}");
        assert!(!bench.editor().is_outdated(), "{is_known}");
        assert!(bench.desk.can_run() && bench.desk.has_unsaved_edits());
        // Only that one: the next is asked about.
        write_again(&mut bench, &path, 1);
        bench.desk.look_again();
        bench.settle();
        bench.unlock("a.pdf", "nuova");
        assert!(bench.editor().is_outdated(), "{is_known}");
    }
}

#[test]
fn undo_cannot_hide_something_on_a_page_that_is_gone() {
    let (mut bench, path) = real(9);
    bench.edit(|editor| editor.go_to(PageKey(7)));
    bench.edit(|editor| editor.paste_text("sulla ottava"));
    bench.run(Command::Escape);
    bench.run(Command::Delete);
    write_again(&mut bench, &path, 2);
    bench.desk.look_again();
    bench.settle();
    assert!(!bench.editor().is_outdated(), "there was nothing to lose");
    assert!(!bench.desk.can_run());
    bench.said();
    bench.desk.undo();
    let words = text("app.editor.lost.one", &["1"]);
    assert!(bench.said().contains(&Event::Tell(words.clone())));
    assert!(bench.editor().selected().is_empty());
    assert_eq!(bench.desk.what_is_missing(), Some(words));
    bench.run(Command::BringBack);
    assert!(bench.desk.can_run());
}

#[test]
fn a_document_that_cannot_be_read_any_more_is_told() {
    let (mut bench, path) = real(2);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    write_again(&mut bench, &path, 2);
    bench.service.says().broken.insert("a.pdf".into());
    bench.desk.look_again();
    bench.settle();
    // Nobody knows yet that it was only for a moment.
    bench.service.says().broken.clear();
    write_again(&mut bench, &path, 2);
    bench.desk.accept_new_document();
    bench.settle();
    let is_told = bench
        .said()
        .iter()
        .any(|event| matches!(event, Event::Tell(_)));
    assert!(is_told || !bench.editor().is_outdated());
    bench.desk.accept_new_document();
    bench.settle();
    assert!(!bench.editor().is_outdated());
    assert_eq!(bench.added().len(), 1);
}

// ------------------------------------------------------------------- the smaller ones

#[test]
fn undo_and_redo_show_where_they_act() {
    let mut bench = open(9);
    bench.edit(|editor| editor.go_to(PageKey(5)));
    bench.edit(|editor| editor.paste_text("sulla sesta"));
    bench.run(Command::Escape);
    let page = |bench: &Bench| bench.editor().view().current_page().0;
    let away = |bench: &mut Bench| {
        bench.run(Command::Escape);
        bench.edit(|editor| editor.go_to(PageKey(0)));
        assert_eq!(page(bench), 0);
    };
    away(&mut bench);
    bench.desk.undo();
    assert_eq!(page(&bench), 5, "where it was");
    away(&mut bench);
    bench.desk.redo();
    assert_eq!(page(&bench), 5);
    bench.run(Command::SelectAll);
    bench.run(Command::Nudge(10.0, 0.0));
    away(&mut bench);
    bench.desk.undo();
    assert_eq!(page(&bench), 5);
}

#[test]
fn selecting_text_at_the_edge_scrolls_as_slowly_as_it_is_asked() {
    let mut bench = open(3);
    bench.tool(Tool::Text);
    bench.drag((100.0, 600.0), (300.0, 610.0));
    bench.edit(|editor| editor.type_text(&"una riga\n".repeat(60)));
    bench.edit(|editor| editor.go_to(PageKey(0)));
    let start = bench.pointer(110.0, 607.0, NONE, 1);
    bench.edit(|editor| editor.press(start));
    let below = Pointer {
        at: Point::new(start.at.x, SCREEN.height + 1.0),
        ..start
    };
    let before = bench.editor().view().scroll();
    for _ in 0..5 {
        bench.edit(|editor| editor.moved(below));
    }
    assert_eq!(
        bench.editor().view().scroll(),
        before,
        "only when the app asks"
    );
    let by = bench.editor().drag_scroll();
    assert!(by.y > 0.0 && by.y < 10.0, "{by:?}");
    bench.edit(|editor| editor.scroll_by(by.x, by.y));
    let moved = bench.editor().view().scroll().y - before.y;
    assert!((moved - by.y).abs() < 1e-6);
    assert!(!bench.editor().typing().unwrap().selection().is_empty());
}

#[test]
fn a_drag_scrolls_near_the_edge_too_and_by_time() {
    let mut bench = open(3);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let start = bench.pointer(150.0, 125.0, NONE, 1);
    bench.edit(|editor| editor.press(start));
    let at = |y: f64| Pointer {
        at: Point::new(500.0, y),
        ..start
    };
    bench.edit(|editor| editor.moved(at(400.0)));
    assert_eq!(bench.editor().drag_scroll(), Point::default());
    // A window that ends with the screen: the pointer cannot go farther.
    bench.edit(|editor| editor.moved(at(SCREEN.height - 1.0)));
    let one = bench.editor().drag_scroll_in(1.0 / 120.0).y;
    let two = bench.editor().drag_scroll_in(1.0 / 60.0).y;
    assert!(one > 0.0 && (two - 2.0 * one).abs() < 1e-9);
    bench.edit(|editor| editor.give_up());
    // Something taken near the edge does not run away.
    let near = at(SCREEN.height - 10.0);
    bench.edit(|editor| editor.press(near));
    let a_little = Pointer {
        at: near.at + Point::new(8.0, 0.0),
        ..near
    };
    bench.edit(|editor| editor.moved(a_little));
    assert_eq!(bench.editor().drag_scroll(), Point::default());
}

#[test]
fn what_is_selected_can_be_dragged_from_under_something_larger() {
    let mut bench = open(1);
    let below = bench.rectangle((200.0, 200.0), (240.0, 240.0));
    let over = bench.rectangle((100.0, 100.0), (400.0, 400.0));
    bench.edit(|editor| editor.focus(below));
    let (start, end) = (
        bench.pointer(220.0, 220.0, NONE, 1),
        bench.pointer(320.0, 220.0, PRIMARY, 1),
    );
    bench.edit(|editor| editor.press(start));
    bench.edit(|editor| editor.moved(end));
    bench.edit(|editor| editor.release(end));
    assert_eq!(bench.bounds(below), [300.0, 200.0, 340.0, 240.0]);
    assert_eq!(bench.bounds(over), [100.0, 100.0, 400.0, 400.0]);
    // A click without a movement takes the one in front.
    bench.click(320.0, 220.0);
    assert_eq!(bench.editor().selected(), [over]);
}

#[test]
fn undo_does_not_tell_again_what_is_hidden() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().boxes = vec![PageBoxes {
        page: 0,
        boxes: vec![Rect::new(100.0, 100.0, 200.0, 120.0)],
    }];
    let mut bench = open_with(service);
    bench.rectangle((100.0, 100.0), (150.0, 150.0));
    let words = Event::Tell(text("app.editor.covered", &[]));
    let times = |told: Vec<Event>| told.iter().filter(|event| **event == words).count();
    let first = bench.said();
    assert_eq!(times(first), 1);
    for _ in 0..5 {
        bench.desk.undo();
        bench.desk.redo();
    }
    let after = bench.said();
    assert_eq!(times(after), 0);
}

#[test]
fn a_new_text_taken_back_to_nothing_can_be_done_again() {
    let mut bench = open(1);
    bench.rectangle((300.0, 300.0), (400.0, 400.0));
    bench.write(100.0, 100.0, "ciao mondo");
    for _ in 0..3 {
        bench.desk.undo();
    }
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.desk.redo_name().as_deref(), Some("Write"));
    // Also when undo has gone on.
    bench.desk.undo();
    assert!(bench.added().is_empty());
    bench.desk.redo();
    assert_eq!(bench.added(), ["Rectangle, page 1"]);
    bench.desk.redo();
    bench.desk.redo();
    assert_eq!(bench.editor().typing().unwrap().text(), "ciao mondo");
    // Something new takes its place.
    for _ in 0..3 {
        bench.desk.undo();
    }
    bench.run(Command::Duplicate);
    bench.run(Command::SelectAll);
    bench.run(Command::Duplicate);
    assert!(bench.desk.redo_name().is_none());
}

#[test]
fn several_turn_together_with_the_keys() {
    let mut bench = open(1);
    let one = bench.rectangle((100.0, 100.0), (140.0, 120.0));
    let two = bench.rectangle((200.0, 100.0), (240.0, 120.0));
    bench.run(Command::SelectAll);
    for _ in 0..6 {
        let held = Modifiers {
            shift: true,
            alt: true,
            ..NONE
        };
        bench.edit(|editor| editor.key(Key::Right, held));
    }
    // By 90 degrees around the middle of both, which is at (170, 110).
    assert_eq!(bench.bounds(one), [160.0, 40.0, 180.0, 80.0]);
    assert_eq!(bench.bounds(two), [160.0, 140.0, 180.0, 180.0]);
    bench.desk.undo();
    assert_eq!(bench.bounds(one), [100.0, 100.0, 140.0, 120.0]);
}

#[test]
fn a_list_that_is_full_takes_nothing_more() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (140.0, 120.0));
    while bench.editor().objects().len() * 2 <= MAX_OBJECTS {
        bench.desk.edit(|editor| {
            editor.run(Command::SelectAll);
            editor.run(Command::Duplicate)
        });
    }
    bench.said();
    let count = bench.editor().objects().len();
    bench.run(Command::SelectAll);
    bench.run(Command::Duplicate);
    assert_eq!(
        bench.editor().objects().len(),
        count,
        "over the number of objects"
    );
    assert!(
        bench
            .said()
            .contains(&Event::Tell(text("app.editor.full", &[])))
    );

    // Over the letters of all the texts, with few objects.
    let mut bench = open(1);
    bench.edit(|editor| editor.paste_text(&"a".repeat(90_000)));
    bench.run(Command::Escape);
    for _ in 0..4 {
        bench.run(Command::SelectAll);
        bench.run(Command::Duplicate);
    }
    assert!(
        bench
            .said()
            .contains(&Event::Tell(text("app.editor.full", &[])))
    );
    assert_eq!(bench.added().len(), 8);
}

#[test]
fn a_failed_save_names_the_document_and_not_its_images() {
    let mut bench = open(1);
    let files = (0..6).map(|i| image(&bench, &format!("{i}.png"))).collect();
    bench.edit(|editor| editor.add_images(files, None));
    bench.start();
    let inputs = bench.service.says().job.as_ref().unwrap().inputs.clone();
    assert_eq!(inputs.len(), 7);
    let failed = |input: Option<u32>| {
        let mut error = PdfError::new(ErrorCode::Internal, "");
        error.input = input;
        JobEvent::File(FileOutcome {
            inputs: inputs.iter().map(|input| input.path.clone()).collect(),
            error: Some(error),
            ..outcome(&at("a.pdf"), &[])
        })
    };
    bench.tell(failed(None));
    bench.finish(false);
    assert_eq!(bench.desk.summary().unwrap().problems()[0].file, "a.pdf");
    // One of the images, when it is the reason.
    bench.start();
    bench.tell(failed(Some(3)));
    bench.finish(false);
    assert_eq!(bench.desk.summary().unwrap().problems()[0].file, "2.png");
}

#[test]
fn a_signature_that_cannot_be_kept_is_told() {
    let mut bench = open(1);
    // Something else is in its place.
    std::fs::create_dir_all(bench.folder.path().join("signature/inside")).unwrap();
    bench.edit(|editor| editor.sign_with(a_signature(), true));
    bench.preferences.flush();
    bench.settle();
    let words = text("app.editor.signature.not-kept", &[]);
    assert!(bench.said().contains(&Event::Tell(words)));
    assert_eq!(bench.added().len(), 1);
    assert_eq!(bench.desk.stage(), Stage::Options);
    // Nor can what is there be deleted, which is another thing to know.
    for forget in [false, true] {
        bench.edit(|editor| match forget {
            true => editor.forget_signature(),
            false => editor.sign_with(a_signature(), false),
        });
        bench.preferences.flush();
        bench.settle();
        let words = text("app.editor.signature.not-deleted", &[]);
        assert!(bench.said().contains(&Event::Tell(words)));
    }
}

/// The one kept is read in the background: it must not come back after the person has made another
/// one, or has deleted it.
#[test]
fn a_signature_kept_that_is_read_late_does_not_come_back() {
    let mut first = open(1);
    first.edit(|editor| editor.sign_with(a_signature(), true));
    first.preferences.flush();
    let kept = first.folder.path().join("signature");
    for is_forgotten in [true, false] {
        let mut bench = Bench::with(FakeService::default());
        std::fs::copy(&kept, bench.folder.path().join("signature")).unwrap();
        bench.add(&["a.pdf"]);
        bench.desk.choose(ToolId::Edit);
        while bench.desk.editor().is_none() {
            bench.background.run_next();
            bench.desk.pump();
        }
        // It has been read, and the desk does not know it yet.
        bench.background.run_all();
        assert!(!bench.editor().has_signature());
        bench.desk.edit(|editor| match is_forgotten {
            true => editor.forget_signature(),
            false => editor.sign_with(a_signature(), false),
        });
        bench.preferences.flush();
        bench.settle();
        assert_eq!(bench.editor().has_signature(), !is_forgotten);
        // Nor in the next document of this window.
        bench.run(Command::SelectAll);
        bench.run(Command::Delete);
        let file = bench.desk.shown()[0];
        bench.desk.remove(&[file].into());
        bench.add(&["b.pdf"]);
        bench.choose(ToolId::Edit);
        assert_eq!(bench.editor().has_signature(), !is_forgotten);
        assert!(!bench.folder.path().join("signature").exists());
    }
}

/// The small pictures of the first pages, as an app asks for them.
fn small(bench: &mut Bench, pages: u32) -> Vec<PreviewRequest> {
    let file = bench.id("a.pdf");
    let request = |page| PreviewRequest {
        file,
        page,
        pixels: 256,
    };
    let wanted: Vec<_> = (0..pages).map(request).collect();
    bench.desk.want_previews(&wanted);
    bench.settle();
    wanted
}

#[test]
fn the_small_pictures_are_of_the_document_that_is_edited() {
    let (mut bench, path) = real(4);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let pages = small(&mut bench, 2);
    let old: Vec<_> = pages
        .iter()
        .map(|&page| bench.desk.preview(page).unwrap())
        .collect();
    let is_old = |bench: &Bench, page: usize| {
        let now = bench.desk.preview(pages[page]).unwrap();
        Arc::ptr_eq(&now, &old[page])
    };
    bench.desk.take_failed_previews();

    write_again(&mut bench, &path, 3);
    bench.desk.look_again();
    bench.settle();
    assert!(bench.editor().is_outdated());
    let drawn = bench.service.says().drawn.len();
    let more = small(&mut bench, 4);
    assert!(is_old(&bench, 0) && is_old(&bench, 1));
    // Those that were not ready can no longer be drawn, and nobody waits for them.
    assert_eq!(bench.service.says().drawn.len(), drawn);
    assert!(bench.desk.preview(more[2]).is_none());
    assert_eq!(bench.desk.take_failed_previews(), more[2..]);
    assert!(bench.desk.has_preview_failed(more[3]));

    // Another one still, which does not open: the pages are always the same.
    write_again(&mut bench, &path, 2);
    bench.service.says().broken.insert("a.pdf".into());
    bench.desk.look_again();
    bench.settle();
    small(&mut bench, 4);
    assert!(is_old(&bench, 0) && is_old(&bench, 1));

    // Another tool works on what is on the disk.
    bench.service.says().broken.clear();
    write_again(&mut bench, &path, 3);
    bench.desk.go_back();
    bench.desk.look_again();
    bench.settle();
    small(&mut bench, 3);
    assert!(!is_old(&bench, 0) && !is_old(&bench, 1));
    bench.choose(ToolId::Edit);
    small(&mut bench, 4);
    assert!(is_old(&bench, 0) && is_old(&bench, 1));

    bench.desk.accept_new_document();
    bench.settle();
    let new = small(&mut bench, 3);
    assert!(!is_old(&bench, 0) && !is_old(&bench, 1));
    assert!(bench.desk.preview(new[2]).is_some());
}

#[test]
fn a_small_picture_of_a_file_replaced_a_moment_ago_is_not_shown() {
    let (mut bench, path) = real(4);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    let old = small(&mut bench, 1)[0];
    write_again(&mut bench, &path, 4);
    // Nobody has looked at the disk yet.
    let pages = small(&mut bench, 3);
    assert!(bench.editor().is_outdated());
    assert!(bench.desk.preview(old).is_some());
    assert!(bench.desk.preview(pages[1]).is_none());
    assert!(bench.desk.has_preview_failed(pages[1]));

    // With nothing to lose the new one is taken at once.
    let (mut bench, path) = real(4);
    small(&mut bench, 1);
    write_again(&mut bench, &path, 4);
    let pages = small(&mut bench, 3);
    assert!(!bench.editor().is_outdated());
    assert!(pages.iter().all(|&page| bench.desk.preview(page).is_some()));
    assert!(
        !pages
            .iter()
            .any(|&page| bench.desk.has_preview_failed(page))
    );
}

/// So many seconds, with all that they bring.
fn wait(bench: &mut Bench, seconds: u64) {
    for _ in 0..seconds * 5 {
        bench.background.advance(Duration::from_millis(200));
        bench.settle();
    }
}

fn are_all_there(bench: &Bench, pages: &[PreviewRequest]) -> bool {
    pages
        .iter()
        .all(|&page| bench.desk.preview(page).is_some() && !bench.desk.has_preview_failed(page))
}

#[test]
fn a_file_that_comes_back_the_same_leaves_no_blank_picture() {
    let (mut bench, path) = real(6);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    small(&mut bench, 2);
    let aside = path.with_file_name("aside.pdf");
    let (from, to) = (path.clone(), aside.clone());
    // Away while the small pictures are drawn, and back before anybody looks at the disk.
    bench.service.says().meanwhile = Some(Box::new(move || std::fs::rename(from, to).unwrap()));
    let file = bench.id("a.pdf");
    let request = |page| PreviewRequest {
        file,
        page,
        pixels: 256,
    };
    let pages: Vec<_> = (0..6).map(request).collect();
    bench.desk.want_previews(&pages);
    while bench.service.says().meanwhile.is_some() {
        assert!(bench.background.run_next());
    }
    bench.background.run_all();
    std::fs::rename(&aside, &path).unwrap();
    wait(&mut bench, 1);
    assert!(!bench.editor().is_outdated());
    assert!(are_all_there(&bench, &pages));

    // Away for longer, and seen by the window: nobody has to accept what is the same.
    std::fs::rename(&path, &aside).unwrap();
    bench.service.says().away = Some(ErrorCode::FileNotFound);
    bench.desk.look_again();
    wait(&mut bench, 3);
    assert!(!bench.desk.can_run());
    std::fs::rename(&aside, &path).unwrap();
    // The program that has brought it back has not finished with it.
    bench.service.says().away = Some(ErrorCode::FileInUse);
    wait(&mut bench, 8);
    assert!(!bench.desk.can_run());
    bench.service.says().away = None;
    wait(&mut bench, 20);
    assert!(!bench.editor().is_outdated());
    assert_eq!(bench.failure(), None);
    bench.desk.want_previews(&pages);
    bench.settle();
    assert!(are_all_there(&bench, &pages));
    assert!(bench.desk.can_run());
}

#[test]
fn a_disk_that_misses_some_answers_leaves_no_blank_page() {
    use ErrorCode::{FileChanged, FileInUse, FileNotFound, FileNotReadable};
    for code in [FileChanged, FileInUse, FileNotFound, FileNotReadable] {
        let (mut bench, _path) = real(60);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        let is_drawn = |bench: &Bench| {
            let frame = bench.editor().frame();
            frame
                .pages
                .iter()
                .all(|page| page.sheet == SheetState::Drawn)
        };
        bench.rest();
        assert!(is_drawn(&bench));
        bench.service.says().away = Some(code);
        bench.edit(|editor| editor.go_to(PageKey(4)));
        let pages = small(&mut bench, 6);
        wait(&mut bench, 4);
        let frame = bench.editor().frame();
        let failed = |page: &PageFrame| page.sheet == SheetState::Failed;
        assert!(
            !frame.pages.iter().any(failed),
            "{code}: no page is to blame"
        );
        assert!(!is_drawn(&bench));
        bench.service.says().away = None;
        wait(&mut bench, 5);
        assert!(is_drawn(&bench), "{code}");
        assert!(are_all_there(&bench, &pages), "{code}");
        assert!(!bench.editor().is_outdated() && bench.desk.can_run());

        // For ever: it is not asked for ever, also beside a page that is really broken.
        bench.service.says().away = Some(code);
        bench.service.says().dead_pages.insert(41);
        bench.edit(|editor| editor.go_to(PageKey(40)));
        let file = bench.id("a.pdf");
        let far = [40, 41, 42].map(|page| PreviewRequest {
            file,
            page,
            pixels: 256,
        });
        bench.desk.want_previews(&far);
        let tries = |bench: &Bench| bench.service.says().tries;
        wait(&mut bench, 120);
        let given_up = tries(&bench);
        wait(&mut bench, 600);
        assert_eq!(tries(&bench), given_up, "{code}");
        assert!(given_up < 100, "{code}: {given_up}");
        // Coming back to the window starts over, also if the file comes a little later.
        bench.desk.look_again();
        wait(&mut bench, 2);
        assert!(tries(&bench) > given_up, "{code}");
        bench.service.says().away = None;
        bench.service.says().dead_pages.clear();
        wait(&mut bench, 10);
        assert!(is_drawn(&bench) && are_all_there(&bench, &far), "{code}");
    }
}

fn sheets(bench: &Bench) -> Vec<SheetState> {
    let frame = bench.editor().frame();
    frame.pages.iter().map(|page| page.sheet).collect()
}

/// Nothing is awaited: all is drawn, or the pages or the message say why not.
fn is_told(bench: &Bench) -> bool {
    bench.editor().is_outdated() || !sheets(bench).contains(&SheetState::Waiting)
}

fn are_drawn(bench: &Bench) -> bool {
    sheets(bench)
        .iter()
        .all(|&sheet| sheet == SheetState::Drawn)
}

/// The editor goes on beside the results of a save, and there the files are not looked at.
#[test]
fn a_file_that_is_away_beside_the_results_comes_back_too() {
    let saved = |pages| {
        let (mut bench, path) = real(pages);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        bench.start();
        bench.settle();
        bench.tell(JobEvent::File(outcome(&path, &["a-edited.pdf"])));
        bench.finish(false);
        assert_eq!(bench.desk.stage(), Stage::Results);
        (bench, path)
    };
    // For a moment.
    let (mut bench, _path) = saved(60);
    bench.service.says().away = Some(ErrorCode::FileNotFound);
    bench.edit(|editor| editor.go_to(PageKey(40)));
    wait(&mut bench, 3);
    bench.service.says().away = None;
    wait(&mut bench, 5);
    assert!(are_drawn(&bench) && !bench.editor().is_outdated());

    // For ever: the pages say so, and can be tried again.
    bench.service.says().away = Some(ErrorCode::FileNotFound);
    bench.edit(|editor| editor.go_to(PageKey(20)));
    wait(&mut bench, 75);
    assert!(sheets(&bench).contains(&SheetState::Failed) && is_told(&bench));
    bench.service.says().away = None;
    bench.desk.look_again();
    wait(&mut bench, 1);
    assert!(are_drawn(&bench));

    // Another one is there.
    let (mut bench, path) = saved(60);
    bench.service.says().away = Some(ErrorCode::FileInUse);
    bench.edit(|editor| editor.go_to(PageKey(40)));
    wait(&mut bench, 1);
    write_again(&mut bench, &path, 3);
    bench.service.says().away = None;
    wait(&mut bench, 5);
    assert!(bench.editor().is_outdated());
    assert_eq!(bench.editor().page_count(), 60);
    bench.desk.accept_new_document();
    wait(&mut bench, 1);
    assert_eq!(bench.editor().page_count(), 3);
    assert!(are_drawn(&bench) && bench.desk.can_run());
}

/// The size and the time of a file are not all of it, where the system gives it no number.
#[test]
fn a_file_with_other_pages_is_not_the_same_whatever_its_stamp() {
    for is_beside_the_results in [false, true] {
        let (mut bench, path) = real(60);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        if is_beside_the_results {
            bench.start();
            bench.settle();
            bench.tell(JobEvent::File(outcome(&path, &["a-edited.pdf"])));
            bench.finish(false);
        }
        bench.service.says().away = Some(ErrorCode::FileInUse);
        bench.edit(|editor| editor.go_to(PageKey(40)));
        wait(&mut bench, 1);
        let documents = |bench: &Bench, pages| {
            let mut says = bench.service.says();
            says.documents.insert("a.pdf".into(), document(pages));
        };
        documents(&bench, 3);
        bench.service.says().away = None;
        wait(&mut bench, 5);
        assert!(bench.editor().is_outdated(), "{is_beside_the_results}");
        bench.desk.accept_new_document();
        wait(&mut bench, 1);
        assert_eq!(bench.editor().page_count(), 3, "{is_beside_the_results}");
        assert!(bench.desk.can_run());
    }
}

#[test]
fn one_page_that_cannot_be_read_is_tried_again_with_the_window() {
    let (mut bench, _path) = real(60);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.service.says().away_page = Some(40);
    bench.edit(|editor| editor.go_to(PageKey(40)));
    wait(&mut bench, 80);
    assert!(sheets(&bench).contains(&SheetState::Failed));
    let tries = bench.service.says().tries;
    wait(&mut bench, 600);
    assert_eq!(bench.service.says().tries, tries);
    assert!(tries < 50, "{tries}");
    bench.service.says().away_page = None;
    bench.desk.look_again();
    wait(&mut bench, 1);
    assert!(are_drawn(&bench));
}

#[test]
fn a_file_that_comes_back_broken_does_not_keep_the_pages_white() {
    let (mut bench, path) = real(60);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.service.says().away = Some(ErrorCode::FileInUse);
    bench.edit(|editor| editor.go_to(PageKey(40)));
    wait(&mut bench, 1);
    write_again(&mut bench, &path, 60);
    bench.service.says().broken.insert("a.pdf".into());
    bench.service.says().away = None;
    wait(&mut bench, 4);
    assert!(is_told(&bench) && !bench.desk.can_run());
}

/// A disk that is no longer there may take minutes to say so.
#[test]
fn a_disk_that_never_answers_does_not_keep_the_pages_white() {
    for (seconds, is_over) in [(60, false), (75, true)] {
        let (mut bench, _path) = real(60);
        bench.service.says().away_page = Some(40);
        bench.edit(|editor| editor.go_to(PageKey(40)));
        while bench.service.says().tries == 0 {
            assert!(bench.background.run_next());
            bench.desk.pump();
        }
        // From here on nothing that was asked is answered. Only the time goes by.
        for _ in 0..seconds {
            bench.background.advance(Duration::from_secs(1));
            bench.desk.pump();
        }
        // What was asked until now, and nothing that comes from the answers.
        let tries = bench.service.says().tries;
        bench.background.run_all();
        let is_asked_once_more = bench.service.says().tries > tries;
        assert_eq!(is_asked_once_more, is_over, "after {seconds} seconds");
        wait(&mut bench, 80);
        assert!(is_told(&bench) && !are_drawn(&bench));
    }
}

/// Whatever the person does and wherever they are, the editor never waits for ever for a file.
#[test]
fn no_page_stays_white_wherever_the_person_is() {
    use ErrorCode::{FileChanged, FileInUse, FileNotFound, FileNotReadable};
    let sessions = std::env::var("PDFAPP_STRESS").ok();
    let sessions = sessions.and_then(|count| count.parse().ok()).unwrap_or(60);
    for seed in 1..=sessions {
        let mut random = Random::new(seed);
        let (mut bench, path) = real(60);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        let mut done = Vec::new();
        for _ in 0..30 {
            let what = random.below(12);
            done.push(what);
            match what {
                0..3 => {
                    let codes = [FileChanged, FileInUse, FileNotFound, FileNotReadable];
                    bench.service.says().away = Some(random.one(&codes));
                }
                3..5 => bench.service.says().away = None,
                5 => {
                    let page = PageKey(random.below(60) as u32);
                    bench.desk.edit(|editor| editor.go_to(page));
                }
                6 => write_again(&mut bench, &path, 60 + random.below(3)),
                7 => bench.desk.look_again(),
                8 if bench.desk.can_run() => {
                    bench.desk.start();
                    bench.settle();
                }
                8 | 9 if bench.desk.stage() == Stage::Running => {
                    bench.tell(JobEvent::File(outcome(&path, &["a-edited.pdf"])));
                    bench.finish(false);
                }
                9 => bench.desk.go_back(),
                10 if bench.desk.stage() == Stage::Tools => bench.desk.choose(ToolId::Edit),
                10 => bench.desk.accept_new_document(),
                _ => {
                    bench
                        .background
                        .advance(Duration::from_millis(100 << random.below(8)));
                }
            }
            if random.below(2) == 0 {
                bench.settle();
            }
        }
        let said = format!("{seed}: {done:?}, {:?}", bench.desk.stage());
        // A page not seen before, with the file as it is now.
        let is_shown =
            |bench: &Bench| bench.desk.stage() != Stage::Tools && bench.desk.editor().is_some();
        if is_shown(&bench) {
            bench.edit(|editor| editor.go_to(PageKey(59)));
            wait(&mut bench, 145);
            assert!(is_told(&bench), "{said}");
            let tries = bench.service.says().tries;
            wait(&mut bench, 200);
            assert_eq!(bench.service.says().tries, tries, "{said}");
        }
        // It is there again: with the window in front all is drawn, or the person is asked.
        bench.service.says().away = None;
        if bench.desk.stage() == Stage::Running {
            bench.finish(false);
        }
        bench.desk.look_again();
        wait(&mut bench, 2);
        if is_shown(&bench) {
            assert!(bench.editor().is_outdated() || are_drawn(&bench), "{said}");
            bench.desk.accept_new_document();
            wait(&mut bench, 2);
            assert!(!bench.editor().is_outdated() && are_drawn(&bench), "{said}");
        }
    }
}
