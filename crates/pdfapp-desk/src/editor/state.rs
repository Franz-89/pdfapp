//! What is on the pages at a moment, and which of it is selected. Cheap to keep a copy of: two
//! copies share all that is the same in both.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use pdfapp_page::{Object, ObjectId, PageKey, Rect, bounds_of};

#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    /// Only the pages with something. From the back to the front.
    pages: BTreeMap<PageKey, Arc<Vec<Arc<Object>>>>,
    /// All on one page.
    pub selected: Vec<ObjectId>,
    pub page: PageKey,
    /// Tells it from every other, to know whether it is the one that was saved.
    pub revision: u64,
}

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
        self.pages.is_empty()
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
        self.pages.len() == other.pages.len()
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
        let pages: BTreeSet<PageKey> = self.pages().chain(other.pages()).collect();
        pages.into_iter().find_map(|page| {
            let (one, two) = (self.on(page), other.on(page));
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
            Some((page, bounds_of(changed)?))
        })
    }

    pub fn select(&mut self, page: PageKey, ids: Vec<ObjectId>) {
        self.page = page;
        self.selected = ids;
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

    /// Puts the objects of a page in another order.
    pub fn arrange(&mut self, page: PageKey, arrange: impl FnOnce(&mut Vec<Arc<Object>>)) {
        if let Some(objects) = self.pages.get_mut(&page) {
            arrange(Arc::make_mut(objects));
        }
    }
}
