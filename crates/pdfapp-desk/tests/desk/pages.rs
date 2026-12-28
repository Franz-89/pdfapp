//! The pages one by one.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use pdfapp_core::{ErrorCode, OptionValue, PageRef, Secret, ToolId};
use pdfapp_desk::{Cut, DeskEvent, PageCommand, PageId, Stage};

use crate::bench::*;

fn ids(bench: &Bench, places: &[usize]) -> BTreeSet<PageId> {
    let tiles = bench.desk.page_tiles();
    places.iter().map(|&place| tiles[place].id).collect()
}

fn act(bench: &mut Bench, command: PageCommand, places: &[usize]) -> Option<String> {
    let ids = ids(bench, places);
    bench.desk.do_with_pages(command, &ids)
}

/// Opens "organize", or another tool, with some documents.
fn open(tool: ToolId, files: &[(&str, usize)]) -> Bench {
    let documents: Vec<_> = files.iter().map(|&(name, n)| (name, document(n))).collect();
    let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
    Bench::on(FakeService::with(&documents), tool, &names)
}

fn typed(bench: &Bench, key: &str) -> String {
    let options = bench.desk.options();
    match options.into_iter().find(|option| option.key == key) {
        Some(option) => match option.value {
            OptionValue::Text(text) => text,
            other => panic!("{other:?}"),
        },
        None => panic!("no option {key}"),
    }
}

fn input_names(bench: &Bench) -> Vec<String> {
    let says = bench.service.says();
    let inputs = says.job.as_ref().unwrap().inputs.iter();
    let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
    inputs.map(|input| name(&input.path)).collect()
}

#[test]
fn the_job_gets_the_pages_and_only_the_files_they_come_from() {
    let mut bench = open(
        ToolId::Organize,
        &[("a.pdf", 2), ("b.pdf", 2), ("c.pdf", 1)],
    );
    assert_eq!(bench.order(), "a1 a2 b1 b2 c1");
    // Several files in one are already something new.
    assert!(bench.desk.can_run());
    act(&mut bench, PageCommand::Delete, &[0, 1]);
    // Going on from the page that took their place.
    assert_eq!(bench.desk.pages_to_select(), ids(&bench, &[0]));
    act(&mut bench, PageCommand::RotateLeft, &[0]);
    assert_eq!(bench.order(), "b1< b2 c1");
    assert_eq!(bench.desk.title().0, "2 files");
    let selected = ids(&bench, &[1, 2]);
    bench.desk.select_pages(selected.clone());
    let set = bench.desk.page_set();
    bench.start();
    assert_eq!(input_names(&bench), ["b.pdf", "c.pdf"]);
    let page = |source, page, rotate| PageRef {
        source,
        page,
        rotate,
    };
    let expected = vec![page(0, 0, 270), page(0, 1, 0), page(1, 0, 0)];
    let options = bench.service.says().job.as_ref().unwrap().options.clone();
    assert_eq!(options.get("pages"), Some(&OptionValue::Pages(expected)));

    // During the job nothing changes, not even with undo.
    bench.desk.undo();
    assert_eq!(act(&mut bench, PageCommand::Delete, &[0]), None);
    assert_eq!(bench.order(), "b1< b2 c1");
    bench.done("b.pdf", &["b-organized.pdf"]);
    bench.finish(false);
    assert_eq!(bench.desk.stage(), Stage::Results);
    assert!(!bench.desk.shows_pages());

    // Going back finds the pages as they were, with their undo and those selected.
    bench.desk.go_back();
    assert_eq!(bench.desk.page_set(), set);
    assert_eq!(bench.desk.pages_to_select(), selected);
    assert_eq!(bench.order(), "b1< b2 c1");
    bench.desk.undo();
    assert_eq!(bench.order(), "b1 b2 c1");
}

