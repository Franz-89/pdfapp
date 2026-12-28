//! Taking back what was done to the files.

use pdfapp_core::ToolId;
use pdfapp_desk::FileState;

use crate::bench::*;

#[test]
fn removing_and_reordering_are_undone() {
    let mut bench = Bench::new();
    bench.choose(ToolId::Merge);
    bench.add(&["a.pdf", "b.pdf", "c.pdf"]);
    bench.desk.move_to(&[bench.id("c.pdf")].into(), 0);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    assert_eq!(bench.names(), ["c.pdf", "b.pdf"]);
    assert_eq!(bench.desk.undo_name(), Some(text("app.action.remove", &[])));
    bench.desk.undo();
    assert_eq!(bench.names(), ["c.pdf", "a.pdf", "b.pdf"]);
    assert_eq!(bench.desk.files_to_select(), [bench.id("a.pdf")]);
    assert_eq!(bench.desk.redo_name(), Some(text("app.action.remove", &[])));
    bench.desk.undo();
    assert_eq!(bench.names(), ["a.pdf", "b.pdf", "c.pdf"]);
    bench.desk.redo();
    bench.desk.redo();
    assert_eq!(bench.names(), ["c.pdf", "b.pdf"]);
    assert_eq!(bench.desk.redo_name(), None);
}

#[test]
fn two_changes_in_a_row_are_two_steps() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "b.pdf"]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.desk.undo();
    assert_eq!(bench.names(), ["a.pdf", "b.pdf"]);
}

#[test]
fn undo_gives_the_tool_only_files_it_takes() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "b.png", "c.pdf"]);
    bench
        .desk
        .remove(&[bench.id("b.png"), bench.id("c.pdf")].into());
    bench.choose(ToolId::Compress);
    bench.desk.undo();
    assert_eq!(bench.names(), ["a.pdf", "c.pdf"]);
}

#[test]
fn a_job_is_not_undone() {
    let mut bench = Bench::running(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    assert_eq!(bench.desk.undo_name(), None);
    bench.done("a.pdf", &["a-rotated.pdf"]);
    bench.finish(false);
    bench.desk.continue_with_results();
    assert_eq!(bench.desk.undo_name(), None);
    bench.desk.undo();
    assert_eq!(bench.names(), ["a-rotated.pdf"]);
}

#[test]
fn a_file_removed_while_it_is_being_opened_comes_back_known() {
    let mut bench = Bench::new();
    bench.desk.add(vec![at("a.pdf")], None);
    while bench.desk.shown().is_empty() {
        assert!(bench.background.run_next());
        bench.desk.pump();
    }
    assert_eq!(bench.states(), [FileState::Checking]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.settle();
    assert!(bench.names().is_empty());
    bench.desk.undo();
    assert_eq!(bench.states(), [FileState::Ready]);
}

/// Random changes, for what nobody thinks of.
#[test]
fn many_changes_one_after_the_other() {
    let mut bench = Bench::new();
    bench.choose(ToolId::Merge);
    let mut random: usize = 7;
    let mut below = |limit: usize| {
        random = (random * 7541 + 137) % 1_000_003;
        random % limit.max(1)
    };
    for step in 0..400 {
        let files = bench.desk.shown().to_vec();
        let some = (0..3).filter_map(|_| files.get(below(files.len())).copied());
        let some = some.collect();
        match step % 8 {
            3 => bench.add_at(&["x.pdf", "y.pdf"], Some(below(30))),
            5 => bench.desk.undo(),
            6 => bench.desk.move_to(&some, below(files.len() + 1)),
            7 => bench.desk.redo(),
            _ => bench.desk.remove(&some),
        }
        if bench.desk.shown().len() < 20 {
            let names: Vec<String> = (0..30).map(|n| format!("{step} {n}.pdf")).collect();
            bench.add(&names.iter().map(String::as_str).collect::<Vec<_>>());
        }
        assert!(!bench.states().contains(&FileState::Checking));
    }
    while bench.desk.undo_name().is_some() {
        bench.desk.undo();
        bench.names();
    }
    assert!(bench.names().is_empty(), "back to the beginning");
}
