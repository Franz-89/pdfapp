//! What is on the pages at a moment, and which of it is selected. Cheap to keep a copy of: two
//! copies share all that is the same in both.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use pdfapp_page::{Object, ObjectId, PageKey, PieceId, Rect, bounds_of};

use super::existing::number_of;
use super::sets::{Edited, Edits};

/// The objects of a page. The states where they are the same share it.
type OnPage = Arc<Vec<Arc<Object>>>;

#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    /// Only the pages with something. From the back to the front.
    pages: BTreeMap<PageKey, OnPage>,
    /// What is changed of what was already there. Only the pages with something.
    edits: BTreeMap<PageKey, Edits>,
    /// All on one page.
    pub selected: Vec<ObjectId>,
    /// Of what was already on the page. Never together with objects.
    piece: Option<PieceId>,
    /// Its number, as for an object.
    number: Option<ObjectId>,
    pub page: PageKey,
    /// Tells it from every other, to know whether it is the one that was saved.
    pub revision: u64,
}

/// The pages already changed by [`State::change_everywhere`], before and after.
#[derive(Default)]
pub(crate) struct Again(Vec<(OnPage, OnPage)>);

impl State {
    pub fn on(&self, page: PageKey) -> &[Arc<Object>] {
        self.pages.get(&page).map_or(&[], |objects| objects)
    }

    pub fn all(&self) -> impl Iterator<Item = &Arc<Object>> {
        self.pages.values().flat_map(|objects| objects.iter())
    }

    pub fn pages(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.pages.keys().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.edits.is_empty()
    }

    pub fn edits_on(&self, page: PageKey) -> Edits {
        self.edits.get(&page).cloned().unwrap_or_default()
    }

    /// Page by page.
    pub fn all_edits(&self) -> impl Iterator<Item = &Arc<Edited>> {
        self.edits.values().flat_map(|edits| edits.values())
    }

    /// The pages with something changed of what was already there.
    pub fn edited_pages(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.edits.keys().copied()
    }

    pub fn edit(&mut self, edited: Edited) {
        let piece = edited.change.piece;
        let edits = self.edits.entry(piece.page).or_default();
        Arc::make_mut(edits).insert(piece, Arc::new(edited));
    }

    pub fn set_edits(&mut self, page: PageKey, edits: Edits) {
        if edits.is_empty() {
            self.edits.remove(&page);
        } else {
            self.edits.insert(page, edits);
        }
    }

    /// Leaves a piece as it was in the document.
    pub fn forget_edit(&mut self, piece: PieceId) {
        self.forget_edits(|edited| edited.change.piece == piece);
    }

    /// Leaves some pieces as they were in the document. Tells how many were changed.
    pub fn forget_edits(&mut self, is_forgotten: impl Fn(&Edited) -> bool) -> usize {
        let mut count = 0;
        self.edits.retain(|_, edits| {
            let gone = edits.values().filter(|edited| is_forgotten(edited)).count();
            if gone > 0 {
                Arc::make_mut(edits).retain(|_, edited| !is_forgotten(edited));
            }
            count += gone;
            !edits.is_empty()
        });
        count
    }

    /// The piece of the page that is selected.
    pub fn piece(&self) -> Option<PieceId> {
        self.piece
    }

    pub fn select_piece(&mut self, piece: PieceId) {
        self.select(piece.page, Vec::new());
        self.piece = Some(piece);
        self.number = Some(number_of(piece));
    }

