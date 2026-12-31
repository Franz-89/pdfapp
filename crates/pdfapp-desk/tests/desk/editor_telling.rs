//! What cannot be done with what was already on a page, what will not come out as one expects, and the
//! small pictures of the pages.

use std::time::Duration;

use pdfapp_core::{ErrorCode, Lang};
use pdfapp_desk::editor::*;
use pdfapp_desk::{Changes, PreviewRequest};
use pdfapp_page::{
    Action, PageKey, Piece, PieceId, Point, Rect, Refusal, Surprise, To, Warning, WhyNot,
};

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
fn every_surprise_has_its_words() {
    for (what, key) in [
        (Surprise::Cut, "cut"),
        (Surprise::OverNeighbor, "over-neighbor"),
        (Surprise::OffPage, "off-page"),
        (Surprise::OnTop, "on-top"),
        (Surprise::OtherColor, "other-color"),
        (Surprise::NoteStays, "note-stays"),
        (Surprise::StaysElsewhere, "stays-elsewhere"),
    ] {
        let mut bench = open_on(pieces());
        let piece = pieces()[1].id;
        bench.service.says().warnings = vec![Warning { piece, what }];
        bench.said();
        bench.drag(IMAGE, (350.0, 330.0));
        bench.rest();
        let words = text(&format!("app.editor.foreseen.{key}"), &[]);
        assert_eq!(told(&bench.said()), [&words[..]]);
    }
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
    for code in [
        ErrorCode::InvalidOption,
        ErrorCode::PageNotEditable,
        ErrorCode::MissingCharacters,
        ErrorCode::ObjectPageOutOfRange,
        ErrorCode::CannotWriteInLine,
        ErrorCode::ChangeNotPossible,
    ] {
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

/// Images in a row, of which the engine refuses what [`refuses`] says.
fn row() -> Vec<Piece> {
    let place = |i: u32| {
        let left = 40.0 + 120.0 * f64::from(i);
        Rect::new(left, 100.0, left + 60.0, 140.0)
    };
    (0..4).map(|i| image(i, place(i))).collect()
}

fn center(index: u32) -> (f64, f64) {
    (70.0 + 120.0 * f64::from(index), 120.0)
}

/// The second cannot be brought below the middle of the page.
fn refuses(change: &pdfapp_page::Change) -> bool {
    match &change.to {
        To::Picture(to) => change.piece.index == 1 && to.placement.center.y > 400.0,
        _ => false,
    }
}

impl Bench {
    /// Nothing is waited for.
    fn drag_at_once(&mut self, from: (f64, f64), to: (f64, f64)) {
        let pointers = [from, to].map(|(x, y)| self.pointer(x, y, crate::editor::PRIMARY, 1));
        let start = self.pointer(from.0, from.1, crate::editor::NONE, 1);
        self.desk.edit(|editor| editor.press(start));
        self.desk.edit(|editor| editor.moved(pointers[1]));
        self.desk.edit(|editor| editor.release(pointers[1]));
    }

    /// Where each image is, as it is saved.
    fn saved_places(&mut self) -> Vec<(u32, f64)> {
        if self.editor().is_empty() {
            return Vec::new();
        }
        self.save();
        let changes = self.saved().changes.into_iter();
        let place = |change: pdfapp_page::Change| match change.to {
            To::Picture(to) => (change.piece.index, to.placement.center.y),
            other => panic!("{other:?}"),
        };
        changes.map(place).collect()
    }
}

fn below((x, _): (f64, f64), y: f64) -> (f64, f64) {
    (x, y)
}

/// Three at once, faster than the engine: only the one that it refuses is left out.
#[test]
fn the_good_changes_of_a_page_stay_when_one_is_refused() {
    let refused = text("app.editor.change-refused", &[]);
    for order in [[0, 1, 2], [1, 0, 2], [2, 0, 1]] {
        let mut bench = open_on(row());
        bench.service.says().refuses = Some(refuses);
        bench.click(500.0, 700.0);
        bench.said();
        for index in order {
            bench.drag_at_once(center(index), below(center(index), 500.0));
        }
        bench.settle();
        bench.rest();
        for (index, y) in [(0, 500.0), (1, 120.0), (2, 500.0)] {
            let (x, _) = center(index);
            assert_eq!(
                bench.seen(x, y),
                color_of(&row()[index as usize]),
                "{index}"
            );
        }
        assert_eq!(told(&bench.said()), [&refused[..]]);
        assert_eq!(bench.saved_places(), [(0, 500.0), (2, 500.0)]);
        assert!(bench.service.says().changed_begun < 40);
    }
}

/// Two are refused together, and while the first is tried the other goes to another place that is refused: it
/// goes back to a place that is in doubt.
#[test]
fn a_change_in_doubt_is_tried_when_the_page_goes_back_to_it() {
    let mut bench = open_on(row());
    let low = |change: &pdfapp_page::Change| match &change.to {
        To::Picture(to) => to.placement.center.y > 400.0,
        _ => false,
    };
    bench.service.says().refuses = Some(low);
    bench.drag_at_once(center(1), below(center(1), 500.0));
    bench.drag_at_once(center(2), below(center(2), 500.0));
    let is_low = |bench: &Bench, index: u32| {
        let at = bench.at(center(index).0, 500.0);
        bench.editor().cursor(at) != Cursor::Arrow
    };
    // Until the first of them is put back.
    while is_low(&bench, 1) {
        assert!(bench.step());
    }
    assert!(is_low(&bench, 2));
    bench.drag_at_once(below(center(2), 500.0), below(center(2), 460.0));
    bench.settle();
    bench.rest();
    assert!(bench.editor().is_empty() && !bench.editor().is_unsaved());
    for index in [1, 2] {
        assert_eq!(
            bench.seen(center(index).0, 120.0),
            color_of(&row()[index as usize])
        );
    }
    let frame = bench.editor().frame();
    let mut marks = frame.pages.iter().flat_map(|page| &page.marks);
    assert!(
        !marks.any(|mark| matches!(mark, Mark::Object { .. })),
        "nothing is in hand"
    );
}

/// Undo and redo go over the step that makes no difference, and nothing is asked or told again.
#[test]
fn a_refused_step_is_passed_over() {
    let mut bench = open_on(row());
    bench.service.says().refuses = Some(refuses);
    bench.drag(center(0), below(center(0), 500.0));
    bench.rest();
    bench.drag_at_once(center(1), below(center(1), 500.0));
    bench
        .desk
        .edit(|editor| editor.choose_tool(Tool::Rectangle));
    bench.desk.edit(|editor| editor.run(Command::Insert));
    bench.settle();
    bench.rest();
    bench.said();
    let begun = bench.service.says().changed_begun;
    let seen = |bench: &mut Bench| {
        bench.rest();
        let editor = bench.editor();
        let objects = editor.frame().pages[0]
            .marks
            .iter()
            .any(|mark| matches!(mark, Mark::Object { id, .. } if id.0 < u64::MAX / 2));
        let first = bench.seen(center(0).0, 500.0) == color_of(&row()[0]);
        let second = bench.seen(center(1).0, 120.0) == color_of(&row()[1]);
        assert!(second, "it never goes");
        (first, objects)
    };
    for _ in 0..3 {
        assert_eq!(seen(&mut bench), (true, true));
        assert!(bench.run(Command::Undo));
        assert_eq!(seen(&mut bench), (true, false));
        let name = bench.editor().undo_name();
        assert_eq!(name, Some(text("app.editor.did.move", &[])));
        assert!(bench.run(Command::Undo));
        assert_eq!(seen(&mut bench), (false, false));
        assert!(!bench.editor().can(Command::Undo));
        assert!(bench.run(Command::Redo));
        assert_eq!(seen(&mut bench), (true, false));
        assert!(bench.run(Command::Redo));
        assert!(!bench.editor().can(Command::Redo));
    }
    assert!(told(&bench.said()).is_empty());
    assert_eq!(bench.service.says().changed_begun, begun, "it is all there");
}

/// The image is brought down and the person goes elsewhere before the answer.
#[test]
fn what_is_refused_out_of_sight_is_told_and_does_not_go_round() {
    let refused = text("app.editor.change-refused", &[]);
    for waits in [false, true] {
        let mut bench = open_on(row());
        bench.service.says().refuses = Some(refuses);
        bench.drag_at_once(center(1), below(center(1), 500.0));
        bench.desk.edit(|editor| editor.go_to(PageKey(2)));
        if waits {
            bench.settle();
            bench.rest();
        }
        bench.desk.edit(|editor| editor.go_to(PageKey(0)));
        bench.settle();
        bench.rest();
        assert_eq!(told(&bench.said()), [&refused[..]], "{waits}");
        assert!(bench.service.says().changed_begun < 20);
        assert_eq!(bench.seen(center(1).0, 120.0), color_of(&row()[1]));
        assert!(bench.editor().is_empty() && !bench.editor().is_unsaved());
        assert!(!bench.editor().can(Command::Undo));
    }
}

#[test]
fn the_same_change_is_refused_at_once_the_next_time() {
    let mut bench = open_on(row());
    bench.service.says().refuses = Some(refuses);
    bench.drag(center(1), below(center(1), 500.0));
    bench.rest();
    bench.said();
    let begun = bench.service.says().changed_begun;
    bench.drag(center(1), below(center(1), 500.0));
    bench.rest();
    // The person has tried it again, and it is known already.
    let refused = text("app.editor.change-refused", &[]);
    assert_eq!(told(&bench.said()), [&refused[..]]);
    let without_it = bench.service.says().changed_begun - begun;
    assert!(
        without_it <= 4,
        "only the page without the image: {without_it}"
    );
    assert!(bench.editor().is_empty());
    // Elsewhere it can go.
    bench.drag(center(1), below(center(1), 300.0));
    bench.rest();
    assert_eq!(bench.saved_places(), [(1, 300.0)]);
}

/// What is on the pages is what is in the file: nobody is asked whether to save it.
#[test]
fn a_change_that_is_refused_after_saving_is_nothing_new() {
    let mut bench = open_on(row());
    bench.service.says().refuses = Some(refuses);
    bench.drag(center(0), below(center(0), 300.0));
    bench.rest();
    bench.save();
    assert!(!bench.editor().is_unsaved());
    bench.drag(center(1), below(center(1), 500.0));
    bench.rest();
    assert!(!bench.editor().is_unsaved());
    bench.drag(center(2), below(center(2), 300.0));
    bench.rest();
    assert!(bench.editor().is_unsaved());
}

/// The engine does not make the page without an image. It can still be moved.
#[test]
fn a_piece_that_cannot_be_taken_away_stays_under_the_hand() {
    let mut bench = open_on(row());
    bench.service.says().refuses = Some(|change| change.to == To::Gone);
    bench.click(500.0, 700.0);
    bench.said();
    bench.drag(center(1), below(center(1), 300.0));
    bench.rest();
    assert_eq!(bench.seen(center(1).0, 300.0), color_of(&row()[1]));
    assert!(told(&bench.said()).is_empty(), "nobody has deleted it");
    bench.click(center(1).0, 300.0);
    bench.run(Command::Delete);
    bench.rest();
    assert_eq!(told(&bench.said()).len(), 1);
    assert_eq!(bench.saved_places(), [(1, 300.0)]);
}

/// Changes that the engine makes one by one, and not together.
#[test]
fn a_page_refused_for_no_change_of_its_own_ends_too() {
    let mut bench = open_on(row());
    bench.drag(center(0), below(center(0), 300.0));
    bench.drag(center(2), below(center(2), 300.0));
    bench.rest();
    bench.service.says().refuses_changes = Some(ErrorCode::InvalidOption);
    bench.edit(|editor| editor.zoom_to(3.0, Point::new(0.0, 0.0)));
    let before = bench.service.says().changed_begun;
    bench.rest();
    bench.rest();
    let begun = bench.service.says().changed_begun - before;
    assert!(begun < 60, "{begun}");
    assert!(!bench.editor().is_empty());
}

#[test]
fn a_warning_that_comes_back_is_told_again() {
    let mut bench = open_on(row());
    bench.service.says().warnings = vec![Warning {
        piece: row()[0].id,
        what: Surprise::OffPage,
    }];
    bench.said();
    for _ in 0..2 {
        bench.drag(center(0), below(center(0), 300.0));
        bench.rest();
        assert_eq!(told(&bench.said()).len(), 1);
        bench.run(Command::Undo);
        bench.rest();
    }
    // Also when the page was left at once, before it was drawn so.
    bench.drag_at_once(center(0), below(center(0), 340.0));
    bench.desk.edit(|editor| editor.go_to(PageKey(2)));
    bench.settle();
    bench.rest();
    assert_eq!(told(&bench.said()).len(), 1);
}

/// An answer about the changes of a moment ago, or about another page, says nothing of now.
#[test]
fn old_warnings_and_those_of_other_pages_are_not_told() {
    let mut bench = open_on(row());
    let of_another = PieceId {
        page: PageKey(1),
        index: 0,
    };
    let warning = |piece| Warning {
        piece,
        what: Surprise::OffPage,
    };
    bench.service.says().warnings_as_they_are = vec![warning(of_another)];
    bench.said();
    bench.drag(center(0), below(center(0), 300.0));
    bench.rest();
    assert!(told(&bench.said()).is_empty());

    bench.service.says().warnings_as_they_are = vec![warning(row()[2].id)];
    let asked = bench.service.says().foreseen;
    bench.drag_at_once(center(0), below(center(0), 300.0));
    bench.drag_at_once(center(2), below(center(2), 300.0));
    while bench.service.says().foreseen == asked {
        assert!(bench.background.waiting() > 0, "it is asked");
        bench.background.run_next();
        if bench.service.says().foreseen == asked {
            bench.desk.pump();
        }
    }
    // Before the answer is heard the image is back.
    bench.service.says().warnings_as_they_are = Vec::new();
    bench.desk.edit(|editor| editor.run(Command::Undo));
    bench.settle();
    bench.rest();
    assert!(told(&bench.said()).is_empty());
}

#[test]
fn a_line_that_is_cut_says_so() {
    let mut all = pieces();
    let mut bench = open_on(all.clone());
    let note = text("app.editor.cut-line", &[]);
    bench.click(120.0, 107.0);
    assert!(!bench.editor().panel().notes.contains(&note));
    let pdfapp_page::PieceKind::Line(line) = &mut all[0].kind else {
        panic!()
    };
    line.is_cut = true;
    let mut bench = open_on(all);
    bench.click(120.0, 107.0);
    assert!(bench.editor().panel().notes.contains(&note));
}

/// Images are moved, turned, deleted and put back, some where the engine refuses them, and the answers come in
/// any order. In the end the page, the list and what undo goes back to are the same, and the requests have an
/// end.
#[test]
fn whatever_is_refused_the_page_is_what_is_saved() {
    let mut seed = 0x4e0_u64;
    let mut below_ = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    // Any image that is below the middle in an odd column of ten points.
    let refuses = |change: &pdfapp_page::Change| match &change.to {
        To::Picture(to) => {
            let at = to.placement.center;
            at.y > 400.0 && (at.y / 20.0).round() as u64 % 2 == 1
        }
        _ => false,
    };
    for session in 0..80 {
        let mut bench = open_on(row());
        bench.service.says().refuses = Some(refuses);
        for _ in 0..25 {
            let index = below_(4) as u32;
            let (x, _) = center(index);
            match below_(6) {
                0..=2 => {
                    let y = 120.0 + 20.0 * below_(30) as f64;
                    // Wherever it is now.
                    let color = color_of(&row()[index as usize]);
                    let ys = (5..80).map(|y| f64::from(y) * 10.0);
                    bench.desk.edit(|editor| editor.go_to(PageKey(0)));
                    let there = { ys }.find(|&y| bench.seen(x, y) == color);
                    if let Some(there) = there {
                        bench.drag_at_once((x, there + 5.0), (x, y));
                    }
                }
                3 => {
                    bench.desk.edit(|editor| editor.run(Command::Undo));
                }
                4 => {
                    bench.desk.edit(|editor| editor.run(Command::Redo));
                }
                _ => {
                    let page = PageKey(below_(2) as u32 * 2);
                    bench.desk.edit(|editor| editor.go_to(page));
                }
            }
            for _ in 0..below_(4) {
                bench.step_at(below_(8) as usize);
            }
        }
        bench.desk.edit(|editor| editor.go_to(PageKey(0)));
        bench.settle();
        bench.rest();
        assert!(
            bench.service.says().changed_begun < 900,
            "session {session}"
        );
        let list = |bench: &mut Bench| {
            if bench.editor().is_empty() {
                return Vec::new();
            }
            bench.save();
            bench.saved().changes
        };
        let changes = list(&mut bench);
        assert!(!changes.iter().any(refuses), "session {session}");
        for piece in row() {
            let change = changes.iter().find(|change| change.piece == piece.id);
            let spot = piece.spot(change.map(|change| &change.to), None).unwrap();
            let at = spot.placement.center;
            assert_eq!(
                bench.seen(at.x, at.y),
                color_of(&piece),
                "session {session}"
            );
        }
        // Each step of undo makes a difference, and redo comes back to the same.
        let mut lists = vec![changes];
        while bench.editor().can(Command::Undo) {
            assert!(bench.run(Command::Undo));
            bench.rest();
            let now = list(&mut bench);
            assert_ne!(Some(&now), lists.last(), "session {session}");
            lists.push(now);
        }
        assert_eq!(lists.last(), Some(&Vec::new()), "session {session}");
        for wanted in lists.iter().rev().skip(1) {
            assert!(bench.run(Command::Redo));
            assert_eq!(list(&mut bench), *wanted, "session {session}");
        }
    }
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
