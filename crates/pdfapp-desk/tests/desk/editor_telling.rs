//! What cannot be done with what was already on a page, what will not come out as one expects, and the
//! small pictures of the pages.

use std::time::Duration;

use pdfapp_core::{ErrorCode, Lang};
use pdfapp_desk::editor::*;
use pdfapp_desk::{Changes, PreviewRequest};
use pdfapp_page::{Action, PageKey, Piece, Rect, Refusal, Surprise, To, Warning, WhyNot};

use crate::bench::*;
use crate::editor_existing::{PLAIN, image, open_on, pieces};

const LINE: (f64, f64) = (141.0, 107.0);
const IMAGE: (f64, f64) = (350.0, 230.0);

fn refuse(piece: &mut Piece, actions: &[Action], why: WhyNot) {
    let refused = actions.iter().map(|&action| Refusal { action, why });
    piece.refused.extend(refused);
}

fn told(events: &[Event]) -> Vec<&str> {
    let told = events.iter().filter_map(|event| match event {
        Event::Tell(words) => Some(&words[..]),
        _ => None,
    });
    told.collect()
}

#[test]
fn a_click_says_what_cannot_be_done_and_what_can() {
    let mut all = pieces();
    refuse(&mut all[0], &[Action::Retype], WhyNot::UnknownLetters);
    let mut bench = open_on(all);
    bench.said();
    bench.click(LINE.0, LINE.1);
    let words = "This line cannot be rewritten: the document does not say which letters it has. \
                 You can move it, change its size, change its color, delete it.";
    assert_eq!(told(&bench.said()), [words]);
    // For as long as it is selected it is beside it.
    assert!(bench.editor().panel().notes.contains(&words.to_owned()));
    // Enter asks again.
    bench.edit(|editor| editor.key(Key::Enter, crate::editor::NONE));
    assert_eq!(told(&bench.said()), [words]);
    // What can be done says nothing.
    bench.run(Command::Nudge(1.0, 0.0));
    assert!(told(&bench.said()).is_empty());
}

#[test]
fn an_image_says_so_when_it_is_dragged() {
    let mut all = pieces();
    refuse(
        &mut all[1],
        &[Action::Move, Action::Resize, Action::Turn],
        WhyNot::SharedMask,
    );
    let mut bench = open_on(all);
    bench.said();
    bench.click(IMAGE.0, IMAGE.1);
    assert!(told(&bench.said()).is_empty(), "to select it is enough");
    bench.drag(IMAGE, (450.0, 300.0));
    let words = "This image cannot be moved: it shares a transparency with something else. \
                 You can replace it, delete it.";
    assert_eq!(told(&bench.said()), [words]);
    bench.run(Command::Turn(90.0));
    let said = bench.said();
    assert!(told(&said)[0].starts_with("This image cannot be turned: "));
}

#[test]
fn when_nothing_can_be_done_it_is_said() {
    let all_of_a_line = [
        Action::Retype,
        Action::Restyle,
        Action::Recolor,
        Action::Move,
        Action::Delete,
    ];
    let mut all = pieces();
    refuse(&mut all[0], &all_of_a_line, WhyNot::TextIsCrop);
    let mut bench = open_on(all);
    bench.said();
    bench.click(LINE.0, LINE.1);
    let said = bench.said();
    assert!(told(&said)[0].ends_with("Nothing else can be done with it."));
    bench.run(Command::Delete);
    assert!(told(&bench.said())[0].starts_with("This line cannot be deleted: "));
    assert!(!bench.editor().is_unsaved());
}

#[test]
fn every_reason_has_its_words_in_every_language() {
    let reasons = [
        WhyNot::InvisibleText,
        WhyNot::TextIsCrop,
        WhyNot::UnknownFont,
        WhyNot::DrawnAgain,
        WhyNot::VerticalText,
        WhyNot::RightToLeft,
        WhyNot::EastAsian,
        WhyNot::UnknownLetters,
        WhyNot::ColoredLetters,
        WhyNot::TooLong,
        WhyNot::SharedMask,
    ];
    let mut seen = Vec::new();
    for why in reasons {
        for (index, actions) in [
            (
                0,
                [
                    Action::Retype,
                    Action::Move,
                    Action::Restyle,
                    Action::Recolor,
                    Action::Delete,
                ],
            ),
            (
                1,
                [
                    Action::Move,
                    Action::Resize,
                    Action::Turn,
                    Action::Replace,
                    Action::Delete,
                ],
            ),
        ] {
            for action in actions {
                let mut all = pieces();
                refuse(&mut all[index], &[action], why);
                let mut bench = open_on(all);
                let at = [LINE, IMAGE][index];
                bench.click(at.0, at.1);
                if bench.editor().is_writing() {
                    bench.run(Command::Escape);
                }
                let notes = bench.editor().panel().notes;
                assert_eq!(notes.len(), 1, "{notes:?}");
                assert!(!notes[0].contains(['?', '{']), "{notes:?}");
                assert!(!seen.contains(&notes[0]), "{notes:?}");
                seen.push(notes[0].clone());
            }
        }
    }
    for key in ["why.shared-mask", "cannot.turn", "can.size", "you-can"] {
        let key = format!("app.editor.{key}");
        let [english, italian] =
            [Lang::En, Lang::It].map(|lang| pdfapp_core::texts::get(lang, &key));
        assert_ne!(english, italian);
    }
}

