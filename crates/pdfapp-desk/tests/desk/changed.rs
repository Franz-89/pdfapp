//! Files that another program changes while they are on the desk.

use std::fs;

use pdfapp_core::{ErrorCode, ToolId};
use pdfapp_desk::{AdviceKind, FileState, PageCommand, PreviewRequest, Stage, counted};

use crate::bench::*;

/// What is known of a file is of when it was opened: it must not close the door for ever.
#[test]
fn a_file_that_changes_is_looked_at_again() {
    for way in ["back in the app", "another tool", "dropped again"] {
        let mut bench = Bench::with(FakeService::default().breaks(&["a.pdf"]));
        let path = bench.folder.path().join("a.pdf");
        fs::write(&path, "half").unwrap();
        let again = |bench: &mut Bench| {
            match way {
                "back in the app" => bench.desk.look_again(),
                "another tool" => {
                    let current = bench.desk.tool().unwrap().id;
                    bench.choose(ToolId::Rotate);
                    bench.desk.choose(current);
                }
                _ => bench.desk.add(vec![path.clone()], None),
            }
            bench.settle();
        };
        bench.desk.add(vec![path.clone()], None);
        bench.settle();
        bench.choose(ToolId::Unlock);
        let missing = |bench: &Bench| bench.desk.what_is_missing();
        assert_eq!(missing(&bench), Some(error(ErrorCode::DamagedPdf)), "{way}");

        // The download ends: it can be read, and has no password.
        fs::write(&path, "the whole of it").unwrap();
        bench.service.says().broken.clear();
        again(&mut bench);
        let not_protected = Some(error(ErrorCode::NotProtected));
        assert_eq!(missing(&bench), not_protected, "{way}");
        assert_eq!(bench.failure(), None, "nothing had been seen of it");

        // Another program protects it.
        fs::write(&path, "the whole of it, encrypted").unwrap();
        let now = ("a.pdf".to_owned(), encrypted());
        bench.service.says().documents.extend([now]);
        again(&mut bench);
        assert_eq!(missing(&bench), None, "{way}");
        assert!(bench.desk.can_run(), "{way}");
        assert_eq!(bench.names().len(), 1, "{way}");

        // Nothing has changed: it is not opened once more.
        let inspected = bench.service.says().inspected;
        again(&mut bench);
        assert_eq!(bench.service.says().inspected, inspected, "{way}");
    }
}

/// The files change while the tools are on screen, where there is no place to say it.
/// The ids of the pages start again: a page selected before must not select another one, which
/// Delete would take away.
#[test]
fn a_document_made_again_has_no_page_selected() {
    for way in ["changed on the disk", "another file"] {
        let service = FakeService::with(&[("a.pdf", document(5)), ("b.pdf", document(5))]);
        let mut bench = Bench::with(service);
        let path = bench.add_real("a.pdf", "before");
        bench.choose(ToolId::Organize);
        let before = bench.desk.page_set().unwrap();
        let some = bench.desk.page_tiles()[2].id;
        bench.desk.select_pages([some].into());
        bench.desk.do_with_pages(PageCommand::Later, &[some].into());
        assert_eq!(bench.desk.pages_to_select(), [some].into());
        if way == "another file" {
            bench.desk.remove(&[bench.id("a.pdf")].into());
            bench.add(&["b.pdf"]);
        } else {
            fs::write(&path, "after, fewer pages").unwrap();
            let now = ("a.pdf".to_owned(), document(4));
            bench.service.says().documents.extend([now]);
            bench.desk.look_again();
            bench.settle();
        }
        assert!(bench.desk.shows_pages(), "{way}");
        assert_ne!(bench.desk.page_set(), Some(before), "{way}");
        assert!(bench.desk.pages_to_select().is_empty(), "{way}");
    }
}

#[test]
fn a_change_is_told_when_a_tool_is_chosen_and_only_once() {
    let one = text("app.changed.one", &["a.pdf"]);
    let pages = format!("{one} {}", text("app.changed.pages", &[]));
    for (count, expected) in [(3, &one), (5, &pages)] {
        let service = FakeService::with(&[("a.pdf", document(3))]);
        let mut bench = Bench::with(service);
        let path = bench.folder.path().join("a.pdf");
        fs::write(&path, "before").unwrap();
        bench.desk.add(vec![path.clone()], None);
        bench.settle();
        bench.choose(ToolId::Organize);
        bench.desk.edit_pages(|editor| {
            let last = editor.pages()[2].id;
            editor.move_to(&[last].into(), 0);
        });
        bench.desk.go_back();

        fs::write(&path, format!("after, {count} pages")).unwrap();
        let now = ("a.pdf".to_owned(), document(count));
        bench.service.says().documents.extend([now]);
        bench.desk.look_again();
        bench.settle();
        // Neither coming back again nor another file makes it forget.
        bench.desk.look_again();
        bench.settle();
        bench.add(&["b.pdf"]);
        bench.desk.remove(&[bench.id("b.pdf")].into());
        bench.choose(ToolId::Organize);
        assert_eq!(bench.failure().as_ref(), Some(expected));
        let editor = bench.desk.page_editor().unwrap();
        assert_eq!(editor.is_changed(), count == 3);

        // It has been read already.
        bench.choose(ToolId::Rotate);
        assert_eq!(bench.failure(), None);
        bench.desk.go_back();
        bench.choose(ToolId::Organize);
        assert_eq!(bench.failure(), None);

        // Of a file that is no longer here there is nothing to say.
        bench.desk.go_back();
        fs::write(&path, "once more").unwrap();
        bench.desk.look_again();
        bench.settle();
        bench.add(&["c.pdf"]);
        bench.desk.remove(&[bench.id("a.pdf")].into());
        bench.choose(ToolId::Rotate);
        assert_eq!(bench.failure(), None);
    }
}

