//! Which images of a page a person would call a picture. A PDF uses images also for shadows, lines,
//! the bars of a chart; and one picture can be cut in strips.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use pdfapp_page::{Action, Matrix, Picture, Point, Quad, Rect, Refusal, WhyNot};

use super::crops::Cropper;
use super::{At, Image, PageContent, shape};
use crate::edits::place::{compose, reverse};

/// An image that covers so much of its page is a scan, or a background.
const WHOLE_PAGE: f64 = 0.9;

/// Nothing thinner is a picture, in points: it is a line or an edge.
const THINNEST: f64 = 4.0;
/// Unless its page is as small: the part of its shorter side.
const THINNEST_PART: f64 = 0.01;

/// Pixels of a side. One or two stretched on a large place are a color, or a shade.
const FEWEST_PIXELS: u32 = 3;

/// A form that covers less of its page than this and has so many lines and shapes is a drawing. Its
/// small images that are partly transparent are its shadows and its shades. The forms that have
/// all that is on a page, as those of browsers, have few shapes.
const DRAWING_PART: f64 = 0.6;
const DRAWING_SHAPES: u32 = 20;
const SHADE_PART: f64 = 0.1;

/// How many times wider than tall a strip is. A photograph is less.
const THIN: f64 = 3.0;

/// Two photographs can be as thin, and touch.
const FEWEST_STRIPS: usize = 3;
const MOST_STRIPS: usize = 10_000;

/// How different the resolution of two strips of the same picture can be.
const SAME_RESOLUTION: f64 = 0.12;

/// One or more images that are one thing.
pub struct Found {
    /// In [`PageContent::images`]: its strips, almost always one.
    pub images: Vec<u32>,
    /// `None` for what a person cannot take.
    pub seen: Option<Seen>,
}

pub struct Seen {
    /// Around what is seen of it, on the page as it is seen, from the top left corner of the image.
    pub quad: Quad,
    pub picture: Picture,
    pub refused: Vec<Refusal>,
}

/// Something that paints one image alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub run: u32,
    /// From a `q` to its `Q`, or one operation that draws.
    pub operations: RangeInclusive<u32>,
}

impl Place {
    /// Nothing more than the operation that draws it.
    pub fn only(at: At) -> Place {
        Place {
            run: at.run,
            operations: at.operation..=at.operation,
        }
    }

    /// The largest one around an image: what moves it brings along its own crop and mask.
    pub fn around(page: &PageContent, image: &Image) -> Place {
        let mut at = image.at;
        loop {
            let blocks = page.stream(at).blocks();
            let up = page.runs[at.run as usize].drawn_by;
            match up.filter(|_| blocks.is_alone(at.operation)) {
                Some(up) => at = up,
                None => {
                    let alone = at.operation..=at.operation;
                    return Place {
                        run: at.run,
                        operations: blocks.around(at.operation).unwrap_or(alone),
                    };
                }
            }
        }
    }

    pub fn start(&self) -> At {
        At {
            run: self.run,
            operation: *self.operations.start(),
        }
    }

    /// Its bytes, in the content of its run.
    pub fn range(&self, page: &PageContent) -> std::ops::Range<usize> {
        let operations = &page.stream_of(self.run).operations;
        let place = |operation: u32| operations[operation as usize].range();
        place(*self.operations.start()).start..place(*self.operations.end()).end
    }

    pub fn is_block(&self) -> bool {
        self.operations.start() != self.operations.end()
    }

    /// Whether an operation is in it, in a form that it draws too.
    pub fn has(&self, page: &PageContent, mut at: At) -> bool {
        while at.run != self.run {
            match page.runs[at.run as usize].drawn_by {
                Some(up) => at = up,
                None => return false,
            }
        }
        self.operations.contains(&at.operation)
    }
}

/// All the images of a page, from the back to the front.
pub fn of(page: &PageContent) -> Vec<Found> {
    let drawings = drawings(page);
    let all = strips(page).into_iter();
    let mut found: Vec<Found> = all
        .map(|images| Found {
            seen: seen(page, &images, &drawings),
            images,
        })
        .collect();
    take_as_the_page(page, &mut found);
    found
}

