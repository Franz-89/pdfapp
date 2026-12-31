//! What will not come out as a person expects, to be said before saving.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use pdfapp_core::PdfError;
use pdfapp_page::{Point, Quad, Surprise, To};
use qpdf::{QPdf, QPdfDictionary, QPdfObject};

use super::leave::{Asked, Leaving};
use super::{Changed, planned};
use crate::assemble::object::{Id, id};
use crate::assemble::resources::add_names;
use crate::changes::reach::{Contents, Plan, copies};
use crate::content::{At, PageContent};
use crate::document::dict;

/// How far out of its page something can be without a word, in points.
const OUT: f64 = 1.0;

/// For each of the changes of a page, made together.
pub fn foresee(
    pdf: &QPdf,
    page: &PageContent,
    changes: &[Changed],
) -> Result<Vec<Vec<Surprise>>, PdfError> {
    let mut found = Vec::with_capacity(changes.len());
    let staying = images_staying(pdf, page, changes)?;
    for change in changes {
        let &(images, piece, to) = change;
        let mut surprises = Vec::new();
        let goes_to = match to {
            To::Picture(_) => piece.spot(Some(to), None).map(|spot| spot.quad),
            _ => None,
        };
        if goes_to.is_some_and(|quad| is_off(page, &quad)) {
            surprises.push(Surprise::OffPage);
        }
        let mut objects = images
            .iter()
            .filter_map(|&index| page.images[index as usize].object);
        if goes_away(to) && objects.any(|object| staying.contains(&object)) {
            surprises.push(Surprise::StaysElsewhere);
        }
        found.push(surprises);
    }
    let all = planned(page, changes)?;
    let asked: Vec<&Asked> = all.iter().map(|one| &one.asked).collect();
    let (_, are_free) = Leaving::new(page, &asked);
    for (one, _) in all.iter().zip(are_free).filter(|(_, is_free)| !is_free) {
        found[one.index].insert(0, Surprise::Cut);
    }
    Ok(found)
}

/// Whether the image that was there is not wanted any more.
fn goes_away(to: &To) -> bool {
    match to {
        To::Gone => true,
        To::Picture(change) => change.image.is_some(),
        To::Line(_) => false,
    }
}

fn is_off(page: &PageContent, quad: &Quad) -> bool {
    let sides = Quad::from(page.sides).0.map(|one| page.to_view.apply(one));
    let is_in = |at: f64, part: fn(&Point) -> f64| {
        let low = sides.iter().map(part).fold(f64::MAX, f64::min);
        let high = sides.iter().map(part).fold(f64::MIN, f64::max);
        (low - OUT..=high + OUT).contains(&at)
    };
    let is_in = |point: &Point| is_in(point.x, |one| one.x) && is_in(point.y, |one| one.y);
    !quad.0.iter().all(is_in)
}

/// The images that would stay in the file after these changes.
fn images_staying(
    pdf: &QPdf,
    page: &PageContent,
    changes: &[Changed],
) -> Result<HashSet<Id>, PdfError> {
    let changes = changes.iter().filter(|(_, _, to)| goes_away(to));
    let images = changes.flat_map(|(images, ..)| images.iter());
    let images: Vec<_> = images.map(|&index| &page.images[index as usize]).collect();
    let mut objects: HashSet<Id> = images.iter().filter_map(|image| image.object).collect();
    if objects.is_empty() || !page.is_complete {
        return Ok(objects);
    }
    let copies = copies(pdf, &objects);
    objects.extend(copies.keys());
    let places: Vec<At> = images.iter().map(|image| image.at).collect();
    let mut needed = staying(pdf, page, &places, objects)?;
    let of_copies = copies.iter().filter(|(copy, _)| needed.contains(copy));
    let of_copies: Vec<Id> = of_copies.map(|(_, image)| *image).collect();
    needed.extend(of_copies);
    Ok(needed)
}

/// Which of some objects would stay in the file, or of the forms around these places, when what is drawn
/// there is not drawn any more, or is a copy.
pub fn staying(
    pdf: &QPdf,
    page: &PageContent,
    places: &[At],
    mut objects: HashSet<Id>,
) -> Result<HashSet<Id>, PdfError> {
    // What will not be drawn: these, and the forms around them, which change or are copied.
    let mut gone: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for &place in places {
        let mut next = Some(place);
        while let Some(at) = next {
            if !gone.entry(at.run).or_default().insert(at.operation) {
                break;
            }
            let run = page.runs[at.run as usize];
            objects.extend(page.stream_of(at.run).object);
            next = run.drawn_by;
        }
    }
    let mut plan = Plan::default();
    for (run, operations) in gone {
        let stream = page.stream_of(run);
        let mut names = HashSet::new();
        let mut start = 0;
        for operation in operations {
            let range = stream.operations[operation as usize].range();
            add_names(&stream.bytes[start..range.start], &mut names);
            start = range.end;
        }
        add_names(&stream.bytes[start..], &mut names);
        if run == 0 {
            plan.page = Some((page.index as usize, names));
        } else {
            plan.drawn.extend(drawn(page, run, &names));
        }
    }
    Ok(Contents::of(pdf)?.needed(pdf, &objects, &plan))
}

/// What some names stand for in the content of a run.
fn drawn(page: &PageContent, run: u32, names: &HashSet<String>) -> Vec<QPdfObject> {
    let list = |run: u32| -> Option<QPdfDictionary> {
        dict(page.resources_of(run)?.clone())?
            .get("/XObject")
            .and_then(dict)
    };
    let lists = [list(run), list(0)];
    let find = |name: &String| lists.iter().flatten().find_map(|list| list.get(name));
    let found = names.iter().filter_map(find);
    found.filter(|object| id(object).is_some()).collect()
}
