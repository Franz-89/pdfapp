//! For tests only: writes PDFs in code, so that the repository holds no binary file of unknown
//! origin, and reads back the results.
//!
//! ```
//! use pdfapp_testkit::{Page, PdfBuilder, numbered};
//!
//! let simple = numbered(3); // three A4 pages with "1", "2" and "3" on them
//! let special = PdfBuilder::new()
//!     .page(Page::new("landscape").size(842, 595).rotate(90))
//!     .catalog("/MarkInfo << /Marked true >>")
//!     .build();
//! # assert!(simple.starts_with(b"%PDF") && special.starts_with(b"%PDF"));
//! ```

mod build;
mod check;
mod measure;
mod poppler;

pub use build::{Page, PdfBuilder, RawPdf, numbered, with_endless_page};
pub use check::{Legacy, Permissions, check, encrypt, encrypt_legacy, labels, open, rotations};
pub use measure::{MANY, book, to_measure};
pub use poppler::poppler;
