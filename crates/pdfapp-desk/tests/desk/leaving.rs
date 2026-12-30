//! What was added to a document and is in no file is never lost without the question.

use pdfapp_core::{ErrorCode, FileOutcome, JobEvent, PdfError, ToolId};
use pdfapp_desk::{Changes, DeskEvent, LeaveAnswer, Stage};

use crate::bench::*;
use crate::editor::*;

type Way = fn(&mut Bench);

/// All that takes a document away. Each starts from the editor with something added.
const WAYS: [(&str, Way); 7] = [
    ("close", |bench| bench.desk.close()),
    ("close from the tools", |bench| {
        bench.desk.go_back();
        bench.desk.close();
    }),
    ("remove", |bench| {
        let file = bench.desk.shown()[0];
        bench.desk.remove(&[file].into());
    }),
    ("undo at the tools", |bench| {
        bench.desk.go_back();
        bench.desk.undo();
    }),
    ("go on with the results", |bench| {
        bench.desk.start();
        bench.settle();
        bench.tell(made("a-edited.pdf"));
        bench.finish(false);
        bench.rectangle((300.0, 300.0), (350.0, 350.0));
        bench.desk.continue_with_results();
    }),
    ("new files after another tool", |bench| {
        bench.desk.go_back();
        bench.choose(ToolId::Compress);
        bench.start();
        bench.tell(made("a-compressed.pdf"));
        bench.finish(false);
        bench.add(&["b.pdf"]);
    }),
    ("remove among others", |bench| {
        bench.desk.go_back();
        bench.add(&["b.pdf"]);
        bench.desk.remove(&[bench.id("a.pdf")].into());
    }),
];

fn started(way: Way) -> Bench {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.desk.take_changes();
    way(&mut bench);
    bench.settle();
    bench
}

fn is_closed(bench: &Bench) -> bool {
    bench.events.contains(&DeskEvent::CanClose)
}

/// The document is still the one being edited, or it has gone.
fn has_left(bench: &Bench) -> bool {
    is_closed(bench) || !bench.names().contains(&"a.pdf".to_owned())
}

#[test]
fn staying_leaves_everything_as_it_was() {
    for (name, way) in WAYS {
        let mut bench = started(way);
        let question = bench.desk.leave_question().expect(name);
        assert!(
            question.can_save && question.title.contains("a.pdf"),
            "{name}"
        );
        assert!(
            bench.desk.take_changes().contains(Changes::QUESTION),
            "{name}"
        );
        assert!(bench.desk.is_leaving() && !is_closed(&bench), "{name}");
        bench.desk.answer_leaving(LeaveAnswer::Stay);
        bench.settle();
        assert!(!bench.desk.is_leaving(), "{name}");
        assert_eq!(bench.desk.leave_question(), None, "{name}");
        assert!(
            bench.desk.has_unsaved_edits() && !is_closed(&bench),
            "{name}"
        );
        // Again, and again there is the question.
        bench.desk.close();
        assert!(bench.desk.leave_question().is_some(), "{name}");
    }
}

#[test]
fn without_saving_it_goes_on() {
    for (name, way) in WAYS {
        let mut bench = started(way);
        bench.desk.answer_leaving(LeaveAnswer::Discard);
        bench.settle();
        assert!(has_left(&bench), "{name}: {:?}", bench.names());
        assert!(!bench.desk.has_unsaved_edits() && !bench.desk.is_leaving());
    }
}

#[test]
fn saving_comes_first_and_then_what_was_asked() {
    for (name, way) in WAYS {
        let mut bench = started(way);
        let jobs = bench.service.says().job.take();
        drop(jobs);
        bench.desk.answer_leaving(LeaveAnswer::Save);
        bench.settle();
        assert_eq!(bench.desk.stage(), Stage::Running, "{name}");
        assert_eq!(bench.desk.leave_question(), None, "{name}: answered");
        assert!(!is_closed(&bench), "{name}");
        assert!(!bench.saved().objects.is_empty(), "{name}");
        bench.tell(made("a-edited (1).pdf"));
        bench.finish(false);
        assert!(has_left(&bench), "{name}: {:?}", bench.names());
        assert!(!bench.desk.is_leaving(), "{name}");
    }
}

#[test]
fn a_file_that_cannot_be_made_keeps_everything() {
    for (name, way) in WAYS {
        for is_refused in [true, false] {
            let mut bench = started(way);
            if is_refused {
                bench.service.says().refusal = Some(PdfError::new(ErrorCode::Internal, ""));
            }
            bench.desk.answer_leaving(LeaveAnswer::Save);
            bench.settle();
            if !is_refused {
                bench.tell(JobEvent::File(FileOutcome {
                    error: Some(PdfError::new(ErrorCode::Internal, "")),
                    ..outcome(&at("a.pdf"), &[])
                }));
                bench.finish(false);
            }
            assert!(!bench.desk.is_leaving() && !is_closed(&bench), "{name}");
            assert!(bench.desk.has_unsaved_edits(), "{name}");
            assert!(
                bench.desk.editor().is_some(),
                "{name}: with the reason beside it"
            );
        }
    }
}

