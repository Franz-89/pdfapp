//! Tools and files.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use pdfapp_core::{ErrorCode, ToolId, tools};
use pdfapp_desk::{AdviceKind, Changes, FileState, Stage, counted};

use crate::bench::*;
use crate::editor::image;

const EN: pdfapp_core::Lang = pdfapp_core::Lang::En;

#[test]
fn only_the_tools_that_take_every_file_are_offered() {
    let mut bench = Bench::new();
    assert_eq!(bench.offered().len(), tools().len());
    bench.add(&["a.pdf"]);
    assert!(!bench.offered().contains(&ToolId::ImagesToPdf));
    assert!(bench.offered().contains(&ToolId::Rotate));
    bench.add(&["b.JPG"]);
    assert_eq!(bench.offered(), [ToolId::Merge]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    assert_eq!(bench.offered(), [ToolId::Merge, ToolId::ImagesToPdf]);
}

#[test]
fn files_of_another_kind_are_left_out_and_told() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "notes.txt", "b.png"]);
    assert_eq!(bench.names(), ["a.pdf", "b.png"]);
    assert_eq!(bench.skipped(), [counted(EN, "app.skipped", 1)]);

    // Choosing a tool that takes only some of them.
    bench.choose(ToolId::Rotate);
    assert_eq!(bench.names(), ["a.pdf"]);
    bench.add(&["c.png"]);
    assert_eq!(bench.names(), ["a.pdf"]);
    assert_eq!(bench.skipped().len(), 3);
}

#[test]
fn the_same_file_twice_only_when_putting_files_together() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "a.pdf"]);
    bench.add(&["a.pdf"]);
    // The same, written in another way.
    bench.desk.add(vec!["/files/./a.pdf".into()], None);
    bench.settle();
    assert_eq!(bench.names().len(), 1);
    bench.choose(ToolId::Merge);
    bench.add(&["a.pdf"]);
    assert_eq!(bench.names().len(), 2);
}

#[test]
fn a_folder_gives_its_files_in_order() {
    let mut bench = Bench::new();
    let folder = bench.folder.path().join("dropped");
    fs::create_dir_all(folder.join("inner")).unwrap();
    for name in [
        "page 10.pdf",
        "page 2.pdf",
        ".hidden.pdf",
        "readme.txt",
        "inner/z.png",
    ] {
        fs::write(folder.join(name), "").unwrap();
    }
    bench.desk.add(vec![at("first.pdf"), folder], None);
    // What comes after waits for its turn.
    bench.desk.add(vec![at("last.pdf")], None);
    bench.settle();
    assert_eq!(
        bench.names(),
        [
            "first.pdf",
            "z.png",
            "page 2.pdf",
            "page 10.pdf",
            "last.pdf"
        ]
    );
    assert_eq!(bench.skipped().len(), 1);
}

#[cfg(unix)]
#[test]
fn a_folder_linked_inside_another_is_left_out_and_told() {
    let service = || FakeService::with(&[("a.pdf", document(2))]);
    let mut bench = Bench::with(service());
    let folder = bench.folder.path().join("dropped");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a.pdf"), "").unwrap();
    // It leads back here: following it, the same files would come in again and again.
    std::os::unix::fs::symlink(&folder, folder.join("again")).unwrap();
    let told = text("app.skipped.one", &["1"]);

    // Putting files together takes the same file more than once.
    bench.choose(ToolId::Merge);
    bench.desk.add(vec![folder.clone()], None);
    bench.settle();
    assert_eq!(bench.names(), ["a.pdf"]);
    assert_eq!(bench.skipped(), std::slice::from_ref(&told));

    // For an app that has looked inside by itself, and among the pages.
    let found = vec![folder.join("a.pdf"), folder.join("again")];
    let mut bench = Bench::with(service());
    bench.desk.add_files(found.clone(), None);
    bench.settle();
    assert_eq!(bench.names(), ["a.pdf"]);
    bench.choose(ToolId::Organize);
    bench.desk.add_files(found, None);
    bench.settle();
    assert_eq!(bench.order(), "a1 a2 b1 b2");
    assert_eq!(bench.skipped(), [told.clone(), told]);
}

