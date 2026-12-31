//! What will not come out as a person expects, to be said before saving.

use std::collections::{HashMap, HashSet};

use pdfapp_page::{Piece, Point, Quad, Surprise, To};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use super::Changing;
use crate::assemble::object::{Id, id};
use crate::assemble::resources::add_names;
use crate::content::PageContent;
use crate::content::bytes::{Budget, MOST, decoded};
use crate::document::{self, array, dict};

/// How far out of its page something can be without a word, in points.
const OUT: f64 = 1.0;

/// Forms looked at to find an image in other pages. In a document with more, nothing is said.
const MOST_FORMS: usize = 20_000;

/// `images` are those of the piece, as for [`change`](super::change).
pub fn foresee(
    pdf: &QPdf,
    page: &PageContent,
    images: &[u32],
    piece: &Piece,
    to: &To,
) -> Vec<Surprise> {
    let mut found = Vec::new();
    let (goes_to, is_new) = match to {
        To::Picture(change) => (
            piece.spot(Some(to), None).map(|spot| spot.quad),
            change.image.is_some(),
        ),
        _ => (None, true),
    };
    if let Some(quad) = goes_to {
        if is_cut(page, images, piece, to, &quad) {
            found.push(Surprise::Cut);
        }
        let sides = Quad::from(page.sides).0.map(|one| page.to_view.apply(one));
        let is_in = |point: &Point| {
            let within = |low: f64, at: f64, high: f64| (low - OUT..=high + OUT).contains(&at);
            let least = |part: fn(&Point) -> f64| sides.iter().map(part).fold(f64::MAX, f64::min);
            let most = |part: fn(&Point) -> f64| sides.iter().map(part).fold(f64::MIN, f64::max);
            within(least(|one| one.x), point.x, most(|one| one.x))
                && within(least(|one| one.y), point.y, most(|one| one.y))
        };
        if !quad.0.iter().all(is_in) {
            found.push(Surprise::OffPage);
        }
    }
    if is_new && stays_elsewhere(pdf, page, images) {
        found.push(Surprise::StaysElsewhere);
    }
    found
}

/// Whether a crop will hide a part of it, because it cannot come out of it.
fn is_cut(page: &PageContent, images: &[u32], piece: &Piece, to: &To, quad: &Quad) -> bool {
    let Some(by) = piece.to_page(to) else {
        return false;
    };
    let mut trial = Changing::new(page);
    images.iter().any(|&index| match to {
        To::Picture(change) if change.image.is_some() => !trial.free(index, piece, &quad.0),
        _ => !trial.move_by(index, piece, by),
    })
}

/// Whether the same image is drawn somewhere else, in this page or in the others.
fn stays_elsewhere(pdf: &QPdf, page: &PageContent, images: &[u32]) -> bool {
    let objects = images
        .iter()
        .filter_map(|&index| page.images[index as usize].object);
    let objects: HashSet<Id> = objects.collect();
    if objects.is_empty() {
        return false;
    }
    let mut others = (0..)
        .zip(&page.images)
        .filter(|(index, _)| !images.contains(index));
    if others.any(|(_, image)| image.object.is_some_and(|object| objects.contains(&object))) {
        return true;
    }
    let mut look = Look {
        objects,
        forms: HashMap::new(),
        budget: Budget::default(),
    };
    let pages = document::pages(pdf).unwrap_or_default();
    let others = (0..).zip(pages).filter(|(index, _)| *index != page.index);
    others.into_iter().any(|(_, page)| {
        let resources = document::inherited(&page, "/Resources").and_then(dict);
        let contents = page.get("/Contents").map_or_else(Vec::new, |contents| {
            array(contents.clone()).map_or_else(|| vec![contents], |all| all.iter().collect())
        });
        resources.is_some_and(|resources| look.draws(&resources, &resources, &contents))
    })
}

struct Look {
    objects: HashSet<Id>,
    /// Whether each form draws one of them. Not while it is being looked at.
    forms: HashMap<Id, bool>,
    budget: Budget,
}

impl Look {
    fn draws(
        &mut self,
        resources: &QPdfDictionary,
        of_page: &QPdfDictionary,
        contents: &[QPdfObject],
    ) -> bool {
        let Some(list) = resources.get("/XObject").and_then(dict) else {
            return false;
        };
        let known = list.keys().into_iter().filter_map(|name| {
            let object = list.get(&name)?;
            Some((name, id(&object)?, object))
        });
        // An image is an object like a form, but has nothing in it to look at.
        let known: Vec<(String, Id, QPdfObject)> = known
            .filter(|(_, id, object)| self.objects.contains(id) || is_form(object))
            .collect();
        if known.is_empty() {
            return false;
        }
        let mut said = HashSet::new();
        for content in contents {
            if let Some(content) = decoded(content.clone(), MOST, &self.budget) {
                add_names(&content, &mut said);
            }
        }
        known
            .into_iter()
            .filter(|(name, ..)| said.contains(name))
            .any(|(_, id, object)| {
                self.objects.contains(&id) || self.form_draws(id, object, of_page)
            })
    }

    fn form_draws(&mut self, id: Id, form: QPdfObject, of_page: &QPdfDictionary) -> bool {
        if let Some(&known) = self.forms.get(&id) {
            return known;
        }
        if self.forms.len() == MOST_FORMS {
            return false;
        }
        self.forms.insert(id, false);
        let own = QPdfStream::from(form.clone())
            .get_dictionary()
            .get("/Resources");
        let own = own.and_then(dict);
        let draws = self.draws(own.as_ref().unwrap_or(of_page), of_page, &[form]);
        self.forms.insert(id, draws);
        draws
    }
}

fn is_form(object: &QPdfObject) -> bool {
    object.get_type() == QPdfObjectType::Stream && {
        let entries = QPdfStream::from(object.clone()).get_dictionary();
        crate::assemble::object::is_name(&entries, "/Subtype", "/Form")
    }
}
