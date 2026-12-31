//! How long images take to be shown and to go in a document: `picture_speed a.png b.jpg`.

use std::env::args;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

use pdfapp_core::InputFile;
use pdfapp_engine::Renderer;
use pdfapp_engine::images::{Layout, image_to_page};
use qpdf::StreamDataMode;

fn main() {
    println!("| Image | MB | 16 pixels | 1024 | 2048 | In a PDF | MB there |");
    println!("|---|---|---|---|---|---|---|");
    for path in args().skip(1).map(PathBuf::from) {
        let bytes = std::fs::metadata(&path).expect("the file is there").len();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        print!("| {name} | {:.1}", bytes as f64 / 1e6);
        let input = InputFile::new(&path);
        for pixels in [16, 1024, 2048] {
            let time = best(|| Renderer::new().picture(&input, pixels).unwrap());
            print!(" | {time:.0} ms");
        }
        let mut size = 0;
        let time = best(|| {
            let pdf = image_to_page(&input, &Layout::default()).unwrap();
            let mut writer = pdf.writer();
            size = writer
                .stream_data_mode(StreamDataMode::Preserve)
                .write_to_memory()
                .unwrap()
                .len();
        });
        println!(" | {time:.0} ms | {:.1} |", size as f64 / 1e6);
    }
}

/// The best of three, in milliseconds.
fn best<T>(mut work: impl FnMut() -> T) -> f64 {
    let times = (0..3).map(|_| {
        let start = Instant::now();
        black_box(work());
        start.elapsed().as_secs_f64() * 1000.0
    });
    times.fold(f64::INFINITY, f64::min)
}
