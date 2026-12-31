//! Writing in a line that was already on a page.

use pdfapp_core::ToolId;
use pdfapp_desk::Changes;
use pdfapp_desk::editor::*;
use pdfapp_page::{Color, LineChange, Motion, ObjectId, Point, Rect, Refusal, To, WhyNot};

use crate::bench::*;
use crate::editor::NONE;
use crate::editor_existing::{PLAIN, line, open_on, pieces};

const IMAGE: (f64, f64) = (350.0, 230.0);

/// In "Total 100", between "Total" and the space: each letter is 8 points wide.
const AFTER_TOTAL: (f64, f64) = (141.0, 107.0);

impl Bench {
    fn text(&self) -> String {
        self.editor()
            .typing()
            .expect("a text is written")
            .text()
            .to_owned()
    }

    fn types(&mut self, words: &str) {
        for letter in words.chars() {
            self.edit(|editor| editor.type_text(&letter.to_string()));
        }
    }

    /// The boxes of the letters painted over the page, on the page.
    fn letters(&self) -> Vec<Rect> {
        let frame = self.editor().frame();
        let marks = frame.pages.iter().flat_map(|page| &page.marks);
        let mut boxes = Vec::new();
        for mark in marks {
            if let Mark::Object { look, by, .. } = mark {
                let bounds = |draw| {
                    let draws = std::slice::from_ref(draw);
                    pdfapp_page::drawn_bounds(draws, fonts())
                };
                let all = look.draws.iter().filter_map(bounds);
                boxes.extend(all.map(|bounds| bounds.moved(*by)));
            }
        }
        boxes
    }

    fn caret(&self) -> Option<(Point, Point)> {
        let frame = self.editor().frame();
        let mut marks = frame.pages.iter().flat_map(|page| &page.marks);
        marks.find_map(|mark| match mark {
            Mark::Caret { from, to } => Some((*from, *to)),
            _ => None,
        })
    }

    fn line_change(&mut self) -> LineChange {
        self.save();
        match &self.saved().changes[..] {
            [change] => match &change.to {
                To::Line(change) => change.clone(),
                other => panic!("{other:?}"),
            },
            others => panic!("{others:?}"),
        }
    }
}

#[test]
fn a_click_on_a_line_puts_the_caret_in_it() {
    let mut bench = open_on(pieces());
    let tiles = |bench: &Bench| {
        let marks = bench.editor().frame().pages[0].marks.clone();
        let tiles = marks
            .into_iter()
            .filter(|mark| matches!(mark, Mark::Tile(_)));
        tiles.collect::<Vec<_>>()
    };
    let before = tiles(&bench);
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert!(bench.editor().is_writing());
    assert_eq!(bench.text(), "Total 100");
    let typing = bench.editor().typing().unwrap();
    assert_eq!((typing.head().index, typing.selection()), (5, 5..5));
    // The page is as it was, with a caret as high as the line.
    assert_eq!(tiles(&bench), before);
    assert!(bench.letters().is_empty());
    let (from, to) = bench.caret().unwrap();
    assert_eq!((from, to), (bench.at(140.0, 100.0), bench.at(140.0, 114.0)));
    assert_eq!(bench.editor().panel().title, "Line: Total 100, page 1");
    // The second click takes the word.
    let pointer = bench.pointer(AFTER_TOTAL.0 - 5.0, AFTER_TOTAL.1, NONE, 2);
    bench.edit(|editor| editor.press(pointer));
    bench.edit(|editor| editor.release(pointer));
    assert_eq!(bench.editor().typing().unwrap().selected_text(), "Total");
    bench.run(Command::Escape);
    assert!(!bench.editor().is_writing() && !bench.editor().is_unsaved());
    assert!(!bench.editor().can(Command::Undo));
    assert_eq!((tiles(&bench), bench.outlines()), (before, 1));
}

#[test]
fn what_is_written_is_seen_with_the_letters_of_the_line() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.types("a");
    assert_eq!(
        bench.seen(102.0, 107.0),
        PLAIN,
        "the line is no longer in the page"
    );
    let letters = bench.letters();
    assert_eq!(letters.len(), 9);
    // The new letter is after "Total", and what follows has moved.
    assert_eq!(letters[5].left, 140.0);
    assert_eq!((letters[6].left, letters[5].bottom), (156.0, 111.0));
    let size = (letters[5].size().width, letters[5].size().height);
    assert_eq!(size, (8.0, 8.0));
    bench.types("b");
    bench.run(Command::Escape);
    bench.rest();
    assert!(bench.letters().is_empty());
    assert_eq!(bench.seen(102.0, 107.0), color_of(&pieces()[0]));
    assert_eq!(bench.line_change().text.as_deref(), Some("Totalab 100"));
}

#[test]
fn until_the_page_without_the_line_comes_it_is_seen_as_it_was() {
    let mut bench = open_on(pieces());
    let pointer = bench.pointer(AFTER_TOTAL.0, AFTER_TOTAL.1, NONE, 1);
    bench.desk.edit(|editor| editor.press(pointer));
    bench.desk.edit(|editor| editor.release(pointer));
    let there = color_of(&pieces()[0]);
    while bench.editor().typing().is_none() {
        assert!(bench.step());
    }
    bench.desk.edit(|editor| editor.type_text("a"));
    loop {
        let in_page = bench.seen(102.0, 107.0) == there;
        assert_ne!(in_page, !bench.letters().is_empty(), "once");
        assert!(bench.caret().is_some());
        if !bench.step() {
            break;
        }
    }
    assert!(!bench.letters().is_empty());
}