#[test]
fn files_that_take_long_to_appear_are_told_and_can_be_given_up() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &[]);
    bench.desk.add(vec![at("a.pdf")], None);
    bench.desk.add(vec![at("b.pdf")], None);
    assert!(bench.desk.is_adding() && !bench.desk.can_run());
    assert_eq!(bench.desk.what_is_missing(), None, "not for a moment");
    assert!(!bench.desk.is_adding_slow());
    bench.background.advance(Duration::from_millis(500));
    bench.desk.pump();
    assert_eq!(bench.desk.needs(), Some(text("app.adding", &[])));
    assert!(bench.desk.is_adding_slow());

    bench.desk.stop_adding();
    assert!(!bench.desk.is_adding());
    let empty = Some(text("app.needs.files", &[]));
    assert_eq!(bench.desk.needs(), empty);
    // What comes late is not added, not even in the place of what was given after.
    bench.desk.add(vec![at("c.pdf")], None);
    bench.settle();
    assert_eq!(bench.names(), ["c.pdf"]);
}

#[test]
fn files_go_where_they_are_dropped_even_if_the_others_move() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Merge, &["a.pdf", "b.pdf"]);
    bench.desk.add(vec![at("new.pdf")], Some(1));
    // Meanwhile `b`, which was to follow, becomes the first.
    bench.desk.move_to(&[bench.id("b.pdf")].into(), 0);
    bench.settle();
    assert_eq!(bench.names(), ["new.pdf", "b.pdf", "a.pdf"]);
}

#[test]
fn files_change_place() {
    let mut bench = Bench::on(
        FakeService::default(),
        ToolId::Merge,
        &["a.pdf", "b.pdf", "c.pdf", "d.pdf"],
    );
    let go = |bench: &mut Bench, which: &[&str], position| {
        let ids = which.iter().map(|name| bench.id(name)).collect();
        bench.desk.move_to(&ids, position);
    };
    go(&mut bench, &["a.pdf"], 2);
    assert_eq!(bench.names(), ["b.pdf", "a.pdf", "c.pdf", "d.pdf"]);
    go(&mut bench, &["b.pdf", "d.pdf"], 3);
    assert_eq!(bench.names(), ["a.pdf", "c.pdf", "b.pdf", "d.pdf"]);
    go(&mut bench, &["d.pdf"], 0);
    assert_eq!(bench.names(), ["d.pdf", "a.pdf", "c.pdf", "b.pdf"]);
    bench.desk.take_changes();
    go(&mut bench, &["d.pdf"], 1);
    // Dropping a file where it was changes nothing.
    assert_eq!(bench.desk.take_changes(), Changes::NONE);

    let said = bench.desk.shift(&[bench.id("d.pdf")].into(), true);
    assert_eq!(said, Some(text("app.announce.position", &["2", "4"])));
    assert_eq!(bench.names(), ["a.pdf", "d.pdf", "c.pdf", "b.pdf"]);
    let view = bench.desk.file(bench.id("d.pdf")).unwrap();
    assert_eq!(view.number, Some(2));
    assert!(view.label.starts_with("2. d.pdf, 1 page"), "{}", view.label);
}

#[test]
fn removing_goes_on_from_the_next_one() {
    let mut bench = Bench::new();
    bench.add(&["a.pdf", "b.pdf", "c.pdf"]);
    bench.desk.remove(&[bench.id("b.pdf")].into());
    assert_eq!(bench.desk.files_to_select(), [bench.id("c.pdf")]);
    bench.desk.remove(&[bench.id("c.pdf")].into());
    assert_eq!(bench.desk.files_to_select(), [bench.id("a.pdf")]);
    bench.desk.remove(&[bench.id("a.pdf")].into());
    assert!(bench.desk.files_to_select().is_empty());
}

#[test]
fn searching_with_a_tool_chosen_looks_for_another() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    bench.desk.search_for("merge");
    assert_eq!(bench.desk.stage(), Stage::Tools);
    assert_eq!(bench.offered(), [ToolId::Merge]);
    assert_eq!(bench.names(), ["a.pdf"]);
    bench.choose(ToolId::Merge);
    assert_eq!(bench.desk.search(), "");
}

#[test]
fn a_file_dragged_over_the_window_is_judged_without_the_disk() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    assert!(bench.desk.could_drop(&[at("x.txt"), at("b.pdf")]));
    assert!(bench.desk.could_drop(&[at("a folder")]));
    // A folder can have a dot in its name.
    assert!(bench.desk.could_drop(&[at("Rossi S.r.l")]));
    assert!(bench.desk.could_drop(&[at("Invoices 2026.12")]));
    assert!(!bench.desk.could_drop(&[at("x.txt"), at("c.png")]));
    bench.start();
    assert!(!bench.desk.could_drop(&[at("b.pdf")]));
}

