//! Lets a picture be seen where a crop would cut it, without taking it out of its layer.
//!
//! Before it, the content restores the states that hold the crop and sets again all that they set
//! but the crops. After it, they are saved again as they were. If the crop is in what draws the form
//! that has the picture, that content does the same around the form, and the crop goes at the start
//! of the form, for all the rest that it draws. If it is the box of the form, the box becomes larger
//! and the old one becomes such a crop.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::{Range, RangeInclusive};

use pdfapp_page::{Matrix, Point, Rect};

use super::around::{Around, Set};
use super::{Order, Written, between, transform};
use crate::changes::Out;
use crate::content::crops::{Crop, Cropper};
use crate::content::pictures::Place;
use crate::content::{At, Blocks, PageContent, Stream};
use crate::edits::place::{compose, reverse};

/// A picture in more pieces than this comes out only when all of it can come out at once: each way
/// out is as long as all that is set around it.
const MOST_APART: usize = 64;

/// Something to be seen in a shape, on the page as it is seen, free of some of the crops around it.
pub struct Asked {
    /// Its pieces, in the order in which they are painted.
    pub places: Vec<Place>,
    /// In [`PageContent::crops`].
    pub crops: BTreeSet<u32>,
    pub shape: Vec<Point>,
}

/// Something in a content that some of the crops around it must not cut.
struct Exit {
    range: Range<usize>,
    /// The first of the levels around it that is left.
    level: usize,
    around: Around,
    /// The form that is drawn there, when the picture is in one.
    into: Option<u32>,
}

/// All those of a page: two pictures in the same form leave it together.
pub struct Leaving<'a> {
    page: &'a PageContent,
    around: HashMap<At, Around>,
    /// The crops that a path makes, by the operation that ends it.
    paths: HashMap<At, u32>,
    /// By run, and by where they start in its content.
    exits: BTreeMap<(u32, usize), Exit>,
    /// What must be seen in the box of a form, in its units.
    in_boxes: BTreeMap<u32, Vec<Point>>,
}

/// The run whose content must be left to be free of a crop.
fn run_of(crop: &Crop) -> u32 {
    match crop.by {
        Cropper::Path { end, .. } | Cropper::Letters(end) => end.run,
        Cropper::Box(run) => run,
    }
}

impl<'a> Leaving<'a> {
    /// Finds a way out for each, or tells that there is none: then a crop goes on cutting it.
    pub fn new(page: &'a PageContent, asked: &[&Asked]) -> (Leaving<'a>, Vec<bool>) {
        let mut wanted: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        let mut want = |at: At| wanted.entry(at.run).or_default().insert(at.operation);
        for one in asked.iter().filter(|one| !one.crops.is_empty()) {
            let (Some(first), Some(last)) = (one.places.first(), one.places.last()) else {
                continue;
            };
            want(first.start());
            if one.places.len() > 1 {
                want(At {
                    run: last.run,
                    operation: last.operations.end() + 1,
                });
                if one.places.len() <= MOST_APART {
                    for place in &one.places {
                        want(place.start());
                    }
                }
            }
            let mut run = first.run;
            while let Some(up) = page.runs[run as usize].drawn_by {
                want(up);
                run = up.run;
            }
        }
        let mut around = HashMap::new();
        for (run, places) in wanted {
            let found = Around::before(page, run, &places).into_iter();
            around.extend(found.map(|(operation, around)| (At { run, operation }, around)));
        }
        let paths = (0..)
            .zip(&page.crops)
            .filter_map(|(index, crop)| match crop.by {
                Cropper::Path { end, .. } => Some((end, index)),
                _ => None,
            });
        let mut leaving = Leaving {
            page,
            around,
            paths: paths.collect(),
            exits: BTreeMap::new(),
            in_boxes: BTreeMap::new(),
        };
        let are_free = asked.iter().map(|one| leaving.free(one)).collect();
        (leaving, are_free)
    }

