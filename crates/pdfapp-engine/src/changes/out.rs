//! Where the changes of a page are gathered, before anything is written.

use std::collections::BTreeMap;
use std::ops::Range;

use pdfapp_page::Rect;
use qpdf::QPdfObject;

use crate::assemble::object::Id;
use crate::content::PageContent;
use crate::document::dict;
use crate::edits::{Resources, Shared};

/// What the changes of a page ask for.
///
/// A run is one of [`PageContent::runs`]: a form that is drawn twice can change in one of them
/// only.
pub struct Out<'a, 'b> {
    /// The fonts and the images that go in the document.
    pub shared: &'a mut Shared<'b>,
    /// Images that the page does not draw any more, where a change took them away.
    pub removed_images: Vec<Id>,
    /// The numbers that the accessibility tags know a content by, whose words were about what is not
    /// there any more.
    pub untold: Vec<Untold>,
    pub(super) runs: BTreeMap<u32, RunOut>,
    pub(super) after: String,
    content: &'a PageContent,
}

/// Something that was marked in the content of a run.
pub struct Untold {
    pub run: u32,
    /// In [`PageContent::marks`].
    pub at: u32,
    /// Its `/MCID`, by which the accessibility tags know it.
    pub mark: Option<f64>,
    /// Nothing else is in the mark, so what describes it goes too.
    pub is_all: bool,
    /// It was a text, which a tag around it can say together with others.
    pub is_text: bool,
}

/// What a run asks for.
#[derive(Default)]
pub(super) struct RunOut {
    pub splices: Vec<(Range<usize>, Vec<u8>)>,
    /// A copy, with what was added.
    pub resources: Option<Resources>,
    pub dropped: Vec<(&'static str, String)>,
    pub is_closed: bool,
    pub sides: Option<Rect>,
}

impl<'a, 'b> Out<'a, 'b> {
    pub(super) fn new(shared: &'a mut Shared<'b>, content: &'a PageContent) -> Out<'a, 'b> {
        Out {
            shared,
            removed_images: Vec::new(),
            untold: Vec::new(),
            runs: BTreeMap::new(),
            after: String::new(),
            content,
        }
    }

    fn run(&mut self, run: u32) -> &mut RunOut {
        self.runs.entry(run).or_default()
    }

    /// Puts bytes in the place of others of the content of a run. An empty range only adds. Those at
    /// the same place stay in the order in which they come. Nothing is saved when two have something
    /// in common.
    pub fn splice(&mut self, run: u32, range: Range<usize>, bytes: impl Into<Vec<u8>>) {
        self.run(run).splices.push((range, bytes.into()));
    }

    /// Lets a run use an object, and gives its name, with the slash. `part` is that of the
    /// resources, such as `/Font`.
    pub fn add(&mut self, run: u32, part: &'static str, object: &QPdfObject) -> String {
        let (pdf, content) = (self.shared.pdf, self.content);
        let resources = self.run(run).resources.get_or_insert_with(|| {
            let around = content.resources_of(run).cloned();
            Resources::copy_of(pdf, around.and_then(dict))
        });
        resources.name(part, object)
    }

    /// A name, with its slash, that a change uses no more after adding another one in its place. It
    /// leaves the resources of the run, unless something else could use it.
    pub fn drop_name(&mut self, run: u32, part: &'static str, name: impl Into<String>) {
        self.run(run).dropped.push((part, name.into()));
    }

    /// Puts the whole content of a run inside `q` and `Q`, for what is added at its ends: what it
    /// leaves open is closed, and what it closes without opening is taken away.
    pub fn close(&mut self, run: u32) {
        self.run(run).is_closed = true;
    }

    /// Lets a form be seen in a larger box, in its own units: the one around all those asked for.
    /// Whoever asks clips the rest of the form to the old one.
    pub fn widen(&mut self, run: u32, sides: Rect) {
        debug_assert_ne!(run, 0, "the page is not a form");
        let known = &mut self.run(run).sides;
        *known = Some(known.map_or(sides, |known| known.and(sides)));
    }

    /// Draws after all that the page has, and before what is added to it, in the units of the page as
    /// it is written, without anything of the state that the page leaves. The names are those of run
    /// 0.
    pub fn draw_after(&mut self, content: &str) {
        self.after.push_str("q\n");
        self.after.push_str(content);
        self.after.push_str("\nQ\n");
    }
}