#[test]
fn on_the_document_being_edited_go_images() {
    let bench = Bench::on(FakeService::default(), ToolId::Edit, &["a.pdf"]);
    assert!(bench.desk.could_drop(&[at("a.png")]));
    for other in ["b.pdf", "notes.exe", "a folder"] {
        assert!(!bench.desk.could_drop(&[at(other)]), "{other}");
        assert!(bench.desk.could_drop(&[at(other), at("a.png")]), "{other}");
    }
    let kinds = bench.desk.accepted_kinds();
    assert!(kinds.images && !kinds.pdf);
}

/// What is dropped, one thing at a time or two, does something only if the app was told that it
/// could: at every moment, for every kind of thing.
#[test]
fn what_can_be_dropped_is_what_is_added() {
    type Moment = fn() -> Bench;
    fn on(tool: ToolId, files: &[&str]) -> Bench {
        let service = FakeService::with(&[("a.pdf", document(2))]).lock(&[("locked.pdf", "x")]);
        Bench::on(service, tool, files)
    }
    fn after(mut bench: Bench) -> Bench {
        bench.start();
        bench.done("a.pdf", &["made.pdf"]);
        bench.finish(false);
        assert_eq!(bench.desk.stage(), Stage::Results);
        bench
    }
    fn edited() -> Bench {
        let mut bench = on(ToolId::Edit, &["a.pdf"]);
        bench.rectangle((100.0, 100.0), (200.0, 150.0));
        bench
    }
    let moments: [(&str, Moment); 12] = [
        ("nothing", Bench::new),
        ("some files", || {
            let mut bench = Bench::new();
            bench.add(&["a.pdf"]);
            bench
        }),
        ("rotate", || on(ToolId::Rotate, &["a.pdf"])),
        ("images", || on(ToolId::ImagesToPdf, &["a.jpg"])),
        ("pages", || on(ToolId::Organize, &["a.pdf"])),
        ("edit without a document", || on(ToolId::Edit, &[])),
        ("edit", || on(ToolId::Edit, &["a.pdf"])),
        ("edit a locked one", || on(ToolId::Edit, &["locked.pdf"])),
        ("running", || {
            let mut bench = on(ToolId::Rotate, &["a.pdf"]);
            bench.start();
            bench
        }),
        ("results", || after(on(ToolId::Rotate, &["a.pdf"]))),
        ("edited, running", || {
            let mut bench = edited();
            bench.start();
            bench
        }),
        ("edited, results", || after(edited())),
    ];
    // How much there is, wherever it goes.
    let all = |bench: &Bench| {
        let objects = bench.desk.editor().map(|editor| editor.objects().len());
        let pages = bench.desk.page_editor().is_some().then(|| bench.order());
        (bench.names(), objects, pages)
    };
    for (moment, make) in moments {
        for things in [
            &["new.png"][..],
            &["new.pdf"],
            &["notes.exe"],
            &["new.png", "new.pdf"],
            &["notes.exe", "new.pdf"],
            &["notes.exe", "new.png"],
        ] {
            let mut bench = make();
            let before = all(&bench);
            let paths: Vec<PathBuf> = things.iter().map(|name| image(&bench, name)).collect();
            let could = bench.desk.could_drop(&paths);
            bench.desk.add(paths, None);
            bench.settle();
            assert_eq!(could, all(&bench) != before, "{moment}: {things:?}");
        }
    }
}

// ----------------------------------------------------------------------------- before starting

#[test]
fn what_is_missing_is_told() {
    let mut bench = Bench::new();
    bench.choose(ToolId::Merge);
    let missing = |bench: &Bench| bench.desk.what_is_missing();
    assert_eq!(missing(&bench), Some(text("app.needs.files", &[])));
    bench.add(&["a.pdf"]);
    assert_eq!(missing(&bench), Some(text("error.too-few-files", &["2"])));
    assert!(!bench.desk.can_run());
    bench.desk.add(vec![at("b.pdf")], None);
    bench.background.run_all();
    bench.desk.pump();
    assert!(!bench.desk.can_run(), "the second is still being opened");
    bench.settle();
    assert_eq!(missing(&bench), None);
    assert!(bench.desk.can_run());
}

