//! What was added to a document and is in no file is never lost without the question.

use pdfapp_core::{ErrorCode, FileOutcome, JobEvent, PdfError, ToolId};
use pdfapp_desk::{Changes, DeskEvent, FileState, LeaveAnswer, Stage};
use pdfapp_page::PageKey;

use crate::bench::*;
use crate::editor::*;
use crate::editor_late::{real, write_again};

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

/// A rectangle on the first page and a text on the eighth of a document that now has two.
fn with_something_lost(has_more: bool) -> Bench {
    let (mut bench, path) = real(9);
    if has_more {
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
    }
    bench.edit(|editor| editor.go_to(PageKey(7)));
    bench.edit(|editor| editor.paste_text("sulla ottava"));
    write_again(&mut bench, &path, 2);
    bench.desk.look_again();
    bench.settle();
    bench.desk.accept_new_document();
    bench.settle();
    assert!(bench.editor().lost_text().is_some());
    bench
}

#[test]
fn what_cannot_be_saved_is_told_and_does_not_keep_anybody_here() {
    for (name, way) in WAYS {
        let mut bench = with_something_lost(true);
        way(&mut bench);
        bench.settle();
        let question = bench.desk.leave_question().expect(name);
        assert!(question.can_save, "{name}");
        let lines: Vec<&str> = question.detail.lines().collect();
        let lost = text("app.editor.lost.one", &["1"]);
        assert_eq!(lines, [&text("app.editor.unsaved.detail", &[]), &lost]);
        let jobs = bench.service.says().jobs;
        bench.desk.answer_leaving(LeaveAnswer::Save);
        bench.settle();
        bench.tell(made("a-edited (1).pdf"));
        bench.finish(false);
        assert_eq!(bench.service.says().jobs, jobs + 1, "{name}: saved once");
        assert_eq!(bench.desk.leave_question(), None, "{name}");
        assert!(has_left(&bench), "{name}: {:?}", bench.names());
        assert!(!bench.desk.has_unsaved_edits(), "{name}");
        assert_ne!(bench.desk.stage(), Stage::Running, "{name}");
    }
}

#[test]
fn with_nothing_that_can_be_saved_there_is_nothing_to_save() {
    let mut bench = with_something_lost(false);
    bench.desk.close();
    let question = bench.desk.leave_question().unwrap();
    assert!(!question.can_save);
    assert_eq!(question.detail, text("app.editor.lost.one", &["1"]));
    bench.desk.answer_leaving(LeaveAnswer::Save);
    bench.settle();
    assert!(bench.desk.leave_question().is_some(), "not an answer");
    assert_eq!(bench.service.says().jobs, 0);
    bench.desk.answer_leaving(LeaveAnswer::Discard);
    bench.settle();
    assert!(is_closed(&bench));

    // The same when all the rest is already in a file.
    let mut bench = with_something_lost(true);
    bench.start();
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    bench.desk.close();
    assert!(!bench.desk.leave_question().unwrap().can_save);
}

/// The file was deleted, or has a password now: there is nothing to make a copy of.
#[test]
fn a_document_that_is_gone_cannot_be_saved() {
    for is_locked in [false, true] {
        for is_answered_before in [false, true] {
            let (mut bench, path) = real(2);
            bench.rectangle((100.0, 100.0), (200.0, 150.0));
            let gone = |bench: &mut Bench| {
                let mut says = bench.service.says();
                if is_locked {
                    says.passwords.insert("a.pdf".into(), "x".into());
                } else {
                    says.broken.insert("a.pdf".into());
                }
                drop(says);
                write_again(bench, &path, 2);
                bench.desk.look_again();
            };
            if is_answered_before {
                bench.desk.close();
                gone(&mut bench);
                // It is being read again, and nobody knows how it is yet.
                let file = bench.desk.shown()[0];
                assert!(bench.desk.can_run());
                while bench.desk.can_run() {
                    bench.background.run_next();
                    bench.desk.pump();
                }
                let is_known = bench.desk.file(file).unwrap().state != FileState::Ready;
                assert!(!is_known && bench.desk.leave_question().unwrap().can_save);
                bench.desk.answer_leaving(LeaveAnswer::Save);
                bench.settle();
            } else {
                gone(&mut bench);
                bench.settle();
                // For one with a password the button asks for it.
                assert_eq!(bench.desk.can_run(), is_locked);
                bench.desk.close();
            }
            let question = bench.desk.leave_question().expect("it asks");
            assert!(!question.can_save, "{is_locked}, {is_answered_before}");
            let reason = if is_locked {
                text("error.password-required", &[])
            } else {
                error(ErrorCode::DamagedPdf)
            };
            assert!(question.detail.starts_with(&reason), "{}", question.detail);
            assert_eq!(bench.service.says().jobs, 0);
            bench.desk.answer_leaving(LeaveAnswer::Stay);
            assert!(bench.desk.has_unsaved_edits());
            bench.desk.close();
            bench.desk.answer_leaving(LeaveAnswer::Discard);
            bench.settle();
            assert!(is_closed(&bench));
        }
    }
}

