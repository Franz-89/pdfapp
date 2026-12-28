//! Bookmarks.

use std::collections::{BTreeSet, HashSet};

use qpdf::{QPdf, QPdfDictionary, QPdfObject};

use super::Plan;
use super::destinations::{Destination, Destinations};
use super::object::{bring, id, integer, is_name, new_indirect, string};
use super::source::Pages;
use super::wiring::Wiring;
use crate::document::{array, dict, number};

pub struct Bookmark {
    /// Position in the document, for counting.
    index: u32,
    title: Vec<u8>,
    color: Option<[f64; 3]>,
    /// Bold and italic.
    style: i64,
    open: bool,
    goal: Goal,
    kids: Vec<Bookmark>,
}

enum Goal {
    /// Only a title for what is under it.
    None,
    Page(Destination),
    /// A page that does not exist, not even in the original.
    Nowhere,
    /// Something else, such as a web address.
    Action(QPdfObject),
}

pub fn read(root: &QPdfDictionary, pages: &Pages, names: &Destinations) -> Vec<Bookmark> {
    let mut reader = Reader {
        pages,
        names,
        seen: HashSet::new(),
        count: 0,
    };
    root.get("/Outlines")
        .and_then(dict)
        .map(|top| reader.kids(&top, 0))
        .unwrap_or_default()
}

struct Reader<'a> {
    pages: &'a Pages,
    names: &'a Destinations,
    seen: HashSet<super::object::Id>,
    count: u32,
}

impl Reader<'_> {
    fn kids(&mut self, parent: &QPdfDictionary, depth: u32) -> Vec<Bookmark> {
        const DEEPEST: u32 = 64;
        let mut all = Vec::new();
        let mut next = parent.get("/First").and_then(dict);
        while let Some(item) = next.filter(|_| depth < DEEPEST) {
            // A damaged list can go back to its beginning.
            if id(&item).is_none_or(|id| !self.seen.insert(id)) {
                break;
            }
            let index = self.count;
            self.count += 1;
            all.push(Bookmark {
                index,
                title: item
                    .get("/Title")
                    .and_then(|t| string(&t))
                    .unwrap_or_default(),
                color: item.get("/C").and_then(array).and_then(|color| {
                    let part = |index| color.get(index).and_then(number);
                    Some([part(0)?, part(1)?, part(2)?])
                }),
                style: item.get("/F").and_then(|f| integer(&f)).unwrap_or(0),
                open: item.get("/Count").and_then(|c| integer(&c)).unwrap_or(0) > 0,
                goal: self.goal(&item),
                kids: self.kids(&item, depth + 1),
            });
            next = item.get("/Next").and_then(dict);
        }
        all
    }

    fn goal(&self, item: &QPdfDictionary) -> Goal {
        let page = |place: Option<QPdfObject>| {
            place
                .and_then(|place| self.names.resolve(&place, self.pages))
                .map_or(Goal::Nowhere, |(_, place)| Goal::Page(place))
        };
        if let Some(place) = item.get("/Dest") {
            return page(Some(place));
        }
        match item.get("/A").and_then(dict) {
            Some(action) if is_name(&action, "/S", "/GoTo") => page(action.get("/D")),
            Some(action) => Goal::Action(action.into()),
            None => Goal::None,
        }
    }
}

/// Adds the bookmarks of the sources to the result, one source after the other.
pub struct Writer<'a> {
    pub target: &'a QPdf,
    pub plan: &'a Plan<'a>,
    /// Those of the result.
    pub pages: &'a [QPdfDictionary],
    /// Which bookmarks were left out: source and position.
    pub lost: BTreeSet<(usize, u32)>,
}

/// A bookmark that is in the result.
struct Written {
    item: QPdfDictionary,
    /// How many lines it takes in the list, itself included.
    lines: i64,
}

impl Writer<'_> {
    /// `wirings` are those of the first instance of each source, which bookmarks go to.
    pub fn write(&mut self, wirings: &mut [(usize, &mut Wiring)]) -> Option<QPdfDictionary> {
        let top = new_indirect(self.target);
        let mut all = Vec::new();
        for (source, wiring) in wirings {
            let bookmarks = &self.plan.sources[*source].bookmarks;
            all.extend(self.level(*source, bookmarks, wiring));
        }
        if all.is_empty() {
            return None;
        }
        top.set("/Type", self.target.new_name("/Outlines"));
        let lines = link(&top, &all);
        top.set("/Count", self.target.new_integer(lines));
        Some(top)
    }

    fn level(
        &mut self,
        source: usize,
        bookmarks: &[Bookmark],
        wiring: &mut Wiring,
    ) -> Vec<Written> {
        bookmarks
            .iter()
            .filter_map(|bookmark| self.bookmark(source, bookmark, wiring))
            .collect()
    }

    fn bookmark(
        &mut self,
        source: usize,
        bookmark: &Bookmark,
        wiring: &mut Wiring,
    ) -> Option<Written> {
        let kids = self.level(source, &bookmark.kids, wiring);
        let goal = match &bookmark.goal {
            Goal::Page(place) => self
                .plan
                .first(source, place.page)
                .map(|position| ("/Dest", place.to_array(&self.pages[position]))),
            Goal::Action(action) => wiring
                .rewire_or_drop(action.clone())
                .map(|action| ("/A", bring(self.target, action))),
            Goal::None | Goal::Nowhere => None,
        };
        if goal.is_none() && kids.is_empty() {
            match bookmark.goal {
                // The title of an empty group says nothing.
                Goal::None | Goal::Nowhere if !bookmark.kids.is_empty() => return None,
                // It did nothing in the original either.
                Goal::None | Goal::Nowhere => {}
                _ => {
                    self.lost.insert((source, bookmark.index));
                    return None;
                }
            }
        }

        let pdf = self.target;
        let item = new_indirect(pdf);
        item.set("/Title", pdf.new_binary_string(&bookmark.title));
        if let Some((key, goal)) = goal {
            item.set(key, goal);
        }
        if let Some(color) = bookmark.color {
            let color = color.map(|part| pdf.new_real(part, 4).into());
            item.set("/C", pdf.new_array_from(color));
        }
        if bookmark.style != 0 {
            item.set("/F", pdf.new_integer(bookmark.style));
        }
        let mut lines = 1;
        if !kids.is_empty() {
            let inside = link(&item, &kids);
            item.set(
                "/Count",
                pdf.new_integer(if bookmark.open { inside } else { -inside }),
            );
            if bookmark.open {
                lines += inside;
            }
        }
        Some(Written { item, lines })
    }
}

/// Connects bookmarks to the one above and to each other. Returns how many lines they take.
fn link(parent: &QPdfDictionary, kids: &[Written]) -> i64 {
    for kid in kids {
        kid.item.set("/Parent", parent);
    }
    for pair in kids.windows(2) {
        pair[0].item.set("/Next", &pair[1].item);
        pair[1].item.set("/Prev", &pair[0].item);
    }
    if let (Some(first), Some(last)) = (kids.first(), kids.last()) {
        parent.set("/First", &first.item);
        parent.set("/Last", &last.item);
    }
    kids.iter().map(|kid| kid.lines).sum()
}