/// The worker may have crashed or taken too long: the same file can open the next time.
#[test]
fn a_file_that_failed_can_be_tried_again() {
    let service = FakeService::default().breaks(&["a.pdf", "b.pdf"]);
    let mut bench = Bench::on(service, ToolId::Rotate, &["a.pdf"]);
    assert_eq!(bench.advice(), [AdviceKind::Failed]);
    bench.desk.retry();
    bench.settle();
    assert!(!bench.desk.can_run());
    bench.service.says().broken.remove("a.pdf");
    bench.desk.retry_file(bench.id("a.pdf"));
    bench.settle();
    assert!(bench.desk.can_run());
    assert_eq!(bench.advice(), []);

    bench.add(&["b.pdf"]);
    let expected = counted(pdfapp_core::Lang::En, "app.advice.failed", 1);
    assert_eq!(bench.desk.notes()[0].message, expected);
    bench.service.says().broken.clear();
    // Dropping it again is trying again.
    bench.add(&["b.pdf"]);
    assert_eq!(bench.states(), [FileState::Ready; 2]);
}

#[test]
fn a_file_replaced_before_the_start_is_not_used_unseen() {
    let service = FakeService::with(&[("a.pdf", document(4))]);
    let mut bench = Bench::with(service);
    let path = bench.folder.path().join("a.pdf");
    fs::write(&path, "before").unwrap();
    bench.desk.add(vec![path.clone()], None);
    bench.settle();
    bench.choose(ToolId::Rotate);
    let picture = PreviewRequest {
        file: bench.id("a.pdf"),
        page: 0,
        pixels: 256,
    };
    bench.desk.want_previews(&[picture]);
    bench.settle();
    assert!(bench.desk.preview(picture).is_some());

    fs::write(&path, "another document").unwrap();
    bench.desk.start();
    assert_eq!(bench.desk.stage(), Stage::Running);
    while bench.desk.stage() == Stage::Running {
        assert!(bench.background.run_next());
        bench.desk.pump();
    }
    assert!(bench.service.says().job.is_none());
    assert!(!bench.desk.can_run(), "it is being opened again");
    bench.settle();
    let told = text("app.changed.one", &["a.pdf"]);
    assert_eq!(bench.failure(), Some(told));
    // The picture of before is gone, and the new one drawn without asking again.
    assert_eq!(bench.service.says().drawn.len(), 2);
    assert!(bench.desk.preview(picture).is_some());

    // Having seen it, starting again uses what is there now.
    bench.start();
    assert_eq!(bench.desk.stage(), Stage::Running);
    assert!(bench.service.says().job.is_some());
}

#[test]
fn a_file_that_leaves_while_it_is_opened_again_stops_nothing() {
    for way in ["for good", "with undo"] {
        let mut bench = Bench::new();
        let path = bench.add_real("a.pdf", "a");
        bench.add_real("i.png", "i");
        fs::write(path, "a, changed").unwrap();
        bench.desk.look_again();
        assert!(bench.background.run_next(), "the look");
        bench.desk.pump();
        // It is being opened again, and its disk may never answer.
        if way == "with undo" {
            bench.desk.remove(&[bench.id("a.pdf")].into());
        }
        bench.desk.choose(ToolId::ImagesToPdf);
        assert!(bench.desk.can_run(), "{way}");
        bench.settle();
        assert!(bench.desk.can_run(), "{way}");
        assert_eq!(bench.failure(), None);
    }
}

/// The folders are looked at one by one, and the person is told once.
#[test]
fn files_of_several_folders_change_together() {
    let names = ["x/a.pdf", "y/b.pdf", "z/c.pdf"];
    let mut bench = Bench::new();
    let paths = names.map(|name| bench.add_real(name, "before"));
    bench.choose(ToolId::Rotate);
    for path in &paths {
        fs::write(path, "after it").unwrap();
    }
    // Coming back twice is one look for each folder.
    bench.desk.look_again();
    bench.desk.look_again();
    let mut looks = 0;
    while bench.background.run_next() {
        looks += 1;
    }
    assert_eq!(looks, 3);
    let inspected = bench.service.says().inspected;
    bench.settle();
    assert_eq!(bench.service.says().inspected, inspected + 3);
    let told = text("app.changed.many", &["3"]);
    assert_eq!(bench.failure(), Some(told));
    assert!(bench.desk.can_run());
}

#[test]
fn a_picture_of_before_that_comes_late_is_not_given() {
    let mut bench = Bench::new();
    let path = bench.add_real("a.pdf", "before");
    let picture = PreviewRequest {
        file: bench.id("a.pdf"),
        page: 0,
        pixels: 256,
    };
    fs::write(path, "after it").unwrap();
    bench.desk.look_again();
    for _ in 0..2 {
        // The look, and then letting the old one go.
        assert!(bench.background.run_next());
        bench.desk.pump();
    }
    bench.background.run_all();
    // It has been opened again, but the desk does not know it yet when the picture is asked for.
    bench.desk.want_previews(&[picture]);
    bench.settle();
    assert_eq!(bench.service.says().drawn.len(), 2);
    assert_eq!(bench.desk.take_drawn(), [picture], "only the new one");
    assert!(bench.desk.preview(picture).is_some());
}