/// A scan can be cut in tiles, which are not joined: it could be a sheet of photographs. Together
/// they cover the page, and each is taken only on purpose, or one click would break the scan.
fn take_as_the_page(page: &PageContent, found: &mut [Found]) {
    /// Squares on each side of the page: enough to know how much is covered.
    const SQUARES: usize = 40;
    let tiles = found.iter_mut().filter_map(|one| one.seen.as_mut());
    let mut tiles: Vec<&mut Seen> = tiles.filter(|seen| !seen.picture.is_page).collect();
    let corners = Quad::from(page.sides).0.map(|one| page.to_view.apply(one));
    let Some(sides) = Rect::around(corners) else {
        return;
    };
    let (size, squares) = (sides.size(), SQUARES as f64);
    let mut is_covered = [[false; SQUARES]; SQUARES];
    for tile in &tiles {
        let quad = tile.quad.0;
        let Some(around) = Rect::around(quad) else {
            continue;
        };
        let squares_in = |low: f64, high: f64, start: f64, length: f64| {
            let square = |at: f64| ((at - start) / length * squares).clamp(0.0, squares) as usize;
            square(low)..(square(high) + 1).min(SQUARES)
        };
        let rows = squares_in(around.top, around.bottom, sides.top, size.height);
        for row in rows {
            let columns = squares_in(around.left, around.right, sides.left, size.width);
            for column in columns {
                let middle = |index: usize| (index as f64 + 0.5) / squares;
                let middle = Point::new(
                    sides.left + middle(column) * size.width,
                    sides.top + middle(row) * size.height,
                );
                is_covered[row][column] |= shape::holds(&quad, &[middle], 0.0);
            }
        }
    }
    let covered = is_covered.iter().flatten().filter(|one| **one).count() as f64;
    if covered >= WHOLE_PAGE * squares * squares {
        for tile in &mut tiles {
            tile.picture.is_page = true;
        }
    }
}

fn seen(page: &PageContent, strips: &[u32], drawings: &[Option<f64>]) -> Option<Seen> {
    let last = &page.images[*strips.last()? as usize];
    let is_hidden = |strip: &u32| page.images[*strip as usize].is_hidden;
    if strips.iter().any(is_hidden) || is_a_shade(page, last, drawings) {
        return None;
    }
    // In the square of one of them, where it stays a box however it is placed.
    let square = compose(page.to_view, last.to_page);
    let back = reverse(square);
    if ![back.a, back.b, back.c, back.d]
        .iter()
        .all(|one| one.is_finite())
    {
        return None;
    }
    let (mut whole, mut seen) = (Vec::new(), Vec::new());
    let mut is_shaped = false;
    for &strip in strips {
        let image = &page.images[strip as usize];
        let quad = image.quad(page.to_view);
        whole.extend(quad.0.map(|corner| back.apply(corner)));
        let left = page.left_by_crops(image.quad(Matrix::IDENTITY).0.to_vec(), image.state.crop);
        let Some(left) = left else { continue };
        let on_page = shape::cropped(left.shape, &Quad::from(page.sides).0);
        let to_view = |point: Point| back.apply(page.to_view.apply(point));
        seen.extend(on_page.into_iter().map(to_view));
        is_shaped |= left.is_shaped;
    }
    let quad = around(square, &seen)?;
    let area = |quad: &Quad| shape::area(&quad.0);
    let thinnest = |rect: Rect| rect.size().width.min(rect.size().height);
    let sides = Rect::around(Quad::from(page.sides).0.map(|one| page.to_view.apply(one)))?;
    let part = area(&quad) / area(&Quad::from(sides));
    let pixels = pixels(page, strips, &whole);
    let is_worth = thinnest(Rect::around(quad.0)?) >= THINNEST.min(thinnest(sides) * THINNEST_PART)
        && pixels.0.min(pixels.1) >= FEWEST_PIXELS
        && last.state.fill_alpha > 0.0;
    if !is_worth {
        return None;
    }
    let is_held = strips
        .iter()
        .any(|&strip| is_held(page, &page.images[strip as usize]));
    let refused = [Action::Move, Action::Resize, Action::Turn].map(|action| Refusal {
        action,
        why: WhyNot::SharedMask,
    });
    Some(Seen {
        quad,
        picture: Picture {
            pixels,
            whole: around(square, &whole)?,
            is_page: part >= WHOLE_PAGE,
            is_shaped,
        },
        refused: refused.into_iter().filter(|_| is_held).collect(),
    })
}

