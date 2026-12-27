//! Opens PDFs on behalf of the app, one request at a time. See `pdfapp_core::protocol`.
//!
//! It is not for people: the app starts it, and talks to it through standard input and output.

use std::io::{self, BufReader, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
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

    let (sender, requests) = mpsc::channel();
    thread::spawn(move || {
        // The app has closed, or crashed: nobody else would remove these files.
        if let Some(folder) = read_requests(&sender) {
            remove_abandoned(&folder);
        }
        process::exit(0);
    });

    let mut renderer = Renderer::new();
    for request in requests {
        let (response, body) = answer(&mut renderer, &request)
            .unwrap_or_else(|error| (Response::Failed(error), Vec::new()));
        // If the app is gone, the other thread is about to end the process.
        let _ = send(&response, &body);
    }
    // The other thread has seen the end of the requests: it cleans up and exits.
    loop {
        thread::park();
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
fn read_requests(sender: &mpsc::Sender<Request>) -> Option<PathBuf> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut folder = None;
    while let Ok(Some((request, _))) = protocol::read_frame(&mut input) {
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

fn answer(renderer: &mut Renderer, request: &Request) -> Result<(Response, Vec<u8>), PdfError> {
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
        } => {
            let Bitmap {
                width,
                height,
                rgba,
            } = renderer.render(input, *page, *max_px)?;
            Ok((Response::Bitmap { width, height }, rgba))
        }
    }
}

fn send(response: &Response, body: &[u8]) -> io::Result<()> {
    protocol::write_frame(&mut io::stdout().lock(), response, body)
}