#[test]
fn enter_says_that_it_is_done_and_pasted_lines_become_one() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.edit(|editor| editor.type_text(" a\n b\n"));
    assert_eq!(bench.text(), "Total a  b 100");
    bench.edit(|editor| editor.key(Key::Enter, NONE));
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.outlines(), 1, "still selected");
    // And again, from the keyboard.
    bench.edit(|editor| editor.key(Key::Enter, NONE));
    assert_eq!(bench.text(), "Total a  b 100");
    bench.edit(|editor| editor.type_text("\n"));
    assert!(!bench.editor().is_writing());
}

#[test]
fn words_are_undone_inside_and_the_whole_outside() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.types("ab cd");
    bench.run(Command::Undo);
    assert_eq!(bench.text(), "Totalab  100");
    bench.run(Command::Redo);
    bench.run(Command::Escape);
    bench.rest();
    assert!(bench.run(Command::Undo));
    bench.rest();
    assert!(!bench.editor().is_unsaved());
    assert_eq!(bench.seen(102.0, 107.0), color_of(&pieces()[0]));
    assert!(bench.run(Command::Redo));
    assert_eq!(bench.line_change().text.as_deref(), Some("Totalab cd 100"));
    // Written back as it was, nothing is changed.
    bench.run(Command::EditText);
    bench.edit(|editor| editor.select_text(5, 10));
    bench.edit(|editor| editor.delete_to(Motion::Left));
    bench.run(Command::Escape);
    bench.rest();
    assert!(bench.editor().is_empty());
}

#[test]
fn a_line_without_letters_goes_away() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.run(Command::SelectAll);
    bench.run(Command::Delete);
    assert!(bench.caret().is_some() && bench.letters().is_empty());
    assert_eq!(bench.seen(102.0, 107.0), PLAIN);
    bench.run(Command::Escape);
    assert_eq!(bench.outlines(), 0);
    bench.save();
    assert_eq!(bench.saved().changes[0].to, To::Gone);
    assert!(bench.run(Command::Undo));
    assert_eq!(bench.seen(102.0, 107.0), color_of(&pieces()[0]));
}

#[test]
fn a_line_is_moved_with_a_drag_and_written_in_where_it_is() {
    let mut bench = open_on(pieces());
    bench.drag_with(AFTER_TOTAL, (AFTER_TOTAL.0, 407.0), NONE);
    assert!(!bench.editor().is_writing());
    bench.rest();
    let y = 107.0 + bench.line_change().moved.y;
    bench.click(AFTER_TOTAL.0, y);
    assert_eq!(bench.editor().typing().unwrap().head().index, 5);
    bench.types("a");
    assert!((bench.letters()[0].bottom - (y + 4.0)).abs() < 0.01);
    bench.run(Command::Escape);
    let change = bench.line_change();
    assert_eq!(change.text.as_deref(), Some("Totala 100"));
    assert!((change.moved.y - (y - 107.0)).abs() < 1e-9);
}

#[test]
fn the_size_and_the_color_are_those_of_the_panel() {
    let red = Color(255, 0, 0);
    let fields = |bench: &Bench| -> Vec<Property> {
        let panel = bench.editor().panel();
        panel.fields.iter().map(|field| field.property).collect()
    };
    let mut bench = open_on(pieces());
    // While it is written in.
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert_eq!(fields(&bench), [Property::TextSize, Property::Color]);
    assert_eq!(bench.editor().properties().text_size, Shared::Same(12.0));
    for size in [14.0, 16.0, 24.0] {
        bench.edit(|editor| editor.change(Change::TextSize(size)));
    }
    bench.edit(|editor| editor.change(Change::Color(red)));
    assert_eq!(bench.letters()[0].size().width, 16.0);
    assert_eq!(bench.editor().properties().color, Shared::Same(red));
    bench.edit(|editor| editor.change(Change::Bold(true)));
    bench.run(Command::Undo);
    assert_eq!(
        bench.editor().properties().color,
        Shared::Same(Color::BLACK)
    );
    bench.run(Command::Undo);
    assert_eq!(bench.editor().properties().text_size, Shared::Same(12.0));
    bench.run(Command::Escape);
    assert!(!bench.editor().is_unsaved());

    // And while it is only selected: one step for a slider.
    assert_eq!(fields(&bench), [Property::TextSize, Property::Color]);
    for size in [14.0, 16.0, 18.0] {
        bench.edit(|editor| editor.change(Change::TextSize(size)));
    }
    bench.rest();
    let change = bench.line_change();
    assert_eq!((change.scale, change.text, change.color), (1.5, None, None));
    bench.edit(|editor| editor.change(Change::Color(red)));
    bench.rest();
    assert_eq!(bench.line_change().color, Some(red));
    assert!(bench.run(Command::Undo) && bench.run(Command::Undo));
    assert!(!bench.editor().can(Command::Undo));
    // What is written next is not red.
    bench.run(Command::Escape);
    bench.write(100.0, 500.0, "a");
    assert_eq!(
        bench.editor().properties().color,
        Shared::Same(Color::BLACK)
    );
}

#[test]
fn letters_of_another_font_are_told_and_those_of_none_are_left_out() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    let note = text("app.editor.similar-letters", &[]);
    bench.types("a");
    assert!(!bench.editor().panel().notes.contains(&note));
    bench.types("€");
    assert!(bench.editor().panel().notes.contains(&note));
    assert_eq!(bench.text(), "Totala€ 100");
    bench.types("日");
    assert_eq!(bench.text(), "Totala€ 100");
    let missing = text("app.editor.missing", &["日"]);
    assert_eq!(bench.editor().warning(), Some(&missing[..]));
}

#[test]
fn a_line_whose_letters_cannot_be_known_is_not_written_in() {
    let mut bench = open_on(pieces());
    bench.service.says().loses = usize::MAX;
    bench.said();
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert!(!bench.editor().is_writing());
    let told = Event::Tell(text("app.editor.cannot-write-here", &[]));
    assert!(bench.said().contains(&told));
    assert_eq!(bench.outlines(), 1);
    // The next time it may be.
    bench.service.says().loses = 0;
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert!(bench.editor().is_writing());
}

