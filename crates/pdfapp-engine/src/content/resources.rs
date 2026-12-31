//! What the names in a content stand for.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use pdfapp_page::Matrix;
use qpdf::{QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use super::budget::Budget;
use super::font::on_one_line;
use super::layers::Layers;
use super::walk::text_string;
use crate::assemble::object::{Id, id, is_name, name, string};
use crate::document::{array, dict, number};

/// The resources of a page or of a form, each looked for only once.
#[derive(Default)]
pub struct Resources {
    all: Option<QPdfDictionary>,
    drawings: HashMap<Vec<u8>, Option<Rc<Drawing>>>,
    looks: HashMap<Vec<u8>, Option<Rc<Look>>>,
    properties: HashMap<Vec<u8>, Option<Rc<Properties>>>,
    spaces: HashMap<Vec<u8>, Space>,
    /// In [`PageContent::fonts`](super::PageContent::fonts).
    pub fonts: HashMap<Vec<u8>, u32>,
}

/// What `Do` paints.
pub enum Drawing {
    Image(Picture),
    Form(Box<Form>),
}

pub struct Picture {
    pub object: Option<Id>,
    /// Columns and rows.
    pub pixels: (u32, u32),
    pub is_stencil: bool,
    /// Parts of it are not seen, as it says itself.
    pub has_mask: bool,
    /// The same for images whose colors are written in the same way.
    pub colors: u64,
    pub is_hidden: bool,
}

pub struct Form {
    pub id: Option<Id>,
    pub content: QPdfObject,
    pub resources: Option<QPdfObject>,
    pub matrix: Matrix,
    /// Left, bottom, right, top: nothing outside is seen.
    pub sides: Option<[f64; 4]>,
    pub is_hidden: bool,
}

/// An entry of `/ExtGState`, only what changes a letter.
#[derive(Default)]
pub struct Look {
    pub font: Option<(QPdfDictionary, f64)>,
    pub fill_alpha: Option<f64>,
    pub stroke_alpha: Option<f64>,
    pub line_width: Option<f64>,
    /// Mixes its color with what is below in a way of its own.
    pub is_blended: Option<bool>,
    /// A drawing says how much each point is seen.
    pub is_masked: Option<bool>,
}

/// An entry of `/Properties`, for marked content.
pub struct Properties {
    /// `/ActualText`, the same for all the marks that have it.
    pub actual_text: Option<Rc<str>>,
    pub is_hidden: bool,
}

/// How many numbers a color has, and what they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Gray,
    Rgb,
    Cmyk,
    /// The ink called `None`: nothing is seen of what it paints.
    Nothing,
    Other,
}

impl Resources {
    pub fn new(all: Option<QPdfDictionary>) -> Resources {
        Resources {
            all,
            ..Resources::default()
        }
    }

    pub fn find(&self, part: &str, name: &[u8]) -> Option<QPdfObject> {
        // The `qpdf` crate takes names as text, and ends them at a zero.
        let name = std::str::from_utf8(name).ok()?;
        if name.contains('\0') {
            return None;
        }
        let part = self.all.as_ref()?.get(part).and_then(dict)?;
        part.get(&format!("/{name}"))
    }

    pub fn drawing(
        &mut self,
        name: &[u8],
        layers: &Layers,
        budget: &Budget,
    ) -> Option<Rc<Drawing>> {
        if let Some(known) = self.drawings.get(name) {
            return known.clone();
        }
        let found = self.find("/XObject", name);
        let found = found.and_then(|object| Drawing::of(object, layers, budget).map(Rc::new));
        self.drawings.insert(name.to_vec(), found.clone());
        found
    }

    pub fn look(&mut self, name: &[u8]) -> Option<Rc<Look>> {
        if let Some(known) = self.looks.get(name) {
            return known.clone();
        }
        let found = self.find("/ExtGState", name).and_then(dict);
        let found = found.map(|state| Rc::new(Look::of(&state)));
        self.looks.insert(name.to_vec(), found.clone());
        found
    }

    pub fn properties(
        &mut self,
        name: &[u8],
        layers: &Layers,
        budget: &Budget,
    ) -> Option<Rc<Properties>> {
        if let Some(known) = self.properties.get(name) {
            return known.clone();
        }
        let found = self.find("/Properties", name).map(|entry| {
            let is_hidden = layers.hide(&entry, budget);
            let text = dict(entry).and_then(|entries| entries.get("/ActualText"));
            Rc::new(Properties {
                actual_text: text
                    .and_then(|text| string(&text))
                    .filter(|text| budget.keep(text.len()))
                    .map(|text| on_one_line(&text_string(&text)).into()),
                is_hidden,
            })
        });
        self.properties.insert(name.to_vec(), found.clone());
        found
    }

