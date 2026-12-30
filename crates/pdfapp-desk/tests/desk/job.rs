//! From the start of a job to its results.

use std::fs;
use std::sync::atomic::Ordering;
use std::time::Duration;

use pdfapp_core::{ErrorCode, FileOutcome, JobEvent, Notice, Options, PdfError, ToolId};
use pdfapp_desk::{AdviceKind, Changes, DeskEvent, FileState, Note, Problem, Stage};

use crate::bench::*;

fn is_cancelled(bench: &Bench) -> bool {
    bench.service.is_cancelled.load(Ordering::SeqCst)
}

#[test]
fn a_job_from_start_to_end() {
    let service = FakeService::default().lock(&[("b.pdf", "secret")]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf", "b.pdf", "c.pdf"]);
    bench.unlock("b.pdf", "secret");
    bench.choose(ToolId::Rotate);
    bench.desk.set_option("angle", "180");
    bench.start();

    {
        let says = bench.service.says();
        let job = says.job.as_ref().unwrap();
        assert_eq!(job.tool, ToolId::Rotate);
        let passwords = job.inputs.iter().map(|file| file.password.as_ref());
        let passwords: Vec<_> = passwords.map(|one| one.map(|p| p.reveal())).collect();
        assert_eq!(passwords, [None, Some("secret"), None]);
        assert_eq!(job.options, Options::new().with("angle", "180"));
        assert_eq!(job.dest, None);
    }

    let [done, total] = [500, 2000];
    bench.desk.take_changes();
    bench.tell(JobEvent::Progress { done, total });
    assert_eq!(bench.desk.progress(), 0.25);
    assert_eq!(bench.desk.take_changes(), Changes::PROGRESS);
    // They end in any order.
    let service = bench.service.clone();
    let secret = ("b-rotated.pdf".to_owned(), "secret".to_owned());
    service.says().passwords.extend([secret]);
    bench.tell(JobEvent::File(failed("c.pdf", ErrorCode::DamagedPdf)));
    for name in ["b", "a"] {
        let output = format!("{name}-rotated.pdf");
        bench.tell(JobEvent::File(FileOutcome {
            notices: vec![Notice::AlreadySmall],
            ..outcome(&at(&format!("{name}.pdf")), &[&output])
        }));
    }
    bench.finish(false);

    assert_eq!(bench.desk.stage(), Stage::Results);
    assert_eq!(bench.names(), ["a-rotated.pdf", "b-rotated.pdf", "c.pdf"]);
    // The protected result opens too.
    assert_eq!(bench.states(), [FileState::Ready; 3]);
    let damaged = error(ErrorCode::DamagedPdf);
    let last = bench.desk.file(bench.id("c.pdf")).unwrap();
    assert_eq!((last.caption, last.has_warning), (damaged.clone(), true));
    let summary = bench.desk.summary().unwrap();
    assert_eq!(summary.title(), text("app.result.partly", &[]));
    let note = Note {
        message: Notice::AlreadySmall.message(pdfapp_core::Lang::En),
        files: 2,
    };
    assert_eq!(summary.notes(), [note]);
    let problem = Problem {
        file: "c.pdf".to_owned(),
        message: damaged,
    };
    assert_eq!(summary.problems(), [problem]);

    // The next tool gets the results, without the original that failed.
    bench.desk.continue_with_results();
    assert_eq!(bench.desk.stage(), Stage::Tools);
    assert_eq!(bench.names(), ["a-rotated.pdf", "b-rotated.pdf"]);
}

#[test]
fn stopping_before_anything_is_done_goes_back_to_the_options() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.stop();
    assert!(is_cancelled(&bench) && bench.desk.is_stopping());
    bench.finish(true);
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert!(bench.desk.can_run());
}

#[test]
fn stopping_halfway_shows_what_was_done() {
    let files = ["a.pdf", "b.pdf"];
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &files);
    bench.done("a.pdf", &["a-rotated.pdf"]);
    bench.desk.stop();
    bench.finish(true);
    assert_eq!(bench.desk.stage(), Stage::Results);
    let title = bench.desk.summary().unwrap().title();
    assert_eq!(title, text("app.result.stopped", &[]));
    assert_eq!(bench.names(), ["a-rotated.pdf"]);
}

#[test]
fn stopping_before_it_has_really_started() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.start();
    bench.desk.stop();
    bench.settle();
    assert!(bench.service.says().job.is_none(), "it never starts");
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert_eq!(bench.failure(), None);
    assert!(bench.desk.can_run());
}

#[test]
fn stopping_while_the_news_of_the_start_is_on_its_way() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.start();
    bench.background.run_all();
    bench.desk.stop();
    bench.settle();
    assert!(is_cancelled(&bench) && bench.desk.is_stopping());

    // The same when it is the window that goes.
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.start();
    bench.background.run_all();
    let service = bench.service.clone();
    assert!(service.says().job.is_some());
    drop(bench);
    assert!(service.is_cancelled.load(Ordering::SeqCst));
}