#[test]
fn without_changes_there_is_nothing_to_save() {
    let mut bench = open(ToolId::Organize, &[("a.pdf", 2)]);
    let missing = |bench: &Bench| bench.desk.what_is_missing();
    assert!(!bench.desk.can_run());
    assert_eq!(missing(&bench), Some(text("app.pages.unchanged", &[])));
    assert!(!bench.desk.can_do_with_pages(PageCommand::Reset, true));
    act(&mut bench, PageCommand::RotateRight, &[0, 1]);
    assert!(bench.desk.can_run());
    act(&mut bench, PageCommand::Delete, &[0, 1]);
    assert_eq!(missing(&bench), Some(text("app.pages.none", &[])));
    assert!(!bench.desk.can_run());
    bench.desk.undo();
    act(&mut bench, PageCommand::Reset, &[]);
    assert_eq!(bench.order(), "a1 a2");
    assert_eq!(bench.desk.undo_name(), Some(text("app.pages.reset", &[])));
    bench.desk.undo();
    assert_eq!(bench.order(), "a1> a2>");
}

#[test]
fn undo_selects_the_pages_that_come_back() {
    let mut bench = open(ToolId::Organize, &[("a.pdf", 5)]);
    let some = ids(&bench, &[1, 3]);
    act(&mut bench, PageCommand::Delete, &[1, 3]);
    bench.desk.undo();
    assert_eq!(bench.desk.pages_to_select(), some);
    let said = act(&mut bench, PageCommand::Later, &[0]);
    assert_eq!(said, Some(text("app.announce.position", &["2", "5"])));
    assert_eq!(bench.order(), "a2 a1 a3 a4 a5");
}

#[test]
fn pages_move_by_a_row_or_where_they_are_dropped() {
    let mut bench = open(ToolId::Organize, &[("a.pdf", 6)]);
    let place = |place: &str| Some(text("app.announce.position", &[place, "6"]));
    let some = ids(&bench, &[0, 1]);
    assert_eq!(bench.desk.shift_pages(&some, 3), place("4"));
    assert_eq!(bench.order(), "a3 a4 a5 a1 a2 a6");
    assert_eq!(bench.desk.pages_to_select(), some);
    // Past the end they stop at the end.
    assert_eq!(bench.desk.shift_pages(&some, 3), place("5"));
    assert_eq!(bench.desk.shift_pages(&some, -3), place("2"));
    assert_eq!(bench.order(), "a3 a1 a2 a4 a5 a6");
    assert_eq!(bench.desk.move_pages(&some, 5), place("4"));
    assert_eq!(bench.order(), "a3 a4 a5 a1 a2 a6");

    bench.start();
    assert_eq!(bench.desk.shift_pages(&some, 1), None, "not during a job");
    assert_eq!(bench.desk.move_pages(&some, 0), None);
}

#[test]
fn a_page_says_where_it_was() {
    let mut bench = open(ToolId::Organize, &[("a.pdf", 1200)]);
    act(&mut bench, PageCommand::Delete, &[0]);
    let page = bench.desk.page(1198).unwrap();
    assert_eq!(page.detail, Some(text("app.pages.was", &["1200"])));
    assert!(page.label.ends_with(&text("app.pages.was", &["1,200"])));
}

#[test]
fn pages_of_another_file_go_where_asked() {
    let mut bench = open(ToolId::Organize, &[("a.pdf", 3)]);
    let new = ("new.pdf".to_owned(), document(2));
    bench.service.says().documents.extend([new]);
    bench.add_at(&["new.pdf", "notes.txt"], Some(1));
    assert_eq!(bench.order(), "a1 b1 b2 a2 a3");
    let new = ids(&bench, &[1, 2]);
    assert_eq!(bench.desk.pages_to_select(), new);
    assert_eq!(bench.desk.insert_position(&new), Some(3));
    // Taken back, they are no longer selected either.
    bench.desk.undo();
    assert!(bench.desk.pages_to_select().is_empty());
    bench.desk.redo();
    assert_eq!(bench.desk.pages_to_select(), new);
    // The file is not one of those on the desk.
    assert_eq!(bench.names(), ["a.pdf"]);
    assert_eq!(bench.skipped().len(), 1);
    let page = bench.desk.page(1).unwrap();
    let origin = text("app.pages.origin", &["1", "new.pdf"]);
    assert!(page.label.contains(&origin), "{}", page.label);
    assert_eq!(
        (page.detail.as_deref(), page.tint),
        (Some("new · 1"), Some(1))
    );
    bench.desk.undo();
    assert_eq!(bench.order(), "a1 a2 a3");
    assert_eq!(bench.desk.page_editor().unwrap().request().0.len(), 1);
}

