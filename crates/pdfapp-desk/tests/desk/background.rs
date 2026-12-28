//! What happens away from the thread of the interface, and how it is told.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{Lang, ToolId};
use pdfapp_desk::{Changes, Desk, FileState, Preferences, PreviewRequest, Stage};

use crate::bench::*;

#[test]
fn hundreds_of_files_at_once_wake_the_app_a_few_times() {
    let mut bench = Bench::new();
    bench.settle();
    bench.desk.take_changes();
    let paths = (0..500).map(|n| at(&format!("{n}.pdf"))).collect();
    bench.desk.add(paths, None);
    let mut wakes = 0;
    while bench.states().is_empty() || bench.states().contains(&FileState::Checking) {
        bench.background.run_all();
        bench.background.advance(Duration::from_millis(30));
        wakes += bench.wakes.swap(0, Ordering::SeqCst);
        bench.desk.pump();
    }
    // One for the files, and one for what is known of all of them.
    assert_eq!(wakes, 2);
    let changes = bench.desk.take_changes();
    assert!(changes.contains(Changes::FILES | Changes::DETAILS));
}

/// The same with real threads, and an app that comes every time it is woken.
#[test]
fn many_files_are_quick_and_do_not_keep_the_window_busy() {
    let folder = tempfile::tempdir().unwrap();
    let preferences = Preferences::load(folder.path().join("settings.json"));
    let service = Arc::new(FakeService::default());
    let (sender, woken) = mpsc::channel();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let wake = move || {
        count.fetch_add(1, Ordering::SeqCst);
        let _ = sender.send(());
    };
    let mut desk = Desk::new(service.clone(), preferences, Lang::En, Arc::new(wake));
    let wait = |desk: &mut Desk, is_done: &dyn Fn(&Desk) -> bool| {
        while !is_done(desk) {
            woken.recv_timeout(Duration::from_secs(60)).unwrap();
            desk.pump();
        }
    };
    let is_known = |desk: &Desk| {
        let mut shown = desk.shown().iter();
        !desk.shown().is_empty()
            && shown.all(|&id| desk.file(id).unwrap().state != FileState::Checking)
    };

    const COUNT: usize = 1000;
    let start = Instant::now();
    desk.choose(ToolId::Rotate);
    let paths: Vec<_> = (0..COUNT).map(|n| at(&format!("{n}.pdf"))).collect();
    desk.add(paths.clone(), None);
    wait(&mut desk, &is_known);
    assert!(desk.can_run());
    desk.start();
    let mut on_event = None;
    while on_event.is_none() {
        on_event = service.says().on_event.clone();
        std::thread::yield_now();
    }
    let on_event = on_event.unwrap();
    for (n, path) in paths.iter().enumerate() {
        let made = format!("{n}-rotated.pdf");
        on_event(pdfapp_core::JobEvent::File(outcome(path, &[&made])));
    }
    on_event(pdfapp_core::JobEvent::Finished { cancelled: false });
    wait(&mut desk, &|desk| desk.stage() == Stage::Results);
    wait(&mut desk, &is_known);
    desk.continue_with_results();
    for word in ["r", "ro", "rot"] {
        desk.search_for(word);
    }
    assert_eq!(desk.shown().len(), COUNT);
    let time = start.elapsed();
    // Far more than it takes, so that a busy computer does not fail.
    assert!(time < Duration::from_secs(20), "{time:?}");
    // What may come by the thousand comes at most every 30 ms, besides single answers.
    let most = 20 + time.as_millis() / 30;
    let wakes = wakes.load(Ordering::SeqCst) as u128;
    assert!(wakes <= most, "{wakes} in {time:?}");
}

#[test]
fn answers_about_a_file_that_has_gone_are_ignored() {
    let mut bench = Bench::on(FakeService::default(), ToolId::Rotate, &["a.pdf"]);
    let request = PreviewRequest {
        file: bench.id("a.pdf"),
        page: 0,
        pixels: 256,
    };
    bench.desk.want_previews(&[request]);
    bench.background.run_all();
    // The picture is on its way, and the desk starts over with another file.
    bench.desk.start();
    bench.settle();
    bench.done("a.pdf", &["a-rotated.pdf"]);
    bench.finish(false);
    bench.add(&["b.pdf"]);
    assert_eq!(bench.desk.file(request.file), None);
    assert!(bench.desk.preview(request).is_none());
}