#[test]
fn what_is_foreseen_is_told_once_and_stays_beside_the_piece() {
    let mut bench = open_on(pieces());
    let image = pieces()[1].id;
    let warning = |what| Warning { piece: image, what };
    bench.service.says().warnings = vec![warning(Surprise::OverNeighbor)];
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::Escape);
    bench.said();
    assert_eq!(bench.service.says().foreseen, 0, "nothing is changed");
    bench.drag(IMAGE, (350.0, 330.0));
    bench.rest();
    let words = text("app.editor.foreseen.over-neighbor", &[]);
    assert_eq!(told(&bench.said()), [&words[..]]);
    assert!(bench.editor().panel().notes.contains(&words));
    // It is still so: not said again. Something new is.
    let other = text("app.editor.foreseen.off-page", &[]);
    bench
        .service
        .says()
        .warnings
        .push(warning(Surprise::OffPage));
    bench.drag((350.0, 330.0), (350.0, 430.0));
    bench.rest();
    assert_eq!(told(&bench.said()), [&other[..]]);
    let notes = bench.editor().panel().notes;
    assert!(notes.contains(&words) && notes.contains(&other));
    // Back where it was there is nothing to say.
    bench.run(Command::Undo);
    bench.run(Command::Undo);
    bench.rest();
    let asked = bench.service.says().foreseen;
    bench.click(IMAGE.0, IMAGE.1);
    assert!(!bench.editor().panel().notes.contains(&words));
    assert_eq!(bench.service.says().foreseen, asked);
}

#[test]
fn nothing_is_foreseen_while_the_hand_moves() {
    let mut bench = open_on(pieces());
    let start = bench.pointer(IMAGE.0, IMAGE.1, crate::editor::NONE, 1);
    bench.edit(|editor| editor.press(start));
    for y in 0..10 {
        let to = bench.pointer(350.0, 240.0 + f64::from(y) * 10.0, crate::editor::NONE, 1);
        bench.edit(|editor| editor.moved(to));
    }
    assert_eq!(bench.service.says().foreseen, 0);
    let end = bench.pointer(350.0, 330.0, crate::editor::NONE, 1);
    bench.edit(|editor| editor.release(end));
    bench.rest();
    assert_eq!(bench.service.says().foreseen, 1);
}

/// The engine says that a change can never be made.
#[test]
fn a_step_that_the_engine_refuses_is_undone() {
    let there = color_of(&pieces()[1]);
    for code in [ErrorCode::InvalidOption, ErrorCode::PageNotEditable] {
        let mut bench = open_on(pieces());
        // It can still be drawn without the piece.
        bench.click(IMAGE.0, IMAGE.1);
        bench.said();
        bench.edit(|editor| editor.run(Command::Duplicate));
        let press = bench.pointer(IMAGE.0, IMAGE.1, crate::editor::NONE, 1);
        let to = bench.pointer(350.0, 400.0, crate::editor::NONE, 1);
        bench.edit(|editor| editor.press(press));
        bench.edit(|editor| editor.moved(to));
        bench.service.says().refuses_changes = Some(code);
        bench.edit(|editor| editor.release(to));
        bench.rest();
        assert_eq!(bench.seen(IMAGE.0, IMAGE.1), there, "{code:?}");
        let refused = text("app.editor.change-refused", &[]);
        assert_eq!(told(&bench.said()), [&refused[..]]);
        assert!(!bench.editor().is_unsaved());
        assert!(!bench.editor().can(Command::Undo) && !bench.editor().can(Command::Redo));
        // The page is not taken for one that cannot be drawn.
        bench.service.says().refuses_changes = None;
        bench.click(IMAGE.0, IMAGE.1);
        bench.run(Command::Delete);
        assert_eq!(bench.seen(IMAGE.0, IMAGE.1), PLAIN);
    }
}

#[test]
fn only_the_refused_step_is_undone() {
    let mut bench = open_on(pieces());
    bench.drag(IMAGE, (350.0, 330.0));
    bench.rest();
    bench.service.says().refuses_changes = Some(ErrorCode::InvalidOption);
    bench.run(Command::Turn(90.0));
    bench.rest();
    let refused = text("app.editor.change-refused", &[]);
    assert!(told(&bench.said()).contains(&&refused[..]));
    // Where the step before had put it.
    assert_eq!(bench.seen(350.0, 330.0), color_of(&pieces()[1]));
    assert_eq!(bench.seen(IMAGE.0, IMAGE.1), PLAIN);
    bench.save();
    let To::Picture(change) = bench.saved().changes[0].to else {
        panic!()
    };
    assert_eq!(
        (change.placement.angle, change.placement.center.y),
        (0.0, 330.0)
    );
}