/// A click on a point of the first page, and nothing is waited for.
fn click_early(bench: &mut Bench, (x, y): (f64, f64), clicks: u32) {
    let pointer = bench.pointer(x, y, NONE, clicks);
    bench.desk.edit(|editor| editor.press(pointer));
    bench.desk.edit(|editor| editor.release(pointer));
}

#[test]
fn letters_that_come_late_find_the_person_where_they_are() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    // An app gives it the letters from now on.
    assert!(bench.editor().is_writing() && bench.editor().typing().is_none());
    bench.settle();
    assert_eq!(bench.editor().typing().unwrap().head().index, 5);

    // Another tool is chosen meanwhile.
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.choose_tool(Tool::Ink));
    bench.settle();
    assert!(!bench.editor().is_writing());

    // Something else is done meanwhile.
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    click_early(&mut bench, (500.0, 500.0), 1);
    assert!(!bench.editor().is_writing());
    bench.settle();
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.seen(102.0, 107.0), color_of(&pieces()[0]));
}

/// All the ways to write, before the letters of the line have come: it ends as if they had been there.
#[test]
fn what_is_done_before_the_letters_come_is_done_when_they_do() {
    type Work = fn(&mut Editor);
    let works: Vec<Vec<Work>> = vec![
        vec![|e| e.type_text("a"), |e| e.type_text("b")],
        vec![|e| {
            e.key(Key::Backspace, NONE);
        }],
        vec![|e| {
            e.key(Key::Delete, NONE);
        }],
        vec![|e| {
            e.run(Command::Delete);
        }],
        vec![
            |e| e.go(Motion::TextStart, false),
            |e| e.type_text("c"),
            |e| e.delete_to(Motion::WordRight),
        ],
        vec![|e| e.compose("ab", 2..2, None), Editor::confirm],
        vec![|e| e.paste_text("1 2")],
        vec![
            |e| {
                e.run(Command::SelectAll);
            },
            |e| e.type_text("9"),
        ],
        vec![
            |e| e.type_text("a"),
            |e| {
                e.run(Command::Undo);
            },
            |e| e.type_text("d"),
        ],
        vec![|e| e.select_text(0, 5), |e| e.replace_text("e", Some(6..9))],
    ];
    for (number, works) in works.into_iter().enumerate() {
        let after = [false, true].map(|is_early| {
            let mut bench = open_on(pieces());
            click_early(&mut bench, AFTER_TOTAL, 1);
            if !is_early {
                bench.settle();
            }
            for work in &works {
                bench.desk.edit(work);
                bench.desk.pump();
            }
            assert_eq!(bench.editor().typing().is_none(), is_early);
            bench.settle();
            let typing = bench.editor().typing().unwrap();
            let after = (typing.text().to_owned(), typing.selection());
            assert_eq!(bench.editor().undo_name().is_some(), after.0 != "Total 100");
            after
        });
        assert_eq!(after[0], after[1], "{number}");
    }
}

/// The page without a line is drawn from the click on, and what is over the page with it.
#[test]
fn all_that_changes_with_a_line_is_drawn_ahead() {
    let service = FakeService::with(&[("a.pdf", document(1))]);
    service.says().pieces.insert(0, pieces());
    let layers = pdfapp_core::PageLayers {
        multiply: true,
        above: true,
        exact: true,
    };
    service.says().layers.insert(0, layers);
    let mut bench = crate::editor::open_with(service);
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    let says = bench.service.says();
    let layers: std::collections::HashSet<_> = says
        .changed_areas
        .iter()
        .map(|(area, _)| format!("{:?}", area.layer))
        .collect();
    assert_eq!(
        layers,
        ["Page", "Multiply", "Above"].map(str::to_owned).into()
    );
}

#[test]
fn enter_before_the_letters_come_ends_the_writing() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench.desk.edit(|editor| editor.key(Key::Enter, NONE));
    // Not for the line as a whole, which is selected then.
    bench.desk.edit(|editor| editor.key(Key::Backspace, NONE));
    bench.desk.edit(|editor| editor.run(Command::Delete));
    bench.settle();
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.line_change().text.as_deref(), Some("Totala 100"));
}

#[test]
fn a_second_click_before_the_letters_come_takes_the_word() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, (120.0, 107.0), 1);
    click_early(&mut bench, (120.0, 107.0), 2);
    bench.settle();
    assert_eq!(bench.editor().typing().unwrap().selected_text(), "Total");
}

/// Two lines one after the other, faster than the engine: the last one is written in, and each is asked for
/// once.
#[test]
fn the_last_of_the_lines_clicked_is_written_in() {
    let all = || {
        let lines = (0..3).map(|i| line(i, "Total 100", 100.0, 100.0 * f64::from(i + 1)));
        lines.collect::<Vec<_>>()
    };
    for is_last_first in [false, true] {
        let mut bench = open_on(all());
        for i in 0..3 {
            click_early(&mut bench, (141.0, 107.0 + 100.0 * f64::from(i)), 1);
            bench.desk.pump();
        }
        let mut steps = 0;
        loop {
            let last = bench.background.waiting().saturating_sub(1);
            if !bench.step_at(if is_last_first { last } else { 0 }) {
                break;
            }
            steps += 1;
            assert!(steps < 200, "it never ends");
        }
        bench.rest();
        bench.types("a");
        // Those that nobody needs any more are not even begun.
        assert_eq!(bench.service.says().letters_asked.len(), 1);
        bench.run(Command::Escape);
        bench.save();
        let [change] = &bench.saved().changes[..] else {
            panic!()
        };
        assert_eq!(change.piece.index, 2);
        bench.rest();
        for i in 0..3 {
            let y = 107.0 + 100.0 * f64::from(i);
            assert_eq!(bench.seen(102.0, y), color_of(&all()[i as usize]));
        }
    }
}