#[test]
fn pictures_come_in_the_order_wanted_and_only_of_files_that_open() {
    let service = FakeService::with(&[("a.pdf", document(9))]).lock(&[("b.pdf", "x")]);
    let mut bench = Bench::with(service);
    bench.add(&["a.pdf", "b.pdf"]);
    let of = |name, page| PreviewRequest {
        file: bench.id(name),
        page,
        pixels: 256,
    };
    let (locked, wanted) = (
        of("b.pdf", 0),
        [5, 6, 2, 0, 1].map(|page| of("a.pdf", page)),
    );
    let mut all = vec![locked];
    all.extend(wanted);
    bench.desk.take_changes();
    bench.desk.want_previews(&all);
    bench.settle();
    let drawn = |bench: &Bench| {
        let says = bench.service.says();
        says.drawn.iter().map(|(_, page)| *page).collect::<Vec<_>>()
    };
    assert_eq!(drawn(&bench), [5, 6, 2, 0, 1]);
    assert_eq!(bench.desk.take_changes(), Changes::PREVIEWS);
    assert_eq!(bench.desk.take_drawn(), wanted);

    // As soon as it opens, without asking again. When it is locked again its picture goes.
    bench.unlock("b.pdf", "x");
    assert!(bench.desk.preview(locked).is_some());
    bench.desk.remove(&[locked.file].into());
    bench.desk.undo();
    assert!(bench.desk.preview(locked).is_none());
}

#[test]
fn thousands_of_pages_change_quickly() {
    let service = FakeService::with(&[("a.pdf", document(5000))]);
    let mut bench = Bench::on(service, ToolId::Organize, &["a.pdf"]);
    let start = Instant::now();
    for step in 0..100 {
        let page = bench.desk.page_tiles()[4000].id;
        bench
            .desk
            .edit_pages(|editor| editor.move_to(&[page].into(), step));
        assert!(bench.desk.can_run());
        for place in 0..100 {
            assert!(bench.desk.page(place).is_some());
        }
    }
    let each = start.elapsed() / 100;
    assert!(each < Duration::from_millis(200), "{each:?}");
}

#[test]
fn a_picture_that_cannot_be_drawn_is_not_waited_for() {
    let mut bench = Bench::new();
    bench.add(&["blank.pdf"]);
    let request = PreviewRequest {
        file: bench.id("blank.pdf"),
        page: 0,
        pixels: 256,
    };
    bench.desk.want_previews(&[request]);
    assert!(!bench.desk.has_preview_failed(request), "it is on its way");
    bench.desk.take_changes();
    bench.settle();
    assert_eq!(bench.desk.take_changes(), Changes::PREVIEWS);
    assert_eq!(bench.desk.take_failed_previews(), [request]);
    assert!(bench.desk.take_drawn().is_empty());
    assert!(bench.desk.has_preview_failed(request));

    // In the grid it is said.
    bench.choose(ToolId::Organize);
    let page = bench.desk.page(0).unwrap();
    assert!(page.has_no_preview);
    let words = [("app.pages.label", "1"), ("app.pages.no-preview", "")];
    let words = words.map(|(key, value)| text(key, &[value]));
    assert_eq!(page.label, words.join(", "));
}

/// An app that takes things in as soon as it is woken must not do it inside a command.
#[test]
fn a_command_never_wakes_the_app_on_its_own_thread() {
    let folder = tempfile::tempdir().unwrap();
    let preferences = Preferences::load(folder.path().join("settings.json"));
    let (sender, woken) = mpsc::channel();
    let wake = Arc::new(move || {
        let _ = sender.send(std::thread::current().id());
    });
    let service = Arc::new(FakeService::default());
    let mut desks = [0, 1].map(|_| {
        let (service, wake) = (service.clone(), wake.clone());
        Desk::new(service, preferences.clone(), Lang::En, wake)
    });
    desks[0].set_destination(Some(folder.path().to_owned()));
    let limit = Duration::from_secs(20);
    let from = [0, 1].map(|_| woken.recv_timeout(limit).unwrap());
    assert!(!from.contains(&std::thread::current().id()));
    desks[1].pump();
    assert!(desks[1].take_changes().contains(Changes::DESTINATION));
}