/// The box around some points of a square, where that square goes. From the corner that is the top
/// left one of an image in it, clockwise.
fn around(square: Matrix, points: &[Point]) -> Option<Quad> {
    let around = Rect::around(points.iter().copied())?;
    let (low, high) = (around.top, around.bottom);
    let corners = [
        (around.left, high),
        (around.right, high),
        (around.right, low),
        (around.left, low),
    ];
    Some(Quad(corners.map(|(x, y)| square.apply(Point::new(x, y)))))
}

/// All the pixels of the strips of one picture. `whole` are their corners in the square of the last.
fn pixels(page: &PageContent, strips: &[u32], whole: &[Point]) -> (u32, u32) {
    let last = &page.images[strips[strips.len() - 1] as usize];
    if strips.len() == 1 {
        return last.pixels;
    }
    let size = Rect::around(whole.iter().copied())
        .unwrap_or_default()
        .size();
    let many = |pixels: u32, times: f64| (f64::from(pixels) * times).round() as u32;
    (
        many(last.pixels.0, size.width),
        many(last.pixels.1, size.height),
    )
}

/// Whether something that would stay where it is decides how it is seen.
fn is_held(page: &PageContent, image: &Image) -> bool {
    let place = Place::around(page, image);
    let mask = image.state.masked_by.filter(|_| image.state.is_masked);
    let mut crops = page.crops_from(image.state.crop);
    mask.is_some_and(|at| !place.has(page, at))
        || crops.any(|(_, crop)| matches!(crop.by, Cropper::Letters(at) if !place.has(page, at)))
}

/// For each run, how much of the page as it is written it covers if it is a drawing.
fn drawings(page: &PageContent) -> Vec<Option<f64>> {
    // What is neither a letter, an image nor a form is a shape.
    let known = page.images.iter().map(|image| image.at.run);
    let known = known.chain(page.shows.iter().map(|show| show.at.run));
    let known = known.chain(page.runs.iter().filter_map(|run| Some(run.drawn_by?.run)));
    let mut shapes: Vec<u32> = (0..page.runs.len() as u32)
        .map(|run| page.stream_of(run).blocks().count())
        .collect();
    for run in known {
        let shapes = &mut shapes[run as usize];
        *shapes = shapes.saturating_sub(1);
    }
    // The inner ones have the higher numbers.
    for (index, run) in page.runs.iter().enumerate().rev() {
        if let Some(at) = run.drawn_by {
            let outer = at.run as usize;
            shapes[outer] = shapes[outer].saturating_add(shapes[index]);
        }
    }
    let whole = shape::area(&Quad::from(page.sides).0);
    let runs = page.runs.iter().zip(shapes);
    runs.map(|(run, shapes)| {
        let corners = Quad::from(run.sides?)
            .0
            .map(|corner| run.to_page.apply(corner));
        let area = shape::area(&corners);
        (shapes >= DRAWING_SHAPES && area < DRAWING_PART * whole).then_some(area)
    })
    .collect()
}

/// Whether an image is a shadow or a shade of a drawing.
fn is_a_shade(page: &PageContent, image: &Image, drawings: &[Option<f64>]) -> bool {
    let covers = shape::area(&image.quad(Matrix::IDENTITY).0);
    let mut run = Some(image.at.run);
    while let Some(index) = run {
        if drawings[index as usize].is_some_and(|area| covers < SHADE_PART * area) {
            return image.has_mask;
        }
        run = page.runs[index as usize].drawn_by.map(|at| at.run);
    }
    false
}

