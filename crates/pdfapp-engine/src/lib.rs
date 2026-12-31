//! Everything that opens a PDF: the tools, reading what a document is, drawing pages.
//!
//! Only `pdfapp-worker` uses this crate, one process per document at a time. A crash here,
//! from a panic or from the C++ libraries, ends that process and nothing else.
//!
//! To write a tool, implement [`Tool`] in its file in `src/tools/`. See `tools/rotate.rs` for
//! a complete example and `tests/rotate.rs` for its tests.

pub mod assemble;
mod cells;
mod changed;
pub mod changes;
pub mod content;
pub mod damage;
pub mod document;
pub mod edits;
pub mod images;
pub mod inspect;
pub mod open;
mod page_tree;
mod paths;
mod pdf_file;
mod rebuilt;
pub mod render;
pub mod run;
pub mod save;
mod sheet;
mod text;
pub mod tools;

pub use cells::CACHED_CELLS;
pub use inspect::{boxes_above, inspect};
pub use render::Renderer;
pub use run::{Outcome, Produced, RunCx, Tool, run};

// What a tool needs from the core.
pub use pdfapp_core::{ErrorCode, InputFile, Notice, Options, PdfError, Suffix, ToolId};
