//! Opens PDFs on behalf of the app, one request at a time. See `pdfapp_core::protocol`.
//!
//! It is not for people: the app starts it, and talks to it through standard input and output.

use std::io::{self, BufReader, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use std::{fs, process, thread};

use pdfapp_core::protocol::{self, Request, Response};
use pdfapp_core::{Bitmap, PdfError};
use pdfapp_engine::Renderer;

fn main() -> ExitCode {
    if io::stdin().is_terminal() {
        eprintln!("This program is a part of {}.", pdfapp_core::APP_NAME);
        return ExitCode::from(2);
    }

    allow_many_open_files();

    // Before any request: what a file does to this process cannot be taken for a failure to start.
    let _ = send(&Response::Ready, &[]);

    let (sender, requests) = mpsc::channel();
    // Set when the request being answered is not wanted any more.
    let dropped = Arc::new(AtomicBool::new(false));
    let told = dropped.clone();
    thread::spawn(move || {
        // The app has closed, or crashed: nobody else would remove these files.
        if let Some(folder) = read_requests(&sender, &told) {
            remove_abandoned(&folder);
        }
        process::exit(0);
    });

    let mut renderer = Renderer::new();
    while let Some(request) = next_request(&requests, &mut renderer, IDLE) {
        let (response, body) = answer(&mut renderer, &request, &dropped)
            .unwrap_or_else(|error| (Response::Failed(error), Vec::new()));
        // If the app is gone, the other thread is about to end the process.
        let _ = send(&response, &body);
    }
    // The other thread has seen the end of the requests: it cleans up and exits.
    loop {
        thread::park();
    }
}

/// A tool keeps all its files open until the result is written. Apps on a Mac start with room for
/// only 256, far fewer than what the system allows on request. If it does not work, a job with
/// too many files says so.
#[cfg(unix)]
fn allow_many_open_files() {
    // macOS refuses more than this, even when it says that there is no limit.
    const ENOUGH: libc::rlim_t = 10_240;
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both functions only use the structure, which lives until the end.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 {
            let wanted = ENOUGH.min(limit.rlim_max);
            if limit.rlim_cur < wanted {
                limit.rlim_cur = wanted;
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            }
        }
    }
}

/// The C library, which qpdf reads files with, has room for only 512.
#[cfg(windows)]
fn allow_many_open_files() {
    unsafe extern "C" {
        fn _setmaxstdio(new_max: i32) -> i32;
    }
    // SAFETY: a function of the C runtime that takes a number, called before any file is open.
    // 8192 is the largest number it accepts.
    unsafe { _setmaxstdio(8192) };
}

/// How long a drawn document stays open when nothing happens.
const IDLE: Duration = Duration::from_secs(10);

/// Waits for the next request. After a while it closes the document that was drawn last: an open
/// file keeps its disk from being ejected.
fn next_request(
    requests: &mpsc::Receiver<Request>,
    renderer: &mut Renderer,
    idle: Duration,
) -> Option<Request> {
    match requests.recv_timeout(idle) {
        Ok(request) => Some(request),
        Err(RecvTimeoutError::Disconnected) => None,
        Err(RecvTimeoutError::Timeout) => {
            renderer.close();
            requests.recv().ok()
        }
    }
}