#[test]
fn an_option_still_empty_is_told_by_its_name() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Extract, &["a.pdf"]);
    let pages = Some(text("app.needs.option", &["Pages"]));
    assert_eq!(bench.desk.needs(), pages);
    // What is wrong is told beside the field, and not twice.
    bench.desk.type_option("pages", "9-");
    assert!(bench.desk.options()[0].problem.is_some());
    assert_eq!((bench.desk.needs(), bench.desk.can_run()), (None, false));
    bench.desk.type_option("pages", " ");
    assert_eq!(bench.desk.needs(), pages);
    bench.desk.type_option("pages", "1");
    assert_eq!((bench.desk.needs(), bench.desk.can_run()), (None, true));

    bench.choose(ToolId::Protect);
    let password = Some(text("app.needs.option", &["New password"]));
    assert_eq!(bench.desk.needs(), password);
    // Only what is shown: with "every so many pages" there is no range.
    bench.choose(ToolId::Split);
    assert_eq!(bench.desk.needs(), pages);
    bench.desk.set_option("mode", "every");
    assert!(bench.desk.can_run());
    // First what the files lack.
    bench.desk.remove(&[bench.id("a.pdf")].into());
    bench.choose(ToolId::Protect);
    assert_eq!(bench.desk.needs(), Some(text("app.needs.files", &[])));
}

#[test]
fn what_is_useless_is_told_before_starting() {
    let missing = |tool, names: &[&str]| {
        let service = FakeService::with(&[("secret.pdf", encrypted())])
            .lock(&[("locked.pdf", "x")])
            .breaks(&["broken.pdf"]);
        let mut bench = Bench::on(service, tool, names);
        bench.desk.type_option("new-password", "new");
        let missing = bench.desk.what_is_missing();
        assert_eq!(bench.desk.can_run(), missing.is_none(), "{tool} {names:?}");
        missing
    };
    let not_protected = Some(error(ErrorCode::NotProtected));
    let protected = Some(error(ErrorCode::AlreadyProtected));
    assert_eq!(missing(ToolId::Unlock, &["plain.pdf"]), not_protected);
    assert_eq!(missing(ToolId::Unlock, &["secret.pdf"]), None);
    // The password will be asked for.
    assert_eq!(missing(ToolId::Unlock, &["locked.pdf"]), None);
    assert_eq!(missing(ToolId::Protect, &["secret.pdf"]), protected);
    assert_eq!(missing(ToolId::Protect, &["locked.pdf"]), protected);
    assert_eq!(missing(ToolId::Protect, &["plain.pdf"]), None);
    assert!(missing(ToolId::Rotate, &["broken.pdf"]).is_some());
    assert_eq!(missing(ToolId::Repair, &["broken.pdf"]), None);
    // One of them can be done.
    assert_eq!(missing(ToolId::Unlock, &["plain.pdf", "secret.pdf"]), None);
}

/// The sheet that says to open the file with Adobe Acrobat is not worth any work.
#[test]
fn a_form_that_only_adobe_shows_is_told_before_starting() {
    let only_adobe = error(ErrorCode::UnsupportedForm);
    let on = |tool, names: &[&str]| {
        let service = FakeService::with(&[("form.pdf", only_for_adobe())]);
        Bench::on(service, tool, names)
    };
    let all = pdfapp_core::all_tools();
    for spec in all.filter(|spec| spec.min_files < 2 && spec.accepts.pdf) {
        let tool = spec.id;
        let bench = on(tool, &["form.pdf"]);
        let is_refused = matches!(
            tool,
            ToolId::Edit | ToolId::Organize | ToolId::Split | ToolId::Extract
        );
        let is_told = bench.desk.what_is_missing().as_ref() == Some(&only_adobe);
        assert_eq!(is_told, is_refused, "{tool}");
        if is_refused {
            // In a note, for all to see, and only there.
            let notes = bench.desk.notes();
            assert_eq!(notes[0].message, only_adobe, "{tool}");
            assert_eq!((notes.len(), bench.desk.needs()), (1, None), "{tool}");
            assert!(!bench.desk.can_run());
        }
    }
    // In one document with others it is enough to stop the job.
    let bench = on(ToolId::Merge, &["a.pdf", "form.pdf"]);
    let named = format!("form.pdf: {only_adobe}");
    assert_eq!(bench.desk.what_is_missing(), Some(named));
    assert!(!bench.desk.can_run());
    // One by one the others can be done.
    let mut bench = on(ToolId::Extract, &["a.pdf", "form.pdf"]);
    bench.desk.type_option("pages", "1");
    assert_eq!(bench.desk.what_is_missing(), None);
}

