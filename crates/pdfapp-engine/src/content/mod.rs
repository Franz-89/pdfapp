//! Reads what a page is made of, so that it can be changed: its operations with the place of their
//! bytes, every letter and image with where it is seen and which operation draws it.
//!
//! PDFium reads pages too, but does not say where in the content something comes from, and damages
//! pages when it writes them. It only draws.
//!
//! Nothing here fails for what a content says: what cannot be understood is left out, and what is
//! too much ends the reading, which [`PageContent::is_complete`] tells.

pub mod bytes;
pub mod font;
mod layers;
mod operands;
mod operations;
mod resources;
mod state;
#[cfg(test)]
mod tests;
mod walk;

use std::collections::HashMap;
use std::rc::Rc;

use pdfapp_core::PdfError;
use pdfapp_page::{Matrix, Point, Quad};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use self::font::{Code, Font};
use self::layers::Layers;
pub use self::operands::{Operand, Operands};
pub use self::operations::{Operation, Part, Stream};
pub use self::resources::Space;
pub use self::state::{Color, Paint, State};
use crate::assemble::object::{Id, id};
use crate::document::{self, array, dict};
use crate::edits::{not_editable, place};

/// Reads the pages of a document. It keeps the fonts, which many pages share.
pub struct ContentReader {
    pages: Vec<QPdfDictionary>,
    layers: Layers,
    fonts: HashMap<Id, Rc<Font>>,
}

/// What is painted on a page. The numbers in it are indexes in its lists, and are the same each
/// time the same page is read.
pub struct PageContent {
    /// The first is the content of the page, the others are the forms that it draws.
    pub streams: Vec<Rc<Stream>>,
    /// Each time a content is drawn: a form can be drawn more than once. The first is the page.
    pub runs: Vec<Run>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// In [`PageContent::streams`].
    pub stream: u32,
    /// The operation that draws the form. `None` for the page.
    pub drawn_by: Option<At>,
}

/// A piece of the content with a name or a meaning, from `BDC` to `EMC`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: At,
    /// The mark around this one.
    pub parent: Option<u32>,
    /// What its letters say to who copies them or listens to them.
    pub actual_text: Option<Rc<str>>,
    /// On a layer that is not shown, or inside such a mark.
    pub is_hidden: bool,
}

/// An operator that shows text.
#[derive(Clone, Debug)]
pub struct Show {
    pub at: At,
    /// Before the operator.
    pub state: State,
    /// In [`PageContent::letters`].
    pub letters: std::ops::Range<u32>,
    /// How much it moves the place of the text, in the units of the text.
    pub advance: f64,
    /// In [`PageContent::marks`].
    pub mark: Option<u32>,
    pub is_hidden: bool,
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
    /// Takes the square from 0 to 1, where every image is, to the page as it is written.
    pub to_page: Matrix,
    pub state: State,
    pub mark: Option<u32>,
    pub is_hidden: bool,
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
        })
    }

    /// A page, 0-based. It fails when its content cannot be taken out of the file.
    pub fn page(&mut self, index: u32) -> Result<PageContent, PdfError> {
        let page = self.pages.get(index as usize);
        let page = page.ok_or_else(|| not_editable(index, "there is no such page"))?;
        let content = content_of(page).map_err(|why| not_editable(index, why))?;
        let resources = document::inherited(page, "/Resources").and_then(dict);
        let to_view = place::reverse(place::to_page(page));
        Ok(walk::page(self, content, resources, to_view))
    }

    /// The font, read once when others can refer to it.
    fn font(&mut self, font: &QPdfDictionary) -> Rc<Font> {
        let Some(id) = id(font) else {
            return Rc::new(Font::read(font));
        };
        let known = self.fonts.entry(id);
        known.or_insert_with(|| Rc::new(Font::read(font))).clone()
    }
}

fn content_of(page: &QPdfDictionary) -> Result<Stream, &'static str> {
    let Some(content) = page.get("/Contents") else {
        return Ok(Stream::default());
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
        let piece = bytes::decoded(object).ok_or("it is broken, or too long")?;
        length += piece.len();
        if length > walk::MOST_BYTES {
            return Err("it is too long");
        }
        pieces.push((id, piece));
    }
    Ok(Stream::new(None, pieces))
}

impl PageContent {
    pub fn stream(&self, at: At) -> &Stream {
        &self.streams[self.runs[at.run as usize].stream as usize]
    }

    pub fn operation(&self, at: At) -> Operation {
        self.stream(at).operations[at.operation as usize]
    }

    pub fn show(&self, letter: &Letter) -> &Show {
        &self.shows[letter.show as usize]
    }

    /// The font of a show, which always has one.
    pub fn font(&self, show: &Show) -> &Font {
        &self.fonts[show.state.font.unwrap_or(0) as usize]
    }

    pub fn letters(&self, show: &Show) -> &[Letter] {
        &self.letters[show.letters.start as usize..show.letters.end as usize]
    }
}

impl Show {
    /// From the units of the text to the page as it is written.
    pub fn to_page(&self) -> Matrix {
        place::compose(self.state.to_page, self.state.text)
    }

    /// How tall the letters are on the page as it is written.
    pub fn size(&self) -> f64 {
        let to_page = self.to_page();
        self.state.size.abs() * to_page.c.hypot(to_page.d)
    }
}

impl Image {
    /// Its corners on the page as it is seen, from the top left one of the image.
    pub fn quad(&self, to_view: Matrix) -> Quad {
        let corners = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)];
        Quad(corners.map(|(x, y)| to_view.apply(self.to_page.apply(Point::new(x, y)))))
    }
}
