//! The engine with a worker that misbehaves on purpose (`examples/fake_worker.rs`).

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use pdfapp_core::{
    Area, Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobHandle, JobSpec,
    Lang, Layer, Notice, Options, Query, Sandbox, Secret, Stamp, ToolId,
};
use tempfile::TempDir;

/// `cargo test` and `cargo nextest run` build the examples too, but do not say where. It is in
/// `examples`, beside some folder that contains this test.
fn fake_worker() -> PathBuf {
    let name = format!("fake_worker{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .unwrap()
        .ancestors()
        .map(|folder| folder.join("examples").join(&name))
        .find(|path| path.is_file())
        .expect("the fake worker is built: run the tests of the whole package")
}

fn engine(max_workers: usize) -> Engine {
    Engine::new(EngineConfig {
        max_workers: Some(max_workers),
        lang: Lang::En,
        ..EngineConfig::new(fake_worker())
    })
    .unwrap()
}

struct Desk {
    folder: TempDir,
}

impl Desk {
    fn new(files: &[&str]) -> Desk {
        let folder = tempfile::tempdir().unwrap();
        for file in files {
            fs::write(folder.path().join(file), "40").unwrap();
        }
        Desk { folder }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The pages, or other work, of `held.pdf` that a worker has begun.
    fn begun(&self) -> BTreeSet<String> {
        let names = self.names().into_iter();
        names
            .filter_map(|name| Some(name.strip_prefix("begun-")?.to_owned()))
            .collect()
    }

    /// Waits until a worker has begun so many of them.
    fn wait_for_begun(&self, count: usize) -> BTreeSet<String> {
        wait_until("a worker begins", || self.begun().len() >= count);
        self.begun()
    }

    /// Lets the workers finish these pages.
    fn go_on(&self, pages: std::ops::Range<u32>) {
        for page in pages {
            fs::write(self.at(&format!("go-on-{page}")), "").unwrap();
        }
    }

    fn job(&self, tool: ToolId, files: &[&str]) -> JobSpec {
        JobSpec {
            tool,
            inputs: files
                .iter()
                .map(|file| InputFile::new(self.at(file)))
                .collect(),
            options: Options::new(),
            dest: None,
        }
    }

    fn names(&self) -> BTreeSet<String> {
        names(self.folder.path())
    }
}

/// Waits for a state, not for a time: how long it takes says nothing, on a busy computer.
fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(60), "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn names(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// Every event of the job, checking what is promised about their order.
fn events(engine: &Engine, spec: JobSpec) -> (Vec<FileOutcome>, bool) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let handle = engine
        .submit(spec, move |event| sink.lock().unwrap().push(event))
        .unwrap();
    handle.wait();
    assert!(handle.is_finished());

    let mut events = std::mem::take(&mut *events.lock().unwrap());
    let Some(JobEvent::Finished { cancelled }) = events.pop() else {
        panic!("the last event is not Finished")
    };
    let mut files = Vec::new();
    let mut last = (0, None);
    for event in events {
        match event {
            JobEvent::Progress { done, total } => {
                assert!(done > last.0 && done <= total, "{done} after {last:?}");
                assert!(last.1.is_none_or(|last| last == total));
                last = (done, Some(total));
            }
            JobEvent::File(outcome) => files.push(outcome),
            JobEvent::Finished { .. } => panic!("Finished arrived twice"),
        }
    }
    if !cancelled {
        assert_eq!(Some(last.0), last.1, "the progress does not reach the end");
    }
    (files, cancelled)
}

fn outcome<'a>(files: &'a [FileOutcome], input: &Path) -> &'a FileOutcome {
    files
        .iter()
        .find(|file| file.inputs[0] == input)
        .expect("an outcome for the file")
}

#[test]
fn results_go_next_to_the_originals() {
    let desk = Desk::new(&["a.pdf", "b.pdf", "b-rotated.pdf"]);
    let (files, cancelled) = events(&engine(4), desk.job(ToolId::Rotate, &["a.pdf", "b.pdf"]));

    assert!(!cancelled);
    assert_eq!(files.len(), 2);
    let b = outcome(&files, &desk.at("b.pdf"));
    assert_eq!(b.outputs, [desk.at("b-rotated (2).pdf")]);
    assert_eq!(b.error, None);
    assert_eq!(b.notices, [Notice::ImagesSkipped(1)]);
    assert_eq!((b.bytes_before, b.bytes_after), (2, 6));
    assert_eq!(fs::read_to_string(desk.at("a.pdf")).unwrap(), "40");
    assert_eq!(fs::read_to_string(desk.at("b-rotated.pdf")).unwrap(), "40");
    assert_eq!(
        desk.names(),
        set(&[
            "a.pdf",
            "a-rotated.pdf",
            "b.pdf",
            "b-rotated.pdf",
            "b-rotated (2).pdf"
        ])
    );
}

