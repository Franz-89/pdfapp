//! The pages one by one: a document put together from several files, and the pages chosen in one.

mod chooser;
mod editor;
mod edits;
mod selection;

pub(crate) use chooser::Ongoing;
pub use chooser::PageChooser;
pub use editor::PageEditor;
pub(crate) use editor::shifted;
pub(crate) use edits::move_together;
pub use edits::{GridPage, PageChange, PageEdits, PageId};
pub use selection::PageSelection;