#[test]
fn an_image_becomes_a_page_and_the_result_goes_next_to_it() {
    let service = FakeService::default().breaks(&["bad.jpg"]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    bench.add_at(&["photo.png", "bad.jpg"], Some(0));
    assert_eq!(bench.order(), "b1 a1");
    let told = format!("bad.jpg: {}", error(ErrorCode::DamagedImage));
    assert_eq!(bench.skipped(), [told]);
    let label = bench.desk.page(0).unwrap().label;
    assert!(
        label.contains("photo.png"),
        "not the page made from it: {label}"
    );

    act(&mut bench, PageCommand::Delete, &[1]);
    bench.start();
    // The result takes its name from this file.
    assert_eq!(input_names(&bench), ["photo.pdf"]);
    let made = {
        let says = bench.service.says();
        let job = says.job.as_ref().unwrap();
        assert_eq!(job.dest.as_deref(), at("photo.png").parent());
        job.inputs[0].path.clone()
    };
    assert!(made.is_file());
    let mut outcome = outcome(&made, &[]);
    outcome.error = Some(pdfapp_core::PdfError::new(ErrorCode::DamagedPdf, ""));
    bench.tell(pdfapp_core::JobEvent::File(outcome));
    bench.finish(false);
    let problem = &bench.desk.summary().unwrap().problems()[0];
    assert_eq!(problem.file, "photo.png");

    // The page goes with the document.
    bench.add(&["other.pdf"]);
    bench.background.run_all();
    // The false engine keeps the last job, but not the folder.
    bench.service.says().on_event = None;
    bench.settle();
    assert!(!made.exists() && !made.parent().unwrap().exists());
}

#[test]
fn a_protected_file_is_asked_for_its_password() {
    let service = FakeService::default()
        .lock(&[("b.pdf", "secret")])
        .breaks(&["c.pdf"]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    bench.add(&["b.pdf", "c.pdf"]);
    let file = bench.desk.password_asked_for().unwrap();
    let title = text("app.password.title", &["b.pdf"]);
    assert_eq!(bench.events, [DeskEvent::PasswordNeeded { file, title }]);
    assert!(bench.desk.is_inserting() && !bench.desk.can_run());
    bench.desk.unlock(file, Secret::new("secret"));
    bench.settle();
    assert_eq!(bench.order(), "a1 b1");
    assert!(bench.skipped()[0].contains("c.pdf"));

    // Without it the file is left out.
    bench.add(&["b.pdf"]);
    bench.desk.give_up_password();
    bench.settle();
    assert_eq!(bench.order(), "a1 b1");
    assert!(!bench.desk.is_inserting());
    bench.start();
    let says = bench.service.says();
    let last = says.job.as_ref().unwrap().inputs[1].password.clone();
    assert_eq!(last, Some(Secret::new("secret")));
}

#[test]
fn passwords_of_added_files_are_skipped_one_by_one_or_all_together() {
    let service = FakeService::default().lock(&[("l.pdf", "x"), ("m.pdf", "y"), ("n.pdf", "z")]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    let names = ["l.pdf", "m.pdf", "b.pdf", "n.pdf"];
    bench.add(&names);
    assert_eq!(bench.desk.passwords_after_this(), 2);
    let first = bench.desk.password_asked_for();
    bench.desk.skip_password();
    assert_ne!(bench.desk.password_asked_for(), first);
    assert_eq!(bench.desk.passwords_after_this(), 1);
    bench.desk.stop_passwords();
    assert_eq!(bench.desk.password_asked_for(), None);
    assert!(!bench.desk.is_inserting());
    assert_eq!(bench.order(), "a1 b1");
    // The next time it asks again.
    bench.add(&names[..1]);
    assert!(bench.desk.password_asked_for().is_some());
}

#[test]
fn files_added_while_others_are_being_opened_wait() {
    let service = FakeService::with(&[("a.pdf", document(3)), ("b.pdf", document(2))])
        .lock(&[("locked.pdf", "secret")]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    bench.add_at(&["locked.pdf"], Some(1));
    assert!(bench.desk.is_inserting());
    // Meanwhile: more files, before the third page, which then moves.
    bench.add_at(&["b.pdf"], Some(2));
    bench.add(&["c.pdf"]);
    let last = ids(&bench, &[2]);
    bench.desk.edit_pages(|editor| editor.move_to(&last, 0));
    assert_eq!(bench.order(), "a3 a1 a2");
    bench.desk.give_up_password();
    bench.settle();
    assert_eq!(bench.order(), "b1 b2 a3 a1 a2 c1");
    assert!(!bench.desk.is_inserting());
}

#[test]
fn another_tool_chosen_meanwhile_leaves_the_pages_as_they_are() {
    let service = FakeService::with(&[("a.pdf", document(3))]).lock(&[("b.pdf", "secret")]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    bench.add(&["b.pdf"]);
    bench.choose(ToolId::Rotate);
    assert_eq!(bench.desk.password_asked_for(), None);
    assert!(!bench.desk.is_inserting() && bench.desk.can_run());
    assert!(bench.service.says().released.contains(&at("b.pdf")));
    bench.choose(ToolId::Organize);
    assert_eq!(bench.order(), "a1 a2 a3");
}

#[test]
fn another_tool_sees_the_pages_in_their_own_order() {
    for tool in [ToolId::Extract, ToolId::Rotate, ToolId::Split] {
        let mut bench = open(ToolId::Organize, &[("a.pdf", 6)]);
        let fifth = ids(&bench, &[4]);
        bench.desk.edit_pages(|editor| editor.move_to(&fifth, 0));
        assert_eq!(bench.order(), "a5 a1 a2 a3 a4 a6");
        bench.choose(tool);
        let pages = |bench: &Bench| {
            let tiles = bench.desk.page_tiles().into_iter();
            tiles.map(|tile| tile.page).collect::<Vec<_>>()
        };
        assert_eq!(pages(&bench), [0, 1, 2, 3, 4, 5], "{tool}");
        bench.desk.choose_pages(|pages| pages.choose(&[0].into()));
        let key = if tool == ToolId::Split {
            "ranges"
        } else {
            "pages"
        };
        assert_eq!(typed(&bench, key), "1", "{tool}");

        // And back: the document is still as it was left.
        bench.choose(ToolId::Organize);
        assert_eq!(bench.order(), "a5 a1 a2 a3 a4 a6");
        assert_eq!(pages(&bench)[0], 4);
    }
}

/// Its disk may be dead: nothing else must wait for it.
#[test]
fn an_image_that_never_answers_among_the_pages_can_be_left_behind() {
    for way in ["given up", "another tool", "back"] {
        let mut bench = open(ToolId::Organize, &[("a.pdf", 2)]);
        act(&mut bench, PageCommand::RotateLeft, &[0]);
        bench.desk.add(vec![at("stuck.png")], None);
        assert!(bench.background.run_next(), "is it a folder");
        bench.desk.pump();
        assert!(bench.desk.is_inserting() && !bench.desk.can_run());
        bench.background.advance(Duration::from_millis(500));
        bench.desk.pump();
        assert_eq!(bench.desk.needs(), Some(text("app.adding", &[])));

        match way {
            "given up" => bench.desk.stop_adding(),
            "another tool" => bench.desk.choose(ToolId::Compress),
            _ => {
                bench.desk.go_back();
                bench.desk.choose(ToolId::Rotate);
            }
        }
        assert!(!bench.desk.is_inserting() && bench.desk.can_run(), "{way}");
        assert_eq!(bench.desk.what_is_missing(), None);

        // What comes late finds nobody.
        bench.settle();
        assert_eq!(bench.names(), ["a.pdf"]);
        bench.choose(ToolId::Organize);
        assert_eq!(bench.order(), "a1< a2", "{way}");
        assert!(bench.skipped().is_empty());
    }
}

/// The pages of the document of before must not be taken from another, out of sight.
#[test]
fn a_locked_file_after_another_document_starts_nothing_unseen() {
    let service = FakeService::with(&[("a.pdf", document(3)), ("l.pdf", document(10))])
        .lock(&[("l.pdf", "x")]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    act(&mut bench, PageCommand::Delete, &[2]);
    bench.start();
    bench.done("a.pdf", &["a-organized.pdf"]);
    bench.finish(false);
    bench.service.says().job = None;
    bench.add(&["l.pdf"]);
    assert_eq!(bench.desk.stage(), Stage::Options);
    assert!(!bench.desk.can_run());
    bench.start();
    // The note with the button for the password says what to do.
    bench.desk.ask_passwords();
    bench.unlock("l.pdf", "x");
    assert!(bench.service.says().job.is_none());
    assert_eq!(bench.desk.page_tiles().len(), 10);
    assert!(!bench.desk.can_run(), "nothing has been done to it");
}

#[test]
fn a_file_protected_meanwhile_hides_the_pages_and_stops_the_start() {
    let service = FakeService::with(&[("a.pdf", document(2)), ("b.pdf", document(3))]);
    let mut bench = Bench::with(service);
    bench.add_real("a.pdf", "a");
    let path = bench.add_real("b.pdf", "b");
    bench.choose(ToolId::Organize);
    assert!(bench.desk.can_run());
    std::fs::write(path, "b, protected").unwrap();
    let secret = ("b.pdf".to_owned(), "x".to_owned());
    bench.service.says().passwords.extend([secret]);
    bench.desk.look_again();
    bench.settle();
    assert!(!bench.desk.shows_pages() && !bench.desk.can_run());
    bench.unlock("b.pdf", "x");
    assert!(bench.desk.shows_pages() && bench.desk.can_run());
}

#[test]
fn the_password_of_an_inserted_file_goes_with_the_document() {
    let service = FakeService::with(&[("a.pdf", document(2))]).lock(&[("b.pdf", "secret")]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    bench.add(&["b.pdf"]);
    let inserted = bench.desk.password_asked_for().unwrap();
    bench.desk.unlock(inserted, Secret::new("secret"));
    bench.settle();
    bench.desk.go_back();
    bench.settle();
    assert!(bench.desk.file(inserted).is_some(), "it is only put aside");
    let released = |bench: &Bench| bench.service.says().released.contains(&at("b.pdf"));
    assert!(!released(&bench));
    bench
        .desk
        .remove(&bench.desk.shown().iter().copied().collect());
    bench.settle();
    assert!(bench.desk.file(inserted).is_none(), "nothing keeps it");
    assert!(released(&bench));
}

// ------------------------------------------------------------------------------ choosing pages

#[test]
fn selecting_fills_the_range_and_the_other_way_round() {
    for (tool, key) in [
        (ToolId::Rotate, "pages"),
        (ToolId::Extract, "pages"),
        (ToolId::Split, "ranges"),
    ] {
        let mut bench = open(tool, &[("a.pdf", 8)]);
        let selected = |bench: &Bench| {
            let pages = bench.desk.pages_to_select().into_iter();
            pages.map(|page| page.0 + 1).collect::<Vec<_>>()
        };
        let chosen = [0, 1, 2, 5].into();
        bench.desk.choose_pages(|pages| pages.choose(&chosen));
        assert_eq!(typed(&bench, key), "1-3, 6", "{tool}");
        bench.desk.type_option(key, "4, 7-");
        assert_eq!(selected(&bench), [4, 7, 8], "{tool}");
        // What is being typed is not rewritten.
        assert_eq!(typed(&bench, key), "4, 7-");
        bench.desk.type_option(key, "4, 70");
        assert!(selected(&bench).is_empty(), "{tool}");
        assert!(!bench.desk.can_run());
    }
}

#[test]
fn only_the_chosen_pages_turn() {
    let mut bench = open(ToolId::Rotate, &[("a.pdf", 3)]);
    let angles = |bench: &Bench| [0, 1, 2].map(|at| bench.desk.page(at).unwrap().angle);
    assert_eq!(angles(&bench), [90; 3], "no pages means all");
    bench.desk.choose_pages(|pages| pages.choose(&[1].into()));
    assert_eq!(angles(&bench), [0, 90, 0]);
    bench.desk.type_option("pages", "9-");
    assert_eq!(angles(&bench), [0; 3], "a mistake is not all the pages");
    assert_eq!(bench.desk.page(3), None);
}

#[test]
fn cuts_are_shown_and_made() {
    let mut bench = open(ToolId::Split, &[("a.pdf", 6)]);
    let cuts = |bench: &Bench| {
        let views = (0..6).map(|at| bench.desk.page(at).unwrap());
        let made = views.filter(|page| page.cut.is_some_and(|cut| cut.is_made));
        made.map(|page| page.number).collect::<Vec<_>>()
    };
    let could = Some(Cut {
        is_made: false,
        can_change: true,
    });
    assert_eq!(bench.desk.page(3).unwrap().cut, could);
    assert_eq!(bench.desk.page(0).unwrap().cut, None);
    let words = |parts: &[String]| Some(parts.join(", "));
    let page = |place: &str| text("app.pages.label", &[place]);
    let said = bench.desk.toggle_cut(3);
    assert_eq!(said, words(&[page("4"), text("app.pages.part", &["2"])]));
    assert_eq!(typed(&bench, "ranges"), "1-3, 4-6");
    assert_eq!(cuts(&bench), [4]);
    let fourth = bench.desk.page(3).unwrap();
    assert_eq!(fourth.detail, Some(text("app.pages.part", &["2"])));
    let said = act(&mut bench, PageCommand::Divide, &[4]);
    assert_eq!(
        said,
        words(&[text("app.pages.divide", &[]), "1 page".into()])
    );
    assert_eq!(typed(&bench, "ranges"), "1-3, 4, 5, 6");
    bench.desk.type_option("ranges", "1-3");
    assert!(bench.desk.page(5).unwrap().is_left_out);
    // Nothing to cut there, and it is said why.
    let said = bench.desk.toggle_cut(5);
    assert_eq!(said, words(&[page("6"), text("app.pages.left-out", &[])]));
    assert_eq!(typed(&bench, "ranges"), "1-3");

    bench.desk.set_option("mode", "every");
    bench.desk.type_option("every", "4");
    assert_eq!(cuts(&bench), [5]);
    let fifth = bench.desk.page(4).unwrap().cut.unwrap();
    assert!(!fifth.can_change, "there is nothing to choose");
    assert_eq!(bench.desk.toggle_cut(4), None);
    assert_eq!(bench.desk.pages_to_select().len(), 6);
}

#[test]
fn more_than_one_file_is_shown_on_the_desk() {
    let mut bench = open(ToolId::Rotate, &[("a.pdf", 3)]);
    assert!(bench.desk.shows_pages());
    bench.add(&["b.pdf"]);
    assert!(!bench.desk.shows_pages());
    assert!(bench.desk.page_tiles().is_empty());
}
