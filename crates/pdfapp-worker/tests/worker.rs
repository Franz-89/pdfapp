//! The engine of the core with the real worker.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pdfapp_core::protocol::{Request, Response, RunRequest, read_frame, write_frame};
use pdfapp_core::{
    Area, Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec, Lang, Layer,
    Options, PageChanges, Query, ToolId,
};
use pdfapp_page::{Change, To};
use pdfapp_testkit::{Permissions, RawPdf, check, encrypt, numbered, rotations};

const WORKER: &str = env!("CARGO_BIN_EXE_pdfapp-worker");

fn engine() -> Engine {
    Engine::new(EngineConfig {
        lang: Lang::En,
        ..EngineConfig::new(WORKER)
    })
    .unwrap()
}

fn run(engine: &Engine, tool: ToolId, inputs: Vec<InputFile>) -> Vec<FileOutcome> {
    let files = Arc::new(Mutex::new(Vec::new()));
    let sink = files.clone();
    let spec = JobSpec {
        tool,
        inputs,
        options: Options::new(),
        dest: None,
    };
    let handle = engine
        .submit(spec, move |event| {
            if let JobEvent::File(outcome) = event {
                sink.lock().unwrap().push(outcome);
            }
        })
        .unwrap();
    handle.wait();
    std::mem::take(&mut *files.lock().unwrap())
}

fn write(folder: &Path, name: &str, bytes: impl AsRef<[u8]>) -> InputFile {
    let path = folder.join(name);
    fs::write(&path, bytes).unwrap();
    InputFile::new(path)
}

#[test]
fn rotate_from_start_to_end() {
    let folder = tempfile::tempdir().unwrap();
    let protected = encrypt(&numbered(2), "sesame", "owner", Permissions::None);
    let good = write(folder.path(), "good.pdf", numbered(3));
    let bad = write(folder.path(), "bad.pdf", "%PDF-1.7 and nothing else");
    let locked = write(folder.path(), "locked.pdf", protected);

    let engine = engine();
    let files = run(
        &engine,
        ToolId::Rotate,
        vec![good, bad, locked.clone().with_password("sesame")],
    );

    let of = |name: &str| {
        let is_it = |file: &&FileOutcome| file.inputs[0].ends_with(name);
        files.iter().find(is_it).unwrap()
    };
    let result = folder.path().join("good-rotated.pdf");
    assert_eq!(of("good.pdf").outputs, [result.as_path()]);
    check(&result, None);
    assert_eq!(rotations(&result, None), [90, 90, 90]);
    let error = of("bad.pdf").error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::DamagedPdf);
    let result = &of("locked.pdf").outputs[0];
    assert_eq!(rotations(result, Some("sesame")), [90, 90]);
    let error = engine.inspect(&InputFile::new(result)).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 5);
}

#[test]
fn documents_are_inspected_and_drawn() {
    let folder = tempfile::tempdir().unwrap();
    let file = write(folder.path(), "a.pdf", numbered(3));
    let engine = engine();
    assert_eq!(engine.inspect(&file).unwrap().page_count(), 3);
    let bitmap = engine.render(&file, 2, 200).unwrap();
    assert_eq!((bitmap.width, bitmap.height), (141, 200));
    assert_eq!(bitmap.rgba.len(), 141 * 200 * 4);
    assert_eq!(
        engine.render(&file, 3, 200).unwrap_err().code,
        ErrorCode::PageOutOfRange
    );
}

/// When the app crashes, its end of the pipe closes and nobody answers any more.
#[test]
fn an_abandoned_worker_ends_and_cleans_up() {
    let folder = tempfile::tempdir().unwrap();
    let staging = folder.path().join("staging");
    fs::create_dir(&staging).unwrap();
    // Long enough to be still at work when the input closes.
    let input = write(folder.path(), "a.pdf", numbered(20_000));
    let mut worker = Command::new(WORKER)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let request = Request::Run(RunRequest {
        tool: ToolId::Rotate,
        inputs: vec![input],
        options: Options::new().validated(ToolId::Rotate.spec()).unwrap(),
        pages: None,
        temp_dir: staging.clone(),
        temp_prefix: "0-".into(),
    });
    let mut stdin = worker.stdin.take().unwrap();
    write_frame(&mut stdin, &request, &[]).unwrap();
    stdin.flush().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    drop(stdin);

    let start = Instant::now();
    while worker.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "still running");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!staging.exists(), "the temporary files are still there");
}

