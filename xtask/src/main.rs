//! Chores of the repository: `cargo xtask <chore>`.

mod areas;
mod bench;
mod check;
mod cli_archive;
mod corpus;
mod corpus_test;
mod edited;
mod inputs;
mod licenses;
mod pdfium;
mod pictures;
mod windows_imports;
mod windows_package;
mod worker;

use pdfapp_core::ToolId;

/// The tools that may still answer "not implemented". Remove one when it arrives: from then on
/// that answer is a failure.
pub const NOT_YET: &[ToolId] = &[];

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage: cargo xtask <chore>

Chores:
  fetch-pdfium   Download the PDFium library for this system into vendor/pdfium
  corpus         Download the public test PDFs into corpus/
  corpus-test    Run every tool over the corpus and check the results
  bench          Measure the speed targets
  licenses       Collect the license texts of what the command line and the worker contain
  cli-archive    Make the archive with the command line alone, for this system, in target/dist
  windows-package
                 Build the installer and the zip for this processor. Only on Windows, with
                 Inno Setup: ISCC names its compiler when it is not in the usual place";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["fetch-pdfium"] => pdfium::fetch(),
        ["corpus"] => corpus::fetch(),
        ["corpus-test", ..] => corpus_test::run(&args[1..]),
        ["bench", ..] => bench::run(&args[1..]),
        ["cli-archive"] => cli_archive::make(),
        ["licenses"] => licenses::collect(None, licenses::Programs::CommandLine),
        ["licenses", folder] => {
            licenses::collect(Some(Path::new(folder)), licenses::Programs::CommandLine)
        }
        ["windows-package"] => windows_package::make(),
        [check::CHORE, path] => check::run(Path::new(path)),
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