/// The person goes on with something else before the letters come: what was typed is written then, as a step of
/// its own, and nothing else changes for them.
#[test]
fn what_was_typed_for_a_line_that_was_left_is_written_later() {
    type Elsewhere = fn(&mut Bench);
    let elsewhere: [Elsewhere; 5] = [
        |bench| click_early(bench, (500.0, 500.0), 1),
        // The image, which stays selected.
        |bench| click_early(bench, (350.0, 230.0), 1),
        |bench| {
            bench.desk.edit(|editor| editor.choose_tool(Tool::Ink));
        },
        |bench| {
            bench
                .desk
                .edit(|editor| editor.go_to(pdfapp_page::PageKey(2)));
            click_early(bench, (300.0, 1900.0), 1);
        },
        // In the middle of a drag.
        |bench| {
            let from = bench.pointer(350.0, 230.0, NONE, 1);
            let to = bench.pointer(350.0, 330.0, NONE, 1);
            bench.desk.edit(|editor| editor.press(from));
            bench.desk.edit(|editor| editor.moved(to));
        },
    ];
    for (number, go) in elsewhere.into_iter().enumerate() {
        let mut bench = open_on(pieces());
        click_early(&mut bench, AFTER_TOTAL, 1);
        bench.desk.edit(|editor| editor.type_text("a"));
        bench.desk.edit(|editor| editor.type_text("b"));
        go(&mut bench);
        let selected = bench.editor().selected().to_vec();
        let (scroll, tool) = (bench.editor().view().scroll(), bench.editor().tool());
        assert!(
            bench.editor().is_unsaved() && bench.editor().is_loading(),
            "{number}"
        );
        bench.settle();
        if number == 4 {
            // Not under the hand.
            assert!(bench.editor().is_dragging() && bench.editor().is_loading());
            let to = bench.pointer(350.0, 330.0, NONE, 1);
            bench.desk.edit(|editor| editor.release(to));
            bench.settle();
        }
        bench.rest();
        assert_eq!(bench.editor().selected(), selected, "{number}");
        assert_eq!(
            (bench.editor().view().scroll(), bench.editor().tool()),
            (scroll, tool)
        );
        assert!(!bench.editor().is_writing() && !bench.editor().is_loading());
        bench.save();
        let first = &bench.saved().changes[0];
        let To::Line(change) = &first.to else {
            panic!()
        };
        assert_eq!(change.text.as_deref(), Some("Totalab 100"), "{number}");
        // One step.
        assert_eq!(
            bench.editor().undo_name(),
            Some(text("app.editor.did.write", &[]))
        );
        bench.run(Command::Undo);
        assert_eq!(bench.editor().is_empty(), number != 4);
    }
}

/// Another line is written in meanwhile: it goes on as if nothing had happened.
#[test]
fn two_lines_can_be_written_before_the_letters_come() {
    let mut bench = open_on(vec![
        line(0, "Total 100", 100.0, 100.0),
        line(1, "Total 100", 100.0, 200.0),
        line(2, "Total 100", 100.0, 300.0),
    ]);
    for i in 0..3 {
        click_early(&mut bench, (141.0, 107.0 + 100.0 * f64::from(i)), 1);
        let letter = ["a", "b", "c"][i as usize];
        bench.desk.edit(|editor| editor.type_text(letter));
        if i == 2 {
            // The last is being composed when the others are written.
            bench.desk.edit(|editor| editor.compose("e", 1..1, None));
        }
    }
    while bench.editor().typing().is_none() {
        assert!(bench.step());
    }
    bench.settle();
    let typing = bench.editor().typing().unwrap();
    assert_eq!(
        (typing.text(), typing.marked()),
        ("Totalce 100", Some(6..7))
    );
    bench.edit(|editor| editor.type_text("d"));
    bench.run(Command::Escape);
    bench.rest();
    bench.save();
    let texts: Vec<Option<String>> = bench
        .saved()
        .changes
        .into_iter()
        .map(|change| match change.to {
            To::Line(change) => change.text,
            _ => None,
        })
        .collect();
    let wanted = ["Totala 100", "Totalb 100", "Totalcd 100"];
    assert_eq!(texts, wanted.map(|one| Some(one.to_owned())));
}

/// The person comes back to the line: they go on from what they had typed.
#[test]
fn a_line_that_is_taken_again_goes_on() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    click_early(&mut bench, (500.0, 500.0), 1);
    click_early(&mut bench, (173.0, 107.0), 1);
    bench.desk.edit(|editor| editor.type_text("b"));
    bench.settle();
    assert!(bench.editor().is_writing());
    // The second click was on the last letter as it was seen then, before the first one had come.
    bench.run(Command::Escape);
    let text = bench.line_change().text.unwrap();
    assert_eq!(
        (text.len(), text.contains('a'), text.contains('b')),
        (11, true, true)
    );
}

/// What was typed and cannot be written is told: the engine does not know the letters, or the line is gone.
#[test]
fn what_was_typed_and_is_not_written_is_told() {
    let told = Event::Tell(text("app.editor.typed-too-early", &[]));
    for is_deleted in [false, true] {
        let mut bench = open_on(pieces());
        bench.service.says().loses_alone = !is_deleted;
        click_early(&mut bench, AFTER_TOTAL, 1);
        bench.desk.edit(|editor| editor.type_text("a"));
        click_early(&mut bench, (500.0, 500.0), 1);
        if is_deleted {
            let at = bench.at(AFTER_TOTAL.0, AFTER_TOTAL.1);
            bench.desk.edit(|editor| editor.open_menu(Some(at)));
            bench.desk.edit(|editor| editor.run(Command::Delete));
        }
        bench.settle();
        bench.rest();
        assert!(bench.said().contains(&told), "{is_deleted}");
        assert!(!bench.editor().is_loading());
        assert_eq!(bench.editor().is_empty(), !is_deleted);
    }
}

