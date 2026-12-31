//! Links, highlights and underlines: annotations over the words of a line, which go where they go.
//!
//! One that is over a single line follows it. Over all of a line it takes the new width, and over some
//! words it follows those that stay. One over more lines stays where it is, without the part that was
//! over a line that is gone. What a person wrote in a note is never thrown away.

use std::collections::{BTreeSet, HashMap, HashSet};

use pdfapp_page::{Point, Rect};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike};

use crate::assemble::object::{Id, id, name, text};
use crate::content::PageContent;
use crate::content::lines::Line;
use crate::document::{self, array, dict, number};
use crate::edits::{self, place};

/// Annotations looked at on a page. With more nothing follows, and it is told.
const MOST: usize = 200_000;

/// A line with where its letters are after its change, by their number in [`PageContent::letters`].
pub struct Moved<'a> {
    pub line: &'a Line,
    /// `None` when it is gone.
    pub to: Option<NewPlace>,
}

pub struct NewPlace {
    /// Where each of those that stay starts.
    pub letters: HashMap<u32, Point>,
    pub start: Point,
    pub end: Point,
    pub scale: f64,
}

/// What happens to an annotation, by its place in the list of the page.
struct Step {
    index: usize,
    what: What,
}

enum What {
    Goes,
    /// It would go, but it has words of its own. With the line, by its place among those moved.
    Stays(usize),
    Moves {
        rect: Rect,
        quads: Option<Vec<[Point; 4]>>,
        /// What it looks like is not in one piece any more. Readers draw it from its lines then.
        loses_look: bool,
    },
}

/// Moves the annotations of a page after its lines, and gives those that are gone.
pub fn follow(
    pdf: &QPdf,
    page: &QPdfDictionary,
    content: &PageContent,
    lines: &[&Line],
    moved: &[Moved],
) -> HashSet<Id> {
    let mut all = annotations(page);
    let mut gone = HashSet::new();
    let mut left_out = HashSet::new();
    let steps = plan(&all, content, lines, moved);
    let is_still = |step: &Step| matches!(step.what, What::Stays(_));
    if steps.iter().all(is_still) {
        return gone;
    }
    let is_copied = copy_shared(pdf, page, &mut all, &steps);
    for step in steps {
        let Some(annotation) = dict(all[step.index].clone()) else {
            continue;
        };
        match step.what {
            What::Stays(_) => {}
            What::Goes => {
                left_out.insert(step.index);
                gone.extend(id(&annotation));
                // The window that opens from it.
                let popup = annotation.get("/Popup").as_ref().and_then(id);
                let popups = all.iter().enumerate();
                let popups = popups.filter(|(_, one)| popup.is_some() && id(*one) == popup);
                left_out.extend(popups.map(|(index, _)| index));
                gone.extend(popup);
            }
            What::Moves {
                rect,
                quads,
                loses_look,
            } => {
                let numbers = |all: &[f64]| {
                    let list = pdf.new_array();
                    all.iter().for_each(|one| list.push(pdf.new_real(*one, 4)));
                    list
                };
                let sides = [rect.left, rect.top, rect.right, rect.bottom];
                annotation.set("/Rect", numbers(&sides));
                if let Some(quads) = quads {
                    let corners = quads.iter().flatten().flat_map(|p| [p.x, p.y]);
                    annotation.set("/QuadPoints", numbers(&corners.collect::<Vec<_>>()));
                }
                if loses_look {
                    annotation.remove("/AP");
                }
            }
        }
    }
    if !left_out.is_empty() || is_copied {
        // Another page can have the same list.
        let kept = pdf.new_array();
        let all = (0..)
            .zip(all)
            .filter(|(index, _)| !left_out.contains(index));
        all.for_each(|(_, one)| kept.push(one));
        page.set("/Annots", kept);
    }
    gone
}

