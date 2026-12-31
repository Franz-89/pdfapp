//! Which operator writes each letter of a changed line, so that it is read in its order and nothing hides
//! it.
//!
//! An operator is a place in the order in which a page is painted, inside a crop, on a layer. A letter that
//! is written by another one than its own can come under a panel that was painted between the two, or
//! outside of a crop. So the choice is judged for each letter where it is written, not where it comes from.

use std::collections::{HashMap, HashSet};

use pdfapp_page::{Fonts, Rect};
use qpdf::{QPdfObject, QPdfStream};

use super::ink;
use super::line::{Added, Glyph};
use super::near::Near;
use crate::assemble::object::id;
use crate::content::lines::Line;
use crate::content::{Operand, Operands, PageContent, Show, State};

/// Less than this is not seen, in points.
pub const ROOM: f64 = 0.5;

/// A letter nearer than this to where it was has not moved, in points.
const STILL: f64 = 1e-4;

/// A letter with the operator that writes it.
#[derive(Clone, Debug)]
pub struct Written {
    /// In [`PageContent::shows`].
    pub host: u32,
    /// The letters of the show from this one on come after it.
    pub before: u32,
    /// It has not moved, and keeps its bytes.
    pub stays: bool,
    pub letter: Added,
}

pub enum Way {
    InOperators(Vec<Written>),
    /// Over the rest of the page, where nothing hides it.
    OnTop(Vec<Added>),
}

/// What judges the ways of one line.
pub struct Judge<'a> {
    page: &'a PageContent,
    line: &'a Line,
    fonts: &'a Fonts,
    /// What is painted over something else, each with how many of [`PageContent::painted`] it can hide.
    covers: &'a Near<u32>,
    /// Where each letter of the line was seen.
    before: Vec<(&'a Show, Rect)>,
    /// How far they went out of their crops.
    cut: f64,
}

impl<'a> Judge<'a> {
    pub fn new(
        page: &'a PageContent,
        line: &'a Line,
        fonts: &'a Fonts,
        covers: &'a Near<u32>,
    ) -> Judge<'a> {
        let before = own_ink(page, line, fonts);
        let cut = before.iter().filter_map(|(show, ink)| out_of(show, *ink));
        Judge {
            page,
            line,
            fonts,
            covers,
            cut: cut.fold(0.0, f64::max),
            before,
        }
    }

    /// The way to write the letters of a line, given in the order in which they are read. `None` when something would hide one of them everywhere.
    pub fn find(&self, letters: &[Added], is_new_text: bool) -> Option<Way> {
        let own = || in_own(self.page, letters);
        let in_order = || {
            if is_new_text {
                in_order(self.page, self.line, letters)
            } else {
                own()
            }
        };
        if let Some(ways) = Some(in_order()).filter(|all| self.is_good(all)) {
            return Some(Way::InOperators(ways));
        }
        // Where the last of the line is painted, over what lies between its parts.
        let has_shadow = self.line.letters.iter().any(|one| one.is_copy);
        let at_last = || at_last(self.page, self.line, letters);
        if let Some(ways) = at_last().filter(|all| !has_shadow && self.is_good(all)) {
            return Some(Way::InOperators(ways));
        }
        if self.can_lift(letters) {
            return Some(Way::OnTop(letters.to_vec()));
        }
        // It was not in its order before either.
        let was_in_order = {
            let own = self.line.letters.iter().map(|one| one.letter);
            own.is_sorted()
        };
        let as_it_was = Some(own()).filter(|all| !was_in_order && self.is_good(all));
        as_it_was.map(Way::InOperators)
    }

    /// Where each letter would be if nothing were hidden.
    pub fn in_own(&self, letters: &[Added]) -> Vec<Written> {
        in_own(self.page, letters)
    }

    /// Whether nothing hides or cuts a letter that did not hide or cut one of the line before, and all
    /// are on their layers.
    fn is_good(&self, letters: &[Written]) -> bool {
        let is_mixed = letters.iter().any(|one| one.host != one.letter.looks);
        if is_mixed && !can_mix(self.page, self.line) {
            return false;
        }
        let mut layers = HashMap::new();
        let mut layers_of = |show: u32| {
            let known = layers.entry(show);
            known.or_insert_with(|| layers_of(self.page, show)).clone()
        };
        letters.iter().filter(|one| !one.stays).all(|one| {
            let host = &self.page.shows[one.host as usize];
            let has_layer = one.host == one.letter.stands
                || are_same(&layers_of(one.host), &layers_of(one.letter.stands));
            has_layer
                && self
                    .ink(&one.letter)
                    .is_none_or(|ink| self.is_seen(host, ink))
        })
    }

    fn is_seen(&self, host: &Show, ink: Rect) -> bool {
        let is_cut = out_of(host, ink).is_some_and(|out| out > self.cut + ROOM);
        !is_cut && !self.is_covered(host.painted, ink)
    }

    /// Whether something painted after `painted` hides a box, that hid nothing of the line before.
    fn is_covered(&self, painted: u32, ink: Rect) -> bool {
        let hides = |cover: Rect, ink: Rect| ink::meet(cover.grown(-ROOM), ink);
        let mut near = self.covers.to(ink).filter(|(_, over)| *over > painted);
        near.any(|(cover, over)| {
            let mut before = self.before.iter();
            let did = before.any(|(show, ink)| *over > show.painted && hides(*cover, *ink));
            hides(*cover, ink) && !did
        })
    }

    fn ink(&self, letter: &Added) -> Option<Rect> {
        let show = &self.page.shows[letter.looks as usize];
        let place = (letter.at, letter.scale);
        ink::around(self.page, show, &letter.glyph, place, self.fonts)
    }

    /// Whether the letters look the same over all the rest of the page. What is seen through something, or
    /// mixes with what is under it, does not.
    fn can_lift(&self, letters: &[Added]) -> bool {
        let shows: HashSet<u32> = letters
            .iter()
            .flat_map(|letter| [letter.looks, letter.stands])
            .collect();
        shows.into_iter().all(|index| {
            let show = &self.page.shows[index as usize];
            let state = &show.state;
            let is_opaque = state.fill_alpha == 1.0 && state.stroke_alpha == 1.0;
            let is_even =
                state.fill_alpha == state.stroke_alpha || !state.fills() || !state.strokes();
            // In a form a transparency can be that of all the form.
            let is_seen_through = is_even && show.at.run == 0;
            !state.is_masked
                && !state.is_blended
                && (is_opaque || is_seen_through)
                && layers_of(self.page, index).is_some()
        })
    }
}