#[test]
fn results_go_in_the_chosen_folder_with_the_chosen_language() {
    let desk = Desk::new(&["a.pdf"]);
    let dest = tempfile::tempdir().unwrap();
    let engine = Engine::new(EngineConfig {
        lang: Lang::It,
        ..EngineConfig::new(fake_worker())
    })
    .unwrap();
    let mut spec = desk.job(ToolId::Rotate, &["a.pdf"]);
    spec.dest = Some(dest.path().to_owned());
    events(&engine, spec);
    assert_eq!(names(dest.path()), set(&["a-ruotato.pdf"]));
    assert_eq!(desk.names(), set(&["a.pdf"]));
}

#[test]
fn a_crash_fails_only_its_file() {
    let desk = Desk::new(&["a.pdf", "crash.pdf", "nonsense.pdf", "refused.pdf", "z.pdf"]);
    // One worker at a time, so that the files after a crash need a new one.
    let engine = engine(1);
    let all = ["a.pdf", "crash.pdf", "nonsense.pdf", "refused.pdf", "z.pdf"];
    let (files, cancelled) = events(&engine, desk.job(ToolId::Rotate, &all));

    assert!(!cancelled);
    let code = |name: &str| {
        let outcome = outcome(&files, &desk.at(name));
        assert_eq!(outcome.outputs.is_empty(), outcome.error.is_some());
        outcome.error.as_ref().map(|error| error.code)
    };
    assert_eq!(code("a.pdf"), None);
    assert_eq!(code("crash.pdf"), Some(ErrorCode::WorkerCrashed));
    assert_eq!(code("nonsense.pdf"), Some(ErrorCode::Internal));
    assert_eq!(code("refused.pdf"), Some(ErrorCode::DamagedPdf));
    assert_eq!(code("z.pdf"), None);
    let mut expected = set(&all);
    expected.extend(set(&["a-rotated.pdf", "z-rotated.pdf"]));
    assert_eq!(desk.names(), expected, "no temporary file is left");
}

/// Submits a job and waits until its worker has written something.
fn submit_and_wait_for_progress(
    engine: &Engine,
    spec: JobSpec,
) -> (JobHandle, mpsc::Receiver<JobEvent>) {
    let (sender, receiver) = mpsc::channel();
    let handle = engine
        .submit(spec, move |event| {
            let _ = sender.send(event);
        })
        .unwrap();
    loop {
        let event = receiver.recv_timeout(Duration::from_secs(20)).unwrap();
        if matches!(event, JobEvent::Progress { .. }) {
            return (handle, receiver);
        }
    }
}

#[test]
fn cancelling_leaves_no_temporary_files() {
    let desk = Desk::new(&["hang.pdf", "b.pdf", "c.pdf"]);
    let engine = engine(1);
    let spec = desk.job(ToolId::Rotate, &["hang.pdf", "b.pdf", "c.pdf"]);
    let (handle, events) = submit_and_wait_for_progress(&engine, spec);
    let staging = |names: BTreeSet<String>| names.iter().any(|name| name.starts_with(".pdfapp-"));
    assert!(staging(desk.names()));

    let start = Instant::now();
    handle.cancel();
    let rest: Vec<_> = events.iter().collect();
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(rest, [JobEvent::Finished { cancelled: true }]);
    assert_eq!(desk.names(), set(&["hang.pdf", "b.pdf", "c.pdf"]));

    // The engine still works.
    let (files, _) = self::events(&engine, desk.job(ToolId::Rotate, &["b.pdf"]));
    assert_eq!(files[0].error, None);
}

#[test]
fn cancelling_reaches_a_job_that_waits_for_a_worker() {
    let desk = Desk::new(&["hang.pdf", "b.pdf"]);
    let engine = engine(1);
    let (first, _events) =
        submit_and_wait_for_progress(&engine, desk.job(ToolId::Rotate, &["hang.pdf"]));
    let second = engine
        .submit(desk.job(ToolId::Rotate, &["b.pdf"]), |_| {})
        .unwrap();
    second.cancel();
    second.wait();
    assert!(!first.is_finished());
    first.cancel();
    first.wait();
    assert_eq!(desk.names(), set(&["hang.pdf", "b.pdf"]));
}

#[test]
fn a_panic_in_the_callback_does_not_stop_the_job() {
    let desk = Desk::new(&["a.pdf"]);
    let handle = engine(1)
        .submit(desk.job(ToolId::Rotate, &["a.pdf"]), |_| {
            panic!("on purpose")
        })
        .unwrap();
    handle.wait();
    assert_eq!(desk.names(), set(&["a.pdf", "a-rotated.pdf"]));
}