#[test]
fn a_request_that_cannot_start_stays_on_the_options() {
    let service = FakeService::default();
    let refusal = PdfError::new(ErrorCode::WorkerUnavailable, "");
    service.says().refusal = Some(refusal);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf"]);
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert_eq!(bench.failure(), Some(error(ErrorCode::WorkerUnavailable)));
    bench.desk.set_option("angle", "180");
    assert_eq!(bench.failure(), None);
}

#[test]
fn a_tool_not_ready_is_told_once_and_not_for_every_file() {
    let files = ["a.pdf", "b.pdf"];
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &files);
    for file in files {
        bench.tell(JobEvent::File(failed(file, ErrorCode::NotImplemented)));
    }
    bench.finish(false);
    let summary = bench.desk.summary().unwrap();
    assert!(summary.is_not_ready() && summary.told().0.is_empty());
    assert_eq!(bench.names(), files);
    assert!(!bench.desk.file(bench.id("a.pdf")).unwrap().has_warning);
    bench.desk.go_back();
    assert_eq!(bench.desk.stage(), Stage::Options);
}

#[test]
fn a_merge_that_fails_shows_which_file_is_to_blame() {
    let files = ["a.pdf", "b.pdf", "c.pdf"];
    let mut bench = Bench::running(FakeService::default(), ToolId::Merge, &files);
    bench.tell(JobEvent::File(FileOutcome {
        inputs: files.map(at).to_vec(),
        error: Some(PdfError::new(ErrorCode::DamagedPdf, "").at_input(1)),
        ..outcome(&at("a.pdf"), &[])
    }));
    bench.finish(false);
    let why = error(ErrorCode::DamagedPdf);
    let problems = bench.desk.summary().unwrap().problems();
    let told: Vec<_> = problems
        .iter()
        .map(|problem| (problem.file.as_str(), &problem.message))
        .collect();
    assert_eq!(told, [("b.pdf", &why)]);
    assert_eq!(bench.names(), files);
    let views = files.map(|name| bench.desk.file(bench.id(name)).unwrap());
    let captions = views.each_ref().map(|view| view.caption == why);
    assert_eq!(captions, [false, true, false], "why, under its name");
    assert_eq!(views.map(|view| view.has_warning), [false, true, false]);
    // Going back, the mistake of before says nothing any more.
    bench.desk.go_back();
    assert!(!bench.desk.file(bench.id("b.pdf")).unwrap().has_warning);
}

#[test]
fn new_files_after_a_job_start_over() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.add(&["during.pdf"]);
    assert_eq!(
        bench.names(),
        ["a.pdf"],
        "nothing is added to a job in progress"
    );
    bench.done("a.pdf", &["a-rotated.pdf"]);
    bench.finish(false);
    bench.add(&["b.pdf"]);
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert_eq!(bench.names(), ["b.pdf"]);
    assert!(bench.desk.summary().is_none());
    // The tool does not take these.
    bench.start();
    bench.done("b.pdf", &["b-rotated.pdf"]);
    bench.finish(false);
    bench.add(&["c.png"]);
    assert_eq!(bench.desk.stage(), Stage::Tools);
    assert_eq!(bench.names(), ["c.png"]);
}

#[test]
fn late_events_of_another_job_are_ignored() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    let old = bench.service.says().on_event.clone().unwrap();
    bench.finish(true);
    bench.start();
    old(JobEvent::File(outcome(&at("a.pdf"), &["old.pdf"])));
    old(JobEvent::Finished { cancelled: true });
    bench.settle();
    assert_eq!(bench.desk.stage(), Stage::Running);
    bench.done("a.pdf", &["new.pdf"]);
    bench.finish(false);
    assert_eq!(bench.names(), ["new.pdf"]);
}

#[test]
fn a_job_quicker_than_the_news_of_its_start() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.start();
    bench.background.run_all();
    // The end arrives before the app has seen that it has started.
    bench.done("a.pdf", &["a-rotated.pdf"]);
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    assert_eq!(bench.names(), ["a-rotated.pdf"]);
}