/// All of the line is taken away, and what is selected meanwhile stays so.
#[test]
fn a_line_left_with_nothing_in_it_goes() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench.desk.edit(|editor| editor.run(Command::SelectAll));
    bench.desk.edit(|editor| editor.run(Command::Delete));
    click_early(&mut bench, (350.0, 230.0), 1);
    let selected = bench.editor().selected().to_vec();
    bench.settle();
    bench.rest();
    assert_eq!(
        (bench.editor().selected(), selected.len()),
        (&selected[..], 1)
    );
    bench.save();
    assert_eq!(bench.saved().changes[0].to, To::Gone);
}

/// The document is another one before the letters come. It is told once, whichever is known first.
#[test]
fn what_was_typed_for_another_document_is_told() {
    let told = Event::Tell(text("app.editor.typed-too-early", &[]));
    for is_last_first in [false, true] {
        let mut bench = open_on(pieces());
        bench.said();
        bench.service.says().is_changed = true;
        click_early(&mut bench, AFTER_TOTAL, 1);
        bench.desk.edit(|editor| editor.type_text("a"));
        click_early(&mut bench, (500.0, 500.0), 1);
        bench
            .desk
            .edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
        let mut steps = 0;
        while !bench.editor().is_outdated() {
            let last = bench.background.waiting().saturating_sub(1);
            bench.step_at(if is_last_first { last } else { 0 });
            bench
                .background
                .advance(std::time::Duration::from_millis(30));
            steps += 1;
            assert!(steps < 200);
        }
        bench.service.says().is_changed = false;
        bench.desk.accept_new_document();
        for _ in 0..20 {
            // The letters stay for last.
            let last = bench.background.waiting().saturating_sub(1);
            bench.step_at(if is_last_first { last.max(1) } else { 0 });
        }
        bench.settle();
        bench.rest();
        let said = bench.said();
        assert_eq!(said.iter().filter(|event| **event == told).count(), 1);
        assert!(!bench.editor().is_unsaved() && !bench.editor().is_loading());
    }
}

/// An input method that was composing in the line that is left is told to finish, as always.
#[test]
fn what_was_being_composed_is_written_and_the_input_method_ends() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.compose("ab", 2..2, None));
    assert!(!bench.editor().must_finish_input_method());
    click_early(&mut bench, (500.0, 500.0), 1);
    assert!(bench.editor().must_finish_input_method());
    bench.desk.edit(Editor::input_method_finished);
    bench.settle();
    assert!(!bench.editor().must_finish_input_method());
    assert_eq!(bench.line_change().text.as_deref(), Some("Totalab 100"));
}

/// The worker dies with the letters of a line in which something was typed. They are asked for once more.
#[test]
fn a_dead_worker_does_not_lose_what_was_typed() {
    let told = |which: &str| Event::Tell(text(which, &[]));
    for is_left in [false, true] {
        for (deaths, is_written) in [(1, true), (2, false)] {
            let mut bench = open_on(pieces());
            bench.said();
            click_early(&mut bench, AFTER_TOTAL, 1);
            bench.desk.edit(|editor| editor.type_text("a"));
            if is_left {
                bench.desk.edit(|editor| editor.choose_tool(Tool::Ink));
            }
            bench.service.says().loses = deaths;
            bench.settle();
            bench.rest();
            assert_eq!(bench.service.says().letters_begun, 2);
            assert!(!bench.editor().is_loading());
            let said = bench.said();
            assert!(!said.contains(&told("app.editor.cannot-write-here")));
            assert_eq!(
                !said.contains(&told("app.editor.typed-too-early")),
                is_written
            );
            if is_written {
                bench.run(Command::Escape);
                let text = bench.line_change().text;
                assert_eq!(text.as_deref(), Some("Totala 100"));
            } else {
                assert!(!bench.editor().is_unsaved());
            }
        }
    }
    // Who has only clicked clicks again.
    let mut bench = open_on(pieces());
    bench.said();
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.service.says().loses = 1;
    bench.settle();
    bench.rest();
    assert_eq!(bench.service.says().letters_begun, 1);
    assert!(bench.said().contains(&told("app.editor.cannot-write-here")));
}

/// The letters come between the key to paste and the image.
#[test]
fn an_image_pasted_beside_a_line_that_was_left_is_selected() {
    let mut bench = open_on(pieces());
    let new = bench.folder.path().join("new.png");
    std::fs::write(&new, "an image").unwrap();
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    click_early(&mut bench, (500.0, 700.0), 1);
    let answer = bench.desk.edit(|editor| editor.run(Command::Paste));
    assert_eq!(answer, Some(Answer::Paste));
    bench.settle();
    assert!(bench.editor().is_unsaved() && !bench.editor().is_loading());
    bench.edit(|editor| editor.add_images(vec![new], None));
    let [selected] = bench.editor().selected() else {
        panic!("the image is selected")
    };
    assert!(bench.editor().object(*selected).is_some());
}

#[test]
fn nothing_typed_leaves_nothing_behind() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench
        .desk
        .edit(|editor| editor.go(Motion::TextStart, false));
    click_early(&mut bench, (500.0, 500.0), 1);
    assert!(!bench.editor().is_unsaved() && !bench.editor().is_loading());
    bench.settle();
    assert!(!bench.editor().is_unsaved() && !bench.editor().can(Command::Undo));
}