#[test]
fn a_folder_that_cannot_be_written_says_so() {
    let desk = Desk::new(&["a.pdf"]);
    let dest = tempfile::tempdir().unwrap();
    let locked = Locked::new(dest.path());
    if !locked.works() {
        eprintln!("skipped: this user can write everywhere");
        return;
    }
    let mut spec = desk.job(ToolId::Rotate, &["a.pdf"]);
    spec.dest = Some(dest.path().to_owned());
    let (files, cancelled) = events(&engine(2), spec);
    assert!(!cancelled);
    let error = files[0].error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::DestinationNotWritable, "{error}");
    drop(locked);
    assert_eq!(names(dest.path()), set(&[]));
}

#[test]
fn a_missing_folder_says_so() {
    let desk = Desk::new(&["a.pdf"]);
    let mut spec = desk.job(ToolId::Rotate, &["a.pdf"]);
    spec.dest = Some(desk.at("missing"));
    let (files, _) = events(&engine(2), spec);
    let error = files[0].error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::DestinationNotFound, "{error}");
}

/// Makes a folder read-only until dropped.
struct Locked<'a>(&'a Path);

impl<'a> Locked<'a> {
    fn new(folder: &'a Path) -> Self {
        let locked = Locked(folder);
        locked.set(true);
        locked
    }

    /// False for root, who ignores permissions.
    fn works(&self) -> bool {
        let probe = self.0.join("probe");
        let writable = fs::write(&probe, "").is_ok();
        let _ = fs::remove_file(probe);
        !writable
    }