#[test]
fn habits_come_back_and_passwords_do_not() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.set_option("angle", "270");
    bench.desk.type_option("pages", "1");
    bench.start();
    bench.finish(true);
    bench.choose(ToolId::Protect);
    bench.desk.type_option("new-password", "hunter2");
    bench.start();
    bench.finish(true);

    let value = |bench: &Bench, key| {
        let options = bench.desk.options();
        let option = options.into_iter().find(|option| option.key == key);
        format!("{:?}", option.unwrap().value)
    };
    bench.choose(ToolId::Rotate);
    assert_eq!(value(&bench, "angle"), "Text(\"270\")");
    assert_eq!(value(&bench, "pages"), "Text(\"\")");
    bench.choose(ToolId::Protect);
    assert!(!bench.desk.can_run(), "the password is to be typed again");
    bench.preferences.flush();
    let saved = fs::read_to_string(bench.folder.path().join("settings.json")).unwrap();
    assert!(
        saved.contains("270") && !saved.contains("hunter2"),
        "{saved}"
    );
}

/// The results must never go to another place in silence.
#[test]
fn a_destination_that_is_gone_stops_the_start() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    let folder = bench.folder.path().join("Results");
    fs::create_dir(&folder).unwrap();
    bench.desk.set_destination(Some(folder.clone()));
    bench.settle();
    assert!(!bench.desk.destination().unwrap().is_missing);
    fs::remove_dir(&folder).unwrap();
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert!(bench.service.says().job.is_none());
    let missing = text("app.destination.missing", &["Results"]);
    assert_eq!(bench.failure(), Some(missing));
    let destination = bench.desk.destination().unwrap();
    assert!(destination.is_missing && destination.folder == folder);

    // The disk is back.
    fs::create_dir(&folder).unwrap();
    bench.start();
    let dest = bench.service.says().job.as_ref().unwrap().dest.clone();
    assert_eq!(dest, Some(folder));
}

/// A folder on a dead disk takes minutes: asking again does not help.
#[test]
fn one_look_at_the_destination_is_enough() {
    let mut bench = Bench::new();
    bench.desk.set_destination(Some(at("gone")));
    bench.settle();
    for _ in 0..20 {
        bench.desk.look_again();
    }
    assert!(bench.background.run_next());
    assert!(!bench.background.run_next());
    bench.settle();
    // The next time it is looked at again.
    bench.desk.look_again();
    assert!(bench.background.run_next());
}

#[test]
fn another_folder_answers_the_complaint_and_every_window_knows_it() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.set_destination(Some(at("gone")));
    bench.start();
    assert!(bench.failure().is_some());
    bench.desk.take_changes();

    // As another window would do.
    let folder = bench.folder.path().to_owned();
    bench.preferences.set_destination(Some(folder.clone()));
    bench.settle();
    assert!(bench.desk.take_changes().contains(Changes::DESTINATION));
    assert_eq!(bench.desk.destination().unwrap().folder, folder);
    bench.desk.set_destination(None);
    assert_eq!(bench.failure(), None);
    assert_eq!(bench.desk.destination(), None);
}

#[test]
fn what_is_known_does_not_change_the_order_of_the_notes() {
    let service = FakeService::with(&[("a.pdf", signed())]);
    let refusal = PdfError::new(ErrorCode::WorkerUnavailable, "");
    service.says().refusal = Some(refusal);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf"]);
    bench.start();
    let kinds: Vec<AdviceKind> = bench.desk.notes().iter().map(|note| note.kind).collect();
    assert_eq!(kinds, [AdviceKind::Signed, AdviceKind::NotStarted]);
}

// ------------------------------------------------------------------------------------- leaving

fn can_close(bench: &Bench) -> usize {
    let events = bench.events.iter();
    events
        .filter(|event| **event == DeskEvent::CanClose)
        .count()
}

#[test]
fn closing_waits_for_the_end_of_the_job() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    assert!(bench.desk.must_ask_to_close());
    bench.desk.close();
    bench.settle();
    assert!(is_cancelled(&bench));
    assert_eq!(can_close(&bench), 0, "the temporary files are still there");
    bench.finish(true);
    assert_eq!(can_close(&bench), 1);
    // Nothing to wait for.
    assert!(!bench.desk.must_ask_to_close());
    bench.desk.close();
    bench.settle();
    assert_eq!(can_close(&bench), 2);
}

#[test]
fn closing_does_not_wait_for_ever() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.close();
    bench.desk.close();
    bench.background.advance(Duration::from_secs(9));
    bench.settle();
    assert_eq!(can_close(&bench), 0);
    bench.background.advance(Duration::from_secs(1));
    bench.settle();
    assert_eq!(can_close(&bench), 1);
    // The end that comes late is not told twice.
    bench.finish(true);
    assert_eq!(can_close(&bench), 1);
}

#[test]
fn a_window_that_goes_stops_its_job_and_lets_the_files_go() {
    let bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    let (background, service) = (bench.background.clone(), bench.service.clone());
    let late = service.says().on_event.clone().unwrap();
    drop(bench);
    assert!(service.is_cancelled.load(Ordering::SeqCst));
    background.run_all();
    assert_eq!(service.says().released, [at("a.pdf")]);
    late(JobEvent::Finished { cancelled: true });
}