/// Where the letters of a line are seen, each with its show.
pub fn own_ink<'a>(page: &'a PageContent, line: &Line, fonts: &Fonts) -> Vec<(&'a Show, Rect)> {
    let ink = |letter: u32| {
        let (letter, glyph) = (&page.letters[letter as usize], Glyph::Own(letter));
        let show = page.show(letter);
        let ink = ink::around(page, show, &glyph, (letter.start, 1.0), fonts)?;
        Some((show, ink))
    };
    let letters = line.letters.iter();
    letters.filter_map(|one| ink(one.letter)).collect()
}

/// How far a box goes out of the crop of a show.
fn out_of(show: &Show, ink: Rect) -> Option<f64> {
    Some(ink::beyond(ink, show.state.clip?))
}

/// The layers that a show is on, from the inner one: it is not shown when one of them is not. `None` when
/// one is not an object of the document, which nothing else can name.
pub fn layers_of(page: &PageContent, show: u32) -> Option<Vec<QPdfObject>> {
    let show = &page.shows[show as usize];
    let mut layers = Vec::new();
    let mut mark = show.mark;
    while let Some(index) = mark {
        let one = &page.marks[index as usize];
        let operands = Operands::read(page.stream(one.at).operands(page.operation(one.at)));
        if matches!(operands.get(1), Some(Operand::Name(tag)) if **tag == *b"OC") {
            layers.push(page.find(one.at.run, "/Properties", operands.name(0)?)?);
        }
        mark = one.parent;
    }
    let mut run = show.at.run;
    while let Some(at) = page.runs[run as usize].drawn_by {
        let operands = Operands::read(page.stream(at).operands(page.operation(at)));
        let form = page.find(at.run, "/XObject", operands.name(0)?)?;
        layers.extend(QPdfStream::from(form).get_dictionary().get("/OC"));
        run = at.run;
    }
    let is_object = |layer: &QPdfObject| id(layer).is_some();
    layers.iter().all(is_object).then_some(layers)
}