    #[cfg(unix)]
    fn set(&self, on: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if on { 0o555 } else { 0o755 };
        fs::set_permissions(self.0, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Denies "Everyone" the right to add files and folders.
    #[cfg(windows)]
    fn set(&self, on: bool) {
        let mut icacls = std::process::Command::new("icacls");
        icacls.arg(self.0);
        if on {
            icacls.args(["/deny", "*S-1-1-0:(WD,AD)"]);
        } else {
            icacls.args(["/remove:d", "*S-1-1-0"]);
        }
        assert!(icacls.output().unwrap().status.success());
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[test]
fn a_worker_cannot_make_the_app_move_other_files() {
    let desk = Desk::new(&["thief.pdf", "victim.txt"]);
    let (files, _) = events(&engine(2), desk.job(ToolId::Rotate, &["thief.pdf"]));
    let error = files[0].error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(desk.names(), set(&["thief.pdf", "victim.txt"]));
}

#[test]
fn a_long_document_is_shared_among_workers() {
    let desk = Desk::new(&["long.pdf"]);
    let (files, _) = events(&engine(4), desk.job(ToolId::PdfToImages, &["long.pdf"]));
    let file = &files[0];
    assert_eq!(file.error, None);
    let expected: Vec<_> = (1..=40)
        .map(|page| desk.at(&format!("long-page-{page:02}.pdf")))
        .collect();
    assert_eq!(file.outputs, expected, "in the order of the pages");
    // Three workers for the job, one kept for previews.
    assert_eq!(file.notices, [Notice::ImagesSkipped(3)]);
    let workers: HashSet<_> = file
        .outputs
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert!(!workers.is_empty() && workers.len() <= 3);
}

#[test]
fn a_shared_document_succeeds_or_fails_as_a_whole() {
    let desk = Desk::new(&["crash-later.pdf", "b.pdf"]);
    let (files, cancelled) = events(
        &engine(4),
        desk.job(ToolId::PdfToImages, &["crash-later.pdf", "b.pdf"]),
    );
    assert!(!cancelled);
    let crashed = outcome(&files, &desk.at("crash-later.pdf"));
    assert_eq!(
        crashed.error.as_ref().map(|error| error.code),
        Some(ErrorCode::WorkerCrashed)
    );
    assert_eq!(outcome(&files, &desk.at("b.pdf")).outputs.len(), 40);
    assert_eq!(desk.names().len(), 42);
}

/// Two workers for jobs, and a short time for each page.
fn impatient_engine() -> Engine {
    Engine::new(EngineConfig {
        max_workers: Some(3),
        lang: Lang::En,
        page_timeout: Duration::from_millis(1500),
        ..EngineConfig::new(fake_worker())
    })
    .unwrap()
}

#[test]
fn a_page_that_never_ends_fails_only_its_file() {
    let desk = Desk::new(&["stuck.pdf", "b.pdf"]);
    let engine = impatient_engine();
    let started = Instant::now();
    // Twelve pages, shared by two workers: the second is the one that gets stuck.
    fs::write(desk.at("stuck.pdf"), "12").unwrap();
    let spec = desk.job(ToolId::PdfToImages, &["stuck.pdf", "b.pdf"]);
    let (files, cancelled) = events(&engine, spec);
    assert!(!cancelled);
    assert!(started.elapsed() < Duration::from_secs(60));

    let stuck = outcome(&files, &desk.at("stuck.pdf"));
    let error = stuck.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::PageTimedOut);
    assert_eq!(error.args, ["8"]);
    assert!(error.message(Lang::En).starts_with("Page 8 "));
    assert_eq!(stuck.outputs, Vec::<PathBuf>::new());

    assert_eq!(outcome(&files, &desk.at("b.pdf")).outputs.len(), 40);
    // The two originals and the pages of the other: nothing temporary.
    assert_eq!(desk.names().len(), 42);
    // The pool still works.
    let (files, _) = events(&engine, desk.job(ToolId::Rotate, &["b.pdf"]));
    assert_eq!(files[0].error, None);
}

#[test]
fn the_time_is_for_each_page_and_only_for_pages() {
    let desk = Desk::new(&["steady.pdf", "late.pdf", "silent.pdf"]);
    let engine = impatient_engine();
    // In all, much longer than the time of one page.
    fs::write(desk.at("steady.pdf"), "7").unwrap();
    fs::write(desk.at("late.pdf"), "3").unwrap();
    for (tool, file) in [
        (ToolId::PdfToImages, "steady.pdf"),
        // Opening a large document comes before the first page.
        (ToolId::PdfToImages, "late.pdf"),
        // Draws nothing.
        (ToolId::Rotate, "silent.pdf"),
    ] {
        let (files, _) = events(&engine, desk.job(tool, &[file]));
        assert_eq!(files[0].error, None, "{file}");
    }
}

#[test]
fn a_wrong_request_is_refused_before_starting() {
    let desk = Desk::new(&["a.pdf"]);
    let engine = engine(1);
    let refuse = |spec: JobSpec| match engine.submit(spec, |_| panic!("no event is expected")) {
        Ok(_) => panic!("the job was accepted"),
        Err(error) => error.code,
    };
    assert_eq!(
        refuse(desk.job(ToolId::Rotate, &[])),
        ErrorCode::TooFewFiles
    );
    assert_eq!(
        refuse(desk.job(ToolId::Merge, &["a.pdf"])),
        ErrorCode::TooFewFiles
    );
    assert_eq!(
        refuse(desk.job(ToolId::Split, &["a.pdf"])),
        ErrorCode::MissingOption
    );
    let mut spec = desk.job(ToolId::Rotate, &["a.pdf"]);
    spec.options.set("password", Secret::new("x"));
    assert_eq!(refuse(spec), ErrorCode::UnknownOption);
}

#[test]
fn questions_about_a_document() {
    let desk = Desk::new(&["a.pdf", "crash.pdf", "hang.pdf", "short.pdf"]);
    let engine = Engine::new(EngineConfig {
        max_workers: Some(1),
        query_timeout: Duration::from_secs(4),
        ..EngineConfig::new(fake_worker())
    })
    .unwrap();
    let file = |name: &str| InputFile::new(desk.at(name));

    assert_eq!(engine.inspect(&file("a.pdf")).unwrap().page_count(), 40);
    let bitmap = engine.render(&file("a.pdf"), 0, 100).unwrap();
    assert_eq!((bitmap.width, bitmap.height), (2, 2));
    assert_eq!(bitmap.rgba, [7; 16]);

    let area = Area {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 3,
        height: 2,
        layer: Layer::Above,
    };
    let bitmap = engine.render_area(&file("a.pdf"), area).unwrap();
    assert_eq!((bitmap.width, bitmap.height), (3, 2));
    assert!(
        engine
            .text_lines(&file("a.pdf"), 0)
            .unwrap()
            .lines
            .is_empty()
    );
    assert!(engine.page_layers(&file("a.pdf"), 0).unwrap().above);

    let code = |name: &str| engine.render(&file(name), 0, 100).unwrap_err().code;
    assert_eq!(code("crash.pdf"), ErrorCode::WorkerCrashed);
    assert_eq!(code("hang.pdf"), ErrorCode::TimedOut);
    assert_eq!(code("short.pdf"), ErrorCode::Internal);
    assert!(engine.inspect(&file("a.pdf")).is_ok());
}

#[test]
fn previews_do_not_wait_for_a_long_job() {
    let desk = Desk::new(&["hang.pdf", "b.pdf"]);
    let engine = engine(2);
    let spec = desk.job(ToolId::Rotate, &["hang.pdf", "b.pdf"]);
    let (handle, _events) = submit_and_wait_for_progress(&engine, spec);
    assert!(
        engine
            .render(&InputFile::new(desk.at("b.pdf")), 0, 10)
            .is_ok()
    );
    assert!(!handle.is_finished());
    handle.cancel();
    handle.wait();
}

#[test]
fn many_files_and_jobs_at_once() {
    let names: Vec<String> = (0..30).map(|n| format!("slow{n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let desk = Desk::new(&names);
    let engine = engine(4);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                let (files, _) = events(&engine, desk.job(ToolId::Rotate, &names));
                assert_eq!(files.len(), 30);
                assert!(files.iter().all(|file| file.error.is_none()));
            });
        }
    });
    assert_eq!(desk.names().len(), 30 * 4);
}