    /// Those of the objects, or that of the piece.
    pub fn selected_numbers(&self) -> &[ObjectId] {
        if self.number.is_some() {
            self.number.as_slice()
        } else {
            &self.selected
        }
    }

    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty() || self.piece.is_some()
    }

    pub fn find(&self, id: ObjectId) -> Option<&Arc<Object>> {
        let here = self.on(self.page).iter().find(|object| object.id == id);
        here.or_else(|| self.all().find(|object| object.id == id))
    }

    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.selected.contains(&id)
    }

    /// From the back to the front.
    pub fn chosen(&self) -> Vec<Arc<Object>> {
        if self.selected.is_empty() {
            return Vec::new();
        }
        let objects = self.on(self.page).iter();
        let chosen = objects.filter(|object| self.is_selected(object.id));
        chosen.cloned().collect()
    }

    /// The only one selected.
    pub fn only(&self) -> Option<&Arc<Object>> {
        match self.selected[..] {
            [id] => self.on(self.page).iter().find(|object| object.id == id),
            _ => None,
        }
    }

    pub fn bounds_of_chosen(&self) -> Option<Rect> {
        bounds_of(self.chosen().iter().map(|object| &**object))
    }

    /// The same objects in the same places: only the selection can be different.
    pub fn has_same_objects(&self, other: &State) -> bool {
        self.edits == other.edits
            && self.pages.len() == other.pages.len()
            && self
                .pages
                .iter()
                .zip(&other.pages)
                .all(|((page, one), (other_page, two))| {
                    page == other_page
                        && (Arc::ptr_eq(one, two)
                            || one.len() == two.len()
                                && one
                                    .iter()
                                    .zip(two.iter())
                                    .all(|(one, two)| Arc::ptr_eq(one, two) || one == two))
                })
    }

    /// Where two states are different: on the first page that is, the box around what was added,
    /// changed or taken away.
    pub fn difference(&self, other: &State) -> Option<(PageKey, Rect)> {
        let edited = self.edited_pages().chain(other.edited_pages());
        let pages = self.pages().chain(other.pages()).chain(edited);
        let pages: BTreeSet<PageKey> = pages.collect();
        pages.into_iter().find_map(|page| {
            let (one, two) = (self.on(page), other.on(page));
            let edited = changed_edits(&self.edits_on(page), &other.edits_on(page));
            let mut changed: Vec<&Object> = Vec::new();
            for (these, those) in [(one, two), (two, one)] {
                let known: HashMap<ObjectId, &Arc<Object>> =
                    those.iter().map(|object| (object.id, object)).collect();
                changed.extend(these.iter().map(|object| &**object).filter(|object| {
                    let same = known.get(&object.id);
                    same.is_none_or(|same| ***same != **object)
                }));
            }
            if changed.is_empty() && one.iter().map(|o| o.id).ne(two.iter().map(|o| o.id)) {
                // Only in another order.
                changed.extend(one.iter().map(|object| &**object));
            }
            let places = bounds_of(changed).into_iter().chain(edited);
            Some((page, places.reduce(Rect::and)?))
        })
    }

    pub fn select(&mut self, page: PageKey, ids: Vec<ObjectId>) {
        self.page = page;
        self.selected = ids;
        self.piece = None;
        self.number = None;
    }

    /// In front of all the others.
    pub fn add(&mut self, object: Object) {
        let objects = self.pages.entry(object.page).or_default();
        Arc::make_mut(objects).push(Arc::new(object));
    }

    /// Puts each in the place of the one with its number.
    pub fn replace(&mut self, changed: impl IntoIterator<Item = Object>) {
        for object in changed {
            let Some(objects) = self.pages.get_mut(&object.page) else {
                continue;
            };
            let objects = Arc::make_mut(objects);
            if let Some(place) = objects.iter_mut().find(|other| other.id == object.id) {
                *place = Arc::new(object);
            }
        }
    }

    pub fn remove(&mut self, page: PageKey, ids: &[ObjectId]) {
        if let Some(objects) = self.pages.get_mut(&page) {
            Arc::make_mut(objects).retain(|object| !ids.contains(&object.id));
            if objects.is_empty() {
                self.pages.remove(&page);
            }
        }
        self.selected.retain(|id| !ids.contains(id));
    }

    /// Changes an object of a page without making another state of it: for something that is found
    /// out later about it. The states that share the page go on sharing it.
    pub fn change_everywhere(
        &mut self,
        page: PageKey,
        change: &impl Fn(&Object) -> Option<Object>,
        again: &mut Again,
    ) -> bool {
        let Some(objects) = self.pages.get_mut(&page) else {
            return false;
        };
        let before = objects.clone();
        let known = again.0.iter().find(|(old, _)| Arc::ptr_eq(old, &before));
        let now = known.map(|(_, now)| now.clone()).unwrap_or_else(|| {
            let one = |object: &Arc<Object>| change(object).map_or(object.clone(), Arc::new);
            let changed = before.iter().any(|object| change(object).is_some());
            let now = if changed {
                Arc::new(before.iter().map(one).collect())
            } else {
                before.clone()
            };
            again.0.push((before.clone(), now.clone()));
            now
        });
        let is_changed = !Arc::ptr_eq(&before, &now);
        *objects = now;
        is_changed
    }

    /// Puts the objects of a page in another order.
    pub fn arrange(&mut self, page: PageKey, arrange: impl FnOnce(&mut Vec<Arc<Object>>)) {
        if let Some(objects) = self.pages.get_mut(&page) {
            arrange(Arc::make_mut(objects));
        }
    }
}

/// Around the pieces that are not the same in two states, where they are in each.
fn changed_edits(one: &Edits, two: &Edits) -> Option<Rect> {
    let mut places = Vec::new();
    for (these, those) in [(one, two), (two, one)] {
        let changed = these
            .iter()
            .filter(|(id, edited)| those.get(id) != Some(edited));
        for (id, edited) in changed {
            places.extend(edited.now);
            if !those.contains_key(id) || edited.now.is_none() {
                places.push(edited.was);
            }
        }
    }
    places.into_iter().reduce(Rect::and)
}
