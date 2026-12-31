//! A worker for the tests of the engine: it speaks the real protocol but opens no PDF. What it
//! does depends on the name of the first file.

use std::io::{stdin, stdout};
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, process, thread};

use pdfapp_core::error::{ErrorCode, PdfError};
use pdfapp_core::job::{DocInfo, PageSize};
use pdfapp_core::naming::Suffix;
use pdfapp_core::notice::Notice;
use pdfapp_core::protocol::{ProducedFile, Request, Response, RunRequest, read_frame, write_frame};
use pdfapp_core::{PageLayers, PageText, ToolId};
use pdfapp_page::Pieces;

fn main() {
    // A copy with this name stands for a worker that the system cannot run.
    if std::env::current_exe().is_ok_and(|program| stem(&program).starts_with("cannot-start")) {
        process::exit(127);
    }
    answer(&Response::Ready, &[]);
    while let Some((request, _)) = read_frame::<Request>(&mut stdin().lock()).unwrap() {
        match request {
            Request::Run(run) => answer(&run_tool(&run), &[]),
            Request::Inspect { input } => {
                misbehave(&input.path);
                hold(&input.path, "info");
                answer(&Response::Info(info(&input.path)), &[]);
            }
            Request::Render {
                input,
                page,
                max_px,
                ..
            } => {
                misbehave(&input.path);
                hold(&input.path, &page.to_string());
                let pixels = match stem(&input.path) {
                    "short" => vec![7; 3],
                    // Which process drew it.
                    "who" | "held" => process::id().to_le_bytes().repeat(4),
                    _ => vec![7; 16],
                };
                answer(
                    &Response::Bitmap {
                        width: 2,
                        height: max_px.min(2),
                    },
                    &pixels,
                );
            }
            Request::RenderArea { input, area, .. } => {
                if stem(&input.path) == "opens" {
                    thread::sleep(Duration::from_millis(2500));
                }
                answer(&Response::Opened, &[]);
                if stem(&input.path) == "opens" {
                    thread::sleep(Duration::from_millis(2500));
                }
                misbehave(&input.path);
                hold(&input.path, &area.page.to_string());
                let pixels = area.width as usize * area.height as usize;
                let rgba = match stem(&input.path) {
                    "who" | "held" => process::id().to_le_bytes().repeat(pixels),
                    _ => vec![7; pixels * 4],
                };
                answer(
                    &Response::Bitmap {
                        width: area.width,
                        height: area.height,
                    },
                    &rgba,
                );
            }
            Request::Cancel => {}
            Request::Pieces { .. } => answer(&Response::Pieces(Pieces::default()), &[]),
            Request::Foresee { .. } => answer(&Response::Warnings(Vec::new()), &[]),
            // No test asks for these of a false worker.
            Request::Letters { .. } | Request::PictureOf { .. } => {
                answer(&Response::Cancelled, &[]);
            }
            Request::BoxesAbove { .. } => answer(&Response::Boxes(Vec::new()), &[]),
            Request::Picture { .. } => answer(
                &Response::Bitmap {
                    width: 1,
                    height: 1,
                },
                &[0; 4],
            ),
            Request::PageLayers { .. } => answer(
                &Response::Layers(PageLayers {
                    multiply: false,
                    above: true,
                    exact: true,
                }),
                &[],
            ),
            Request::TextLines { .. } => answer(
                &Response::Text(PageText {
                    lines: Vec::new(),
                    complete: true,
                }),
                &[],
            ),
        }
    }
}