/// Two pages; drawing the second never ends, because its pattern repeats a million times a
/// million times.
fn endless_second_page() -> Vec<u8> {
    let mut pdf = RawPdf::new();
    let catalog = pdf.reserve();
    let pages = pdf.reserve();
    let size = "[0 0 1200 1200]";
    let pattern = pdf.add_stream(
        &format!(
            "/PatternType 1 /PaintType 1 /TilingType 1 /BBox {size} \
             /XStep 0.001 /YStep 0.001 /Resources << >>"
        ),
        b"q 1100 1100 100 100 re f Q",
    );
    let empty = pdf.add_stream("", b"");
    let tiled = pdf.add_stream("", b"q /Pattern cs /P1 scn 0 0 1200 1200 re f Q");
    let first = pdf.add(format!(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox {size} /Contents {empty} 0 R >>"
    ));
    let second = pdf.add(format!(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox {size} /Contents {tiled} 0 R \
         /Resources << /Pattern << /P1 {pattern} 0 R >> >> >>"
    ));
    pdf.set(
        pages,
        format!("<< /Type /Pages /Kids [{first} 0 R {second} 0 R] /Count 2 >>"),
    );
    pdf.set(catalog, format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    pdf.finish(catalog)
}

#[test]
fn a_page_that_pdfium_never_ends_is_given_up() {
    let folder = tempfile::tempdir().unwrap();
    let endless = write(folder.path(), "endless.pdf", endless_second_page());
    let good = write(folder.path(), "good.pdf", numbered(1));
    let engine = Engine::new(EngineConfig {
        lang: Lang::En,
        page_timeout: Duration::from_secs(5),
        ..EngineConfig::new(WORKER)
    })
    .unwrap();

    let files = run(&engine, ToolId::PdfToImages, vec![endless, good]);

    let of = |name: &str| {
        let is_it = |file: &&FileOutcome| file.inputs[0].ends_with(name);
        files.iter().find(is_it).unwrap()
    };
    let error = of("endless.pdf").error.as_ref().unwrap();
    assert_eq!(
        (error.code, error.args.as_slice()),
        (ErrorCode::PageTimedOut, ["2".to_owned()].as_slice())
    );
    assert_eq!(of("good.pdf").error, None);
    // The two originals and the image of the other: nothing temporary.
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
}

#[test]
fn an_area_and_the_lines_of_a_page_are_asked_of_a_worker() {
    let folder = tempfile::tempdir().unwrap();
    let file = write(folder.path(), "a.pdf", numbered(2));
    let engine = engine();
    let area = Area {
        page: 1,
        scale: 2.0,
        x: 0,
        y: 1500,
        width: 300,
        height: 200,
        layer: Layer::Page,
    };
    let bitmap = engine.render_area(&file, area).unwrap();
    assert_eq!((bitmap.width, bitmap.height), (300, 200));
    assert!(bitmap.rgba.as_chunks().0.contains(&[0, 0, 0, 255]));
    let lines = engine.text_lines(&file, 1).unwrap().lines;
    assert_eq!(lines[0].text, "2");
    assert_eq!(
        engine.text_lines(&file, 2).unwrap_err().code,
        ErrorCode::PageOutOfRange
    );
}

/// All that the editor asks of what is already on a page.
#[test]
fn a_changed_page_is_asked_of_a_worker() {
    let folder = tempfile::tempdir().unwrap();
    let file = write(folder.path(), "a.pdf", numbered(2));
    let engine = engine();
    let query = Query::new();
    let found = engine.pieces_for(&file, 1, &query).unwrap().unwrap();
    let piece = &found.pieces[0];
    assert_eq!((found.pieces.len(), piece.id.page.0), (1, 1));
    let letters = engine.letters_for(&file, piece.id, &query).unwrap();
    assert_eq!(letters.unwrap().text(), "2");
    let alone = engine
        .picture_of(&file, piece.id, 2.0, &query)
        .unwrap()
        .unwrap();
    let (clear, ink) = ([0, 0, 0, 0], [0, 0, 0, 255]);
    let pixels = alone.rgba.as_chunks().0;
    assert!(pixels.contains(&clear) && pixels.contains(&ink));
    let error = engine.picture_of(&file, piece.id, f64::NAN, &query);
    assert_eq!(error.unwrap_err().code, ErrorCode::RenderFailed);

    let changes = PageChanges {
        list: vec![Change::new(piece, To::Gone)],
        images: Vec::new(),
    };
    let foreseen = engine.foresee(&file, 1, &changes.list, &query).unwrap();
    assert_eq!(foreseen.unwrap(), []);
    let area = Area {
        page: 1,
        scale: 0.5,
        x: 0,
        y: 0,
        width: 200,
        height: 420,
        layer: Layer::Page,
    };
    let is_blank = |rgba: &[u8]| rgba.iter().all(|&byte| byte == 255);
    let drawn = engine
        .render_changed(&file, area, &changes, &query)
        .unwrap()
        .unwrap();
    assert!(is_blank(&drawn.rgba));
    let before = engine.render_area(&file, area).unwrap();
    assert!(!is_blank(&before.rgba) && drawn != before);
    let small = engine.render_with(&file, 1, 100, &changes).unwrap();
    assert!(is_blank(&small.rgba) && !is_blank(&engine.render(&file, 1, 100).unwrap().rgba));

    // Given up, and about a file that is another one.
    let dropped = Query::new();
    dropped.cancel();
    assert!(engine.pieces_for(&file, 1, &dropped).unwrap().is_none());
    assert!(
        engine
            .render_changed(&file, area, &changes, &dropped)
            .unwrap()
            .is_none()
    );
    write(folder.path(), "a.pdf", numbered(1));
    let error = engine
        .render_changed(&file, area, &changes, &query)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PageOutOfRange);
}