/// Pages could be missing without anybody noticing.
#[test]
fn a_file_that_changes_while_it_is_used_gives_no_result() {
    let write = |path: &Path, text: &str| fs::write(path, text).unwrap();
    type Change<'a> = (&'a str, &'a dyn Fn(&Path));
    let changes: [Change; 5] = [
        ("cut", &|path| write(path, "4")),
        ("longer", &|path| write(path, "40 and more")),
        ("as long as before", &|path| write(path, "41")),
        ("another file", &|path| {
            let other = path.with_file_name("other");
            write(&other, "40");
            fs::rename(other, path).unwrap();
        }),
        ("gone", &|path| fs::remove_file(path).unwrap()),
    ];
    for (tool, name) in [
        (ToolId::Rotate, "waits.pdf"),
        // Read by many workers, and one that fails because of it.
        (ToolId::PdfToImages, "waits.pdf"),
        (ToolId::Rotate, "waits-refused.pdf"),
    ] {
        for (what, change) in &changes {
            let what = format!("{what}, {tool:?}, {name}");
            let desk = Desk::new(&[name]);
            let (handle, events) =
                submit_and_wait_for_progress(&engine(4), desk.job(tool, &[name]));
            change(&desk.at(name));
            fs::write(desk.at("go-on"), "").unwrap();
            handle.wait();
            let outcome = events.iter().find_map(|event| match event {
                JobEvent::File(outcome) => Some(outcome),
                _ => None,
            });
            let outcome = outcome.unwrap();
            let error = outcome.error.expect(&what);
            let is_gone = !desk.at(name).exists();
            if is_gone && name == "waits-refused.pdf" {
                assert_eq!(error.code, ErrorCode::DamagedPdf, "{what}");
            } else {
                assert_eq!(error.code, ErrorCode::FileChanged, "{what}");
                assert_eq!(error.input, Some(0), "{what}");
            }
            assert_eq!(outcome.outputs, [] as [PathBuf; 0], "{what}");
            let mut left = set(&[name, "go-on"]);
            left.retain(|file| !is_gone || file != name);
            assert_eq!(desk.names(), left, "{what}");
        }
    }

    // One of many, put together.
    let desk = Desk::new(&["waits.pdf", "b.pdf"]);
    let spec = desk.job(ToolId::Merge, &["waits.pdf", "b.pdf"]);
    let (handle, events) = submit_and_wait_for_progress(&engine(1), spec);
    fs::write(desk.at("b.pdf"), "400").unwrap();
    fs::write(desk.at("go-on"), "").unwrap();
    handle.wait();
    let error = events.iter().find_map(|event| match event {
        JobEvent::File(outcome) => outcome.error,
        _ => None,
    });
    let error = error.unwrap();
    assert_eq!((error.code, error.input), (ErrorCode::FileChanged, Some(1)));
}

#[test]
fn a_missing_worker_is_reported_at_once() {
    let error = Engine::new(EngineConfig::new("/nowhere/pdfapp-worker")).err();
    assert_eq!(error.unwrap().code, ErrorCode::WorkerUnavailable);
}

#[test]
fn a_released_file_is_closed() {
    let desk = Desk::new(&["who.pdf", "a.pdf", "held.pdf"]);
    let engine = engine(1);
    let worker = |name: &str| {
        let file = InputFile::new(desk.at(name));
        engine.render(&file, 0, 10).unwrap().rgba[..4].to_vec()
    };
    let first = worker("who.pdf");
    engine.release(&desk.at("another.pdf"));
    assert_eq!(worker("who.pdf"), first);

    // Looking at another file does not close this one.
    engine.inspect(&InputFile::new(desk.at("a.pdf"))).unwrap();
    engine.release(&desk.at("who.pdf"));
    let second = worker("who.pdf");
    assert_ne!(second, first, "the process that had the file is gone");

    // A folder, such as a disk to eject.
    engine.release(desk.folder.path());
    let third = worker("who.pdf");
    assert_ne!(third, second);

    // While it is being drawn.
    let busy = std::thread::scope(|scope| {
        let busy = scope.spawn(|| worker("held.pdf"));
        desk.wait_for_begun(1);
        engine.release(&desk.at("held.pdf"));
        desk.go_on(0..1);
        busy.join().unwrap()
    });
    assert_ne!(worker("held.pdf"), busy);
}

/// Counting the pages can take long, and until a worker has been told about the temporary
/// folder nobody would remove it if the app were killed.
#[test]
fn there_is_no_temporary_folder_while_counting_the_pages() {
    let desk = Desk::new(&["held.pdf"]);
    let handle = engine(4)
        .submit(desk.job(ToolId::PdfToImages, &["held.pdf"]), |_| {})
        .unwrap();
    desk.wait_for_begun(1);
    assert_eq!(desk.names(), set(&["held.pdf", "begun-info"]));
    handle.cancel();
    handle.wait();
    assert_eq!(desk.names(), set(&["held.pdf", "begun-info"]));
}