    fn free(&mut self, asked: &Asked) -> bool {
        if asked.crops.is_empty() {
            return true;
        }
        let spans = match self.together(asked) {
            Some(span) => vec![span],
            None if asked.places.len() <= MOST_APART => {
                let places = asked.places.iter();
                places
                    .map(|place| (place.run, place.operations.clone()))
                    .collect()
            }
            None => return false,
        };
        let exits = spans
            .into_iter()
            .map(|(run, span)| self.exits_of(run, span, &asked.crops));
        let Some(exits) = exits.collect::<Option<Vec<_>>>() else {
            return false;
        };
        for (is_boxed, run, exit) in exits.into_iter().flatten() {
            if is_boxed {
                let back = reverse(self.start_of(run));
                let shape = asked.shape.iter().map(|&point| back.apply(point));
                self.in_boxes.entry(run).or_default().extend(shape);
            }
            let level = exit.level;
            let known = self.exits.entry((run, exit.range.start)).or_insert(exit);
            known.level = known.level.min(level);
        }
        true
    }

    /// From the first to the last of its pieces, when nothing else is painted between them, nothing
    /// is set for what follows, and no crop that must be left is there.
    fn together(&self, asked: &Asked) -> Option<(u32, RangeInclusive<u32>)> {
        let (first, last) = (asked.places.first()?, asked.places.last()?);
        let span = *first.operations.start()..=*last.operations.end();
        if asked.places.len() == 1 {
            return Some((first.run, span));
        }
        let run = first.run;
        let stream = self.page.stream_of(run);
        let inside = &stream.operations[*span.start() as usize..=*span.end() as usize];
        let paints = |operation: &&_| Blocks::paints(stream.operator(**operation));
        let around = |operation: u32| self.around.get(&At { run, operation });
        let is_alone = inside.iter().filter(paints).count() == asked.places.len();
        let is_kept = around(*span.start())?.levels == around(span.end().checked_add(1)?)?.levels;
        let is_there = |crop: &u32| match self.page.crops[*crop as usize].by {
            Cropper::Path { end, .. } => end.run == run && span.contains(&end.operation),
            _ => false,
        };
        let is_clear = !asked.crops.iter().any(is_there);
        (is_alone && is_kept && is_clear).then_some((run, span))
    }

    /// What must be left to be free of some crops, from the inside, with the runs in whose box it
    /// must be seen.
    fn exits_of(
        &self,
        run: u32,
        span: RangeInclusive<u32>,
        crops: &BTreeSet<u32>,
    ) -> Option<Vec<(bool, u32, Exit)>> {
        let page = self.page;
        let all = || crops.iter().map(|&index| &page.crops[index as usize]);
        // What letters show cannot be written again.
        if all().any(|crop| matches!(crop.by, Cropper::Letters(_))) {
            return None;
        }
        let outermost = all().map(run_of).min()?;
        let mut exits = Vec::new();
        let mut at = At {
            run,
            operation: *span.start(),
        };
        let mut range = Place {
            run,
            operations: span,
        }
        .range(page);
        let mut into = None;
        loop {
            let around = self.around.get(&at)?;
            let is_left = |set: &Set| match set {
                Set::Crop(path) => self
                    .crop_of(at.run, path)
                    .is_some_and(|crop| crops.contains(&crop)),
                _ => false,
            };
            let is_boxed = all().any(|crop| crop.by == Cropper::Box(at.run));
            let level = if at.run > outermost || is_boxed {
                0
            } else {
                around
                    .levels
                    .iter()
                    .position(|sets| sets.iter().any(is_left))?
            };
            if around.is_in_text {
                return None;
            }
            let exit = Exit {
                range,
                level,
                around: around.clone(),
                into,
            };
            exits.push((at.run > outermost || is_boxed, at.run, exit));
            if at.run <= outermost {
                return Some(exits);
            }
            into = Some(at.run);
            at = page.runs[at.run as usize].drawn_by?;
            range = page.operation(at).range();
        }
    }

    /// The one that a path of a run makes.
    fn crop_of(&self, run: u32, path: &Range<u32>) -> Option<u32> {
        let end = At {
            run,
            operation: path.end,
        };
        self.paths.get(&end).copied()
    }

    /// From the units in which a content starts to the page as it is seen.
    fn start_of(&self, run: u32) -> Matrix {
        compose(self.page.to_view, self.page.runs[run as usize].to_page)
    }

