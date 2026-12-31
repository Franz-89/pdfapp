//! Changes an image: where it is, how large, which one it is, whether it is there.
//!
//! An image is painted in a square that a matrix takes to its place. A matrix is added in front of
//! the largest piece of the content that paints only it, so that its crop and its mask go with it,
//! and it stays between what is below it and what is above it. See [`leave`] for when a crop of
//! something else would cut it there.

mod around;
mod foresee;
mod leave;
#[cfg(test)]
mod tests;
mod words;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pdfapp_core::PdfError;
use pdfapp_page::{Action, ImageRef, Matrix, PictureChange, Piece, Point, Size, To};
use qpdf::QPdfStream;

use self::leave::{Asked, Leaving, write_crop};
use super::Out;
use crate::content::crops::{Crop, Cropper};
use crate::content::pictures::Place;
use crate::content::{At, Image, Operands, PageContent};
use crate::document::number;
use crate::edits::matrix;
use crate::edits::place::{compose, reverse};
use crate::images::Embedded;

pub use self::foresee::{foresee, staying};
pub use self::words::{forget_tags, is_only_about, shares_words, still_said};

/// How far something can go out of a crop without a person seeing that it is cut, in points.
const UNSEEN: f64 = 0.05;

/// The images of a piece, in [`PageContent::images`], the piece, and what becomes of it.
pub type Changed<'a> = (&'a [u32], &'a Piece, &'a To);

/// What is written at the same place of a content, in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    /// For all that a form draws.
    Start,
    /// After a picture.
    End,
    Back,
    /// Before the next one.
    Leave,
    Before,
}

/// What the pictures of a page ask to add.
#[derive(Default)]
struct Written(Vec<(Order, u32, usize, Vec<u8>)>);

impl Written {
    fn add(&mut self, order: Order, run: u32, at: usize, bytes: Vec<u8>) {
        self.0.push((order, run, at, bytes));
    }
}

/// What is done with a piece.
enum Done<'a> {
    Gone,
    /// Where each point of the page as it is seen goes.
    Moved(Matrix),
    New {
        change: &'a PictureChange,
        image: ImageRef,
        /// Its shape and its mask go with it.
        moved: Option<Matrix>,
    },
}

/// A piece that changes, and what must be left for it.
struct One<'a> {
    /// In the list of changes.
    index: usize,
    images: &'a [u32],
    piece: &'a Piece,
    done: Done<'a>,
    asked: Asked,
}

/// All the images of a page that change, once for each page.
pub fn change(page: &PageContent, changes: &[Changed], out: &mut Out) -> Result<(), PdfError> {
    let all = planned(page, changes)?;
    let asked: Vec<&Asked> = all.iter().map(|one| &one.asked).collect();
    let (leaving, are_free) = Leaving::new(page, &asked);
    let units = units(page, &all);
    let mut written = Written::default();
    for (one, is_free) in all.iter().zip(are_free) {
        let by = match one.done {
            Done::Moved(by) => Some(by),
            Done::New { moved, .. } => moved,
            Done::Gone => None,
        };
        if let Some(by) = by {
            for (place, image) in one.asked.places.iter().zip(one.moved_images()) {
                let units = units[&place.start()];
                let mut before = Vec::new();
                transform(between(units, compose(by, units)), &mut before);
                if is_free {
                    // What was hidden of it stays hidden.
                    let whole = page.images[*image as usize].quad(page.to_view).0;
                    for crop in one
                        .asked
                        .crops
                        .iter()
                        .map(|&crop| &page.crops[crop as usize])
                    {
                        if !holds(page, crop, &whole) {
                            write_crop(page, crop, units, &mut before);
                        }
                    }
                }
                wrap(page, place, before, &mut written);
            }
        }
        if matches!(one.done, Done::Moved(_)) {
            continue;
        }
        let Some((&last, others)) = one.images.split_last() else {
            continue;
        };
        for &index in others {
            put(page, index, Vec::new(), out);
        }
        let new = match &one.done {
            Done::New {
                change,
                image,
                moved,
            } => drawn(page, last, one.piece, change, *image, *moved, out)?,
            _ => Vec::new(),
        };
        put(page, last, new, out);
        words::forget(page, one.images, out);
    }
    leaving.write(&mut written, out);
    written.0.sort_by_key(|(order, ..)| *order);
    for (_, run, at, bytes) in written.0 {
        out.splice(run, at..at, bytes);
    }
    Ok(())
}

impl One<'_> {
    /// Those that a matrix is added to: only the last one stays in the place of a new image.
    fn moved_images(&self) -> &[u32] {
        match self.done {
            Done::New { .. } => &self.images[self.images.len().saturating_sub(1)..],
            _ => self.images,
        }
    }
}