#[cfg(unix)]
#[test]
fn a_result_is_as_private_as_its_originals() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new(&["a.pdf", "b.pdf", "c.pdf", "d.pdf"]);
    let mode = |name: &str| fs::metadata(desk.at(name)).unwrap().permissions().mode() & 0o777;
    let set_mode = |name: &str, mode| {
        fs::set_permissions(desk.at(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    // What a new file gets here, which depends on the umask.
    let new = mode("a.pdf");
    set_mode("a.pdf", 0o600);
    set_mode("b.pdf", 0o444);
    set_mode("c.pdf", 0o777);
    set_mode("d.pdf", 0o640);
    let files = ["a.pdf", "b.pdf", "c.pdf"];
    events(&engine(2), desk.job(ToolId::Rotate, &files));
    assert_eq!(mode("a-rotated.pdf"), 0o600);
    assert_eq!(
        mode("b-rotated.pdf"),
        new & 0o444 | 0o600,
        "it can be changed"
    );
    assert_eq!(mode("c-rotated.pdf"), new, "no wider than a new file");

    events(
        &engine(2),
        desk.job(ToolId::Merge, &["c.pdf", "d.pdf", "b.pdf"]),
    );
    assert_eq!(mode("c-merged.pdf"), new & 0o640 & 0o444 | 0o600);
}

#[test]
fn what_a_sandbox_keeps_to_itself_is_neither_written_nor_taken_for_missing() {
    let desk = Desk::new(&["a.pdf"]);
    // Without links in the way, such as that of the temporary folder of macOS.
    let hidden = tempfile::tempdir().unwrap();
    let private = hidden.path().canonicalize().unwrap();
    let engine = Engine::new(EngineConfig {
        lang: Lang::En,
        sandbox: Sandbox::new(vec![private.clone()], Vec::new()),
        ..EngineConfig::new(fake_worker())
    })
    .unwrap();
    let error = |spec: JobSpec| {
        let (mut files, _) = events(&engine, spec);
        files.remove(0).error.expect("refused").code
    };

    let mut spec = desk.job(ToolId::Rotate, &["a.pdf"]);
    spec.dest = Some(private.clone());
    assert_eq!(error(spec), ErrorCode::DestinationNotVisible);
    assert_eq!(names(&private), set(&[]));

    // Beside the original follows the same rule.
    fs::write(private.join("b.pdf"), "40").unwrap();
    let mut spec = desk.job(ToolId::Rotate, &[]);
    spec.inputs = vec![InputFile::new(private.join("b.pdf"))];
    assert_eq!(error(spec), ErrorCode::DestinationNotVisible);
    assert_eq!(names(&private), set(&["b.pdf"]));

    let missing = InputFile::new(private.join("c.pdf"));
    let mut spec = desk.job(ToolId::Rotate, &[]);
    spec.inputs = vec![missing.clone()];
    assert_eq!(error(spec), ErrorCode::FileNotVisible);
    assert_eq!(
        engine.inspect(&missing).unwrap_err().code,
        ErrorCode::FileNotVisible
    );
}

#[test]
fn a_worker_that_cannot_start_does_not_blame_the_files() {
    let desk = Desk::new(&["a.pdf", "b.pdf"]);
    let name = format!("cannot-start{}", std::env::consts::EXE_SUFFIX);
    let worker = desk.at(&name);
    fs::copy(fake_worker(), &worker).unwrap();
    let engine = Engine::new(EngineConfig::new(worker)).unwrap();
    let error = engine
        .inspect(&InputFile::new(desk.at("a.pdf")))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::WorkerUnavailable, "{}", error.detail);
}

/// An area of one pixel of a page.
fn dot(page: u32) -> Area {
    Area {
        page,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        layer: Layer::Page,
    }
}

#[test]
fn numbers_that_mean_nothing_are_refused_before_any_worker() {
    // The worker would end on this file.
    let desk = Desk::new(&["crash.pdf"]);
    let engine = engine(1);
    let file = InputFile::new(desk.at("crash.pdf"));
    let bad = [
        Area {
            scale: f64::NAN,
            ..dot(0)
        },
        Area {
            scale: f64::INFINITY,
            ..dot(0)
        },
        Area {
            scale: 0.0,
            ..dot(0)
        },
        Area {
            scale: -2.0,
            ..dot(0)
        },
        Area { width: 0, ..dot(0) },
        Area {
            width: 20_000,
            ..dot(0)
        },
        Area {
            width: 10_000,
            height: 10_000,
            ..dot(0)
        },
    ];
    for area in bad {
        let error = engine.render_area(&file, area).unwrap_err();
        assert_eq!(error.code, ErrorCode::RenderFailed, "{area:?}");
    }
}

#[test]
fn a_request_that_is_dropped_before_its_turn_is_never_sent() {
    let desk = Desk::new(&["crash.pdf"]);
    let engine = engine(1);
    let file = InputFile::new(desk.at("crash.pdf"));
    let query = Query::new();
    query.cancel();
    assert_eq!(engine.render_area_for(&file, dot(0), &query), Ok(None));
    assert_eq!(engine.page_layers_for(&file, 0, &query), Ok(None));
    assert!(matches!(engine.text_lines_for(&file, 0, &query), Ok(None)));
}

#[test]
fn a_waiting_request_is_dropped_without_waiting_longer() {
    let desk = Desk::new(&["held.pdf"]);
    let engine = engine(1);
    let file = InputFile::new(desk.at("held.pdf"));
    let query = Query::new();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| engine.render_area(&file, dot(0)).unwrap());
        desk.wait_for_begun(1);
        let waiting = scope.spawn(|| engine.render_area_for(&file, dot(1), &query));
        wait_until("it waits", || engine.waiting() == 1);
        query.cancel();
        assert_eq!(waiting.join().unwrap(), Ok(None));
        assert!(!first.is_finished(), "the worker is still busy");
        desk.go_on(0..1);
    });
    assert_eq!(desk.begun(), set(&["0"]));
}

