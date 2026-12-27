//! The engine of the core with the real worker.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pdfapp_core::protocol::{Request, RunRequest, write_frame};
use pdfapp_core::{
    Engine, EngineConfig, ErrorCode, FileOutcome, InputFile, JobEvent, JobSpec, Lang, Options,
    ToolId,
};
use pdfapp_testkit::{Permissions, check, encrypt, numbered, rotations};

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
