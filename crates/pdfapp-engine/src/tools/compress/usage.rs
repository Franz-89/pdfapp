//! How large each image is drawn on the pages.

use std::collections::HashMap;
use std::rc::Rc;

use pdfapp_core::PdfError;
use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use super::content::{self, Operation};
use super::graph::{self, Id};
use crate::document;

/// The largest size at which each image is drawn, as width and height in points. An image
/// that is not in the map is drawn nowhere that could be read.
///
/// When a part of the document cannot be read, the map is empty: an image could be drawn
/// larger there than anywhere else.
pub fn drawn_sizes(pdf: &QPdf) -> Result<HashMap<Id, (f64, f64)>, PdfError> {
    let mut walk = Walk::default();
    for page in document::pages(pdf)? {
        let resources = document::inherited(&page, "/Resources").and_then(document::dict);
        let unit = page
            .get("/UserUnit")
            .and_then(document::number)
            .filter(|&unit| unit > 0.0)
            .unwrap_or(1.0);
        if page.get("/Contents").is_none() {
            continue;
        }
        match page.get_page_content_data() {
            Ok(content) => walk.content(
                &content::operations(&content),
                resources.as_ref(),
                [unit, 0.0, 0.0, unit, 0.0, 0.0],
            ),
            Err(_) => walk.incomplete = true,
        }
    }
    if walk.incomplete {
        walk.sizes.clear();
    }
    Ok(walk.sizes)
}

/// Limits for documents built to never end.
const DEEPEST_FORM: usize = 16;
const MOST_OPERATIONS: usize = 2_000_000;

#[derive(Default)]
struct Walk {
    sizes: HashMap<Id, (f64, f64)>,
    /// A form can be drawn many times: its content is read once.
    forms: HashMap<Id, Rc<Vec<Operation>>>,
    /// The forms being drawn now.
    open: Vec<Id>,
    operations: usize,
    incomplete: bool,
}

/// a b c d e f, as in a PDF.
type Matrix = [f64; 6];

/// The transformation `first`, then `then`.
fn multiply(first: Matrix, then: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [g, h, i, j, k, l] = then;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

impl Walk {
    fn content(
        &mut self,
        operations: &[Operation],
        resources: Option<&QPdfDictionary>,
        start: Matrix,
    ) {
        let xobjects = resources
            .and_then(|resources| resources.get("/XObject"))
            .and_then(document::dict);
        let mut current = start;
        let mut saved = Vec::new();
        for operation in operations {
            self.operations += 1;
            if self.operations > MOST_OPERATIONS {
                self.incomplete = true;
                return;
            }
            match operation {
                Operation::Save => saved.push(current),
                Operation::Restore => current = saved.pop().unwrap_or(current),
                Operation::Transform(matrix) => current = multiply(*matrix, current),
                Operation::Draw(name) => {
                    let object = xobjects.as_ref().and_then(|xobjects| xobjects.get(name));
                    if let Some(object) = object {
                        self.draw(object, resources, current);
                    }
                }
            }
        }
    }

    fn draw(&mut self, object: QPdfObject, resources: Option<&QPdfDictionary>, matrix: Matrix) {
        if object.get_type() != QPdfObjectType::Stream {
            return;
        }
        let id = (object.get_id(), object.get_generation());
        let stream = QPdfStream::from(object);
        let dictionary = stream.get_dictionary();
        match graph::name(dictionary.get("/Subtype")).as_str() {
            "/Image" => {
                // The image fills the unit square.
                let [a, b, c, d, ..] = matrix;
                let (width, height) = (a.hypot(b), c.hypot(d));
                if width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() {
                    let size = self.sizes.entry(id).or_default();
                    *size = (size.0.max(width), size.1.max(height));
                }
            }
            "/Form" => {
                // A form that draws itself is drawn once by readers too.
                if self.open.contains(&id) {
                    return;
                }
                if self.open.len() >= DEEPEST_FORM {
                    self.incomplete = true;
                    return;
                }
                let Some(operations) = self.form(id, &stream) else {
                    self.incomplete = true;
                    return;
                };
                let own = dictionary.get("/Resources").and_then(document::dict);
                let inner = multiply(form_matrix(&dictionary), matrix);
                self.open.push(id);
                self.content(&operations, own.as_ref().or(resources), inner);
                self.open.pop();
            }
            _ => {}
        }
    }

    fn form(&mut self, id: Id, stream: &QPdfStream) -> Option<Rc<Vec<Operation>>> {
        if let Some(found) = self.forms.get(&id) {
            return Some(found.clone());
        }
        // Data that cannot be decoded comes back as it is: do not read it as content.
        if !super::images::only_lossless_filters(&stream.get_dictionary()) {
            return None;
        }
        let data = stream.get_data(StreamDecodeLevel::Specialized).ok()?;
        let operations = Rc::new(content::operations(&data));
        self.forms.insert(id, operations.clone());
        Some(operations)
    }
}

fn form_matrix(dictionary: &QPdfDictionary) -> Matrix {
    let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let Some(array) = dictionary.get("/Matrix").and_then(document::array) else {
        return identity;
    };
    let mut matrix = identity;
    for (index, value) in matrix.iter_mut().enumerate() {
        match array.get(index).and_then(document::number) {
            Some(number) => *value = number,
            None => return identity,
        }
    }
    matrix
}