#[test]
fn a_file_that_is_not_as_expected_is_told() {
    let desk = Desk::new(&["a.pdf", "held.pdf"]);
    let engine = engine(1);
    let file = InputFile::new(desk.at("a.pdf"));
    let query = Query::new().expecting(Stamp::of(&file.path).unwrap());
    assert!(
        engine
            .render_area_for(&file, dot(0), &query)
            .unwrap()
            .is_some()
    );
    fs::write(&file.path, b"another version").unwrap();
    let error = engine.render_area_for(&file, dot(0), &query).unwrap_err();
    assert_eq!(error.code, ErrorCode::FileChanged);

    // Changed while the worker was drawing it.
    let file = InputFile::new(desk.at("held.pdf"));
    let query = Query::new().expecting(Stamp::of(&file.path).unwrap());
    std::thread::scope(|scope| {
        let drawing = scope.spawn(|| engine.render_area_for(&file, dot(0), &query));
        desk.wait_for_begun(1);
        fs::write(&file.path, b"another version").unwrap();
        desk.go_on(0..1);
        let error = drawing.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::FileChanged);
    });
}

#[test]
fn one_page_has_one_worker_and_each_page_returns_to_its_own() {
    let desk = Desk::new(&["held.pdf"]);
    let engine = engine(4);
    let file = InputFile::new(desk.at("held.pdf"));
    let who = |page| drawer(&engine, &file, page);
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| who(9));
        desk.wait_for_begun(1);
        let b = scope.spawn(|| who(9));
        wait_until("the second waits", || engine.waiting() == 1);
        desk.go_on(9..10);
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!(a, b, "a second worker would draw the same page again");
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| who(0));
        let second = scope.spawn(|| who(1));
        // Another page does not wait.
        desk.wait_for_begun(3);
        desk.go_on(0..2);
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(first, second);
    assert_eq!(who(0), first);
    assert_eq!(who(1), second);
    assert_eq!(who(0), first);
}

/// Which process of the fake worker drew a page of `who.pdf` or `held.pdf`.
fn drawer(engine: &Engine, file: &InputFile, page: u32) -> Vec<u8> {
    engine.render_area(file, dot(page)).unwrap().rgba
}

#[test]
fn looking_at_pages_takes_two_workers_however_many_ask() {
    let desk = Desk::new(&["held.pdf"]);
    let engine = engine(8);
    let file = InputFile::new(desk.at("held.pdf"));
    let mut drawers = HashSet::new();
    for pages in [0..5, 5..10] {
        std::thread::scope(|scope| {
            let asked: Vec<_> = pages
                .clone()
                .map(|page| {
                    let (engine, file) = (&engine, &file);
                    scope.spawn(move || drawer(engine, file, page))
                })
                .collect();
            desk.wait_for_begun(pages.start as usize + 2);
            wait_until("the others wait", || engine.waiting() == 3);
            desk.go_on(pages);
            drawers.extend(asked.into_iter().map(|thread| thread.join().unwrap()));
        });
    }
    assert_eq!(drawers.len(), 2, "the same two processes, not new ones");
}

/// Thousands of quick requests, so that one often ends while another looks for a worker. Nothing
/// here ends a worker, so each process that ever answers is alive until the end.
#[test]
fn there_are_never_three_that_look_at_pages() {
    let desk = Desk::new(&["who.pdf"]);
    let engine = Engine::new(EngineConfig {
        max_workers: Some(8),
        view_idle: Duration::from_secs(600),
        view_memory: u64::MAX,
        ..EngineConfig::new(fake_worker())
    })
    .unwrap();
    let file = InputFile::new(desk.at("who.pdf"));
    let drawers = Mutex::new(HashSet::new());
    std::thread::scope(|scope| {
        for thread in 0..6 {
            let (engine, file, drawers) = (&engine, &file, &drawers);
            scope.spawn(move || {
                for n in 0..500 {
                    let who = drawer(engine, file, thread * 500 + n);
                    drawers.lock().unwrap().insert(who);
                }
            });
        }
    });
    assert_eq!(drawers.into_inner().unwrap().len(), 2);
}

