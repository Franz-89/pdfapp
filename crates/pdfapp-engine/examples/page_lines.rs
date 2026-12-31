//! Prints the lines of a page, one JSON object each, to look at how letters are joined.
//!
//! ```sh
//! cargo run --release -p pdfapp-engine --example page_lines -- <file> <page, from 1>
//! ```
//!
//! It opens the file in this process: set a limit of time for a stranger's one.

use std::process::ExitCode;
use std::time::Instant;

use pdfapp_core::{InputFile, PdfError};
use pdfapp_engine::content::ContentReader;
use pdfapp_engine::open;
use serde_json::json;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, page] = &args[..] else {
        eprintln!("Usage: page_lines <file> <page>");
        return ExitCode::from(2);
    };
    let page = page.parse::<u32>().unwrap_or(1).saturating_sub(1);
    match print(&InputFile::new(file), page) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.code.as_str());
            ExitCode::FAILURE
        }
    }
}

fn print(input: &InputFile, page: u32) -> Result<(), PdfError> {
    let pdf = open::pdf(input)?;
    let page = ContentReader::new(&pdf)?.page(page)?;
    let start = Instant::now();
    let lines = page.lines();
    let time = start.elapsed();
    for line in &lines {
        let mut shows: Vec<u32> = line
            .letters
            .iter()
            .map(|one| page.letters[one.letter as usize].show)
            .collect();
        shows.sort_unstable();
        shows.dedup();
        println!(
            "{}",
            json!({
                "id": line.id,
                "text": line.text,
                "quad": line.quad.0.map(|p| [p.x, p.y]),
                "size": line.size,
                "color": format!("{:?}", line.color),
                "is_one_color": line.is_one_color,
                "is_one_size": line.is_one_size,
                "obstacles": format!("{:?}", line.obstacles),
                "operators": shows.len(),
            })
        );
    }
    eprintln!(
        "{} lines in {:.2} ms",
        lines.len(),
        time.as_secs_f64() * 1000.0
    );
    Ok(())
}
