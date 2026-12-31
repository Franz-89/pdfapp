//! What is changed of the original pages, and with which changes each page is drawn.
//!
//! The engine draws a page with a set of changes. A drawing takes a moment, so the page goes on being
//! shown with the set it had until all that is different in the window has come, and then changes at once.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use pdfapp_page::{Change, Piece, PieceId, Rect};

/// A piece that is not as it was.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edited {
    pub change: Change,
    /// Around what it painted, and around what it paints now: nothing when it is gone.
    pub was: Rect,
    pub now: Option<Rect>,
    /// Of a line with a new text: see [`Piece::spot`].
    pub width: Option<f64>,
}

/// Those of a page. The states where they are the same share it.
pub(crate) type Edits = Arc<BTreeMap<PieceId, Arc<Edited>>>;

/// How far out of its box something can paint, for each point of its height: the tail of an italic
/// letter, an accent on a capital.
const OUT: f64 = 0.5;

impl Edited {
    /// `None` when the change makes no sense for this piece.
    pub fn new(piece: &Piece, change: Change, width: Option<f64>) -> Option<Edited> {
        let place = |spot: pdfapp_page::Spot| Rect::around(spot.quad.0);
        let is_gone = change.to == pdfapp_page::To::Gone;
        let now = piece.spot(Some(&change.to), width).and_then(place);
        if !change.is_about(piece) || change.validate().is_err() || now.is_none() != is_gone {
            return None;
        }
        Some(Edited {
            change,
            was: piece.spot(None, None).and_then(place)?,
            now,
            width,
        })
    }
}

/// The changes a page is drawn with. No two different sets have the same number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct SetId(u32);

impl SetId {
    /// The page as it is in the document.
    pub const ORIGINAL: SetId = SetId(0);
}

/// Another set in which a part of a page looks the same.
pub(crate) struct Alike {
    pub set: SetId,
    /// The parts of the page that do not, in points.
    pub different: Vec<Rect>,
}

struct Known {
    id: SetId,
    edits: Edits,
    /// As the engine takes them.
    list: Arc<Vec<Change>>,
}

/// The sets of each page.
#[derive(Default)]
pub(crate) struct Sets {
    /// The one used last is at the end.
    known: HashMap<u32, Vec<Known>>,
    last: u32,
    /// The one that a page must have, and the one with which it is seen until that has come.
    wished: HashMap<u32, SetId>,
    shown: HashMap<u32, SetId>,
    /// The one that a page will need as soon as the hand moves.
    ahead: HashMap<u32, SetId>,
}

/// More than these of a page are forgotten, and drawn again if they come back.
const MOST: usize = 24;

impl Sets {
    /// The page must be seen with these changes. Tells whether it is another set than before.
    pub fn wish(&mut self, page: u32, edits: &Edits) -> bool {
        let id = self.number(page, edits);
        self.wished.insert(page, id).unwrap_or_default() != id
    }

    /// The page will soon be seen with these changes, if any.
    pub fn look_ahead(&mut self, page: u32, edits: Option<&Edits>) {
        match edits {
            Some(edits) => {
                let id = self.number(page, edits);
                self.ahead.insert(page, id);
            }
            None => {
                self.ahead.remove(&page);
            }
        }
    }

    pub fn ahead(&self, page: u32) -> Option<SetId> {
        self.ahead.get(&page).copied()
    }

    fn number(&mut self, page: u32, edits: &Edits) -> SetId {
        if edits.is_empty() {
            return SetId::ORIGINAL;
        }
        let known = self.known.entry(page).or_default();
        let is_it = |one: &Known| Arc::ptr_eq(&one.edits, edits) || one.edits == *edits;
        let found = known.iter().position(is_it);
        let set = match found {
            Some(place) => known.remove(place),
            None => {
                self.last += 1;
                let list = edits.values().map(|edited| edited.change.clone());
                Known {
                    id: SetId(self.last),
                    edits: edits.clone(),
                    list: Arc::new(list.collect()),
                }
            }
        };
        let id = set.id;
        known.push(set);
        let shown = self.shown.get(&page).copied();
        if known.len() > MOST
            && let Some(oldest) = known.iter().position(|one| Some(one.id) != shown)
        {
            known.remove(oldest);
        }
        id
    }