#[test]
fn a_form_that_only_adobe_shows_is_not_opened_in_the_editor() {
    let service = FakeService::with(&[("form.pdf", only_for_adobe())]);
    let mut bench = Bench::on(service, ToolId::Edit, &["form.pdf"]);
    assert!(bench.desk.editor().is_none());
    // Another one in its place is.
    bench.desk.remove(&[bench.id("form.pdf")].into());
    bench.settle();
    bench.add(&["a.pdf"]);
    assert!(bench.desk.editor().is_some() && bench.desk.notes().is_empty());
}

#[test]
fn a_signed_file_is_told_before_touching_it() {
    let service = FakeService::with(&[("a.pdf", signed())]);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf", "b.pdf"]);
    assert_eq!(bench.advice(), [AdviceKind::Signed]);
    // Making images of a signed file does not touch the signature.
    bench.choose(ToolId::PdfToImages);
    assert_eq!(bench.advice(), []);
}

#[test]
fn a_damaged_file_is_told_except_to_repair_it() {
    let service = FakeService::with(&[("a.pdf", damaged())]);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf", "b.pdf"]);
    let messages: Vec<String> = bench.desk.notes().into_iter().map(|n| n.message).collect();
    assert_eq!(messages, [counted(EN, "app.advice.damaged", 1)]);
    bench.choose(ToolId::Repair);
    assert_eq!(bench.advice(), []);
}

#[test]
fn merging_a_protected_file_warns_until_there_is_a_new_password() {
    let service = FakeService::with(&[("a.pdf", encrypted())]);
    let mut bench = Bench::on(service, ToolId::Merge, &["a.pdf", "b.pdf"]);
    assert_eq!(bench.advice(), [AdviceKind::PasswordLost]);
    bench.desk.type_option("new-password", "new");
    assert_eq!(bench.advice(), []);
    // One file alone keeps its password.
    bench.choose(ToolId::Rotate);
    assert_eq!(bench.advice(), []);
}

#[test]
fn a_problem_already_in_a_note_is_not_told_twice() {
    let service = FakeService::default().breaks(&["a.pdf"]);
    let bench = Bench::on(service, ToolId::Rotate, &["a.pdf"]);
    assert_eq!(bench.advice(), [AdviceKind::Failed]);
    assert_eq!(bench.desk.notes()[0].message, error(ErrorCode::DamagedPdf));
    assert!(bench.desk.what_is_missing().is_some());
    assert_eq!(bench.desk.needs(), None);
}