/// The tool may still be writing, and Windows does not delete an open file: keeps trying until
/// the tool ends, for a while.
fn remove_abandoned(folder: &Path) {
    for _ in 0..500 {
        if fs::remove_dir_all(folder).is_ok() || !folder.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Passes the requests on until the app closes its side. Returns the folder of the temporary
/// files of the last request.
fn read_requests(sender: &mpsc::Sender<Request>, dropped: &AtomicBool) -> Option<PathBuf> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut folder = None;
    while let Ok(Some((request, _))) = protocol::read_frame::<Request>(&mut input) {
        // Read here, while the main thread is busy drawing. Nothing else is sent before the
        // answer, so it cannot be about another request.
        if matches!(request, Request::Cancel) {
            dropped.store(true, Ordering::Relaxed);
            continue;
        }
        dropped.store(false, Ordering::Relaxed);
        folder = match &request {
            Request::Run(run) => Some(run.temp_dir.clone()),
            _ => None,
        };
        if sender.send(request).is_err() {
            break;
        }
    }
    folder
}

fn answer(
    renderer: &mut Renderer,
    request: &Request,
    dropped: &AtomicBool,
) -> Result<(Response, Vec<u8>), PdfError> {
    let mut dropped = || dropped.load(Ordering::Relaxed);
    let cancelled = (Response::Cancelled, Vec::new());
    // Its file, and for what a person changes also the page, which is taken out of it.
    let of_a_page = match request {
        Request::RenderArea {
            input,
            area,
            changes,
        } => Some((input, (!changes.list.is_empty()).then_some(area.page))),
        Request::PageLayers { input, .. } | Request::TextLines { input, .. } => Some((input, None)),
        Request::Letters { input, piece } | Request::PictureOf { input, piece, .. } => {
            Some((input, Some(piece.page.0)))
        }
        Request::Foresee { input, page, .. } | Request::Pieces { input, page } => {
            Some((input, Some(*page)))
        }
        _ => None,
    };
    if let Some((input, original)) = of_a_page {
        if dropped() {
            return Ok(cancelled);
        }
        match original {
            Some(page) => renderer.open_original(input, page)?,
            None => renderer.open_for_areas(input)?,
        }
        let _ = send(&Response::Opened, &[]);
        if dropped() {
            return Ok(cancelled);
        }
    }
    match request {
        Request::Run(run) => {
            // A tool may need the memory of the document left open by the previews.
            renderer.close();
            let outcome = pdfapp_engine::run(run, &mut |done, total| {
                let _ = send(&Response::Progress { done, total }, &[]);
            })?;
            let files = outcome.produced_files();
            let notices = outcome.notices;
            Ok((Response::Done { files, notices }, Vec::new()))
        }
        Request::Inspect { input } => {
            let info = pdfapp_engine::inspect(input)?;
            Ok((Response::Info(info), Vec::new()))
        }
        Request::Render {
            input,
            page,
            max_px,
            changes,
        } => {
            let Bitmap {
                width,
                height,
                rgba,
            } = renderer.render_with(input, *page, *max_px, changes)?;
            Ok((Response::Bitmap { width, height }, rgba))
        }
        Request::RenderArea {
            input,
            area,
            changes,
        } => {
            let drawn = renderer.render_changed(input, *area, changes, &mut dropped)?;
            let Some(Bitmap {
                width,
                height,
                rgba,
            }) = drawn
            else {
                return Ok(cancelled);
            };
            Ok((Response::Bitmap { width, height }, rgba))
        }

        // Taken by the thread that reads.
        Request::Cancel => Ok(cancelled),
        Request::PageLayers { input, page } => {
            let layers = renderer.page_layers(input, *page)?;
            Ok((Response::Layers(layers), Vec::new()))
        }
        Request::Pieces { input, page } => {
            let pieces = renderer.pieces(input, *page)?;
            Ok((Response::Pieces(pieces), Vec::new()))
        }
        Request::Letters { input, piece } => {
            let letters = renderer.letters(input, *piece)?;
            Ok((Response::Letters(letters), Vec::new()))
        }
        Request::PictureOf {
            input,
            piece,
            scale,
            is_copy,
        } => {
            let drawn = if *is_copy {
                renderer.copy_of(input, *piece, *scale)
            } else {
                renderer.picture_of(input, *piece, *scale)
            };
            let Bitmap {
                width,
                height,
                rgba,
            } = drawn?;
            Ok((Response::Bitmap { width, height }, rgba))
        }
        Request::Foresee {
            input,
            page,
            changes,
        } => {
            let warnings = renderer.foresee(input, *page, changes)?;
            Ok((Response::Warnings(warnings), Vec::new()))
        }
        Request::BoxesAbove { input } => {
            let boxes = pdfapp_engine::boxes_above(input)?;
            Ok((Response::Boxes(boxes), Vec::new()))
        }
        Request::Picture { input, max_px } => {
            let Bitmap {
                width,
                height,
                rgba,
            } = renderer.picture(input, *max_px)?;
            Ok((Response::Bitmap { width, height }, rgba))
        }
        Request::TextLines { input, page } => {
            let text = renderer.text_lines(input, *page)?;
            Ok((Response::Text(text), Vec::new()))
        }
    }
}

fn send(response: &Response, body: &[u8]) -> io::Result<()> {
    protocol::write_frame(&mut io::stdout().lock(), response, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_core::InputFile;

    #[test]
    fn a_drawn_document_is_closed_after_a_while() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        fs::write(&path, pdfapp_testkit::numbered(1)).unwrap();
        let input = InputFile::new(path);
        let mut renderer = Renderer::new();
        renderer.render(&input, 0, 10).unwrap();
        let (sender, requests) = mpsc::channel();
        let inspect = || Request::Inspect {
            input: input.clone(),
        };

        sender.send(inspect()).unwrap();
        assert!(next_request(&requests, &mut renderer, Duration::from_secs(20)).is_some());
        assert!(renderer.is_open(), "a request arrived in time");

        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                sender.send(inspect()).unwrap();
            });
            let request = next_request(&requests, &mut renderer, Duration::from_millis(10));
            assert!(request.is_some());
        });
        assert!(!renderer.is_open(), "nothing happened for a while");

        drop(sender);
        assert!(next_request(&requests, &mut renderer, Duration::from_millis(10)).is_none());
    }
}
