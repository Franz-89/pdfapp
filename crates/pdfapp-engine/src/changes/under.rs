//! What nobody sees under a line, and says the same.

use pdfapp_page::{LineChange, Point, Rect, To};

use super::ink;
use super::line::LineTo;
use super::picture::shares_words;
use crate::content::lines::Line;
use crate::content::obstacles::Obstacle;
use crate::content::pieces::Pieces;

/// A text that a program recognised can be under the same one, for who copies it, and nobody sees it. It goes
/// when the line above is changed, which says it by itself.
pub fn add_copies<'a>(pieces: &'a Pieces, lines: &mut Vec<LineTo<'a>>) {
    let mut copies: Vec<LineTo> = Vec::new();
    for &(index, line, to) in lines.iter() {
        let only_color = |change: &LineChange| {
            change.text.is_none() && change.scale == 1.0 && change.moved == Point::default()
        };
        if matches!(to, To::Line(change) if only_color(change)) {
            continue;
        }
        let copy_of = |other: &&Line| is_under(other, line) && plain(other) == plain(line);
        for copy in pieces.lines().into_iter().filter(copy_of) {
            let is_known = |one: &LineTo| std::ptr::eq(one.1, copy);
            if !lines.iter().chain(&copies).any(is_known) {
                copies.push((index, copy, &To::Gone));
            }
        }
    }
    lines.append(&mut copies);
}

/// Whether what nobody sees under a line says a part of it, or more.
pub fn has_other_copy(pieces: &Pieces, line: &Line) -> bool {
    let mut all = pieces.lines().into_iter();
    all.any(|other| {
        is_under(other, line)
            && plain(other) != plain(line)
            && shares_words(&other.text, &line.text)
    })
}

/// The lines, but for those that nobody sees under another one.
pub fn seen(pieces: &Pieces) -> Vec<&Line> {
    let mut all = pieces.lines();
    let shown: Vec<&Line> = all
        .iter()
        .copied()
        .filter(|line| !is_invisible(line))
        .collect();
    all.retain(|line| !is_invisible(line) || !shown.iter().any(|other| is_under(line, other)));
    all
}

fn is_invisible(line: &Line) -> bool {
    line.obstacles.contains(&Obstacle::Invisible)
}

fn plain(line: &Line) -> String {
    line.text.split_whitespace().collect()
}

/// Whether nobody sees a line, and it is in the place of another one.
fn is_under(other: &Line, line: &Line) -> bool {
    let around = |line: &Line| Rect::around(line.quad.0);
    let meet = || {
        let (Some(a), Some(b)) = (around(other), around(line)) else {
            return false;
        };
        let (a, b) = (a.grown(-0.25 * other.size), b.grown(-0.25 * line.size));
        ink::meet(a, b)
    };
    is_invisible(other) && !std::ptr::eq(other, line) && meet()
}