/// Who closes the window at once is asked, and a save has what was typed.
#[test]
fn what_is_typed_before_the_letters_come_is_not_saved_yet() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    assert!(!bench.editor().is_unsaved());
    bench.desk.edit(|editor| editor.type_text("a"));
    assert!(bench.editor().is_unsaved() && bench.desk.has_unsaved_edits());
    bench.desk.close();
    assert!(bench.desk.leave_question().is_some());
    // A save can be asked for, and is done after it.
    assert!(bench.desk.can_run());
    bench.desk.answer_leaving(pdfapp_desk::LeaveAnswer::Save);
    bench.settle();
    let To::Line(change) = &bench.saved().changes[0].to else {
        panic!()
    };
    assert_eq!(change.text.as_deref(), Some("Totala 100"));
}

#[test]
fn a_zoom_before_the_letters_come_does_not_move_the_caret() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench
        .desk
        .edit(|editor| editor.zoom_to(2.0, Point::new(700.0, 500.0)));
    bench.settle();
    assert_eq!(bench.text(), "Totala 100");
}

#[test]
fn a_refusal_of_the_engine_is_not_asked_again_and_a_lost_worker_is() {
    for (is_refused, asked) in [(true, 1), (false, 3)] {
        let mut bench = open_on(pieces());
        bench.service.says().loses_alone = is_refused;
        for i in 0..3 {
            if !is_refused {
                bench.service.says().loses = usize::MAX;
            }
            let before = bench.service.says().letters_begun;
            bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
            bench.rest();
            assert!(!bench.editor().is_writing());
            assert!(bench.service.says().letters_begun <= before + 1, "{i}");
        }
        assert_eq!(bench.service.says().letters_begun, asked);
    }
}

/// "abc" is in a font of the document that has no other letters, and only the last letter is of one that has
/// this character, which the included fonts do not have.
#[test]
fn a_character_is_judged_where_it_is_typed() {
    let mut bench = open_on(vec![line(0, "abc日", 100.0, 100.0)]);
    bench.click(104.0, 107.0);
    bench.edit(|editor| editor.go(Motion::TextStart, false));
    bench.types("日");
    let missing = bench.editor().typing().unwrap().missing(fonts()).to_vec();
    assert_eq!((bench.text().as_str(), missing), ("日abc日", vec![]));
    assert_eq!(bench.editor().warning(), None);
    // One that nothing has is refused at once, wherever it is.
    let told = text("app.editor.missing", &["本"]);
    for motion in [Motion::TextStart, Motion::Right, Motion::TextEnd] {
        bench.edit(|editor| editor.go(motion, false));
        bench.types("本");
        assert_eq!(bench.text(), "日abc日");
        assert_eq!(bench.editor().warning(), Some(&told[..]));
    }
    // An accent that nothing can put on that letter is judged with it.
    bench.edit(|editor| editor.type_text("\u{301}"));
    assert!(bench.editor().typing().unwrap().missing(fonts()).is_empty());
}

/// A line that goes from left to right does not take letters that go the other way, also when its document has
/// them; and a tab that is pasted becomes a space.
#[test]
fn a_line_does_not_take_what_the_engine_would_refuse() {
    let own = "Total 100\u{5d0}";
    let mut bench = open_on(vec![line(0, own, 100.0, 100.0)]);
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.types("\u{5d0}");
    assert_eq!(bench.text(), own);
    let missing = text("app.editor.missing", &["\u{5d0}"]);
    assert_eq!(bench.editor().warning(), Some(&missing[..]));
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.edit(|editor| editor.paste_text("1\t2"));
    bench.run(Command::Escape);
    assert_eq!(bench.line_change().text.as_deref(), Some("Total1 2 100"));
}

#[test]
fn the_color_that_a_line_has_is_no_change() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.edit(|editor| editor.change(Change::Color(Color::BLACK)));
    bench.run(Command::Escape);
    assert!(!bench.editor().can(Command::Undo) && !bench.editor().is_unsaved());
    let red = Color(255, 0, 0);
    for color in [red, Color::BLACK] {
        bench.edit(|editor| editor.change(Change::Color(color)));
        bench.rest();
        assert_eq!(bench.editor().is_empty(), color == Color::BLACK);
    }
}

/// The room that is left counts all the changes, not only what was added.
#[test]
fn a_line_has_no_more_room_than_the_list() {
    let long = "a".repeat(9_000);
    let place = |i: u32| {
        (
            f64::from(i % 10) * 50.0 + 40.0,
            f64::from(i / 10) * 40.0 + 40.0,
        )
    };
    let all = (0..112).map(|i| {
        let (x, y) = place(i);
        let mut one = line(i, "a", x, y);
        if let pdfapp_page::PieceKind::Line(line) = &mut one.kind
            && i < 111
        {
            line.text = long.clone();
        }
        one
    });
    let mut bench = open_on(all.collect());
    let click = |bench: &mut Bench, i: u32| {
        let (x, y) = place(i);
        bench.click(x + 4.0, y + 7.0);
        bench.run(Command::Escape);
    };
    for i in 0..110 {
        click(&mut bench, i);
        bench.run(Command::Delete);
    }
    let (x, y) = place(111);
    bench.click(x + 4.0, y + 7.0);
    bench.edit(|editor| editor.type_text(&"b".repeat(9_999)));
    bench.run(Command::Escape);
    bench.save();
    // 110 times 9,000 are there already.
    assert_eq!(bench.saved().validate(), Ok(()));
    let texts = bench
        .saved()
        .changes
        .iter()
        .map(pdfapp_page::Change::amount)
        .sum::<usize>();
    assert!(texts > 999_900 && texts <= 1_000_000, "{texts}");
}