/// All the images, in groups. A picture that was cut in strips is one group: they are painted one
/// after the other, each under the one before or over it, and are written in the same way. Two
/// photographs that touch must stay two, so whatever is not clear is left apart.
fn strips(page: &PageContent) -> Vec<Vec<u32>> {
    /// Images in the same place, one over the other. Of more only the last ones are looked at.
    const MOST_NEAR: usize = 16;
    let mut groups: Vec<Vec<u32>> = Vec::new();
    // Where the last ones start and end, to find who touches them, with their group.
    let mut near: HashMap<(i64, i64), Vec<(u32, usize)>> = HashMap::new();
    let mut last_painted = None;
    for (index, image) in (0..).zip(&page.images) {
        let before = last_painted.replace(image.painted);
        if before.is_none_or(|last| last + 1 != image.painted) {
            near.clear();
        }
        let ends = ends(&image.quad(page.to_view));
        let mut touched = None;
        if is_thin(image) {
            let around = ends.iter().flat_map(|&end| cells(end, 1));
            let touching = around.filter_map(|cell| near.get(&cell));
            touched = touching
                .flat_map(|all| all.iter().rev().take(MOST_NEAR))
                .find(|(other, _)| are_strips(page, &page.images[*other as usize], image))
                .map(|(_, group)| *group);
        }
        let group = touched.unwrap_or_else(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(index);
        for end in ends {
            for cell in cells(end, 0) {
                near.entry(cell).or_default().push((index, group));
            }
        }
    }
    let mut apart = Vec::with_capacity(groups.len());
    for group in groups {
        if group.len() == 1 || is_one_picture(page, &group) {
            apart.push(group);
        } else {
            apart.extend(group.into_iter().map(|image| vec![image]));
        }
    }
    apart.sort_by_key(|images| images.last().copied());
    apart
}

/// The middles of the top and of the bottom of an image.
fn ends(quad: &Quad) -> [Point; 2] {
    let [a, b, c, d] = quad.0;
    [(a + b) * 0.5, (c + d) * 0.5]
}

/// A square of some points around a place, and those near it.
fn cells(at: Point, near: i64) -> impl Iterator<Item = (i64, i64)> {
    const SIDE: f64 = 4.0;
    let (x, y) = ((at.x / SIDE).floor() as i64, (at.y / SIDE).floor() as i64);
    (-near..=near).flat_map(move |i| (-near..=near).map(move |j| (x + i, y + j)))
}

fn is_thin(image: &Image) -> bool {
    f64::from(image.pixels.0) >= THIN * f64::from(image.pixels.1)
}

/// Whether two images could have been one, of which one was the part under the other.
fn are_strips(page: &PageContent, a: &Image, b: &Image) -> bool {
    let is_same = a.at.run == b.at.run
        && a.is_stencil == b.is_stencil
        && a.has_mask == b.has_mask
        && a.colors == b.colors
        && a.pixels.0 == b.pixels.0;
    if !is_same {
        return false;
    }
    // Points for each pixel, down the image.
    let tall = |image: &Image| {
        let m = compose(page.to_view, image.to_page);
        m.c.hypot(m.d) / f64::from(image.pixels.1.max(1))
    };
    let (of_a, of_b) = (tall(a), tall(b));
    if (of_a - of_b).abs() > SAME_RESOLUTION * of_a.max(of_b) {
        return false;
    }
    // A pixel, or what is lost in writing the numbers.
    let within = (of_a.max(of_b) * 1.2).clamp(0.35, 2.0);
    let (a, b) = (a.quad(page.to_view).0, b.quad(page.to_view).0);
    let is_near = |a: Point, b: Point| (a - b).length() <= within;
    // Both corners: they are as wide, and turned as much.
    let is_under = |over: &[Point; 4], under: &[Point; 4]| {
        is_near(over[3], under[0]) && is_near(over[2], under[1])
    };
    is_under(&a, &b) || is_under(&b, &a)
}

/// Whether these strips are what a program makes of one picture: some, as tall as each other but for
/// what was left at the end.
fn is_one_picture(page: &PageContent, strips: &[u32]) -> bool {
    let tall = |strip: &u32| page.images[*strip as usize].pixels.1;
    let most = strips.iter().map(tall).max().unwrap_or(0);
    let shorter = strips.iter().filter(|strip| tall(strip) < most).count();
    (FEWEST_STRIPS..=MOST_STRIPS).contains(&strips.len()) && shorter <= 1
}
