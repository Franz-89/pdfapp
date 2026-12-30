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
                answer(&Response::Info(info(&input.path)), &[]);
            }
            Request::Render { input, max_px, .. } => {
                misbehave(&input.path);
                if stem(&input.path) == "slow" {
                    thread::sleep(Duration::from_millis(500));
                }
                let pixels = vec![7; if stem(&input.path) == "short" { 3 } else { 16 }];
                let pixels = if stem(&input.path).starts_with("who") || stem(&input.path) == "slow"
                {
                    process::id().to_le_bytes().repeat(4)
                } else {
                    pixels
                };
                answer(
                    &Response::Bitmap {
                        width: 2,
                        height: max_px.min(2),
                    },
                    &pixels,
                );
            }
            Request::RenderArea { input, area } => {
                if stem(&input.path) == "opens" {
                    thread::sleep(Duration::from_millis(1000));
                }
                answer(&Response::Opened, &[]);
                if stem(&input.path) == "opens" {
                    thread::sleep(Duration::from_millis(1000));
                }
                misbehave(&input.path);
                let pixels = area.width as usize * area.height as usize;
                // Which process drew it, and slowly, so that requests meet.
                let rgba = if stem(&input.path) == "slow" {
                    thread::sleep(Duration::from_millis(500));
                    process::id().to_le_bytes().repeat(pixels)
                } else if stem(&input.path) == "who" {
                    process::id().to_le_bytes().repeat(pixels)
                } else {
                    vec![7; pixels * 4]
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

/// Until the test has made the file `go-on` beside this one.
fn wait_for_the_test(path: &Path) {
    let start = Instant::now();
    while !path.with_file_name("go-on").exists() && start.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(5));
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
        wait_for_the_test(path);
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