/// Lines are clicked, written in and left in every order, and the answers come in any order. The requests
/// have a bound, nothing is out of sight, and what is not written in is not held.
#[test]
fn requests_end_whatever_is_clicked() {
    let mut seed = 0xc11c_u64;
    let mut below = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let words = ["Total 100", "abc def", "12 34 56", "face"];
    let all: Vec<_> = (0..4)
        .map(|i| line(i, words[i as usize], 100.0, 100.0 * f64::from(i + 1)))
        .collect();
    for session in 0..150 {
        let mut bench = open_on(all.clone());
        for _ in 0..30 {
            match below(8) {
                0..=2 => {
                    let y = 107.0 + 100.0 * below(4) as f64;
                    click_early(&mut bench, (120.0, y), 1);
                }
                3 => click_early(&mut bench, (500.0, 600.0), 1),
                4 | 5 => {
                    bench.desk.edit(|editor| editor.type_text("a"));
                }
                6 => {
                    let key = [Key::Backspace, Key::Enter, Key::Escape][below(3) as usize];
                    bench.desk.edit(|editor| editor.key(key, NONE));
                }
                _ => {
                    let command = [Command::Undo, Command::Redo][below(2) as usize];
                    bench.desk.edit(|editor| editor.run(command));
                }
            }
            for _ in 0..below(3) {
                bench.step_at(below(8) as usize);
                bench.check_painted();
            }
        }
        bench.desk.edit(|editor| editor.run(Command::Escape));
        bench.settle();
        bench.rest();
        let begun = bench.service.says().letters_begun;
        assert!(begun <= 60, "{begun} in session {session}");
        assert!(
            bench.service.says().letters_asked.len() <= 4,
            "once for each"
        );
        assert!(bench.letters().is_empty(), "nothing is in hand in the end");
        bench.service.says().changed_areas.clear();
        // Nothing is held, so a page is drawn only with what it has.
        bench.edit(|editor| editor.zoom_to(1.5, Point::new(0.0, 0.0)));
        bench.rest();
        let saved = if bench.editor().is_empty() {
            Vec::new()
        } else {
            bench.save();
            bench.saved().changes
        };
        let says = bench.service.says();
        assert!(
            says.changed_areas
                .iter()
                .all(|(_, changes)| *changes == saved)
        );
    }
}

#[test]
fn what_cannot_be_rewritten_is_only_selected() {
    let mut all = pieces();
    all[0].refused = vec![Refusal {
        action: pdfapp_page::Action::Retype,
        why: WhyNot::RightToLeft,
    }];
    let mut bench = open_on(all);
    let at = bench.at(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert_eq!(bench.editor().cursor(at), Cursor::Move);
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    assert!(!bench.editor().is_writing());
    assert!(!bench.editor().can(Command::EditText));
    assert_eq!(bench.outlines(), 1);
    // Its color can still be another.
    let red = Color(255, 0, 0);
    bench.edit(|editor| editor.change(Change::Color(red)));
    assert_eq!(bench.line_change().color, Some(red));
}

#[test]
fn an_input_method_composes_in_a_line_too() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.edit(|editor| editor.compose("e", 1..1, None));
    bench.edit(|editor| editor.compose("ea", 2..2, None));
    assert_eq!(bench.text(), "Totalea 100");
    let marks = bench.editor().frame().pages[0].marks.clone();
    assert!(marks.iter().any(|mark| matches!(mark, Mark::Underline(_))));
    bench.edit(|editor| editor.type_text("a"));
    assert_eq!(bench.text(), "Totala 100");
    assert!(!bench.editor().must_finish_input_method());
}

/// Written in, moved, undone and given up while the answers come in their own time.
#[test]
fn at_rest_every_line_is_in_the_page_as_it_is_saved() {
    let mut seed = 0x11e_u64;
    let mut below = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let all = vec![
        line(0, "Total 100", 60.0, 60.0),
        line(1, "abc def", 60.0, 160.0),
    ];
    for _ in 0..80 {
        let mut bench = open_on(all.clone());
        for _ in 0..40 {
            match below(12) {
                0..=2 => {
                    let at = (62.0 + below(60) as f64, [67.0, 167.0][below(2) as usize]);
                    let pointer = bench.pointer(at.0, at.1, NONE, 1 + below(2) as u32);
                    bench.desk.edit(|editor| editor.press(pointer));
                    bench.desk.edit(|editor| editor.release(pointer));
                }
                3..=6 => {
                    let letter = ["a", "b ", "9", "€"][below(4) as usize];
                    bench.desk.edit(|editor| editor.type_text(letter));
                }
                7 => {
                    bench.desk.edit(|editor| editor.delete_to(Motion::WordLeft));
                }
                other => {
                    let command = [
                        Command::Undo,
                        Command::Redo,
                        Command::Escape,
                        Command::Nudge(5.0, 0.0),
                    ][other as usize - 8];
                    bench.desk.edit(|editor| editor.run(command));
                }
            }
            for _ in 0..below(4) {
                bench.step();
            }
        }
        bench.run(Command::Escape);
        bench.rest();
        assert!(bench.letters().is_empty(), "all of it is in the page");
        let changes = if bench.editor().is_empty() {
            Vec::new()
        } else {
            bench.save();
            bench.saved().changes
        };
        for piece in &all {
            let change = changes.iter().find(|change| change.piece == piece.id);
            let spot = piece.spot(change.map(|change| &change.to), None);
            let start = match change.map(|change| &change.to) {
                Some(To::Line(change)) => change.moved,
                _ => Point::default(),
            };
            let first = piece.line().unwrap().start + start + Point::new(2.0, -4.0);
            let expected = if spot.is_some() {
                color_of(piece)
            } else {
                PLAIN
            };
            assert_eq!(bench.seen(first.x, first.y), expected);
        }
    }
}

