//! Lets a picture be seen where a crop would cut it, without taking it out of its layer.
//!
//! Before it, the content restores the states that hold the crop and sets again all that they set
//! but the crops. After it, they are saved again as they were. If the crop is in what draws the form
//! that has the picture, that content does the same around the form, and the crop goes at the start
//! of the form, for all the rest that it draws. If it is the box of the form, the box becomes larger
//! and the old one becomes such a crop.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use pdfapp_page::{Matrix, Point, Rect};

use super::around::{Around, Set};
use super::{Order, Written, between, transform};
use crate::changes::Out;
use crate::content::crops::{Crop, Cropper};
use crate::content::pictures::Place;
use crate::content::{PageContent, Stream};
use crate::edits::place::{compose, reverse};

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
    pub fn new(page: &'a PageContent) -> Leaving<'a> {
        Leaving {
            page,
            exits: BTreeMap::new(),
            in_boxes: BTreeMap::new(),
        }
    }

    /// Lets what is in a place be seen in a shape, on the page as it is seen, free of some of the
    /// crops around it. `false` when it cannot be: then nothing is done.
    pub fn leave(&mut self, place: &Place, crops: &BTreeSet<u32>, shape: &[Point]) -> bool {
        let page = self.page;
        let all = || crops.iter().map(|&index| &page.crops[index as usize]);
        let Some(outermost) = all().map(run_of).min() else {
            return true;
        };
        let mut found = Vec::new();
        let mut at = place.start();
        let mut range = place.range(page);
        let mut into = None;
        loop {
            let around = Around::of(page, at);
            let is_left = |set: &Set| match set {
                Set::Crop(path) => all().any(|crop| crop.by.is_path_of(at.run, path.end)),
                _ => false,
            };
            let is_boxed = all().any(|crop| crop.by == Cropper::Box(at.run));
            let mut levels = around.levels.iter();
            let level = if at.run > outermost || is_boxed {
                Some(0)
            } else {
                levels.position(|sets| sets.iter().any(is_left))
            };
            let Some(level) = level.filter(|_| !around.is_in_text) else {
                return false;
            };
            if around.levels[level..]
                .iter()
                .flatten()
                .any(|set| *set == Set::Letters)
            {
                return false;
            }
            found.push((
                at.run,
                is_boxed,
                Exit {
                    range,
                    level,
                    around,
                    into,
                },
            ));
            if at.run <= outermost {
                break;
            }
            into = Some(at.run);
            let Some(up) = page.runs[at.run as usize].drawn_by else {
                return false;
            };
            at = up;
            range = page.operation(at).range();
        }
        for (run, is_boxed, exit) in found {
            if run > outermost || is_boxed {
                let back = reverse(self.start_of(run));
                let shape = shape.iter().map(|&point| back.apply(point));
                self.in_boxes.entry(run).or_default().extend(shape);
            }
            let level = exit.level;
            let known = self.exits.entry((run, exit.range.start)).or_insert(exit);
            known.level = known.level.min(level);
        }
        true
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
                if let Set::Crop(path) = set {
                    let mut all = self.page.crops.iter();
                    if let Some(crop) = all.find(|crop| crop.by.is_path_of(run, path.end)) {
                        write_crop(self.page, crop, units, &mut lost);
                    }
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
                        Set::Letters => continue,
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