    pub fn wished(&self, page: u32) -> SetId {
        self.wished.get(&page).copied().unwrap_or_default()
    }

    pub fn shown(&self, page: u32) -> SetId {
        self.shown.get(&page).copied().unwrap_or_default()
    }

    /// From now on the page is seen as it must be.
    pub fn show_wished(&mut self, page: u32) {
        self.shown.insert(page, self.wished(page));
    }

    /// The pages that are not yet seen as they must be.
    pub fn late(&self) -> Vec<u32> {
        let pages = self.wished.keys().copied();
        pages
            .filter(|&page| self.wished(page) != self.shown(page))
            .collect()
    }

    /// What a set does to a piece. `None` when it leaves it as it was.
    pub fn edit_of(&self, set: SetId, piece: PieceId) -> Option<&Arc<Edited>> {
        self.find(piece.page.0, set)?.edits.get(&piece)
    }

    pub fn edits(&self, page: u32, set: SetId) -> Edits {
        let found = self.find(page, set);
        found.map_or_else(Edits::default, |known| known.edits.clone())
    }

    pub fn changes(&self, page: u32, set: SetId) -> Arc<Vec<Change>> {
        let found = self.find(page, set);
        found.map_or_else(Arc::default, |known| known.list.clone())
    }

    fn find(&self, page: u32, set: SetId) -> Option<&Known> {
        self.known.get(&page)?.iter().find(|known| known.id == set)
    }

    /// Where a page is not the same with one set and with another.
    pub fn different(&self, page: u32, one: SetId, other: SetId) -> Vec<Rect> {
        if one == other {
            return Vec::new();
        }
        let nothing = Edits::default();
        let edits = |set| self.find(page, set).map_or(&nothing, |known| &known.edits);
        let (one, other) = (edits(one), edits(other));
        let mut places = Vec::new();
        for (these, those) in [(one, other), (other, one)] {
            for (piece, edited) in these.iter() {
                let there = those.get(piece);
                if there.is_some_and(|there| Arc::ptr_eq(there, edited) || there == edited) {
                    continue;
                }
                places.extend(edited.now);
                if there.is_none() {
                    places.push(edited.was);
                }
            }
        }
        let grown = |place: Rect| place.grown(1.0 + OUT * smaller_side(place));
        places.into_iter().map(grown).collect()
    }

    /// The other sets that a part of the page can be taken from while its own is not there: the one it is
    /// seen with, that of the document, and the others from the last one.
    pub fn alike(&self, page: u32, set: SetId) -> Vec<Alike> {
        let known = self.known.get(&page).into_iter().flatten().rev();
        let mut others = vec![self.shown(page), SetId::ORIGINAL];
        others.extend(known.map(|known| known.id));
        let mut seen = vec![set];
        others.retain(|other| {
            let is_new = !seen.contains(other);
            seen.push(*other);
            is_new
        });
        let alike = |other| Alike {
            set: other,
            different: self.different(page, set, other),
        };
        others.into_iter().map(alike).collect()
    }

    /// Another version of the document.
    pub fn clear(&mut self) {
        // The numbers go on: an answer about one of before must not be taken for another.
        *self = Sets {
            last: self.last,
            ..Sets::default()
        };
    }
}

fn smaller_side(place: Rect) -> f64 {
    let size = place.size();
    size.width.min(size.height)
}

#[cfg(test)]
mod tests {
    use pdfapp_page::{Color, Line, LineChange, PageKey, PieceKind, Point, Quad, To};

    use super::*;

