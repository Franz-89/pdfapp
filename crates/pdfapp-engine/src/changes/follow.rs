//! Links, highlights and underlines: annotations over the words of a line, which go where they go.
//!
//! One that is over a single line follows it. Over all of a line it takes the new width, and over some
//! words it follows those that stay. One over more lines stays where it is, without the part that was
//! over a line that is gone. What a person wrote in a note is never thrown away.

use std::collections::{HashMap, HashSet};

use pdfapp_page::{Point, Rect};
use qpdf::{QPdf, QPdfDictionary, QPdfObject};

use crate::assemble::object::{Id, id, name, text};
use crate::content::PageContent;
use crate::content::lines::Line;
use crate::document::{array, dict, number};
use crate::edits::place;

/// Annotations looked at on a page.
const MOST: usize = 5000;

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
    let all = annotations(page);
    let mut gone = HashSet::new();
    let mut left_out = HashSet::new();
    for step in plan(&all, content, lines, moved) {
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
    if !left_out.is_empty() {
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

/// The lines, by their place among those moved, that leave behind a note with words of its own.
pub fn left_behind(
    page: &QPdfDictionary,
    content: &PageContent,
    lines: &[&Line],
    moved: &[Moved],
) -> HashSet<usize> {
    let steps = plan(&annotations(page), content, lines, moved);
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
        if let Some(what) = step(&annotation, &rows, moved, &answered) {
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
    let lines: HashSet<usize> = over.iter().flatten().copied().collect();
    let first = *lines.iter().next()?;
    let has_words = || is_mark && has_own_words(annotation, rows[first].line, answered);
    if lines.len() > 1 {
        let is_gone = |rows: &Vec<usize>| {
            let mut all = rows.iter();
            !rows.is_empty() && all.all(|&row| of_row(row).is_some_and(|at| moved[at].to.is_none()))
        };
        let kept = parts.iter().zip(&over).filter(|(_, rows)| !is_gone(rows));
        let kept: Vec<[Point; 4]> = kept.map(|(part, _)| *part).collect();
        if kept.len() == parts.len() {
            return None;
        }
        if kept.is_empty() {
            let line = lines.iter().find_map(|&row| of_row(row))?;
            let has_words = is_mark
                && lines
                    .iter()
                    .all(|&row| has_own_words(annotation, rows[row].line, answered));
            return Some(if has_words {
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

/// Whether a person wrote something in a mark, or answered it. Some programs put there the words that
/// are under it.
fn has_own_words(annotation: &QPdfDictionary, line: &Line, answered: &HashSet<Id>) -> bool {
    let plain = |text: &str| text.split_whitespace().collect::<String>();
    let says = annotation.get("/Contents").as_ref().and_then(text);
    let says = says.map(|text| plain(&text)).unwrap_or_default();
    let is_of_line = plain(&line.text).contains(&says);
    let has_more = says.is_empty() && annotation.has("/RC");
    let is_answered = id(annotation).is_some_and(|id| answered.contains(&id));
    is_answered || has_more || (!says.is_empty() && !is_of_line)
}

fn numbers(list: QPdfObject) -> Vec<f64> {
    let list = array(list);
    let list = list.iter().flat_map(|all| all.iter());
    list.map_while(number)
        .filter(|one| one.is_finite())
        .collect()
}