    pub fn write(self, written: &mut Written, out: &mut Out) {
        // What crops all the rest of a form, in its units.
        let mut starts: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        for (&run, points) in &self.in_boxes {
            let Some(sides) = self.page.runs[run as usize].sides else {
                continue;
            };
            let is_in = |point: &Point| {
                (sides.left..=sides.right).contains(&point.x)
                    && (sides.top..=sides.bottom).contains(&point.y)
            };
            if !points.iter().all(is_in)
                && let Some(needed) = Rect::around(points.iter().copied())
            {
                out.widen(run, sides.and(needed));
                box_of(sides, starts.entry(run).or_default());
            }
        }
        // The outer ones first, which have the lower numbers.
        for (&(run, _), exit) in &self.exits {
            let Some(into) = exit.into else { continue };
            let units = self.start_of(into);
            let mut lost = Vec::new();
            if exit.level == 0
                && let Some(start) = starts.get(&run)
            {
                let outer = self.start_of(run);
                transform(between(units, outer), &mut lost);
                lost.extend_from_slice(start);
                transform(between(outer, units), &mut lost);
            }
            for set in exit.around.levels[exit.level..].iter().flatten() {
                if let Set::Crop(path) = set
                    && let Some(crop) = self.crop_of(run, path)
                {
                    write_crop(self.page, &self.page.crops[crop as usize], units, &mut lost);
                }
            }
            starts.entry(into).or_default().extend(lost);
        }
        for (&run, start) in &starts {
            out.close(run);
            written.add(Order::Start, run, 0, start.clone());
        }
        for ((run, _), exit) in self.exits {
            let stream = self.page.stream_of(run);
            let left = &exit.around.levels[exit.level..];
            if exit.level == 0 {
                out.close(run);
            }
            let mut before = b"Q ".repeat(left.len());
            before.extend_from_slice(b"q");
            let mut back = b"Q".to_vec();
            for (index, sets) in (exit.level..).zip(left) {
                back.extend_from_slice(b" q ");
                if let Some(start) = starts.get(&run).filter(|_| index == 0) {
                    back.extend_from_slice(start);
                }
                for set in sets {
                    let words = match set {
                        Set::Written(range) => &stream.bytes[range.clone()],
                        Set::Said(said) => said.as_bytes(),
                        Set::Crop(path) => {
                            crop_to(stream, path.clone(), &mut back);
                            continue;
                        }
                    };
                    back.extend_from_slice(words);
                    back.push(b' ');
                    before.push(b' ');
                    before.extend_from_slice(words);
                }
            }
            written.add(Order::Leave, run, exit.range.start, before);
            written.add(Order::Back, run, exit.range.end, back);
        }
    }
}

/// Writes a path again, and crops to it. What a damaged content has in the middle of it is left out.
fn crop_to(stream: &Stream, path: Range<u32>, out: &mut Vec<u8>) {
    for &operation in &stream.operations[path.start as usize..path.end as usize] {
        if let b"m" | b"l" | b"c" | b"v" | b"y" | b"re" | b"h" | b"W" | b"W*" =
            stream.operator(operation)
        {
            out.extend_from_slice(&stream.bytes[operation.range()]);
            out.push(b' ');
        }
    }
    out.extend_from_slice(b"n ");
}

fn box_of(sides: Rect, out: &mut Vec<u8>) {
    let (width, height) = (sides.right - sides.left, sides.bottom - sides.top);
    let path = format!("{} {} {width} {height} re W n ", sides.left, sides.top);
    out.extend_from_slice(path.as_bytes());
}

/// Crops where the units are others, which are the same again after. The letters cannot.
pub fn write_crop(page: &PageContent, crop: &Crop, units: Matrix, out: &mut Vec<u8>) {
    let own = compose(page.to_view, crop.to_page);
    transform(between(units, own), out);
    match crop.by {
        Cropper::Path { first, end } => {
            crop_to(page.stream(end), first..end.operation, out);
        }
        Cropper::Box(run) => {
            if let Some(sides) = page.runs[run as usize].sides {
                box_of(sides, out);
            }
        }
        Cropper::Letters(_) => {}
    }
    transform(between(own, units), out);
}