    fn piece(index: u32) -> Piece {
        let top = 100.0 * f64::from(index);
        let page = PageKey(0);
        Piece {
            id: PieceId { page, index },
            quad: Quad::from(Rect::new(10.0, top, 60.0, top + 10.0)),
            kind: PieceKind::Line(Line {
                text: format!("line {index}"),
                size: 10.0,
                is_one_size: true,
                color: Some(Color::BLACK),
                is_one_color: true,
                is_cut: false,
                start: Point::new(10.0, top + 8.0),
                angle: 0.0,
            }),
            refused: Vec::new(),
        }
    }

    fn edits(all: &[(u32, To)]) -> Edits {
        let one = |(index, to): &(u32, To)| {
            let piece = piece(*index);
            let change = Change::new(&piece, to.clone());
            let edited = Edited::new(&piece, change, None).unwrap();
            (piece.id, Arc::new(edited))
        };
        Arc::new(all.iter().map(one).collect())
    }

    fn moved(x: f64) -> To {
        To::Line(LineChange {
            moved: Point::new(x, 0.0),
            ..LineChange::default()
        })
    }

    #[test]
    fn the_same_changes_are_the_same_set() {
        let mut sets = Sets::default();
        assert!(!sets.wish(0, &edits(&[])));
        assert_eq!(sets.wished(0), SetId::ORIGINAL);
        assert!(sets.wish(0, &edits(&[(1, To::Gone)])));
        let gone = sets.wished(0);
        assert_eq!(sets.changes(0, gone).len(), 1);
        assert_eq!(sets.late(), [0]);
        assert_eq!(sets.shown(0), SetId::ORIGINAL);
        sets.show_wished(0);
        assert!(sets.late().is_empty());
        assert!(sets.wish(0, &edits(&[(1, moved(9.0))])));
        assert_ne!(sets.wished(0), gone);
        assert!(sets.wish(0, &edits(&[(1, To::Gone)])));
        assert_eq!(sets.wished(0), gone);
        // Another page has its own, and another document none of these.
        assert!(sets.wish(1, &edits(&[(1, To::Gone)])));
        assert_ne!(sets.wished(1), gone);
        sets.clear();
        sets.wish(0, &edits(&[(1, To::Gone)]));
        assert_ne!(sets.wished(0), gone);
    }

    #[test]
    fn two_sets_are_different_where_a_piece_was_or_is() {
        let mut sets = Sets::default();
        sets.wish(0, &edits(&[(1, To::Gone), (2, moved(200.0))]));
        let one = sets.wished(0);
        sets.show_wished(0);
        sets.wish(0, &edits(&[(1, To::Gone), (2, moved(300.0))]));
        let other = sets.wished(0);
        let touches = |places: &[Rect], x: f64, y: f64| {
            places.iter().any(|place| place.contains(Point::new(x, y)))
        };
        // The one that is gone in both is not looked at, nor is where the other was before both.
        let places = sets.different(0, one, other);
        assert!(touches(&places, 230.0, 205.0) && touches(&places, 330.0, 205.0));
        assert!(!touches(&places, 30.0, 205.0) && !touches(&places, 30.0, 105.0));
        let places = sets.different(0, SetId::ORIGINAL, other);
        assert!(touches(&places, 30.0, 205.0) && touches(&places, 30.0, 105.0));
        assert!(!touches(&places, 230.0, 205.0));
        assert!(sets.different(0, other, other).is_empty());

        let alike: Vec<SetId> = sets.alike(0, other).iter().map(|one| one.set).collect();
        assert_eq!(alike, [one, SetId::ORIGINAL]);
    }

    #[test]
    fn old_sets_are_forgotten_but_not_the_one_that_is_seen() {
        let mut sets = Sets::default();
        sets.wish(0, &edits(&[(0, To::Gone)]));
        let seen = sets.wished(0);
        sets.show_wished(0);
        for x in 1..100 {
            sets.wish(0, &edits(&[(0, moved(f64::from(x)))]));
        }
        assert_eq!(sets.known[&0].len(), MOST);
        assert_eq!(sets.changes(0, seen).len(), 1);
        assert_eq!(sets.changes(0, sets.wished(0)).len(), 1);
    }
}
