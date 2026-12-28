//! The pages one by one: the results are read page by page.

use std::path::Path;

use crate::harness::{Desktop, measure_pages};
use crate::samples::report_of;

/// Left for who measures the final program.
const THOUSAND: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/thousand.pdf");

#[test]
#[ignore = "needs a desktop"]
fn how_smooth_a_thousand_pages_are() {
    let _desktop = Desktop::take();
    std::fs::write(THOUSAND, report_of(1000)).unwrap();
    println!("in a debug build:\n{}", measure_pages(Path::new(THOUSAND)));
}