#[test]
fn what_is_added_while_it_is_being_saved_is_asked_about() {
    let mut bench = started(|bench| bench.desk.close());
    bench.desk.answer_leaving(LeaveAnswer::Save);
    bench.settle();
    bench.rectangle((300.0, 300.0), (350.0, 350.0));
    bench.tell(made("a-edited.pdf"));
    bench.finish(false);
    assert_eq!(bench.service.says().jobs, 1, "not by itself");
    assert!(!is_closed(&bench) && bench.desk.leave_question().is_some());
    bench.desk.answer_leaving(LeaveAnswer::Save);
    bench.settle();
    assert_eq!(bench.saved().objects.len(), 2);
    bench.tell(made("a-edited (1).pdf"));
    bench.finish(false);
    assert!(is_closed(&bench));
}

#[test]
fn stopping_the_saving_stays() {
    for is_made in [false, true] {
        let mut bench = started(|bench| bench.desk.close());
        bench.desk.answer_leaving(LeaveAnswer::Save);
        bench.settle();
        bench.desk.stop();
        if is_made {
            bench.tell(made("a-edited.pdf"));
        }
        bench.finish(true);
        assert!(!bench.desk.is_leaving() && !is_closed(&bench), "{is_made}");
        assert_eq!(bench.added(), ["Rectangle, page 1"]);
        assert_eq!(bench.desk.has_unsaved_edits(), !is_made);
    }
}

#[test]
fn the_question_goes_with_its_reason() {
    type End = fn(&mut Bench);
    let ends: [(&str, End); 2] = [
        ("undone", |bench| bench.desk.undo()),
        ("saved", |bench| {
            bench.start();
            bench.tell(made("a-edited.pdf"));
            bench.finish(false);
        }),
    ];
    for (name, end) in ends {
        let mut bench = started(|bench| bench.desk.close());
        assert!(bench.desk.leave_question().is_some());
        bench.desk.take_changes();
        end(&mut bench);
        assert!(!bench.desk.has_unsaved_edits(), "{name}");
        let changes = bench.desk.take_changes();
        assert!(changes.contains(Changes::QUESTION), "{name}");
        assert_eq!(bench.desk.leave_question(), None, "{name}");
        assert!(!bench.desk.is_leaving(), "{name}");
        bench.settle();
        assert!(!is_closed(&bench), "{name}: it has to be asked again");
        // Nothing of it is left for the next question.
        bench.rectangle((300.0, 300.0), (350.0, 350.0));
        let file = bench.desk.shown()[0];
        bench.desk.remove(&[file].into());
        bench.desk.answer_leaving(LeaveAnswer::Discard);
        bench.settle();
        assert!(!is_closed(&bench), "{name}");
    }
}

