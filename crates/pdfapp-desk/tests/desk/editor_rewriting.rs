//! Writing in a line that was already on a page.

use pdfapp_desk::editor::*;
use pdfapp_page::{Color, LineChange, Motion, Point, Rect, Refusal, To, WhyNot};

use crate::bench::*;
use crate::editor::NONE;
use crate::editor_existing::{PLAIN, line, open_on, pieces};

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
    while !bench.editor().is_writing() {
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

#[test]
fn letters_that_come_late_find_the_person_where_they_are() {
    let press = |bench: &mut Bench| {
        let pointer = bench.pointer(AFTER_TOTAL.0, AFTER_TOTAL.1, NONE, 1);
        bench.desk.edit(|editor| editor.press(pointer));
        bench.desk.edit(|editor| editor.release(pointer));
        assert!(!bench.editor().is_writing());
    };
    let mut bench = open_on(pieces());
    press(&mut bench);
    bench.settle();
    assert!(bench.editor().is_writing());

    let mut bench = open_on(pieces());
    press(&mut bench);
    bench.desk.edit(|editor| editor.run(Command::Escape));
    bench.settle();
    assert!(!bench.editor().is_writing());
    assert_eq!(bench.seen(102.0, 107.0), color_of(&pieces()[0]));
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
