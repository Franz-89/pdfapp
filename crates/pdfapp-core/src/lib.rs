//! The part of the app that every interface shares: which tools exist and what they accept,
//! running jobs, naming the results, and every text shown to people.
//!
//! PDFs are never opened here. [`Engine`] starts `pdfapp-worker` processes and talks to them
//! through [`protocol`], so a broken or hostile file can only take down a worker.

pub mod area;
pub mod catalog;
pub mod engine;
pub mod error;
pub mod job;
pub mod naming;
pub mod notice;
pub mod options;
pub mod pages;
pub mod protocol;
mod query;
mod sandbox;
pub mod settings;
mod stamp;
pub mod texts;

pub use area::{Area, Layer, PageBoxes, PageLayers, PageText, Point, Quad, TextLine};
pub use catalog::{
    Accepts, Grouping, OptionKind, OptionSpec, ToolId, ToolSpec, When, all_tools, tools,
};
pub use engine::{Engine, EngineConfig, JobHandle};
pub use error::{ErrorCode, PdfError};
pub use job::{Bitmap, DocInfo, FileOutcome, InputFile, JobEvent, JobSpec, PageSize, Secret};
pub use naming::Suffix;
pub use notice::Notice;
pub use options::{OptionValue, Options};
pub use pages::PageRef;
pub use pdfapp_page::EditList;
pub use protocol::{MOST_COPIED, PageChanges};
pub use query::Query;
pub use sandbox::{OWN_PREFIX, Sandbox};
pub use settings::Settings;
pub use stamp::Stamp;
pub use texts::Lang;

/// The name shown to people. It is still to be chosen: this is the only place to change it.
pub const APP_NAME: &str = "pdfapp";