/// What each change needs. Those that change nothing are left out.
fn planned<'a>(page: &PageContent, changes: &[Changed<'a>]) -> Result<Vec<One<'a>>, PdfError> {
    let mut all = Vec::with_capacity(changes.len());
    for (index, &(images, piece, to)) in changes.iter().enumerate() {
        let nonsense = || PdfError::internal("a picture with a place that makes no sense");
        let done = match to {
            To::Gone => Done::Gone,
            To::Line(_) => return Err(nonsense()),
            To::Picture(change) => {
                let by = piece.to_page(to).ok_or_else(nonsense)?;
                let still = is_still(by, piece);
                match change.image {
                    None if still => continue,
                    None => Done::Moved(by),
                    Some(image) => {
                        let has_own = |&last: &u32| {
                            let is_shaped =
                                piece.picture().is_some_and(|picture| picture.is_shaped);
                            is_shaped || page.images[last as usize].state.is_masked
                        };
                        // Unless they are not only for it.
                        let goes = piece.why_not(Action::Move).is_none() && !still;
                        let moved = images.last().is_some_and(has_own) && goes;
                        Done::New {
                            change,
                            image,
                            moved: moved.then_some(by),
                        }
                    }
                }
            }
        };
        let mut one = One {
            index,
            images,
            piece,
            done,
            asked: Asked {
                places: Vec::new(),
                crops: BTreeSet::new(),
                shape: Vec::new(),
            },
        };
        one.asked = asked(page, &one);
        all.push(one);
    }
    Ok(all)
}

/// What a piece must come out of to be seen where it goes.
fn asked(page: &PageContent, one: &One) -> Asked {
    let quad = one.piece.quad.0;
    let is_shaped = one.piece.picture().is_some_and(|picture| picture.is_shaped);
    let (images, by, shape) = match &one.done {
        Done::Gone => (&one.images[..0], None, quad),
        Done::Moved(by) => (one.images, Some(by), quad.map(|corner| by.apply(corner))),
        Done::New {
            moved: Some(by), ..
        } => (
            one.moved_images(),
            Some(by),
            quad.map(|corner| by.apply(corner)),
        ),
        // In a shape it is cut on purpose.
        Done::New { change, .. } => {
            let images = if is_shaped {
                &one.images[..0]
            } else {
                one.moved_images()
            };
            (images, None, change.placement.corners().0)
        }
    };
    let mut places = Vec::with_capacity(images.len());
    let mut crops = BTreeSet::new();
    for &index in images {
        let image = &page.images[index as usize];
        let whole = image.quad(page.to_view).0;
        let place = match by {
            Some(_) => Place::around(page, image),
            None => Place::only(image.at),
        };
        crops.extend(crops_around(page, image, &place, |crop| {
            !holds(page, crop, &shape) || (by.is_some() && !holds(page, crop, &whole))
        }));
        places.push(place);
    }
    Asked {
        places,
        crops,
        shape: shape.to_vec(),
    }
}

/// From the units at the start of each place to the page as it is seen.
fn units(page: &PageContent, all: &[One]) -> HashMap<At, Matrix> {
    let mut units = HashMap::new();
    let mut wanted: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for one in all {
        for (place, &index) in one.asked.places.iter().zip(one.moved_images()) {
            let (at, image) = (place.start(), &page.images[index as usize]);
            if at == image.at {
                units.insert(at, compose(page.to_view, image.state.to_page));
            } else {
                wanted.entry(at.run).or_default().insert(at.operation);
            }
        }
    }
    for (run, places) in wanted {
        let stream = page.stream_of(run);
        let mut to_view = compose(page.to_view, page.runs[run as usize].to_page);
        let mut saved = Vec::new();
        let last = places.last().map_or(0, |last| *last as usize + 1);
        for (operation, &one) in (0..).zip(&stream.operations[..last]) {
            if places.contains(&operation) {
                units.insert(At { run, operation }, to_view);
            }
            match stream.operator(one) {
                b"q" => saved.push(to_view),
                b"Q" => to_view = saved.pop().unwrap_or(to_view),
                b"cm" => {
                    let operands = Operands::read(stream.operands(one));
                    let [f, e, d, c, b, a] = [0, 1, 2, 3, 4, 5].map(|index| operands.number(index));
                    to_view = compose(to_view, Matrix { a, b, c, d, e, f });
                }
                _ => {}
            }
        }
    }
    units
}

/// Writes something in the place of the operator that draws an image.
fn put(page: &PageContent, index: u32, bytes: Vec<u8>, out: &mut Out) {
    let image = &page.images[index as usize];
    out.splice(image.at.run, page.operation(image.at).range(), bytes);
    out.removed_images.extend(image.object);
}

