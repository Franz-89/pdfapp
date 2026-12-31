//! Reads what a page is made of, so that it can be changed: its operations with the place of their
//! bytes, every letter and image with where it is seen and which operation draws it.
//!
//! PDFium reads pages too, but does not say where in the content something comes from, and damages
//! pages when it writes them. It only draws.
//!
//! Nothing here fails for what a content says: what cannot be understood is left out, and what is
//! too much ends the reading, which [`PageContent::is_complete`] tells.

mod blocks;
pub mod bytes;
pub mod font;
mod layers;
#[cfg(test)]
mod line_tests;
pub mod lines;
pub mod obstacles;
mod operands;
mod operations;
pub mod pieces;
mod reading;
pub(crate) mod resources;
mod state;
#[cfg(test)]
pub(crate) mod tests;
mod walk;

use std::collections::HashMap;
use std::rc::Rc;

use pdfapp_core::PdfError;
use pdfapp_page::{Matrix, Point, Quad, Rect};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

pub use self::blocks::Blocks;
use self::bytes::Budget;
use self::font::{Code, Font};
use self::layers::Layers;
pub use self::operands::{Operand, Operands};
pub use self::operations::{Operation, Part, Stream};
use self::resources::Resources;
pub use self::resources::Space;
pub use self::state::{Color, Paint, State};
use crate::assemble::object::{Id, id, is_exact};
use crate::document::{self, array, dict};
use crate::edits::{not_editable, place};

/// Reads the pages of a document. It keeps the fonts, which many pages share.
pub struct ContentReader {
    pages: Vec<QPdfDictionary>,
    layers: Layers,
    fonts: HashMap<Id, Rc<Font>>,
    /// For the page that is being read.
    budget: Budget,
}

/// What is painted on a page. The numbers in it are indexes in its lists, and are the same each
/// time the same page is read.
pub struct PageContent {
    /// Of the page, from 0.
    pub index: u32,
    /// The first is the content of the page, the others are the forms that it draws.
    pub streams: Vec<Rc<Stream>>,
    /// Each time a content is drawn: a form can be drawn more than once. The first is the page.
    pub runs: Vec<Run>,
    /// What the names in the contents stand for. The first are those of the page.
    pub resources: Vec<Option<QPdfObject>>,
    /// Those of the page are written where other pages can find them too.
    pub inherits_resources: bool,
    pub fonts: Vec<Rc<Font>>,
    pub marks: Vec<Mark>,
    pub shows: Vec<Show>,
    /// Those of a show are one after the other.
    pub letters: Vec<Letter>,
    pub images: Vec<Image>,
    /// From the bottom to the top.
    pub painted: Vec<Painted>,
    /// From the page as it is written to the page as it is seen, in points.
    pub to_view: Matrix,
    /// What is shown of the page as it is written.
    pub sides: Rect,
    /// When not, there is more on the page than what is read.
    pub is_complete: bool,
}

/// An operation, in one of the times it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct At {
    /// In [`PageContent::runs`].
    pub run: u32,
    /// In [`Stream::operations`].
    pub operation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    /// In [`PageContent::streams`].
    pub stream: u32,
    /// The operation that draws the form. `None` for the page.
    pub drawn_by: Option<At>,
    /// In [`PageContent::resources`]: those of the form, or else those around it.
    pub resources: u32,
    /// From the units of the content to the page as it is written.
    pub to_page: Matrix,
}

/// A piece of the content with a name or a meaning, from `BDC` to `EMC`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: At,
    /// The mark around this one.
    pub parent: Option<u32>,
    /// What its letters say to who copies them or listens to them.
    pub actual_text: Option<Rc<str>>,
    /// The nearest mark that says it, this one or one around it.
    pub said_by: Option<u32>,
    /// On a layer that is not shown, or inside such a mark.
    pub is_hidden: bool,
}

/// An operator that shows text.
#[derive(Clone, Debug)]
pub struct Show {
    pub at: At,
    /// With what the operator itself does before showing: `'` and `"` go to the next line, and `"` sets
    /// the spaces.
    pub state: State,
    /// How tall the letters of the font are where the size is 1. It is 1 but for some fonts drawn by
    /// contents, which are made of any units.
    pub em: f64,
    /// In [`PageContent::letters`].
    pub letters: std::ops::Range<u32>,
    /// How much it moves the place of the text, in the units of the text.
    pub advance: f64,
    /// In [`PageContent::marks`].
    pub mark: Option<u32>,
    pub is_hidden: bool,
    /// Its place in [`PageContent::painted`].
    pub painted: u32,
}