#[test]
fn what_was_done_after_a_refused_step_stays() {
    let mut bench = open_on(pieces());
    bench.service.says().refuses_changes = Some(ErrorCode::InvalidOption);
    let pointer = bench.pointer(IMAGE.0, IMAGE.1, crate::editor::NONE, 1);
    bench.desk.edit(|editor| editor.press(pointer));
    bench.desk.edit(|editor| editor.release(pointer));
    bench.desk.edit(|editor| editor.run(Command::Delete));
    // Before the answer comes something is added.
    bench
        .desk
        .edit(|editor| editor.choose_tool(Tool::Rectangle));
    bench.desk.edit(|editor| editor.run(Command::Insert));
    bench.settle();
    bench.rest();
    assert_eq!(bench.seen(IMAGE.0, IMAGE.1), color_of(&pieces()[1]));
    let refused = text("app.editor.change-refused", &[]);
    assert!(told(&bench.said()).contains(&&refused[..]));
    bench.save();
    let saved = bench.saved();
    assert_eq!((saved.objects.len(), saved.changes.len()), (1, 0));
}

#[test]
fn letters_of_another_font_have_dots_under_them() {
    let mut bench = open_on(pieces());
    let dots = |bench: &Bench| {
        let marks = bench.editor().frame().pages[0].marks.clone();
        let found = marks.into_iter().find_map(|mark| match mark {
            Mark::Underline(lines) => Some(lines),
            _ => None,
        });
        found.unwrap_or_default()
    };
    bench.click(LINE.0, LINE.1);
    bench.edit(|editor| editor.type_text("a"));
    assert!(dots(&bench).is_empty());
    bench.edit(|editor| editor.type_text("€"));
    let found = dots(&bench);
    assert!(found.len() > 1);
    // Only under that letter, which starts at 148 and is about 9 points wide.
    let (start, end) = (bench.at(148.0, 0.0).x, bench.at(158.0, 0.0).x);
    assert!(
        found
            .iter()
            .all(|(from, to)| from.x >= start - 0.01 && to.x <= end)
    );
    assert!(
        found
            .iter()
            .all(|(from, to)| (to.x - from.x) < 3.0 && from.y == to.y)
    );
}

// ----------------------------------------------------------------------------- the small pictures

fn small(bench: &Bench, page: u32) -> PreviewRequest {
    PreviewRequest {
        file: bench.editor().file(),
        page,
        pixels: 256,
    }
}

impl Bench {
    /// Lets so many thousandths of a second go by.
    fn wait(&mut self, milliseconds: u64) {
        self.background.advance(Duration::from_millis(milliseconds));
        self.settle();
    }
}

#[test]
fn a_small_picture_has_the_changes_after_a_while() {
    let mut bench = open_on(pieces());
    let requests = [small(&bench, 0), small(&bench, 1)];
    bench.desk.want_previews(&requests);
    bench.settle();
    let before = bench.desk.preview(requests[0]).unwrap();
    bench.desk.take_drawn();
    bench.desk.take_changes();

    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::Delete);
    assert!(bench.service.says().small.is_empty(), "not at once");
    assert_eq!(bench.desk.preview(requests[0]).unwrap(), before);
    bench.wait(600);
    assert_eq!(bench.service.says().small, [(0, 256, 1)]);
    assert!(bench.desk.take_changes().contains(Changes::PREVIEWS));
    assert_eq!(bench.desk.take_drawn(), [requests[0]]);
    let after = bench.desk.preview(requests[0]).unwrap();
    assert_eq!(after.rgba, [1; 4]);
    assert_ne!(bench.desk.preview(requests[1]).unwrap(), after);

    // Undone, it is the one of the document at once.
    bench.run(Command::Undo);
    assert_eq!(bench.desk.take_drawn(), [requests[0]]);
    assert_eq!(bench.desk.preview(requests[0]).unwrap(), before);
    bench.wait(600);
    assert_eq!(bench.service.says().small.len(), 1);
}

#[test]
fn small_pictures_wait_for_the_last_change_and_only_those_shown_are_drawn() {
    let mut all = pieces();
    all.push(image(2, Rect::new(100.0, 400.0, 200.0, 460.0)));
    let mut bench = open_on(all);
    bench.click(IMAGE.0, IMAGE.1);
    bench.run(Command::Delete);
    bench.wait(600);
    assert!(bench.service.says().small.is_empty(), "nobody shows it");
    bench.run(Command::Undo);
    let request = small(&bench, 0);
    bench.desk.want_previews(&[request]);
    bench.settle();
    for (x, y) in [IMAGE, (150.0, 430.0)] {
        // Without letting any time go by.
        bench.press_and_release(x, y, 1);
        bench.desk.edit(|editor| editor.run(Command::Delete));
        while bench.step() {}
    }
    assert!(bench.service.says().small.is_empty());
    bench.wait(600);
    assert_eq!(bench.service.says().small, [(0, 256, 2)]);
    assert_eq!(bench.desk.preview(request).unwrap().rgba, [2; 4]);
    assert_eq!(bench.editor().view().visible().start, PageKey(0).0);
    bench.save();
    let gone = bench.saved().changes;
    assert!(gone.iter().all(|change| change.to == To::Gone));
}