fn answer(response: &Response, body: &[u8]) {
    write_frame(&mut stdout().lock(), response, body).unwrap();
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

/// Until the test has made this file beside the one asked about. Not for ever: a test that fails waits for
/// its workers.
fn wait_for_the_test(path: &Path, signal: &str) {
    let start = Instant::now();
    while !path.with_file_name(signal).exists() && start.elapsed() < Duration::from_secs(60) {
        thread::sleep(Duration::from_millis(5));
    }
}

/// With the file `held`: says that this work has begun, with the file `begun-<work>`, and goes on when the
/// test makes `go-on-<work>`. So a test knows who is working, and until when, however slow the computer is.
fn hold(path: &Path, work: &str) {
    if stem(path) == "held" {
        fs::write(path.with_file_name(format!("begun-{work}")), "").unwrap();
        wait_for_the_test(path, &format!("go-on-{work}"));
    }
}

fn misbehave(path: &Path) {
    match stem(path) {
        "crash" => process::abort(),
        "hang" => thread::sleep(Duration::from_secs(600)),
        "nonsense" => println!("this is not a frame, and it is long enough to be read as one"),
        _ => {}
    }
}

/// The file contains its number of pages.
fn info(path: &Path) -> DocInfo {
    let pages = fs::read_to_string(path).unwrap().trim().parse().unwrap();
    let size = PageSize {
        width: 595.0,
        height: 842.0,
    };
    DocInfo {
        pages: vec![size; pages],
        encrypted: false,
        restricted: false,
        damaged: false,
        signed: false,
        pdfa: false,
        tagged: false,
        needs_adobe: false,
    }
}

/// Draws pages as PDF to images does, when the name of the file asks for it: `stuck` never
/// ends page 8, `steady` takes a while for each one, `late` a long time before the first.
fn draw_pages(run: &RunRequest) -> Option<Response> {
    let path = &run.inputs[0].path;
    let pause = |millis| thread::sleep(Duration::from_millis(millis));
    let name = stem(path);
    if run.tool != ToolId::PdfToImages || !["stuck", "steady", "late"].contains(&name) {
        return None;
    }
    if name == "late" {
        pause(2500);
    }
    let pages = run
        .pages
        .clone()
        .unwrap_or(0..info(path).pages.len() as u32);
    let total = pages.len() as u32;
    let progress = |done| answer(&Response::Progress { done, total }, &[]);
    progress(0);
    let mut files = Vec::new();
    for (done, page) in (1..).zip(pages) {
        if name == "stuck" && page == 7 {
            pause(600_000);
        }
        if name == "steady" {
            pause(300);
        }
        let temp_name = format!("{}{}.pdf", run.temp_prefix, files.len());
        fs::write(run.temp_dir.join(&temp_name), "drawn").unwrap();
        files.push(ProducedFile {
            temp_name,
            suffix: Suffix::Page(page + 1),
            ext: "pdf".into(),
        });
        progress(done);
    }
    Some(Response::Done {
        files,
        notices: Vec::new(),
    })
}

fn run_tool(run: &RunRequest) -> Response {
    if let Some(response) = draw_pages(run) {
        return response;
    }
    let mut files = Vec::new();
    let mut write = |suffix, content: String| {
        let temp_name = format!("{}{}.pdf", run.temp_prefix, files.len());
        fs::write(run.temp_dir.join(&temp_name), content).unwrap();
        files.push(ProducedFile {
            temp_name,
            suffix,
            ext: "pdf".into(),
        });
    };

    let path = &run.inputs[0].path;
    match &run.pages {
        Some(pages) => {
            for page in pages.clone() {
                write(Suffix::Page(page + 1), process::id().to_string());
                if stem(path) == "crash-later" && page == 5 {
                    process::abort();
                }
            }
        }
        None => write(Suffix::Tool, "result".into()),
    }
    answer(&Response::Progress { done: 1, total: 2 }, &[]);
    if stem(path).starts_with("slow") {
        thread::sleep(Duration::from_millis(100));
    }
    if stem(path) == "silent" {
        thread::sleep(Duration::from_millis(2500));
    }
    if stem(path).starts_with("waits") {
        wait_for_the_test(path, "go-on");
    }
    misbehave(path);
    if ["refused", "waits-refused"].contains(&stem(path)) {
        return Response::Failed(PdfError::new(ErrorCode::DamagedPdf, "refused"));
    }
    if stem(path) == "thief" {
        files[0].temp_name = "../victim.txt".into();
    }
    Response::Done {
        files,
        notices: vec![Notice::ImagesSkipped(1)],
    }
}