#[test]
fn an_image_still_on_its_way_counts() {
    let mut bench = open(1);
    let path = image(&bench, "logo.png");
    bench
        .desk
        .edit(|editor| editor.add_images(vec![path], None));
    assert!(bench.desk.has_unsaved_edits());
    bench.desk.close();
    bench.desk.answer_leaving(LeaveAnswer::Save);
    assert_eq!(bench.desk.stage(), Stage::Options, "it waits for the image");
    bench.settle();
    assert_eq!(bench.desk.stage(), Stage::Running);
    assert_eq!(bench.saved().objects.len(), 1);
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert!(is_closed(&bench));
}

/// Only one question, also when a job is in progress.
#[test]
fn closing_while_it_is_being_saved() {
    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.start();
    assert!(!bench.desk.must_ask_to_close());
    bench.desk.close();
    assert!(bench.desk.leave_question().is_some());
    bench.desk.answer_leaving(LeaveAnswer::Save);
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert!(is_closed(&bench), "the job that was going on is enough");

    let mut bench = open(1);
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    bench.start();
    bench.desk.close();
    bench.desk.answer_leaving(LeaveAnswer::Discard);
    bench.settle();
    assert!(!is_closed(&bench), "the job is asked to stop first");
    bench.finish(true);
    assert!(is_closed(&bench));
}

#[test]
fn a_document_that_changed_can_only_be_left_without_saving() {
    let mut bench = Bench::with(FakeService::with(&[("a.pdf", document(2))]));
    let path = bench.add_real("a.pdf", "one");
    bench.choose(ToolId::Edit);
    bench.edit(|editor| editor.set_screen(SCREEN));
    bench.rectangle((100.0, 100.0), (200.0, 150.0));
    std::fs::write(&path, "another one").unwrap();
    bench.desk.look_again();
    bench.settle();
    bench.desk.close();
    let question = bench.desk.leave_question().unwrap();
    assert!(!question.can_save);
    assert_eq!(question.detail, bench.editor().outdated_text());
    bench.desk.answer_leaving(LeaveAnswer::Save);
    assert!(bench.desk.leave_question().is_some(), "not an answer");
    bench.desk.answer_leaving(LeaveAnswer::Stay);
    assert!(bench.desk.has_unsaved_edits());
}

#[test]
fn without_anything_to_lose_nothing_is_asked() {
    for (name, way) in WAYS {
        let mut bench = open(1);
        if name == "go on with the results" {
            continue;
        }
        way(&mut bench);
        bench.settle();
        assert_eq!(bench.desk.leave_question(), None, "{name}");
        assert!(has_left(&bench), "{name}");
    }
}

/// Whatever is done in whatever order, only an answer, a saved file or undo in the editor makes the
/// edits go away.
#[test]
fn nothing_else_loses_them() {
    let sessions = std::env::var("PDFAPP_STRESS").ok();
    let sessions = sessions.and_then(|count| count.parse().ok()).unwrap_or(150);
    for seed in 1..=sessions {
        let mut random = seed * 0x9e37_79b9_u64 + 1;
        let mut below = |most: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % most
        };
        let mut bench = open(1);
        let mut names = 0;
        for step in 0..60 {
            let had = bench.desk.has_unsaved_edits();
            let is_shown = bench.desk.editor().is_some();
            let what = below(16);
            let mut may_go = false;
            let desk = &mut bench.desk;
            match what {
                0 | 1 if is_shown => {
                    bench.rectangle((100.0, 100.0), (200.0, 150.0));
                }
                2 => desk.go_back(),
                3 => desk.choose(ToolId::Edit),
                4 => desk.choose([ToolId::Compress, ToolId::Merge][below(2) as usize]),
                5 => {
                    names += 1;
                    bench.add(&[&format!("{names}.pdf")]);
                }
                6 => {
                    let shown = desk.shown().to_vec();
                    if !shown.is_empty() {
                        let file = shown[below(shown.len() as u64) as usize];
                        desk.remove(&[file].into());
                    }
                }
                7 => {
                    may_go = is_shown;
                    desk.undo();
                }
                8 => {
                    may_go = is_shown;
                    desk.redo();
                }
                9 => desk.start(),
                10 | 11 if desk.stage() == Stage::Running => {
                    may_go = what == 10;
                    let name = format!("saved {step}.pdf");
                    if what == 10 {
                        bench.tell(made(&name));
                    }
                    bench.finish(what == 11);
                }
                12 => desk.close(),
                13 => desk.continue_with_results(),
                _ => {
                    let answers = [LeaveAnswer::Save, LeaveAnswer::Discard, LeaveAnswer::Stay];
                    let answer = answers[below(3) as usize];
                    may_go = desk.leave_question().is_some() && answer == LeaveAnswer::Discard;
                    desk.answer_leaving(answer);
                }
            }
            bench.settle();
            let has = bench.desk.has_unsaved_edits();
            assert!(has || !had || may_go, "{seed}, step {step}, {what}");
            if is_closed(&bench) {
                assert!(!has, "{seed}, step {step}: closed with something to lose");
                break;
            }
        }
    }
}