fn are_same(a: &Option<Vec<QPdfObject>>, b: &Option<Vec<QPdfObject>>) -> bool {
    let names = |layers: &[QPdfObject]| layers.iter().filter_map(id).collect::<Vec<_>>();
    a.as_deref()
        .zip(b.as_deref())
        .is_some_and(|(a, b)| names(a) == names(b))
}

/// Whether the letters of a line can be written by the operators of each other: not when some mix with
/// what is under them in a way that has no name of ours.
fn can_mix(page: &PageContent, line: &Line) -> bool {
    let shows = line
        .letters
        .iter()
        .map(|one| page.show(&page.letters[one.letter as usize]));
    let mut states = shows.map(|show| &show.state);
    let Some(first) = states.next() else {
        return true;
    };
    let looks = |state: &State| {
        let alpha = (state.fill_alpha, state.stroke_alpha);
        (alpha, state.is_blended, state.is_masked)
    };
    let is_plain = |state: &State| {
        !state.is_blended && !state.is_masked && state.fill_alpha == state.stroke_alpha
    };
    states.all(|state| looks(state) == looks(first) || (is_plain(state) && is_plain(first)))
}

fn is_still(page: &PageContent, new: &Added) -> Option<u32> {
    match new.glyph {
        Glyph::Own(letter) => {
            let start = page.letters[letter as usize].start;
            (new.scale == 1.0 && (new.at - start).length() < STILL).then_some(letter)
        }
        _ => None,
    }
}

/// Each written by the operator among whose letters it stands.
fn in_own(page: &PageContent, letters: &[Added]) -> Vec<Written> {
    // For each show, after which of its letters the next one comes.
    let mut places: HashMap<u32, u32> = HashMap::new();
    let written = letters.iter().map(|letter| {
        let host = letter.stands;
        let still = is_still(page, letter);
        let before = match letter.glyph {
            Glyph::Own(own) if page.letters[own as usize].show == host => own,
            _ => places.get(&host).copied().unwrap_or_else(|| {
                let show = &page.shows[host as usize];
                show.letters.start
            }),
        };
        places.insert(host, before + u32::from(still.is_some()));
        Written {
            host,
            before,
            stays: still.is_some(),
            letter: letter.clone(),
        }
    });
    written.collect()
}

/// One after the other in the content too, because that is how programs read them, copy them and search in
/// them. A letter that has not moved keeps its bytes as long as nothing new must come before it.
fn in_order(page: &PageContent, line: &Line, letters: &[Added]) -> Vec<Written> {
    let mut host = None;
    // The last letter that has stayed, while nothing new follows it.
    let mut last = None;
    // Where the next new letter goes, among those of a show.
    let mut place = None;
    let mut written = Vec::with_capacity(letters.len());
    for new in letters {
        let show = new.stands;
        let is_later = host.is_none_or(|host| show > host);
        if let Some(letter) = is_still(page, new)
            && (is_later || (host == Some(show) && last.is_some_and(|last| letter > last)))
        {
            (host, last) = (Some(show), Some(letter));
            place = Some((show, letter + 1));
            written.push(Written {
                host: show,
                before: letter,
                stays: true,
                letter: new.clone(),
            });
            continue;
        }
        let at = host.map_or(show, |host| show.max(host));
        // After the letters of the line that stayed there, and before those of another line.
        let before = match place {
            Some((show, before)) if show == at => before,
            _ => first_in(page, line, at),
        };
        place = Some((at, before));
        written.push(Written {
            host: at,
            before,
            stays: false,
            letter: new.clone(),
        });
        (host, last) = (Some(at), None);
    }
    written
}

/// The first letter that a line has in a show.
fn first_in(page: &PageContent, line: &Line, show: u32) -> u32 {
    let own = line.letters.iter().map(|one| one.letter);
    let own = own.filter(|letter| page.letters[*letter as usize].show == show);
    own.min().unwrap_or(u32::MAX)
}

/// All written by the operator of the line that is painted last.
fn at_last(page: &PageContent, line: &Line, letters: &[Added]) -> Option<Vec<Written>> {
    let shows = line.letters.iter();
    let host = shows
        .map(|one| page.letters[one.letter as usize].show)
        .max()?;
    let before = first_in(page, line, host);
    let written = letters.iter().map(|letter| Written {
        host,
        before,
        stays: false,
        letter: letter.clone(),
    });
    Some(written.collect())
}
