//! The changes to the pages chosen for a tool are undone one by one, and the files under them stay.

use pdfapp_core::ToolId;
use pdfapp_desk::{PageCommand, PageId, Stage};

use crate::bench::{Bench, FakeService, document, text};

fn open(tool: ToolId) -> Bench {
    let service = FakeService::with(&[("a.pdf", document(9)), ("b.pdf", document(9))]);
    Bench::on(service, tool, &["a.pdf"])
}

fn typed(bench: &Bench) -> String {
    let options = bench.desk.options();
    let is_range = |key: &str| key == "pages" || key == "ranges";
    let range = options.iter().find(|option| is_range(option.key));
    match &range.expect("a range").value {
        pdfapp_core::OptionValue::Text(text) => text.clone(),
        other => panic!("{other:?}"),
    }
}

fn choose(bench: &mut Bench, some: &[u32]) {
    let some = some.iter().copied().collect();
    bench.desk.choose_pages(|pages| pages.choose(&some));
}

#[test]
fn every_change_of_the_choice_is_undone_and_never_the_file() {
    for tool in [ToolId::Extract, ToolId::Rotate, ToolId::Split] {
        let key = if tool == ToolId::Split {
            "ranges"
        } else {
            "pages"
        };
        let mut bench = open(tool);
        assert_eq!(bench.desk.undo_name(), None, "nothing is chosen yet");
        bench.desk.undo();
        assert_eq!(bench.names(), ["a.pdf"], "{tool}");

        // Typing is one change, with the mistakes on the way.
        for text in ["5", "5,", "5, 1", "5, 1-", "5, 1-2"] {
            bench.desk.type_option(key, text);
        }
        choose(&mut bench, &[6]);
        choose(&mut bench, &[6, 8]);
        assert_eq!(typed(&bench), "7, 9");
        assert_eq!(bench.desk.undo_name(), Some(text("app.pages.choose", &[])));
        bench.desk.undo();
        assert_eq!(typed(&bench), "7");
        bench.desk.undo();
        // As it was written, and not in order.
        assert_eq!(typed(&bench), "5, 1-2");
        let selected = bench.desk.pages_to_select();
        assert_eq!(selected, [0, 1, 4].map(PageId).into(), "{tool}");
        bench.desk.undo();
        assert_eq!(
            (typed(&bench), bench.desk.undo_name()),
            (String::new(), None)
        );
        bench.desk.undo();
        assert_eq!(bench.names(), ["a.pdf"], "{tool}");

        bench.desk.redo();
        bench.desk.redo();
        assert_eq!(typed(&bench), "7");
        // Something else after that cannot be done again.
        bench.desk.type_option(key, "3");
        assert_eq!(bench.desk.redo_name(), None);
        // Typing again after undo is a change of its own.
        bench.desk.undo();
        bench.desk.type_option(key, "4");
        bench.desk.undo();
        assert_eq!(typed(&bench), "7");
    }
}

#[test]
fn cuts_come_back_with_undo() {
    let mut bench = open(ToolId::Split);
    bench.desk.type_option("ranges", "1-2, 3-9");
    bench.desk.toggle_cut(5);
    assert_eq!(bench.desk.undo_name(), Some(text("app.pages.cut", &[])));
    bench.desk.toggle_cut(2);
    assert_eq!(bench.desk.undo_name(), Some(text("app.pages.join", &[])));
    let some = [6].map(PageId).into();
    bench.desk.do_with_pages(PageCommand::Divide, &some);
    assert_eq!(typed(&bench), "1-5, 6, 7, 8-9");
    assert_eq!(bench.desk.undo_name(), Some(text("app.pages.divide", &[])));
    for before in ["1-5, 6-9", "1-2, 3-5, 6-9", "1-2, 3-9", ""] {
        bench.desk.undo();
        assert_eq!(typed(&bench), before);
    }
    for after in ["1-2, 3-9", "1-2, 3-5, 6-9", "1-5, 6-9", "1-5, 6, 7, 8-9"] {
        bench.desk.redo();
        assert_eq!(typed(&bench), after);
    }
    // The cuts between pages that are not chosen are not in the text, and come back too.
    choose(&mut bench, &[0]);
    bench.desk.undo();
    choose(&mut bench, &(0..9).collect::<Vec<_>>());
    assert_eq!(typed(&bench), "1-5, 6, 7, 8-9");
}

#[test]
fn a_rectangle_is_one_change_and_can_be_given_up() {
    let mut bench = open(ToolId::Extract);
    let sweep = |bench: &mut Bench, some: &[u32]| {
        let some = some.iter().copied().collect();
        bench.desk.sweep_pages(|pages| pages.choose(&some));
    };
    bench.desk.type_option("pages", "7, 1-2");
    sweep(&mut bench, &[2]);
    sweep(&mut bench, &[2, 3]);
    bench.desk.give_up_sweep();
    assert_eq!(typed(&bench), "7, 1-2");
    assert_eq!(bench.desk.redo_name(), None, "as if it had never been");

    sweep(&mut bench, &[2]);
    sweep(&mut bench, &[2, 3]);
    bench.desk.end_sweep();
    // It is too late, and there is nothing to give up twice.
    bench.desk.give_up_sweep();
    sweep(&mut bench, &[8]);
    bench.desk.end_sweep();
    assert_eq!(typed(&bench), "9");
    bench.desk.undo();
    assert_eq!(typed(&bench), "3-4");
    bench.desk.undo();
    assert_eq!(typed(&bench), "7, 1-2");
    // One that changes nothing leaves nothing to undo, and does not take back what was before.
    sweep(&mut bench, &[0, 1, 6]);
    bench.desk.give_up_sweep();
    assert_eq!(typed(&bench), "7, 1-2");
}

#[test]
fn the_undo_of_the_choice_lasts_as_long_as_the_choice() {
    let mut bench = open(ToolId::Split);
    choose(&mut bench, &[0, 1]);
    // With "every so many pages" there is nothing to choose, nor to undo.
    bench.desk.set_option("mode", "every");
    assert_eq!(bench.desk.undo_name(), None);
    bench.desk.undo();
    assert_eq!(bench.names(), ["a.pdf"]);
    bench.desk.set_option("mode", "ranges");
    assert!(bench.desk.undo_name().is_some());

    // The results take the place of the pages, and going back finds them again.
    bench.start();
    assert_eq!(bench.desk.undo_name(), None, "not during the job");
    bench.done("a.pdf", &["a 1.pdf"]);
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    bench.desk.go_back();
    bench.desk.undo();
    assert_eq!(typed(&bench), "");

    // Another document has nothing of the one before. Without pages undo is about the files.
    choose(&mut bench, &[3]);
    let file = bench.id("a.pdf");
    bench.desk.remove(&[file].into());
    bench.desk.undo();
    bench.settle();
    assert_eq!(bench.names(), ["a.pdf"]);
    bench.desk.go_back();
    bench.choose(ToolId::Extract);
    assert_eq!(bench.desk.undo_name(), None);
}
