//! Chores of the repository: `cargo xtask <chore>`.

mod pdfium;

use std::process::ExitCode;

const USAGE: &str = "Usage: cargo xtask <chore>

Chores:
  fetch-pdfium   Download the PDFium library for this system into vendor/pdfium";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["fetch-pdfium"] => pdfium::fetch(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}
