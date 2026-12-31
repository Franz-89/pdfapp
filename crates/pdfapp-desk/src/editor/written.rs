//! What a text looks like while it is being written: line by line, because a letter changes one or two of
//! them, and a text can have thousands.

use std::sync::Arc;

use pdfapp_page::{Color, FontId, LayoutLine, Object, Point, Typing};

use super::fonts;
use super::looks::{Look, Placed};

#[derive(Default)]
pub(super) struct Written {
    lines: Vec<Known>,
    /// What all the lines have in common, when they were made.
    style: Option<Style>,
}

/// Not where the box is: a line that is only moved keeps its look.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Style {
    font: FontId,
    size: f64,
    color: Color,
    opacity: f32,
    /// How the box is turned.
    turned: [f64; 4],
}

struct Known {
    line: LayoutLine,
    says: String,
    look: Arc<Look>,
    /// The start of its baseline on the page, when the look was made.
    made_at: Point,
}

impl Known {
    /// The same letters at the same distances: only the line can be elsewhere.
    fn is(&self, line: &LayoutLine, says: &str) -> bool {
        let old = &self.line;
        self.says == says
            && old.glyphs.len() == line.glyphs.len()
            && old.glyphs.iter().zip(&line.glyphs).all(|(one, other)| {
                let height = |y: f64, line: &LayoutLine| y - line.baseline;
                one.glyph == other.glyph
                    && (one.at.x - other.at.x).abs() < 1e-6
                    && (height(one.at.y, old) - height(other.at.y, line)).abs() < 1e-6
            })
    }
}

impl Written {
    /// Looks at the text again after a change. The lines before it and after it stay.
    pub fn update(&mut self, typing: &Typing, object: &Object) {
        let (text, to_page) = (typing.text_box(), object.placement.to_page());
        let style = Style {
            font: text.font_id(),
            size: text.size,
            color: text.color,
            opacity: object.opacity,
            turned: [to_page.a, to_page.b, to_page.c, to_page.d],
        };
        if self.style.replace(style) != Some(style) {
            self.lines.clear();
        }
        let lines = &typing.layout(fonts()).lines;
        // With the character after it: at the end of a paragraph there is a space that nobody sees.
        let says = |line: &LayoutLine| {
            let after = typing.text()[line.text.end..].chars().next();
            let end = line.text.end + after.map_or(0, char::len_utf8);
            &typing.text()[line.text.start..end]
        };
        let is_same = |(old, line): &(&Known, &LayoutLine)| old.is(line, says(line));
        let before = self.lines.iter().zip(lines).take_while(is_same).count();
        let rest = self.lines[before..].iter().rev();
        let after = rest.zip(lines[before..].iter().rev());
        let after = after.take_while(is_same).count();
        let new = lines[before..lines.len() - after].iter().map(|line| {
            let draws = typing.draw_line(line, &object.placement, object.opacity, fonts());
            Known {
                look: Look::new(draws, fonts()),
                made_at: to_page.apply(Point::new(0.0, line.baseline)),
                says: says(line).to_owned(),
                line: line.clone(),
            }
        });
        let new: Vec<Known> = new.collect();
        self.lines.splice(before..self.lines.len() - after, new);
        // Where they are now.
        for (known, line) in self.lines.iter_mut().zip(lines) {
            known.line.baseline = line.baseline;
            let moved = line.glyphs.iter().zip(&mut known.line.glyphs);
            moved.for_each(|(now, old)| old.at.y = now.at.y);
        }
    }

    /// The lines that are not empty, in order.
    pub fn placed(&self, object: &Object) -> impl Iterator<Item = Placed> {
        let to_page = object.placement.to_page();
        let lines = self
            .lines
            .iter()
            .filter(|known| known.look.bounds.is_some());
        lines.map(move |known| Placed {
            look: known.look.clone(),
            by: to_page.apply(Point::new(0.0, known.line.baseline)) - known.made_at,
        })
    }
}