#[test]
fn an_area_of_a_page_that_never_ends_is_given_up() {
    let folder = tempfile::tempdir().unwrap();
    let file = write(folder.path(), "endless.pdf", endless_second_page());
    let engine = Engine::new(EngineConfig {
        query_timeout: Duration::from_secs(5),
        ..EngineConfig::new(WORKER)
    })
    .unwrap();
    let area = |page| Area {
        page,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 512,
        height: 512,
        layer: Layer::Page,
    };
    let error = engine.render_area(&file, area(1)).unwrap_err();
    assert_eq!(error.code, ErrorCode::TimedOut);
    // Another worker takes over.
    assert!(engine.render_area(&file, area(0)).is_ok());
}

#[test]
fn a_worker_stops_drawing_what_is_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let file = write(folder.path(), "a.pdf", numbered(1));
    let mut worker = Command::new(WORKER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    // Hundreds of cells, far more than are drawn before the second message is read.
    let request = Request::RenderArea {
        input: file,
        area: Area {
            page: 0,
            scale: 16.0,
            x: 0,
            y: 0,
            width: 8192,
            height: 4320,
            layer: Layer::Page,
        },
        changes: PageChanges::default(),
    };
    write_frame(&mut input, &request, &[]).unwrap();
    write_frame(&mut input, &Request::Cancel, &[]).unwrap();
    let mut was_opened = false;
    let mut answer = || {
        let mut next = || read_frame::<Response>(&mut output).unwrap().unwrap().0;
        match next() {
            // The first time the message may come before it.
            Response::Opened => {
                was_opened = true;
                next()
            }
            response => response,
        }
    };
    assert_eq!(answer(), Response::Ready);
    assert_eq!(answer(), Response::Cancelled);
    // The next request is served.
    write_frame(&mut input, &request, &[]).unwrap();
    assert!(matches!(answer(), Response::Bitmap { .. }));
    assert!(was_opened, "it says when the page begins");
    drop(input);
    worker.wait().unwrap();
}

fn many_files(folder: &Path) -> Vec<InputFile> {
    let page = numbered(1);
    (0..600)
        .map(|n| write(folder, &format!("{n}.pdf"), &page))
        .collect()
}

#[test]
fn hundreds_of_files_are_merged() {
    let folder = tempfile::tempdir().unwrap();
    let files = run(&engine(), ToolId::Merge, many_files(folder.path()));
    assert_eq!(files[0].error, None);
    let result = InputFile::new(&files[0].outputs[0]);
    assert_eq!(engine().inspect(&result).unwrap().page_count(), 600);
}

/// Runs a merge with a worker that starts with a limit on open files, like the apps of a Mac.
#[cfg(unix)]
fn merge_with_limit(limit: &str) -> FileOutcome {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("worker.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\n{limit}\nexec '{WORKER}' \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let engine = Engine::new(EngineConfig::new(&script)).unwrap();
    run(&engine, ToolId::Merge, many_files(folder.path())).remove(0)
}

#[cfg(unix)]
#[test]
fn a_low_limit_on_open_files_is_raised() {
    assert_eq!(merge_with_limit("ulimit -Sn 256").error, None);
}

#[cfg(unix)]
#[test]
fn a_limit_that_cannot_be_raised_is_told() {
    let error = merge_with_limit("ulimit -n 256").error.unwrap();
    assert_eq!(error.code, ErrorCode::TooManyOpenFiles);
}