#[test]
fn what_was_asked_last_is_drawn_first() {
    let desk = Desk::new(&["held.pdf"]);
    let engine = engine(8);
    let file = InputFile::new(desk.at("held.pdf"));
    std::thread::scope(|scope| {
        let ask = |page| {
            let (engine, file) = (&engine, &file);
            scope.spawn(move || drawer(engine, file, page));
        };
        // The first two go straight to a worker, and the others wait, one behind the other.
        ask(0);
        ask(1);
        desk.wait_for_begun(2);
        for (count, page) in (1..).zip(2..5) {
            ask(page);
            wait_until("it waits", || engine.waiting() == count);
        }
        // One place at a time, so that only one can take it.
        let mut expected = set(&["0", "1"]);
        for (free, next) in [(0, 4), (4, 3), (3, 2)] {
            desk.go_on(free..free + 1);
            expected.insert(next.to_string());
            assert_eq!(desk.wait_for_begun(expected.len()), expected);
        }
        desk.go_on(1..3);
    });
}

#[test]
fn a_dropped_request_is_answered_at_once() {
    let desk = Desk::new(&["held.pdf", "a.pdf"]);
    let engine = engine(1);
    let ask_and_drop = |page: u32| {
        let file = InputFile::new(desk.at("held.pdf"));
        let query = Query::new();
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| engine.render_area_for(&file, dot(page), &query));
            desk.wait_for_begun(page as usize + 1);
            query.cancel();
            // The worker is still drawing: only the test can let it go on.
            assert_eq!(asked.join().unwrap(), Ok(None));
        });
    };
    let start = Instant::now();
    ask_and_drop(0);
    desk.go_on(0..1);
    let file = InputFile::new(desk.at("a.pdf"));
    engine.render_area(&file, dot(0)).unwrap();
    // A drawing that does not end: its worker is ended, and the next page is served.
    ask_and_drop(1);
    engine.render_area(&file, dot(0)).unwrap();
    // The fake worker goes on by itself after a minute.
    assert!(start.elapsed() < Duration::from_secs(50));
}

/// The time of a page is counted from when its document is open, and opening it has a limit of its
/// own: here each takes two seconds and a half, and the limit is four.
#[test]
fn a_request_knows_when_its_document_is_open() {
    let desk = Desk::new(&["opens.pdf"]);
    let engine = Engine::new(EngineConfig {
        max_workers: Some(1),
        query_timeout: Duration::from_secs(4),
        ..EngineConfig::new(fake_worker())
    })
    .unwrap();
    let file = InputFile::new(desk.at("opens.pdf"));
    let query = Query::new();
    let start = Instant::now();
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| engine.render_area_for(&file, dot(0), &query));
        while query.working_for().is_none() {
            assert!(!asked.is_finished(), "it has not been told");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(asked.join().unwrap().unwrap().is_some());
    });
    let working = query.working_for().unwrap();
    let before = start.elapsed() - working;
    assert!(before >= Duration::from_millis(2500), "{before:?}");
}

#[test]
fn a_worker_that_is_not_looking_any_more_ends() {
    let desk = Desk::new(&["who.pdf"]);
    let engine = |view_idle| {
        Engine::new(EngineConfig {
            max_workers: Some(2),
            view_idle,
            ..EngineConfig::new(fake_worker())
        })
        .unwrap()
    };
    let file = InputFile::new(desk.at("who.pdf"));
    let patient = engine(Duration::from_secs(600));
    assert_eq!(drawer(&patient, &file, 0), drawer(&patient, &file, 0));

    let engine = engine(Duration::from_millis(100));
    let first = drawer(&engine, &file, 0);
    // Asking starts its time again, so each pause is longer than the one before.
    let mut pauses = (0..8).map(|n| Duration::from_millis(200 << n));
    let has_ended = pauses.any(|pause| {
        std::thread::sleep(pause);
        drawer(&engine, &file, 0) != first
    });
    assert!(has_ended);
}

#[test]
fn a_worker_that_grew_too_large_is_replaced() {
    let desk = Desk::new(&["who.pdf"]);
    let engine = |view_memory| {
        Engine::new(EngineConfig {
            max_workers: Some(1),
            view_memory,
            ..EngineConfig::new(fake_worker())
        })
        .unwrap()
    };
    let file = InputFile::new(desk.at("who.pdf"));
    // Any process takes more than a byte.
    let small = engine(1);
    assert_ne!(drawer(&small, &file, 0), drawer(&small, &file, 0));
    let large = engine(u64::MAX);
    assert_eq!(drawer(&large, &file, 0), drawer(&large, &file, 0));
}
