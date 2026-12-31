//! Changes an image: where it is, how large, which one it is, whether it is there.
//!
//! An image is painted in a square that a matrix takes to its place. A matrix is added in front of
//! the largest piece of the content that paints only it, so that its crop and its mask go with it,
//! and it stays between what is below it and what is above it. See [`leave`] for when a crop of
//! something else would cut it there.

mod around;
mod foresee;
mod forget;
mod leave;
#[cfg(test)]
mod tests;
mod words;

use std::collections::BTreeSet;

use pdfapp_core::PdfError;
use pdfapp_page::{Action, ImageRef, Matrix, PictureChange, Piece, Point, Quad, Rect, Size, To};
use qpdf::QPdfStream;

use self::around::Around;
use self::leave::{Leaving, write_crop};
use super::Out;
use crate::content::crops::{Crop, Cropper};
use crate::content::pictures::Place;
use crate::content::{Image, Operands, PageContent};
use crate::document::number;
use crate::edits::matrix;
use crate::edits::place::{compose, reverse};
use crate::images::Embedded;

pub use self::foresee::foresee;
pub use self::forget::after_all;

/// How far something can go out of a crop without a person seeing that it is cut, in points.
const UNSEEN: f64 = 0.05;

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

/// All the images of a page that change, once for each page: their numbers are in
/// [`PageContent::images`].
pub fn change(
    page: &PageContent,
    changes: &[(&[u32], &Piece, &To)],
    out: &mut Out,
) -> Result<(), PdfError> {
    let mut all = Changing::new(page);
    for &(images, piece, to) in changes {
        let Some((&last, others)) = images.split_last() else {
            continue;
        };
        let nonsense = || PdfError::internal("a picture with a place that makes no sense");
        match to {
            To::Picture(PictureChange {
                placement,
                image: Some(image),
            }) => {
                for &index in others {
                    all.remove(index, out);
                }
                let moved = piece.to_page(to).ok_or_else(nonsense)?;
                let size = placement.size;
                let new = New {
                    image: *image,
                    size,
                    place: placement
                        .to_page()
                        .after(size.width, size.height, Point::default()),
                };
                all.replace(last, piece, moved, &new, out)?;
                words::forget(page, images, out);
            }
            To::Picture(_) => {
                let moved = piece.to_page(to).ok_or_else(nonsense)?;
                for &index in images {
                    if !is_still(moved, piece) {
                        all.move_by(index, piece, moved);
                    }
                }
            }
            To::Gone => {
                for &index in images {
                    all.remove(index, out);
                }
                words::forget(page, images, out);
            }
            To::Line(_) => return Err(nonsense()),
        }
    }
    let Changing {
        leaving,
        mut written,
        ..
    } = all;
    leaving.write(&mut written, out);
    written.0.sort_by_key(|(order, ..)| *order);
    for (_, run, at, bytes) in written.0 {
        out.splice(run, at..at, bytes);
    }
    Ok(())
}

/// Another image, and where it goes.
struct New {
    image: ImageRef,
    size: Size,
    /// From the square between (0, 0) and (1, 1), with y going down, to the page as it is seen.
    place: Matrix,
}

struct Changing<'a> {
    page: &'a PageContent,
    leaving: Leaving<'a>,
    written: Written,
}