#[derive(Clone, Debug)]
pub struct Letter {
    /// In [`PageContent::shows`].
    pub show: u32,
    /// The element of the array of `TJ`, numbers included. 0 for the other operators.
    pub element: u32,
    /// Where its code starts in that text, in bytes.
    pub offset: u32,
    pub code: Code,
    pub characters: Option<Rc<str>>,
    /// Of the letter alone, 1 being the size of the text. Its height in a vertical font.
    pub width: f64,
    /// From the start of the show, in the units of the text.
    pub along: f64,
    /// How much it moves the next one, with the spaces.
    pub advance: f64,
    /// The two ends of its base line, on the page as it is written.
    pub start: Point,
    pub end: Point,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub at: At,
    /// `None` when it is written in the content, or in its resources.
    pub object: Option<Id>,
    /// Columns and rows, as the image says.
    pub pixels: (u32, u32),
    /// It has no colors: it is filled with that of the state.
    pub is_stencil: bool,
    /// Takes the square from 0 to 1, where every image is, to the page as it is written.
    pub to_page: Matrix,
    pub state: State,
    pub mark: Option<u32>,
    pub is_hidden: bool,
    /// Its place in [`PageContent::painted`].
    pub painted: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Painted {
    Show(u32),
    Image(u32),
}

impl ContentReader {
    pub fn new(pdf: &QPdf) -> Result<ContentReader, PdfError> {
        Ok(ContentReader {
            pages: document::pages(pdf)?,
            layers: Layers::of(pdf),
            fonts: HashMap::new(),
            budget: Budget::default(),
        })
    }

    /// A page, 0-based. It fails when its content cannot be taken out of the file.
    pub fn page(&mut self, index: u32) -> Result<PageContent, PdfError> {
        let page = self.pages.get(index as usize);
        let page = page.ok_or_else(|| not_editable(index, "there is no such page"))?;
        self.budget = Budget::default();
        let content = content_of(page, &self.budget).map_err(|why| not_editable(index, why))?;
        let resources = document::inherited(page, "/Resources");
        let inherits_resources = resources.is_some() && !page.has("/Resources");
        let to_view = place::reverse(place::to_page(page));
        let [left, bottom, right, top] = document::visible_box(page);
        let sides = Rect::new(left, bottom, right, top);
        let start = PageContent {
            index,
            streams: vec![Rc::new(content)],
            runs: vec![Run {
                stream: 0,
                drawn_by: None,
                resources: 0,
                to_page: Matrix::IDENTITY,
            }],
            resources: vec![resources],
            inherits_resources,
            fonts: Vec::new(),
            marks: Vec::new(),
            shows: Vec::new(),
            letters: Vec::new(),
            images: Vec::new(),
            painted: Vec::new(),
            to_view,
            sides,
            is_complete: true,
        };
        Ok(walk::page(self, start))
    }

    /// The font, read once when others can refer to it.
    fn font(&mut self, font: &QPdfDictionary) -> Rc<Font> {
        let Some(id) = id(font) else {
            return Rc::new(Font::read(font, &self.budget));
        };
        let budget = &self.budget;
        let known = self.fonts.entry(id);
        known
            .or_insert_with(|| Rc::new(Font::read(font, budget)))
            .clone()
    }
}

fn content_of(page: &QPdfDictionary, budget: &Budget) -> Result<Stream, &'static str> {
    let Some(content) = page.get("/Contents") else {
        return Ok(Stream::new(None, Vec::new()));
    };
    let objects: Vec<QPdfObject> = match array(content.clone()) {
        Some(all) => all.iter().collect(),
        None => vec![content],
    };
    let mut pieces = Vec::new();
    let mut length = 0;
    for object in objects {
        if object.get_type() != QPdfObjectType::Stream {
            continue;
        }
        let id = id(&object);
        let piece = bytes::decoded(object, bytes::MOST, budget);
        let piece = piece.ok_or("it is broken, or too long")?;
        length += piece.len();
        if length > walk::MOST_BYTES {
            return Err("it is too long");
        }
        pieces.push((id, piece));
    }
    Ok(Stream::new(None, pieces))
}

impl PageContent {
    /// The letters joined into lines, as a person sees them.
    pub fn lines(&self) -> Vec<lines::Line> {
        lines::of(self)
    }

    pub fn stream(&self, at: At) -> &Stream {
        self.stream_of(at.run)
    }

    pub fn stream_of(&self, run: u32) -> &Stream {
        &self.streams[self.runs[run as usize].stream as usize]
    }

    pub fn resources_of(&self, run: u32) -> Option<&QPdfObject> {
        self.resources[self.runs[run as usize].resources as usize].as_ref()
    }

    /// What a name, without its slash, stands for in a run. PDFium looks in the page too.
    pub fn find(&self, run: u32, part: &str, name: &[u8]) -> Option<QPdfObject> {
        let in_run =
            |run| Resources::new(self.resources_of(run).cloned().and_then(dict)).find(part, name);
        in_run(run).or_else(|| in_run(0))
    }