#[test]
fn closing_wins_over_what_was_asked_before() {
    let remove = WAYS[2].1;
    // While the question is there, and while the answer is being carried out.
    for is_answered in [false, true] {
        for is_saved in [true, false] {
            let mut bench = started(remove);
            if is_answered {
                bench.desk.answer_leaving(LeaveAnswer::Save);
                bench.settle();
            }
            bench.desk.close();
            bench.desk.close();
            if !is_answered {
                bench.desk.answer_leaving(LeaveAnswer::Save);
                bench.settle();
            }
            if is_saved {
                bench.tell(made("a-edited.pdf"));
            }
            bench.finish(!is_saved);
            assert_eq!(bench.service.says().jobs, 1);
            assert_eq!(is_closed(&bench), is_saved, "{is_answered}");
            assert_eq!(bench.desk.has_unsaved_edits(), !is_saved);
        }
    }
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
/// edits go away; an answer to save is worth one saving; and in the end the desk is closed, or is
/// still here with all of them.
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
        let (mut bench, path) = real(5);
        let mut names = 0;
        // How many jobs there can be: one for each time that somebody has asked for one.
        let mut most_jobs = 0;
        let jobs = |bench: &Bench| bench.service.says().jobs;
        for step in 0..60 {
            let had = bench.desk.has_unsaved_edits();
            let is_shown = bench.desk.editor().is_some();
            let before = is_shown.then(|| (bench.added(), bench.editor().lost_text()));
            let is_running = bench.desk.stage() == Stage::Running;
            let is_leaving = bench.desk.is_leaving() && bench.desk.leave_question().is_none();
            let what = below(22);
            // The edits may go away, and they may change.
            let (mut may_go, mut may_change) = (false, false);
            let desk = &mut bench.desk;
            match what {
                0 | 1 if is_shown => {
                    may_change = true;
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
                    (may_go, may_change) = (is_shown, true);
                    desk.undo();
                }
                8 => {
                    (may_go, may_change) = (is_shown, true);
                    desk.redo();
                }
                9 => {
                    most_jobs += 1;
                    desk.start();
                }
                10 | 11 | 16 | 17 if is_running => {
                    // Made, stopped, not made.
                    may_go = what != 11 && what != 17;
                    // With what the question said that could not be saved.
                    may_change = is_leaving;
                    if may_go {
                        bench.tell(made(&format!("saved {step}.pdf")));
                    } else if what == 17 {
                        bench.tell(JobEvent::File(FileOutcome {
                            error: Some(PdfError::new(ErrorCode::Internal, "")),
                            ..outcome(&at("a.pdf"), &[])
                        }));
                    }
                    bench.finish(what == 11);
                }
                12 | 18 => desk.close(),
                13 => desk.continue_with_results(),
                19 if is_shown => {
                    let page = below(5) as u32;
                    bench.edit(|editor| editor.go_to(PageKey(page)));
                }
                20 => {
                    write_again(&mut bench, &path, 1 + below(5) as usize);
                    bench.desk.look_again();
                }
                21 => {
                    may_change = true;
                    desk.accept_new_document();
                }
                _ => {
                    let answers = [LeaveAnswer::Save, LeaveAnswer::Discard, LeaveAnswer::Stay];
                    let answer = answers[below(3) as usize];
                    let is_asked = desk.leave_question().is_some();
                    may_go = is_asked && answer == LeaveAnswer::Discard;
                    may_change = may_go;
                    most_jobs += usize::from(is_asked && answer == LeaveAnswer::Save);
                    desk.answer_leaving(answer);
                }
            }
            bench.settle();
            let said = format!("{seed}, step {step}, {what}");
            let has = bench.desk.has_unsaved_edits();
            assert!(has || !had || may_go, "{said}");
            assert!(jobs(&bench) <= most_jobs, "{said}: saved by itself");
            let question = bench.desk.leave_question();
            assert!(question.is_none() || has, "{said}: nothing to ask about");
            assert!(question.is_none() || bench.desk.is_leaving(), "{said}");
            if is_closed(&bench) {
                assert!(!has, "{said}: closed with something to lose");
                break;
            }
            let is_still_shown = bench.desk.editor().is_some();
            if let Some(before) = before.filter(|_| had && has && is_still_shown && !may_change) {
                let now = (bench.added(), bench.editor().lost_text());
                assert_eq!(before, now, "{said}");
            }
        }
        if !is_closed(&bench) {
            end(&mut bench, below(2) == 0, &format!("{seed}, at the end"));
        }
    }
}

/// Closes the desk, with an answer to save when there can be one: it closes at the first saving
/// that goes well, and stays whole at one that does not.
fn end(bench: &mut Bench, goes_well: bool, said: &str) {
    let is_over = |bench: &Bench| bench.desk.stage() != Stage::Running;
    if !is_over(bench) {
        bench.finish(true);
    }
    if is_closed(bench) {
        return;
    }
    bench.desk.close();
    bench.settle();
    let Some(question) = bench.desk.leave_question() else {
        return assert!(is_closed(bench), "{said}");
    };
    if !question.can_save {
        bench.desk.answer_leaving(LeaveAnswer::Discard);
        bench.settle();
        return assert!(is_closed(bench), "{said}");
    }
    let jobs = bench.service.says().jobs;
    bench.desk.answer_leaving(LeaveAnswer::Save);
    bench.settle();
    if is_over(bench) {
        // The file has changed and nobody had looked: nothing is made of another document.
        assert!(bench.editor().is_outdated(), "{said}");
        assert!(bench.desk.has_unsaved_edits() && !bench.desk.is_leaving());
        return assert!(!is_closed(bench), "{said}");
    }
    if goes_well {
        bench.tell(made("last.pdf"));
    }
    bench.finish(!goes_well);
    assert_eq!(bench.service.says().jobs, jobs + 1, "{said}");
    assert_eq!(is_closed(bench), goes_well, "{said}");
    assert_eq!(bench.desk.has_unsaved_edits(), !goes_well, "{said}");
    assert!(!bench.desk.is_leaving(), "{said}");
}