impl<'a> Changing<'a> {
    fn new(page: &'a PageContent) -> Changing<'a> {
        Changing {
            page,
            leaving: Leaving::new(page),
            written: Written::default(),
        }
    }

    /// Takes away the operator that draws it.
    fn remove(&mut self, index: u32, out: &mut Out) {
        self.put(index, Vec::new(), out);
    }

    /// Writes something in the place of the operator that draws it.
    fn put(&mut self, index: u32, bytes: Vec<u8>, out: &mut Out) {
        let image = &self.page.images[index as usize];
        out.splice(image.at.run, self.page.operation(image.at).range(), bytes);
        out.removed_images.extend(image.object);
        // If the forms around it are copied, nothing here draws the original ones.
        let mut next = Some(image.at);
        while let Some(at) = next {
            let stream = self.page.stream(at);
            let operands = Operands::read(stream.operands(self.page.operation(at)));
            let name = operands
                .name(0)
                .and_then(|name| std::str::from_utf8(name).ok());
            if let Some(name) = name {
                out.drop_name(at.run, "/XObject", format!("/{name}"));
            }
            next = self.page.runs[at.run as usize].drawn_by;
        }
    }

    fn holds(&self, crop: &Crop, shape: &[Point]) -> bool {
        let to_view = self.page.to_view;
        let back = reverse(to_view);
        let shape: Vec<Point> = shape.iter().map(|&point| back.apply(point)).collect();
        crop.holds(&shape, UNSEEN / to_view.a.hypot(to_view.b))
    }

    /// The crops of an image that are around a place, and not in it, and that cut something.
    fn crops_around(
        &self,
        image: &Image,
        place: &Place,
        cuts: impl Fn(&Crop) -> bool,
    ) -> BTreeSet<u32> {
        let is_around = |crop: &Crop| {
            let by = match crop.by {
                Cropper::Path { end, .. } | Cropper::Letters(end) => Some(end),
                Cropper::Box(run) => self.page.runs[run as usize].drawn_by,
            };
            by.is_none_or(|by| !place.has(self.page, by))
        };
        let crops = self.page.crops_from(image.state.crop);
        crops
            .filter(|(_, crop)| is_around(crop) && cuts(crop))
            .map(|(index, _)| index)
            .collect()
    }

    /// `by` is from the page as it is seen to where each point of it goes. `false` when a crop cuts
    /// it there all the same.
    fn move_by(&mut self, index: u32, piece: &Piece, by: Matrix) -> bool {
        let page = self.page;
        let image = &page.images[index as usize];
        let place = Place::around(page, image);
        let whole = image.quad(page.to_view).0;
        let to = piece.quad.0.map(|corner| by.apply(corner));
        let crops = self.crops_around(image, &place, |crop| {
            !self.holds(crop, &whole) || !self.holds(crop, &to)
        });
        let units = Around::of(page, place.start()).to_view;
        let mut before = Vec::new();
        transform(between(units, compose(by, units)), &mut before);
        let is_free = self.leaving.leave(&place, &crops, &to);
        if is_free {
            // What was hidden of it stays hidden.
            for crop in crops.iter().map(|&crop| &page.crops[crop as usize]) {
                if !self.holds(crop, &whole) {
                    write_crop(page, crop, units, &mut before);
                }
            }
        }
        self.wrap(&place, before);
        is_free
    }

    /// Lets a new image be seen in the place of an old one. `false` when a crop cuts it all the same.
    /// In a shape it is cut on purpose.
    fn free(&mut self, index: u32, piece: &Piece, to: &[Point]) -> bool {
        if piece.picture().is_some_and(|picture| picture.is_shaped) {
            return true;
        }
        let image = &self.page.images[index as usize];
        let place = Place::only(image.at);
        let crops = self.crops_around(image, &place, |crop| !self.holds(crop, to));
        self.leaving.leave(&place, &crops, to)
    }

    fn replace(
        &mut self,
        index: u32,
        piece: &Piece,
        by: Matrix,
        new: &New,
        out: &mut Out,
    ) -> Result<(), PdfError> {
        let page = self.page;
        let image = &page.images[index as usize];
        let run = image.at.run;
        let embedded = out.shared.image(new.image)?;
        let [a, b, c, d, e, f] = embedded.upright;
        let upright = Matrix { a, b, c, d, e, f };
        let units = Around::of(page, image.at).to_view;
        let mut content = b"q".to_vec();
        let is_shaped = piece.picture().is_some_and(|picture| picture.is_shaped);
        if is_shaped || image.state.is_masked {
            // The shape and the mask go with it, unless they are not only for it.
            let goes = piece.why_not(Action::Move).is_none() && !is_still(by, piece);
            let back = if goes {
                self.move_by(index, piece, by);
                reverse(by)
            } else {
                Matrix::IDENTITY
            };
            transform(between(units, compose(back, new.place)), &mut content);
            let mut own = upright;
            if is_shaped {
                // It covers all the shape, and nothing else.
                content.extend_from_slice(b"0 0 1 1 re W n");
                own = compose(filling(&embedded, new.size), upright);
            }
            transform(own, &mut content);
        } else {
            let square = Quad::from(Rect::new(0.0, 0.0, 1.0, 1.0)).0;
            self.free(index, piece, &square.map(|corner| new.place.apply(corner)));
            transform(between(units, compose(new.place, upright)), &mut content);
        }
        let layer = image.object.and_then(|(number, generation)| {
            let object = out.shared.pdf.get_object_by_id(number, generation)?;
            QPdfStream::from(object).get_dictionary().get("/OC")
        });
        let name = out.add(run, "/XObject", &embedded.xobject);
        match layer {
            Some(layer) => {
                let layer = out.add(run, "/Properties", &layer);
                let drawing = format!("/OC {layer} BDC {name} Do EMC Q");
                content.extend_from_slice(drawing.as_bytes());
            }
            None => content.extend_from_slice(format!("{name} Do Q").as_bytes()),
        }
        self.put(index, content, out);
        Ok(())
    }

    /// Puts something in front of what is in a place, for it alone.
    fn wrap(&mut self, place: &Place, mut before: Vec<u8>) {
        let range = place.range(self.page);
        if place.is_block() {
            let start = self.page.operation(place.start()).range().end;
            self.written.add(Order::Before, place.run, start, before);
        } else {
            before.splice(0..0, *b"q ");
            self.written
                .add(Order::Before, place.run, range.start, before);
            self.written
                .add(Order::End, place.run, range.end, b"Q".to_vec());
        }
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