    /// The name, with its slash, that a run has for an object.
    pub fn name_of(&self, run: u32, part: &str, object: &QPdfObject) -> Option<String> {
        let wanted = id(object)?;
        let names = self
            .resources_of(run)
            .cloned()
            .and_then(dict)?
            .get(part)
            .and_then(dict)?;
        let mut keys = names.keys().into_iter();
        keys.find(|key| is_exact(key) && names.get(key).and_then(|one| id(&one)) == Some(wanted))
    }

    pub fn operation(&self, at: At) -> Operation {
        self.stream(at).operations[at.operation as usize]
    }

    /// Whether two paints look the same. Those without a color that can be said are the same when
    /// they are written in the same way.
    pub fn is_same_paint(&self, a: &Paint, b: &Paint) -> bool {
        let written = |at: Option<At>| {
            let at = at?;
            let bytes = &self.stream(at).bytes[self.operation(at).range()];
            Some((self.runs[at.run as usize].stream, bytes))
        };
        let whole = |paint: &Paint| {
            (
                written(paint.space.map(|space| space.0)),
                written(paint.set),
            )
        };
        a.color == b.color && (a.color.is_some() || whole(a) == whole(b))
    }

    pub fn show(&self, letter: &Letter) -> &Show {
        &self.shows[letter.show as usize]
    }

    /// The font of a show, which always has one.
    pub fn font(&self, show: &Show) -> &Font {
        &self.fonts[show.state.font.unwrap_or(0) as usize]
    }

    /// How many times a content is drawn on this page. Other pages can draw it too.
    pub fn times_drawn(&self, stream: u32) -> usize {
        self.runs.iter().filter(|run| run.stream == stream).count()
    }

    pub fn letters(&self, show: &Show) -> &[Letter] {
        &self.letters[show.letters.start as usize..show.letters.end as usize]
    }
}

impl Show {
    /// What a person sees its letters in.
    pub fn paint(&self) -> &Paint {
        match self.state.mode {
            1 | 5 => &self.state.stroke,
            _ => &self.state.fill,
        }
    }

    /// Nothing is seen of its letters, whatever is behind them: they have no ink, or are wholly
    /// transparent.
    pub fn is_invisible(&self) -> bool {
        let state = &self.state;
        let is_nothing = |paint: &Paint, alpha: f64| {
            alpha == 0.0 || matches!(paint.space, Some((_, Space::Nothing)))
        };
        let fill = is_nothing(&state.fill, state.fill_alpha);
        let stroke = is_nothing(&state.stroke, state.stroke_alpha);
        match state.mode {
            0 | 4 => fill,
            1 | 5 => stroke,
            2 | 6 => fill && stroke,
            3 => true,
            // Only a clip, for what comes after.
            _ => false,
        }
    }

    /// From the units of the text to the page as it is written.
    pub fn to_page(&self) -> Matrix {
        place::compose(self.state.to_page, self.state.text)
    }

    /// How tall the letters are on the page as it is written.
    pub fn size(&self) -> f64 {
        let to_page = self.to_page();
        self.state.size.abs() * self.em * to_page.c.hypot(to_page.d)
    }
}

impl Image {
    /// The box of what is seen of it, on the page as it is seen. `None` when it is all cut.
    ///
    /// When it is slanted, or its crop is not a box, less than this can be seen.
    pub fn seen(&self, page: &PageContent) -> Option<Rect> {
        let whole = Quad::from(Rect::new(0.0, 0.0, 1.0, 1.0)).0;
        let whole = Rect::around(whole.map(|corner| self.to_page.apply(corner)))?;
        let clip = self.state.clip.unwrap_or(whole);
        let seen = shared(shared(whole, clip)?, page.sides)?;
        place::around(page.to_view, seen)
    }

    /// The part of the page that it covers, from 0 to 1. A scan covers almost all of it.
    pub fn share_of_page(&self, page: &PageContent) -> f64 {
        let area = |rect: Rect| (rect.right - rect.left) * (rect.bottom - rect.top);
        let all = place::around(page.to_view, page.sides).map_or(0.0, area);
        self.seen(page).map_or(0.0, |seen| area(seen) / all)
    }

    /// Its corners on the page as it is seen, from the top left one of the image.
    pub fn quad(&self, to_view: Matrix) -> Quad {
        let corners = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)];
        Quad(corners.map(|(x, y)| to_view.apply(self.to_page.apply(Point::new(x, y)))))
    }
}

/// What is in both, if anything.
fn shared(a: Rect, b: Rect) -> Option<Rect> {
    let (left, top) = (a.left.max(b.left), a.top.max(b.top));
    let (right, bottom) = (a.right.min(b.right), a.bottom.min(b.bottom));
    (left < right && top < bottom).then(|| Rect::new(left, top, right, bottom))
}