fn holds(page: &PageContent, crop: &Crop, shape: &[Point]) -> bool {
    let back = reverse(page.to_view);
    let shape: Vec<Point> = shape.iter().map(|&point| back.apply(point)).collect();
    crop.holds(&shape, UNSEEN / page.to_view.a.hypot(page.to_view.b))
}

/// The crops of an image that are around a place, and not in it, and that cut something.
fn crops_around(
    page: &PageContent,
    image: &Image,
    place: &Place,
    cuts: impl Fn(&Crop) -> bool,
) -> Vec<u32> {
    let is_around = |crop: &Crop| {
        let by = match crop.by {
            Cropper::Path { end, .. } | Cropper::Letters(end) => Some(end),
            Cropper::Box(run) => page.runs[run as usize].drawn_by,
        };
        by.is_none_or(|by| !place.has(page, by))
    };
    let crops = page.crops_from(image.state.crop);
    let crops = crops.filter(|(_, crop)| is_around(crop) && cuts(crop));
    crops.map(|(index, _)| index).collect()
}

/// What draws a new image in the place of an old one.
fn drawn(
    page: &PageContent,
    index: u32,
    piece: &Piece,
    change: &PictureChange,
    image: ImageRef,
    moved: Option<Matrix>,
    out: &mut Out,
) -> Result<Vec<u8>, PdfError> {
    let old = &page.images[index as usize];
    let size = change.placement.size;
    // From the square between (0, 0) and (1, 1), with y going down, to the page as it is seen, before
    // what moves it with its shape.
    let place = change.placement.to_page();
    let place = place.after(size.width, size.height, Point::default());
    let place = moved.map_or(place, |by| compose(reverse(by), place));
    let embedded = out.shared.image(image)?;
    let [a, b, c, d, e, f] = embedded.upright;
    let upright = Matrix { a, b, c, d, e, f };
    let units = compose(page.to_view, old.state.to_page);
    let mut content = b"q".to_vec();
    if piece.picture().is_some_and(|picture| picture.is_shaped) {
        // It covers all the shape, and nothing else.
        transform(between(units, place), &mut content);
        content.extend_from_slice(b"0 0 1 1 re W n");
        transform(compose(filling(&embedded, size), upright), &mut content);
    } else {
        transform(between(units, compose(place, upright)), &mut content);
    }
    let layer = old.object.and_then(|(number, generation)| {
        let object = out.shared.pdf.get_object_by_id(number, generation)?;
        QPdfStream::from(object).get_dictionary().get("/OC")
    });
    let name = out.add(old.at.run, "/XObject", &embedded.xobject);
    match layer {
        Some(layer) => {
            let layer = out.add(old.at.run, "/Properties", &layer);
            let drawing = format!("/OC {layer} BDC {name} Do EMC Q");
            content.extend_from_slice(drawing.as_bytes());
        }
        None => content.extend_from_slice(format!("{name} Do Q").as_bytes()),
    }
    Ok(content)
}

/// Puts something in front of what is in a place, for it alone.
fn wrap(page: &PageContent, place: &Place, mut before: Vec<u8>, written: &mut Written) {
    let range = place.range(page);
    if place.is_block() {
        let start = page.operation(place.start()).range().end;
        written.add(Order::Before, place.run, start, before);
    } else {
        before.splice(0..0, *b"q ");
        written.add(Order::Before, place.run, range.start, before);
        written.add(Order::End, place.run, range.end, b"Q".to_vec());
    }
}

/// Makes an image large enough to cover the square of a box, with its own proportions.
fn filling(image: &Embedded, size: Size) -> Matrix {
    let entries = QPdfStream::from(image.xobject.clone()).get_dictionary();
    let side = |key| entries.get(key).and_then(number).unwrap_or(1.0);
    let (mut width, mut height) = (side("/Width"), side("/Height"));
    if image.upright[0] == 0.0 {
        // It is stored on its side.
        (width, height) = (height, width);
    }
    let times = (size.width / width).max(size.height / height);
    let (across, down) = (width * times / size.width, height * times / size.height);
    let corner = Point::new((1.0 - across) / 2.0, (1.0 - down) / 2.0);
    Matrix::IDENTITY.after(across, down, corner)
}

/// Whether what is moved so stays where it is.
fn is_still(by: Matrix, piece: &Piece) -> bool {
    let mut corners = piece.quad.0.iter();
    corners.all(|&corner| (by.apply(corner) - corner).length() < 1e-4)
}

/// The matrix that takes the units of a place of a content to others. Both are given as they are on
/// the page.
fn between(units: Matrix, others: Matrix) -> Matrix {
    compose(reverse(units), others)
}

fn transform(by: Matrix, out: &mut Vec<u8>) {
    out.extend_from_slice(format!(" {} cm ", matrix(by)).as_bytes());
}
