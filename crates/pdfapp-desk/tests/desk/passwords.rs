//! Asking for passwords, trying them and forgetting them.

use pdfapp_core::{Secret, ToolId};
use pdfapp_desk::{AdviceKind, DeskEvent, FileState, Stage};

use crate::bench::*;

/// The files whose password was asked for, by the title of the question.
fn asked(bench: &Bench) -> Vec<String> {
    let events = bench.events.iter();
    events
        .filter_map(|event| match event {
            DeskEvent::PasswordNeeded { title, .. } => Some(title.clone()),
            _ => None,
        })
        .collect()
}

fn answers(bench: &Bench) -> Vec<bool> {
    let events = bench.events.iter();
    events
        .filter_map(|event| match event {
            DeskEvent::PasswordTried { is_right, .. } => Some(*is_right),
            _ => None,
        })
        .collect()
}

fn title(name: &str) -> String {
    text("app.password.title", &[name])
}

#[test]
fn a_right_password_opens_the_others_with_the_same() {
    use FileState::{Locked, Ready};
    let service =
        FakeService::default().lock(&[("a.pdf", "one"), ("b.pdf", "one"), ("c.pdf", "two")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf", "b.pdf", "c.pdf"]);
    assert_eq!(bench.states(), [Locked; 3]);
    assert_eq!(bench.advice(), [AdviceKind::Locked]);
    bench.unlock("a.pdf", "wrong");
    assert_eq!(bench.states(), [Locked; 3]);
    bench.unlock("a.pdf", "one");
    assert_eq!(answers(&bench), [false, true]);
    assert_eq!(bench.states(), [Ready, Ready, Locked]);
}

#[test]
fn starting_asks_for_the_passwords_one_after_the_other() {
    let service =
        FakeService::default().lock(&[("a.pdf", "one"), ("b.pdf", "one"), ("c.pdf", "two")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf", "b.pdf", "c.pdf"]);
    bench.start();
    assert_eq!(asked(&bench), [title("a.pdf")]);
    bench.unlock("a.pdf", "wrong");
    assert_eq!(asked(&bench).len(), 1, "the question is still open");
    assert_eq!(bench.desk.password_asked_for(), Some(bench.id("a.pdf")));

    // Giving up leaves everything as it is.
    bench.desk.give_up_password();
    bench.settle();
    assert_eq!(bench.desk.stage(), Stage::Options);
    bench.start();
    bench.unlock("a.pdf", "one");
    assert_eq!(bench.desk.stage(), Stage::Options);
    // Not `b`, which the first has opened.
    assert_eq!(asked(&bench)[1..], [title("a.pdf"), title("c.pdf")]);
    bench.unlock("c.pdf", "two");
    assert_eq!(bench.desk.stage(), Stage::Running);
}

const THREE: [&str; 3] = ["a.pdf", "b.pdf", "c.pdf"];

fn three_locked(tool: ToolId) -> Bench {
    let service =
        FakeService::default().lock(&[("a.pdf", "one"), ("b.pdf", "two"), ("c.pdf", "three")]);
    Bench::on(service, tool, &THREE)
}

#[test]
fn a_file_can_be_skipped_and_the_others_go_on() {
    let mut bench = three_locked(ToolId::Compress);
    bench.start();
    assert_eq!(bench.desk.passwords_after_this(), 2);
    bench.desk.skip_password();
    bench.settle();
    assert_eq!(bench.desk.passwords_after_this(), 1);
    bench.unlock("b.pdf", "two");
    assert_eq!(asked(&bench), THREE.map(title));
    assert_eq!(bench.desk.passwords_after_this(), 0);
    bench.desk.skip_password();
    bench.settle();
    // The one that opens is enough. The results tell of the others.
    assert_eq!(bench.desk.stage(), Stage::Running);
    let inputs = bench.service.says().job.as_ref().unwrap().inputs.len();
    assert_eq!(inputs, 3);

    // Beside the results there is nothing to ask about the originals.
    bench.done("b.pdf", &["b-compressed.pdf"]);
    bench.finish(false);
    bench.desk.ask_passwords();
    assert_eq!(bench.desk.password_asked_for(), None);
}

#[test]
fn a_file_that_does_not_open_is_no_reason_to_start_without_the_others() {
    for (tool, stage) in [
        (ToolId::Compress, Stage::Options),
        (ToolId::Repair, Stage::Running),
    ] {
        let service = FakeService::default()
            .lock(&[("a.pdf", "one")])
            .breaks(&["b.pdf"]);
        let mut bench = Bench::on(service, tool, &["a.pdf", "b.pdf"]);
        bench.start();
        bench.desk.skip_password();
        assert_eq!(bench.desk.stage(), stage, "{tool}");
    }
}

#[test]
fn skipping_starts_nothing_that_cannot_be_done() {
    // Nothing is left to do, or the result needs them all.
    for (tool, password) in [(ToolId::Compress, None), (ToolId::Merge, Some("one"))] {
        let mut bench = three_locked(tool);
        bench.start();
        match password {
            Some(password) => bench.unlock("a.pdf", password),
            None => bench.desk.skip_password(),
        }
        bench.desk.skip_password();
        bench.desk.skip_password();
        bench.settle();
        assert_eq!(asked(&bench), THREE.map(title), "{tool}");
        assert_eq!(bench.desk.password_asked_for(), None);
        assert_eq!(bench.desk.stage(), Stage::Options, "{tool}");
        // Starting again asks for them all again.
        let next = if password.is_some() { "b.pdf" } else { "a.pdf" };
        bench.start();
        assert_eq!(bench.desk.password_asked_for(), Some(bench.id(next)));
    }
}

#[test]
fn stopping_the_questions_starts_nothing() {
    let mut bench = three_locked(ToolId::Compress);
    bench.start();
    bench.unlock("a.pdf", "one");
    bench.desk.stop_passwords();
    bench.settle();
    assert_eq!(bench.desk.password_asked_for(), None);
    assert_eq!(bench.desk.stage(), Stage::Options);
    // Without starting, they go on in the same way.
    bench.desk.ask_passwords();
    bench.desk.skip_password();
    assert_eq!(bench.desk.password_asked_for(), Some(bench.id("c.pdf")));
    bench.desk.skip_password();
    assert_eq!(bench.desk.password_asked_for(), None);
    // One question alone has no next.
    bench.desk.ask_password(bench.id("b.pdf"));
    assert_eq!(bench.desk.passwords_after_this(), 0);
    bench.desk.skip_password();
    assert_eq!(bench.desk.password_asked_for(), None);
}

#[test]
fn a_password_can_be_given_without_starting() {
    let service = FakeService::default().lock(&[("a.pdf", "one"), ("b.pdf", "two")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf", "b.pdf"]);
    bench.desk.ask_password(bench.id("b.pdf"));
    // Only one question at a time.
    bench.desk.ask_passwords();
    bench.settle();
    assert_eq!(asked(&bench), [title("b.pdf")]);
    bench.unlock("b.pdf", "two");
    assert_eq!(bench.desk.password_asked_for(), None);
    bench.desk.ask_passwords();
    bench.settle();
    assert_eq!(asked(&bench)[1..], [title("a.pdf")]);
    bench.unlock("a.pdf", "one");
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert!(bench.desk.can_run());
}

#[test]
fn a_question_goes_away_with_its_file() {
    let service = FakeService::default().lock(&[("a.pdf", "one")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf", "b.pdf"]);
    bench.start();
    assert!(bench.desk.password_asked_for().is_some());
    bench.desk.remove(&[bench.id("a.pdf")].into());
    assert_eq!(bench.desk.password_asked_for(), None);
}

#[test]
fn a_question_goes_away_with_its_file_also_during_an_attempt() {
    let service = FakeService::default().lock(&[("a.pdf", "one"), ("b.pdf", "two")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf", "b.pdf"]);
    let file = bench.id("a.pdf");
    bench.desk.ask_password(file);
    bench.desk.unlock(file, Secret::new("one"));
    bench.desk.remove(&[file].into());
    bench.settle();
    assert_eq!(bench.desk.password_asked_for(), None);
    bench.desk.ask_passwords();
    assert_eq!(bench.desk.password_asked_for(), Some(bench.id("b.pdf")));
}

#[test]
fn a_question_goes_away_with_what_it_was_for() {
    let service = FakeService::default().lock(&[("a.pdf", "one")]);
    let mut bench = Bench::on(service, ToolId::Compress, &["a.pdf"]);
    bench.start();
    let file = bench.desk.password_asked_for().unwrap();
    // The answer must not start another job than the one it was asked for.
    bench.choose(ToolId::Rotate);
    assert_eq!(bench.desk.password_asked_for(), None);
    bench.desk.unlock(file, Secret::new("one"));
    bench.settle();
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert_eq!(bench.states(), [FileState::Ready]);
}

#[test]
fn a_file_that_changes_during_an_attempt_is_asked_for_again() {
    let service = FakeService::default().lock(&[("a.pdf", "one")]);
    let mut bench = Bench::with(service);
    let path = bench.folder.path().join("a.pdf");
    std::fs::write(&path, "before").unwrap();
    bench.desk.add(vec![path.clone()], None);
    bench.settle();
    let file = bench.id("a.pdf");
    bench.desk.ask_password(file);
    std::fs::write(&path, "changed").unwrap();
    bench.desk.look_again();
    bench.background.run_all();
    // Tried on the file of before, and answered after it was seen to have changed.
    bench.desk.unlock(file, Secret::new("one"));
    bench.background.run_all();
    bench.settle();
    assert_eq!(bench.states(), [FileState::Locked]);
    assert_eq!(answers(&bench), [false]);
    assert_eq!(bench.desk.password_asked_for(), Some(file));
    bench.unlock("a.pdf", "one");
    assert_eq!(bench.states(), [FileState::Ready]);
}

#[test]
fn the_password_of_a_removed_file_is_forgotten() {
    let service = FakeService::default().lock(&[("a.pdf", "secret")]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf", "b.pdf"]);
    bench.unlock("a.pdf", "secret");
    assert_eq!(bench.states(), [FileState::Ready; 2]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.desk.undo();
    bench.settle();
    assert_eq!(bench.names(), ["a.pdf", "b.pdf"]);
    // It is asked for again.
    assert_eq!(bench.states(), [FileState::Locked, FileState::Ready]);

    // The same when it is the undo that takes the file away.
    bench.unlock("a.pdf", "secret");
    bench.desk.undo();
    assert!(bench.names().is_empty());
    bench.desk.redo();
    bench.settle();
    assert_eq!(bench.states(), [FileState::Locked, FileState::Ready]);
}

/// It is not only hidden: a file that is opened again would use it.
#[test]
fn a_forgotten_password_is_not_used_when_the_file_changes() {
    let service = FakeService::default().lock(&[("a.pdf", "secret")]);
    let mut bench = Bench::with(service);
    let path = bench.add_real("a.pdf", "before");
    bench.unlock("a.pdf", "secret");
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.desk.undo();
    std::fs::write(path, "after").unwrap();
    bench.desk.look_again();
    bench.settle();
    assert_eq!(bench.states(), [FileState::Locked]);
}

/// The same for a result, which is opened with the password of its original.
#[test]
fn a_result_that_leaves_while_it_is_being_opened_is_locked_again() {
    let service = FakeService::default().lock(&[("a.pdf", "x"), ("a-rotated.pdf", "x")]);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf"]);
    bench.unlock("a.pdf", "x");
    bench.start();
    let on_event = bench.service.says().on_event.clone().unwrap();
    let made = outcome(&at("a.pdf"), &["a-rotated.pdf"]);
    on_event(pdfapp_core::JobEvent::File(made));
    on_event(pdfapp_core::JobEvent::Finished { cancelled: false });
    bench.desk.pump();
    assert_eq!(bench.states(), [FileState::Checking]);
    bench.background.run_all();
    // The answer is on its way.
    bench.desk.continue_with_results();
    bench.desk.remove(&[bench.id("a-rotated.pdf")].into());
    bench.settle();
    bench.desk.undo();
    assert_eq!(bench.states(), [FileState::Locked]);
}

#[test]
fn an_answer_that_comes_late_does_not_bring_the_password_back() {
    let service = FakeService::default().lock(&[("a.pdf", "secret")]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf"]);
    let file = bench.id("a.pdf");
    bench.desk.unlock(file, Secret::new("secret"));
    bench.background.run_all();
    // The answer is on its way, and the file leaves.
    bench.desk.remove(&[file].into());
    bench.settle();
    bench.desk.undo();
    assert_eq!(bench.states(), [FileState::Locked]);

    // It leaves and is back before the answer.
    bench.desk.unlock(file, Secret::new("secret"));
    bench.background.run_all();
    bench.desk.remove(&[file].into());
    bench.desk.undo();
    bench.settle();
    assert_eq!(bench.states(), [FileState::Locked]);
}

#[test]
fn files_left_out_by_a_tool_lose_their_password_too() {
    let service = FakeService::default().lock(&[("a.pdf", "secret")]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf", "b.png"]);
    bench.unlock("a.pdf", "secret");
    bench.choose(ToolId::ImagesToPdf);
    assert_eq!(bench.names(), ["b.png"]);
    assert!(bench.service.says().released.contains(&at("a.pdf")));
    assert!(bench.desk.undo_name().is_none());
}

#[test]
fn a_file_taken_away_is_let_go() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "b.pdf"]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.settle();
    assert_eq!(bench.service.says().released, [at("a.pdf")]);
    let (service, background) = (bench.service.clone(), bench.background.clone());
    drop(bench);
    background.run_all();
    let released = &service.says().released;
    assert!(released.contains(&at("b.pdf")));
}