#[test]
fn a_longer_line_is_taken_where_its_new_letters_are() {
    let mut bench = open_on(pieces());
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.types("abcdefghi");
    bench.run(Command::Escape);
    bench.rest();
    bench.run(Command::Escape);
    assert_eq!(bench.outlines(), 0);
    // The line ended at 172 before, and ends at 244 now.
    bench.click(242.0, 107.0);
    assert!(bench.editor().is_writing());
    assert_eq!(bench.editor().typing().unwrap().head().index, 18);
    // Twice as large, it is twice as long.
    bench.edit(|editor| editor.change(Change::TextSize(24.0)));
    bench.run(Command::Escape);
    bench.edit(|editor| editor.run(Command::Nudge(0.0, 5.0)));
    bench.rest();
    bench.run(Command::Escape);
    bench.click(380.0, 107.0);
    assert_eq!(bench.outlines(), 1);
}

#[test]
fn new_words_in_a_font_without_outlines_are_seen_until_the_page_has_them() {
    let mut bench = open_on(pieces());
    bench.service.says().has_no_outlines = true;
    bench.click(AFTER_TOTAL.0, AFTER_TOTAL.1);
    bench.types("ab");
    assert_eq!(bench.letters().len(), 10, "similar letters");
    bench.desk.edit(|editor| editor.run(Command::Escape));
    while bench.seen(102.0, 107.0) == PLAIN {
        assert_eq!(bench.letters().len(), 10);
        assert!(bench.step());
    }
    assert!(bench.letters().is_empty());
}

/// A save asked for right after a key is not lost: it is done once, when the text is there.
#[test]
fn a_save_waits_for_what_was_just_typed() {
    for is_left in [false, true] {
        let mut bench = open_on(pieces());
        click_early(&mut bench, AFTER_TOTAL, 1);
        bench.desk.edit(|editor| editor.type_text("a"));
        if is_left {
            click_early(&mut bench, (500.0, 500.0), 1);
        }
        assert!(bench.desk.can_run(), "{is_left}");
        bench.desk.start();
        assert_eq!(bench.service.says().jobs, 0);
        let words = text("app.editor.adding-text", &[]);
        assert!(!bench.desk.can_run());
        assert_eq!(bench.desk.needs().as_deref(), Some(&words[..]));
        bench.settle();
        assert_eq!(bench.service.says().jobs, 1, "{is_left}");
        let change = bench.saved().changes[0].to.clone();
        let To::Line(change) = change else { panic!() };
        assert_eq!(change.text.as_deref(), Some("Totala 100"));
    }
}

/// An app asks again what can be done only when it is told that something changed.
#[test]
fn what_is_typed_before_the_letters_come_is_told_to_the_app() {
    let both = Changes::EDITOR | Changes::OPTIONS;
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.take_changes();
    assert!(!bench.desk.can_run());
    bench.desk.edit(|editor| editor.type_text("a"));
    assert!(bench.desk.take_changes().contains(both));
    assert!(bench.desk.can_run());
    bench.desk.edit(|editor| editor.type_text("b"));
    assert!(bench.desk.take_changes().contains(Changes::EDITOR));
    bench.desk.start();
    assert!(bench.desk.take_changes().contains(Changes::OPTIONS));
    assert!(!bench.desk.can_run());

    // Also when an input method composes it.
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.take_changes();
    bench.desk.edit(|editor| editor.compose("a", 1..1, None));
    assert!(bench.desk.take_changes().contains(both));
}

/// An image comes in the meantime: it is waited for too.
#[test]
fn a_save_that_waits_has_the_image_that_was_added_after() {
    let mut bench = open_on(pieces());
    let new = bench.new_image("new.png");
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench.desk.start();
    bench.desk.edit(|editor| editor.add_images(vec![new], None));
    bench.settle();
    assert_eq!(bench.service.says().jobs, 1);
    let saved = bench.saved();
    assert_eq!((saved.changes.len(), saved.objects.len()), (1, 1));
}

#[test]
fn a_save_that_waits_is_given_up_when_the_text_is_lost() {
    let told = Event::Tell(text("app.editor.typed-too-early", &[]));
    let mut bench = open_on(pieces());
    bench.drag(IMAGE, (350.0, 330.0));
    bench.rest();
    bench.said();
    bench.service.says().loses_alone = true;
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench.desk.start();
    bench.settle();
    assert!(bench.said().contains(&told));
    assert_eq!(bench.service.says().jobs, 0);
    // What else was changed can be saved.
    assert!(bench.desk.can_run());
}

/// The person has gone to another tool: nothing starts behind them.
#[test]
fn a_save_that_waits_is_forgotten_elsewhere() {
    let mut bench = open_on(pieces());
    click_early(&mut bench, AFTER_TOTAL, 1);
    bench.desk.edit(|editor| editor.type_text("a"));
    bench.desk.start();
    bench.desk.choose(ToolId::Compress);
    bench.settle();
    bench.desk.choose(ToolId::Edit);
    bench.settle();
    assert_eq!(bench.service.says().jobs, 0);
    assert!(bench.editor().is_unsaved());
}

/// Its name for a screen reader is short, and has more than the words.
#[test]
fn the_words_of_a_line_are_all_there_as_they_are_now() {
    let long = "word ".repeat(30);
    let mut bench = open_on(vec![line(0, &long, 100.0, 100.0), pieces()[1].clone()]);
    let first = ObjectId(1 << 63);
    assert_eq!(bench.editor().words_of(first), Some(long.clone()));
    assert_eq!(bench.editor().words_of(ObjectId(1 << 63 | 1)), None);
    bench.desk.edit(|editor| editor.focus(first));
    bench.run(Command::EditText);
    bench.settle();
    bench.edit(|editor| editor.go(Motion::TextEnd, false));
    bench.edit(|editor| editor.type_text("end"));
    let new = Some(format!("{long}end"));
    assert_eq!(bench.editor().words_of(first), new);
    bench.run(Command::Escape);
    assert_eq!(bench.editor().words_of(first), new);
    bench.desk.edit(|editor| editor.focus(first));
    bench.run(Command::Delete);
    assert_eq!(bench.editor().words_of(first), None);
}