    pub fn space(&mut self, name: &[u8]) -> Space {
        match name {
            b"DeviceGray" | b"G" => return Space::Gray,
            b"DeviceRGB" | b"RGB" => return Space::Rgb,
            b"DeviceCMYK" | b"CMYK" => return Space::Cmyk,
            _ => {}
        }
        if let Some(known) = self.spaces.get(name) {
            return *known;
        }
        let space = self
            .find("/ColorSpace", name)
            .map_or(Space::Other, space_of);
        self.spaces.insert(name.to_vec(), space);
        space
    }
}

/// The device spaces, and those that a profile describes with as many numbers.
fn space_of(object: QPdfObject) -> Space {
    let (kind, second) = match array(object.clone()) {
        Some(parts) => (parts.get(0), parts.get(1)),
        None => (Some(object), None),
    };
    match kind.and_then(|kind| name(&kind)).as_deref() {
        Some("/DeviceGray") => Space::Gray,
        Some("/DeviceRGB") => Space::Rgb,
        Some("/DeviceCMYK") => Space::Cmyk,
        Some("/Separation") if second.as_ref().and_then(name).as_deref() == Some("/None") => {
            Space::Nothing
        }
        Some("/ICCBased") => {
            let profile = second.filter(|one| one.get_type() == QPdfObjectType::Stream);
            let entries = profile.map(|one| QPdfStream::from(one).get_dictionary());
            match entries
                .and_then(|entries| entries.get("/N"))
                .and_then(number)
            {
                Some(1.0) => Space::Gray,
                Some(3.0) => Space::Rgb,
                Some(4.0) => Space::Cmyk,
                _ => Space::Other,
            }
        }
        _ => Space::Other,
    }
}

impl Drawing {
    fn of(object: QPdfObject, layers: &Layers, budget: &Budget) -> Option<Drawing> {
        if object.get_type() != QPdfObjectType::Stream {
            return None;
        }
        let object_id = id(&object);
        let entries = QPdfStream::from(object.clone()).get_dictionary();
        let is_hidden = entries
            .get("/OC")
            .is_some_and(|layer| layers.hide(&layer, budget));
        if is_name(&entries, "/Subtype", "/Image") {
            let side = |key| entries.get(key).and_then(number).unwrap_or(0.0) as u32;
            let is_true =
                |value: QPdfObject| value.get_type() == QPdfObjectType::Boolean && value.as_bool();
            return Some(Drawing::Image(Picture {
                object: object_id,
                pixels: (side("/Width"), side("/Height")),
                is_stencil: entries.get("/ImageMask").is_some_and(is_true),
                has_mask: entries.has("/SMask") || entries.has("/Mask"),
                colors: colors(&entries),
                is_hidden,
            }));
        }
        if !is_name(&entries, "/Subtype", "/Form") {
            return None;
        }
        let matrix = numbers(&entries, "/Matrix").map(matrix);
        Some(Drawing::Form(Box::new(Form {
            id: object_id,
            content: object,
            resources: entries.get("/Resources"),
            matrix: matrix.unwrap_or(Matrix::IDENTITY),
            sides: numbers(&entries, "/BBox"),
            is_hidden,
        })))
    }
}

fn colors(image: &QPdfDictionary) -> u64 {
    let mut hasher = DefaultHasher::new();
    for key in ["/ColorSpace", "/BitsPerComponent", "/Filter", "/Decode"] {
        if let Some(value) = image.get(key) {
            // Two profiles can be the same: then two strips are two pictures, as when in doubt.
            match id(&value) {
                Some(id) => id.hash(&mut hasher),
                None => value.to_binary().hash(&mut hasher),
            }
        }
        key.hash(&mut hasher);
    }
    hasher.finish()
}

impl Look {
    fn of(state: &QPdfDictionary) -> Look {
        let alpha = |key| state.get(key).and_then(number);
        let font = || {
            let font = state.get("/Font").and_then(array)?;
            Some((dict(font.get(0)?)?, font.get(1).and_then(number)?))
        };
        Look {
            font: font(),
            fill_alpha: alpha("/ca"),
            stroke_alpha: alpha("/CA"),
            line_width: alpha("/LW"),
            is_blended: state.get("/BM").map(|mode| {
                let first = array(mode.clone()).and_then(|modes| modes.get(0));
                let mode = name(&first.unwrap_or(mode));
                !matches!(mode.as_deref(), Some("/Normal" | "/Compatible"))
            }),
            is_masked: state.get("/SMask").map(|mask| name(&mask).is_none()),
        }
    }
}

pub fn numbers<const N: usize>(entries: &QPdfDictionary, key: &str) -> Option<[f64; N]> {
    let values = entries.get(key).and_then(array)?;
    let mut numbers = [0.0; N];
    for (index, one) in numbers.iter_mut().enumerate() {
        *one = values.get(index).and_then(number)?;
    }
    Some(numbers)
}

pub fn matrix([a, b, c, d, e, f]: [f64; 6]) -> Matrix {
    Matrix { a, b, c, d, e, f }
}
