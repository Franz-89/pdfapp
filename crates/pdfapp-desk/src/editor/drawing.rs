//! A line that is being drawn by hand, in parts: what is done stays as it is, and only its end is made
//! and painted again at each movement, however long the line is.

use std::sync::Arc;

use pdfapp_page::{Draw, HandLine, Object, PageKey, Point, Stroke};

use super::acting::UNBORN;
use super::looks::Look;

/// So many small parts become a large one.
const SMALL: usize = 16;

/// A line with more points left than this is ended, and another one goes on from there: each time that a
/// line is moved a copy of its points is made, and undo keeps them.
const MOST_POINTS: usize = 20_000;

#[derive(Debug)]
pub(super) struct Drawing {
    pub page: PageKey,
    line: HandLine,
    stroke: Stroke,
    opacity: f32,
    /// What will not change any more. The large ones are before the small ones.
    large: Vec<Arc<Look>>,
    small: Vec<Arc<Look>>,
    /// How many curves are in the large ones, and in all of them.
    in_large: usize,
    in_parts: usize,
    /// The rest, up to the pen.
    end: Arc<Look>,
    /// All together, for a transparent line: parts one over the other would show where they meet.
    whole: Option<Arc<Look>>,
}

impl Drawing {
    pub fn new(page: PageKey, at: Point, stroke: Stroke, opacity: f32, tolerance: f64) -> Drawing {
        let mut line = HandLine::new(tolerance);
        line.push(at);
        let mut drawing = Drawing {
            page,
            line,
            stroke,
            opacity,
            large: Vec::new(),
            small: Vec::new(),
            in_large: 0,
            in_parts: 0,
            end: Look::of_part(Vec::new()),
            whole: None,
        };
        drawing.update();
        drawing
    }

    /// The pen went there. To see it call [`Drawing::update`], once for many points.
    pub fn push(&mut self, at: Point) {
        self.line.push(at);
    }

    pub fn is_full(&self) -> bool {
        self.line.settled().len() >= MOST_POINTS
    }

    /// The same pen goes on from there with another line.
    pub fn go_on(&self, at: Point) -> Drawing {
        let tolerance = self.line.tolerance();
        Drawing::new(self.page, at, self.stroke, self.opacity, tolerance)
    }

    pub fn update(&mut self) {
        let settled = self.line.settled_curves();
        if settled > self.in_parts {
            let new = self.line.draw_settled(self.in_parts..settled, self.stroke);
            self.small.push(Look::of_part(new));
            self.in_parts = settled;
        }
        if self.small.len() >= SMALL {
            let together = self.line.draw_settled(self.in_large..settled, self.stroke);
            self.large
                .push(Look::in_place_of(self.small.iter(), together));
            self.small.clear();
            self.in_large = settled;
        }
        self.end = Look::of_part(self.line.draw_rest(settled, self.stroke));
        if self.opacity < 1.0 {
            let group = Draw::Group {
                draws: self.parts().flat_map(|look| look.draws.clone()).collect(),
                opacity: self.opacity,
            };
            self.whole = Some(Look::in_place_of(self.parts(), vec![group]));
        }
    }

    fn parts(&self) -> impl Iterator<Item = &Arc<Look>> {
        let done = self.large.iter().chain(&self.small);
        done.chain(std::iter::once(&self.end))
    }

    /// To paint one after the other.
    pub fn looks(&self) -> Vec<Arc<Look>> {
        match &self.whole {
            Some(whole) => vec![whole.clone()],
            None => self.parts().cloned().collect(),
        }
    }

    /// What is on the page when the pen goes up: it looks as it did.
    pub fn object(&self) -> Option<Object> {
        let mut made = Object::hand_line(UNBORN, self.page, &self.line, self.stroke).ok()?;
        made.opacity = self.opacity;
        Some(made)
    }
}