#[test]
fn the_sheet_turns_only_if_the_first_page_does() {
    let service = FakeService::with(&[("a.pdf", document(5))]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf"]);
    let file = bench.id("a.pdf");
    let angle = |bench: &Bench| bench.desk.file(file).unwrap().angle;
    assert_eq!(angle(&bench), 0);
    bench.choose(ToolId::Rotate);
    assert_eq!(angle(&bench), 90);
    bench.desk.set_option("angle", "270");
    for (typed, expected) in [("2-", 0), ("1, 3", 270), ("1-9", 0), ("", 270)] {
        bench.desk.type_option("pages", typed);
        assert_eq!(angle(&bench), expected, "{typed}");
    }
}

#[test]
fn the_files_to_know_about_are_marked() {
    let both = pdfapp_core::DocInfo {
        damaged: true,
        ..signed()
    };
    let service = FakeService::with(&[("a.pdf", signed()), ("b.pdf", both)]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf", "b.pdf", "c.pdf"]);
    let shown = bench.desk.shown().iter();
    let marks: Vec<Option<String>> = shown.map(|&id| bench.desk.file(id).unwrap().mark).collect();
    let expected = [Some("Signed"), Some("Damaged · Signed"), None];
    assert_eq!(marks, expected.map(|mark| mark.map(str::to_owned)));
}

#[test]
fn rows_are_as_high_as_the_tallest_file() {
    let mut slides = document(1);
    slides.pages[0].height = 300.0;
    slides.pages[0].width = 600.0;
    let service = FakeService::with(&[("a.pdf", slides)]).lock(&[("c.pdf", "x")]);
    let mut bench = Bench::with(service);
    assert_eq!(bench.desk.tallest_file(), None);
    bench.add(&["a.pdf"]);
    assert_eq!(bench.desk.tallest_file(), Some(0.5));
    bench.add(&["b.pdf"]);
    assert!(bench.desk.tallest_file().unwrap() > 1.4);
    bench.add(&["c.pdf"]);
    assert_eq!(bench.desk.tallest_file(), None, "one is not known");
}

#[test]
fn the_title_says_what_is_on_the_desk() {
    let service = FakeService::with(&[("a.pdf", document(1200))]).lock(&[("l.pdf", "x")]);
    let mut bench = Bench::with(service);
    assert_eq!(bench.desk.title().1, None);
    bench.add(&["a.pdf", "b.png"]);
    let expected = ("2 files".to_owned(), Some("1,201 pages".to_owned()));
    assert_eq!(bench.desk.title(), expected);
    bench.add(&["l.pdf"]);
    assert_eq!(bench.desk.title().1, None, "the sum would be wrong");
}

#[test]
fn a_mistake_of_ours_does_not_leave_a_file_waiting() {
    let mut bench = Bench::new();
    bench.add(&["panic.pdf"]);
    assert_eq!(bench.states(), [FileState::Failed]);
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_unicode_is_kept_exactly() {
    use std::os::unix::ffi::OsStringExt;
    let name = std::ffi::OsString::from_vec(b"/files/caf\xe9.pdf".to_vec());
    let path = PathBuf::from(name);
    let mut bench = Bench::new();
    bench.desk.add(vec![path.clone()], None);
    bench.settle();
    assert_eq!(bench.names(), ["caf\u{fffd}.pdf"], "only to be shown");
    let file = bench.desk.file(bench.desk.shown()[0]).unwrap();
    assert_eq!((file.path, file.state), (path.clone(), FileState::Ready));
    bench.choose(ToolId::Rotate);
    bench.start();
    assert_eq!(
        bench.service.says().job.as_ref().unwrap().inputs[0].path,
        path
    );

    // The one that failed is found among the files, and stays on the desk.
    let mut outcome = outcome(&path, &[]);
    outcome.error = Some(pdfapp_core::PdfError::new(ErrorCode::DamagedPdf, ""));
    bench.tell(pdfapp_core::JobEvent::File(outcome));
    bench.finish(false);
    let file = bench.desk.file(bench.desk.shown()[0]).unwrap();
    assert_eq!(file.caption, error(ErrorCode::DamagedPdf));
}

#[cfg(not(unix))]
#[test]
fn long_and_network_paths_are_kept_exactly() {
    for path in [
        PathBuf::from(r"\\server\share\a.pdf"),
        PathBuf::from(format!(r"C:\{}\a.pdf", "long folder ".repeat(30).trim())),
        PathBuf::from(r"\\?\C:\files\a.pdf"),
    ] {
        let mut bench = Bench::new();
        bench.desk.add(vec![path.clone()], None);
        bench.settle();
        let file = bench.desk.file(bench.desk.shown()[0]).unwrap();
        assert_eq!(file.path, path);
    }
}

#[test]
fn a_tool_that_takes_none_of_the_files_changes_nothing() {
    let service = FakeService::with(&[("a.pdf", document(3)), ("b.pdf", document(1))]);
    let mut bench = Bench::on(service, ToolId::Merge, &["a.pdf", "b.pdf"]);
    bench.desk.move_to(&[bench.id("b.pdf")].into(), 0);
    bench.choose(ToolId::ImagesToPdf);
    assert_eq!(bench.names(), ["b.pdf", "a.pdf"]);
    assert_eq!(bench.desk.tool().unwrap().id, ToolId::Merge);
    assert_eq!(bench.desk.stage(), Stage::Options);
    let name = text("tool.images-to-pdf.name", &[]);
    assert_eq!(bench.skipped(), [text("app.choose.none", &[&name])]);
    bench.desk.undo();
    assert_eq!(bench.names(), ["a.pdf", "b.pdf"]);

    // Some of them are enough, as none at all.
    bench.desk.go_back();
    bench.add(&["photo.png"]);
    bench.choose(ToolId::ImagesToPdf);
    assert_eq!(bench.names(), ["photo.png"]);
    bench.desk.remove(&[bench.id("photo.png")].into());
    bench.choose(ToolId::Split);
    assert_eq!(bench.desk.tool().unwrap().id, ToolId::Split);
}

#[test]
fn choosing_the_tool_already_open_keeps_its_options() {
    let service = FakeService::with(&[("a.pdf", document(3))]);
    let mut bench = Bench::on(service, ToolId::Split, &["a.pdf"]);
    bench.desk.type_option("ranges", "1-2, 3");
    bench.desk.take_changes();
    bench.choose(ToolId::Split);
    assert_eq!(bench.desk.take_changes(), Changes::NONE);
    assert_eq!(bench.desk.options()[1].value, "1-2, 3".into());
}
