//! What hides a part of what is painted, and what shape it has.

use pdfapp_page::{Matrix, Point, Quad, Rect};

use super::operands::Operands;
use super::operations::Stream;
use super::shape;
use super::{At, PageContent};

/// Crops one inside the other. Past as many, a page is not one that a person edits.
const DEEPEST: usize = 200;

/// Nothing outside it is seen, of what is painted in the same state.
#[derive(Clone, Copy, Debug)]
pub struct Crop {
    pub by: Cropper,
    /// Its corners when it has four, on the page as it is written.
    pub corners: Option<[Point; 4]>,
    /// The box around it, on the page as it is written.
    pub around: Rect,
    /// From the units it is written in to the page as it is written.
    pub to_page: Matrix,
    /// The one that it is inside, in [`PageContent::crops`].
    pub outer: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cropper {
    /// The operations of a path: the first, and the one after `W` that ends it.
    Path { first: u32, end: At },
    /// The box of the form that starts there, by its place in [`PageContent::runs`].
    Box(u32),
    /// The letters shown before this `ET`.
    Letters(At),
}

impl Cropper {
    /// Whether it is the path that an operation ends.
    pub fn is_path_of(self, run: u32, operation: u32) -> bool {
        matches!(self, Cropper::Path { end, .. } if end == At { run, operation })
    }
}

/// The points that a path goes through, or is pulled by.
pub struct Outline {
    pub points: Vec<Point>,
    is_four_sided: bool,
}

impl Outline {
    pub fn read(stream: &Stream, operations: std::ops::Range<usize>) -> Outline {
        let mut pieces: Vec<Vec<Point>> = Vec::new();
        let mut has_curves = false;
        for &operation in &stream.operations[operations] {
            let operands = || Operands::read(stream.operands(operation));
            let pairs = match stream.operator(operation) {
                b"m" => {
                    pieces.push(Vec::new());
                    1
                }
                b"l" => 1,
                b"v" | b"y" => 2,
                b"c" => 3,
                b"re" => {
                    let operands = operands();
                    let [height, width, y, x] = [0, 1, 2, 3].map(|index| operands.number(index));
                    pieces.push(corners(x, y, x + width, y + height).to_vec());
                    continue;
                }
                _ => continue,
            };
            has_curves |= pairs > 1;
            if pieces.is_empty() {
                pieces.push(Vec::new());
            }
            let operands = operands();
            let points = (0..pairs)
                .map(|pair| Point::new(operands.number(pair * 2 + 1), operands.number(pair * 2)));
            pieces
                .last_mut()
                .expect("there is one")
                .extend(points.rev());
        }
        if pieces.len() > 1 {
            // Some programs go to the start again after closing a shape.
            pieces.retain(|piece| piece.len() > 1);
        }
        Outline {
            is_four_sided: pieces.len() == 1 && !has_curves,
            points: pieces.concat(),
        }
    }

    pub fn of_box(sides: Rect) -> Outline {
        Outline {
            points: Quad::from(sides).0.to_vec(),
            is_four_sided: true,
        }
    }

    /// Of something that is only known to be inside it.
    pub fn without_corners(self) -> Outline {
        Outline {
            is_four_sided: false,
            ..self
        }
    }

    pub fn corners(&self) -> Option<[Point; 4]> {
        shape::corners(&self.points).filter(|_| self.is_four_sided)
    }
}

pub fn corners(left: f64, bottom: f64, right: f64, top: f64) -> [Point; 4] {
    [(left, bottom), (right, bottom), (right, top), (left, top)].map(|(x, y)| Point::new(x, y))
}

impl Crop {
    /// Whether it surely hides nothing of a shape on the page as it is written, going out of it by
    /// no more than `within`.
    pub fn holds(&self, shape: &[Point], within: f64) -> bool {
        self.corners
            .is_some_and(|corners| shape::holds(&corners, shape, within))
    }

    /// Whether what is in it can be seen to have another shape. In a circle there is a box that
    /// nothing cuts.
    fn shapes(&self, shape: &[Point]) -> bool {
        const EDGE: f64 = (1.0 - std::f64::consts::FRAC_1_SQRT_2) / 2.0;
        let is_safe = |at: f64, low: f64, high: f64| {
            let edge = (high - low) * EDGE;
            (low + edge..=high - edge).contains(&at)
        };
        let Rect {
            left,
            top,
            right,
            bottom,
        } = self.around;
        let is_inside =
            |point: &Point| is_safe(point.x, left, right) && is_safe(point.y, top, bottom);
        self.corners.is_none() && !shape.iter().all(is_inside)
    }
}

/// What the crops leave of something.
pub struct Left {
    /// On the page as it is written. Where a crop has not four corners, that of the box around it.
    pub shape: Vec<Point>,
    /// Less than that is seen.
    pub is_shaped: bool,
}

impl PageContent {
    /// From the innermost, with their places in [`PageContent::crops`].
    pub fn crops_from(&self, crop: Option<u32>) -> impl Iterator<Item = (u32, &Crop)> {
        let outer = |index: &u32| self.crops[*index as usize].outer;
        let indexes = std::iter::successors(crop, outer);
        indexes.map(|index| (index, &self.crops[index as usize]))
    }

    /// Whether something has too many crops around it to find out what is seen of it.
    pub fn is_too_deep(&self, crop: Option<u32>) -> bool {
        self.crops_from(crop).nth(DEEPEST).is_some()
    }

    /// `None` when nothing is seen of it, or when it is [too deep](Self::is_too_deep).
    pub fn left_by_crops(&self, shape: Vec<Point>, crop: Option<u32>) -> Option<Left> {
        let mut left = Left {
            shape,
            is_shaped: false,
        };
        for (depth, (_, crop)) in self.crops_from(crop).enumerate() {
            if depth == DEEPEST {
                return None;
            }
            left.is_shaped |= crop.shapes(&left.shape);
            let corners = crop.corners.unwrap_or(Quad::from(crop.around).0);
            left.shape = shape::cropped(left.shape, &corners);
            if shape::area(&left.shape) == 0.0 {
                return None;
            }
        }
        Some(left)
    }
}