/// Puts copies in the place of the annotations that move and another page has too, with those that are
/// about them. The other page keeps its own.
fn copy_shared(pdf: &QPdf, page: &QPdfDictionary, all: &mut [QPdfObject], steps: &[Step]) -> bool {
    let list = page.get("/Annots").as_ref().and_then(id);
    let mut elsewhere = HashSet::new();
    let mut is_list_shared = false;
    let own = id(page);
    let pages = document::pages(pdf).unwrap_or_default();
    for other in pages.iter().filter(|other| id(*other) != own) {
        let of_other = other.get("/Annots");
        is_list_shared |= list.is_some() && of_other.as_ref().and_then(id) == list;
        elsewhere.extend(annotations(other).iter().filter_map(id));
    }
    let is_shared = |one: &QPdfObject| match id(one) {
        Some(id) => elsewhere.contains(&id),
        None => is_list_shared,
    };
    let moves = steps
        .iter()
        .filter(|step| matches!(step.what, What::Moves { .. }));
    let mut copies: HashMap<usize, QPdfObject> = HashMap::new();
    let mut new: HashMap<Id, QPdfObject> = HashMap::new();
    let mut left: Vec<usize> = moves.map(|step| step.index).collect();
    let partners = ["/Popup", "/Parent", "/IRT"];
    while let Some(index) = left.pop() {
        let Some(entries) = dict(all[index].clone()).filter(|_| is_shared(&all[index])) else {
            continue;
        };
        if copies.contains_key(&index) {
            continue;
        }
        let copy = edits::own(&entries);
        copy.set("/P", page);
        // The tags speak of the one that stays.
        copy.remove("/StructParent");
        let copy = copy.into_indirect();
        let old = id(&all[index]);
        if let Some(old) = old {
            new.insert(old, copy.clone());
        }
        copies.insert(index, copy);
        let speaks_of_it = |one: &QPdfObject| {
            let entries = dict(one.clone());
            let of = |key: &&str| entries.as_ref()?.get(key).as_ref().and_then(id);
            old.is_some() && partners.iter().any(|key| of(key) == old)
        };
        let others = all.iter().enumerate();
        left.extend(
            others
                .filter(|(_, one)| speaks_of_it(one))
                .map(|(at, _)| at),
        );
    }
    for copy in copies.values().cloned().filter_map(dict) {
        for key in partners {
            let known = copy.get(key).as_ref().and_then(id);
            if let Some(new) = known.and_then(|known| new.get(&known)) {
                copy.set(key, new);
            }
        }
    }
    let is_any = !copies.is_empty();
    for (index, copy) in copies {
        all[index] = copy;
    }
    is_any
}

/// The lines, by their place among those moved, that leave behind a note with words of its own.
pub fn left_behind(
    page: &QPdfDictionary,
    content: &PageContent,
    lines: &[&Line],
    moved: &[Moved],
) -> HashSet<usize> {
    let all = annotations(page);
    if all.len() > MOST {
        return (0..moved.len()).collect();
    }
    let steps = plan(&all, content, lines, moved);
    let stay = steps.into_iter().filter_map(|step| match step.what {
        What::Stays(line) => Some(line),
        _ => None,
    });
    stay.collect()
}

fn annotations(page: &QPdfDictionary) -> Vec<QPdfObject> {
    let all = page.get("/Annots").and_then(array);
    all.map_or_else(Vec::new, |all| all.iter().collect())
}

fn plan(all: &[QPdfObject], content: &PageContent, lines: &[&Line], moved: &[Moved]) -> Vec<Step> {
    if moved.is_empty() || all.is_empty() || all.len() > MOST {
        return Vec::new();
    }
    let rows: Vec<Row> = lines
        .iter()
        .filter_map(|line| Row::of(content, line))
        .collect();
    let answered: HashSet<Id> = all
        .iter()
        .filter_map(|one| id(&dict(one.clone())?.get("/IRT")?))
        .collect();
    let mut steps = Vec::new();
    for (index, one) in all.iter().enumerate() {
        let Some(annotation) = dict(one.clone()) else {
            continue;
        };
        if let Some(what) = step(content, &annotation, &rows, moved, &answered) {
            steps.push(Step { index, what });
        }
    }
    steps
}

/// A line as marks are over it: along it, and across.
struct Row<'a> {
    line: &'a Line,
    direction: Point,
    /// Of the seen letters that say something: each with where it starts and ends.
    letters: Vec<(u32, f64, f64)>,
    /// Its lowest and its highest side.
    low: f64,
    high: f64,
}

impl<'a> Row<'a> {
    fn of(content: &PageContent, line: &'a Line) -> Option<Row<'a>> {
        let direction = line.direction;
        let from_view = place::reverse(content.to_view);
        let across = Point::new(-direction.y, direction.x);
        let sides = line
            .quad
            .0
            .map(|corner| from_view.apply(corner).dot(across));
        let is_said = |letter: &u32| {
            let says = content.letters[*letter as usize].characters.as_deref();
            !says.is_some_and(|text| text.chars().all(char::is_whitespace))
        };
        let letters = line.letters.iter().map(|one| one.letter).filter(is_said);
        let letters: Vec<_> = letters
            .map(|letter| {
                let one = &content.letters[letter as usize];
                let (start, end) = (one.start.dot(direction), one.end.dot(direction));
                (letter, start.min(end), start.max(end))
            })
            .collect();
        (!letters.is_empty()).then_some(Row {
            line,
            direction,
            letters,
            low: sides.into_iter().fold(f64::INFINITY, f64::min),
            high: sides.into_iter().fold(f64::NEG_INFINITY, f64::max),
        })
    }

    /// Along the line and across it.
    fn measure(&self, point: Point) -> Point {
        let across = Point::new(-self.direction.y, self.direction.x);
        Point::new(point.dot(self.direction), point.dot(across))
    }

    fn point(&self, at: Point) -> Point {
        let across = Point::new(-self.direction.y, self.direction.x);
        self.direction * at.x + across * at.y
    }

    /// The letters that four corners are over.
    fn under(&self, corners: &[Point; 4]) -> Vec<(u32, f64, f64)> {
        /// Of the height of the line. Less is a mark on the next one, that touches this.
        const ENOUGH: f64 = 0.4;
        let Some(around) = Rect::around(corners.map(|corner| self.measure(corner))) else {
            return Vec::new();
        };
        let common = around.bottom.min(self.high) - around.top.max(self.low);
        if common < ENOUGH * (self.high - self.low) {
            return Vec::new();
        }
        let is_under = |&(_, start, end): &(u32, f64, f64)| {
            (around.left..=around.right).contains(&((start + end) / 2.0))
        };
        self.letters.iter().copied().filter(is_under).collect()
    }
}

fn step(
    content: &PageContent,
    annotation: &QPdfDictionary,
    rows: &[Row],
    moved: &[Moved],
    answered: &HashSet<Id>,
) -> Option<What> {
    let kind = name(&annotation.get("/Subtype")?)?;
    let is_link = kind == "/Link";
    let is_mark = ["/Highlight", "/Underline", "/Squiggly", "/StrikeOut"].contains(&&*kind);
    if !is_link && !is_mark {
        return None;
    }
    let sides = numbers(annotation.get("/Rect")?);
    let &[a, b, c, d] = &sides[..] else {
        return None;
    };
    let rect = Rect::new(a.min(c), b.min(d), a.max(c), b.max(d));
    let quads = annotation
        .get("/QuadPoints")
        .map(numbers)
        .unwrap_or_default();
    let quads: Vec<[Point; 4]> = quads
        .as_chunks::<8>()
        .0
        .iter()
        .map(|all| [0, 2, 4, 6].map(|at| Point::new(all[at], all[at + 1])))
        .collect();
    let has_quads = !quads.is_empty();
    let parts = if has_quads {
        quads
    } else {
        vec![pdfapp_page::Quad::from(rect).0]
    };
    // For each part, the lines it is over.
    let over: Vec<Vec<usize>> = parts
        .iter()
        .map(|part| {
            (0..rows.len())
                .filter(|&row| !rows[row].under(part).is_empty())
                .collect()
        })
        .collect();
    let of_row = |row: usize| {
        let mut all = moved.iter();
        all.position(|one| std::ptr::eq(one.line, rows[row].line))
    };
    let lines: BTreeSet<usize> = over.iter().flatten().copied().collect();
    let first = *lines.iter().next()?;
    let has_words = || {
        let under = words_under(content, rows, &parts);
        is_mark && has_own_words(annotation, &under, answered)
    };
    if lines.len() > 1 {
        let is_gone = |rows: &Vec<usize>| {
            let mut all = rows.iter();
            !rows.is_empty() && all.all(|&row| of_row(row).is_some_and(|at| moved[at].to.is_none()))
        };
        let kept = parts.iter().zip(&over).filter(|(_, rows)| !is_gone(rows));
        let kept: Vec<[Point; 4]> = kept.map(|(part, _)| *part).collect();
        if let Some(by) = moved_together(content, rows, &lines, |row| Some(&moved[of_row(row)?])) {
            let quads = parts.iter().map(|part| part.map(|corner| corner + by));
            return Some(What::Moves {
                rect: rect.moved(by),
                quads: has_quads.then(|| quads.collect()),
                loses_look: false,
            });
        }
        if kept.len() == parts.len() {
            return None;
        }
        if kept.is_empty() {
            let line = lines.iter().find_map(|&row| of_row(row))?;
            return Some(if has_words() {
                What::Stays(line)
            } else {
                What::Goes
            });
        }
        let new = Rect::around(kept.iter().flatten().copied())?;
        let old = Rect::around(parts.iter().flatten().copied())?;
        return Some(What::Moves {
            rect: with_margins(rect, old, new, 1.0),
            quads: Some(kept),
            loses_look: true,
        });
    }
    let row = &rows[first];
    let line = of_row(first)?;
    let goes = || {
        Some(if has_words() {
            What::Stays(line)
        } else {
            What::Goes
        })
    };
    let Some(to) = &moved[line].to else {
        return goes();
    };
    let mut new_parts = Vec::with_capacity(parts.len());
    let (mut old_letters, mut new_letters) = (Vec::new(), Vec::new());
    for part in &parts {
        let under = row.under(part);
        if under.is_empty() {
            continue;
        }
        let Some((from, until)) = new_ends(row, &under, to) else {
            continue;
        };
        let around = Rect::around(part.map(|corner| row.measure(corner)))?;
        let old = ends(under.iter().map(|&(_, start, end)| (start, end)))?;
        let base = row.measure(row.line.start).y;
        let new_base = row.measure(to.start).y;
        let side = |height: f64| new_base + (height - base) * to.scale;
        // The distances from the words at the two ends stay.
        let left = from - (old.0 - around.left) * to.scale;
        let right = until + (around.right - old.1) * to.scale;
        let wide = (around.right - around.left).max(1e-6);
        new_parts.push(part.map(|corner| {
            let corner = row.measure(corner);
            let along = left + (corner.x - around.left) / wide * (right - left);
            row.point(Point::new(along, side(corner.y)))
        }));
        let (low, high) = (row.low, row.high);
        let box_of = |(from, until): (f64, f64), low: f64, high: f64| {
            [(from, low), (until, low), (until, high), (from, high)]
                .map(|(x, y)| row.point(Point::new(x, y)))
        };
        old_letters.extend(box_of(old, low, high));
        new_letters.extend(box_of((from, until), side(low), side(high)));
    }
    if new_parts.is_empty() {
        return goes();
    }
    let (old, new) = (Rect::around(old_letters)?, Rect::around(new_letters)?);
    let is_same =
        |a: &[Point; 4], b: &[Point; 4]| a.iter().zip(b).all(|(a, b)| (*a - *b).length() < 1e-3);
    if new_parts.len() == parts.len() && parts.iter().zip(&new_parts).all(|(a, b)| is_same(a, b)) {
        return None;
    }
    Some(What::Moves {
        rect: with_margins(rect, old, new, to.scale),
        loses_look: new_parts.len() != parts.len(),
        quads: has_quads.then_some(new_parts),
    })
}

/// Where the letters that were under a mark start and end now, along the line. `None` when there is
/// none any more.
fn new_ends(row: &Row, under: &[(u32, f64, f64)], to: &NewPlace) -> Option<(f64, f64)> {
    if under.len() == row.letters.len() {
        let (start, end) = (row.measure(to.start).x, row.measure(to.end).x);
        return Some((start.min(end), start.max(end)));
    }
    let stay = under.iter().filter_map(|(letter, start, end)| {
        let now = row.measure(*to.letters.get(letter)?).x;
        Some((now, now + (end - start) * to.scale))
    });
    ends(stay)
}

fn ends(all: impl Iterator<Item = (f64, f64)>) -> Option<(f64, f64)> {
    all.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// A box that is around `new` as `rect` was around `old`.
fn with_margins(rect: Rect, old: Rect, new: Rect, scale: f64) -> Rect {
    Rect::new(
        new.left + (rect.left - old.left) * scale,
        new.top + (rect.top - old.top) * scale,
        new.right + (rect.right - old.right) * scale,
        new.bottom + (rect.bottom - old.bottom) * scale,
    )
}

/// How far some lines go, when it is the same for all and nothing else changes in them.
fn moved_together<'a>(
    content: &PageContent,
    rows: &[Row],
    lines: &BTreeSet<usize>,
    moved: impl Fn(usize) -> Option<&'a Moved<'a>>,
) -> Option<Point> {
    let mut all = None;
    for &row in lines {
        let to = moved(row)?.to.as_ref()?;
        let line = &rows[row];
        let by = to.start - line.line.start;
        let is_same = |other: Point| (other - by).length() < 1e-3;
        let mut letters = line.letters.iter();
        let is_whole = letters.all(|(letter, ..)| {
            let was = content.letters[*letter as usize].start;
            to.letters
                .get(letter)
                .is_some_and(|&now| (now - was - by).length() < 1e-3)
        });
        if to.scale != 1.0 || !is_whole || !all.is_none_or(is_same) {
            return None;
        }
        all = Some(by);
    }
    all.filter(|by| by.length() > 1e-3)
}

/// What a person reads under the parts of a mark, without spaces.
fn words_under(content: &PageContent, rows: &[Row], parts: &[[Point; 4]]) -> String {
    let mut words = String::new();
    for part in parts {
        for row in rows {
            for (letter, ..) in row.under(part) {
                let says = content.letters[letter as usize].characters.as_deref();
                // What has no name is no word that a program could have copied.
                words.push_str(says.unwrap_or("\u{fffd}"));
            }
        }
    }
    plain(&words)
}

fn plain(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Whether a person wrote something in a mark, or answered it. Some programs put there the words that
/// are under it: only when it says those, all of them and nothing else, nobody wrote it.
fn has_own_words(annotation: &QPdfDictionary, under: &str, answered: &HashSet<Id>) -> bool {
    let is_own = |says: Option<String>| says.is_some_and(|says| !says.is_empty() && says != under);
    let says = annotation.get("/Contents").as_ref().and_then(text);
    // It is written as a page of the web, in a string or in a stream.
    let rich = annotation.get("/RC").map(|rich| match text(&rich) {
        Some(rich) => without_tags(&rich),
        None => "?".to_owned(),
    });
    let is_answered = id(annotation).is_some_and(|id| answered.contains(&id));
    is_answered || is_own(says.map(|says| plain(&says))) || is_own(rich)
}

/// The text of a rich one, without spaces. What is not understood stays in it.
fn without_tags(rich: &str) -> String {
    let mut left = rich;
    let mut words = String::new();
    while let Some((before, rest)) = left.split_once('<') {
        words.push_str(before);
        left = rest.split_once('>').map_or("", |(_, after)| after);
    }
    words.push_str(left);
    for (name, character) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&#13;", ""),
        ("&amp;", "&"),
    ] {
        words = words.replace(name, character);
    }
    plain(&words)
}

fn numbers(list: QPdfObject) -> Vec<f64> {
    let list = array(list);
    let list = list.iter().flat_map(|all| all.iter());
    list.map_while(number)
        .filter(|one| one.is_finite())
        .collect()
}
