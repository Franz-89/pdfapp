//! A line that is being drawn by hand, in parts: what is done stays as it is, and only its end is made
//! and painted again at each movement, however long the line is.

use std::sync::Arc;

use pdfapp_page::{Draw, HandLine, MAX_POINTS, Object, PageKey, Point, Stroke};

use super::acting::UNBORN;
use super::looks::{Look, widened};

/// So many small parts become a large one.
const SMALL: usize = 16;

/// An object has room for [`MAX_POINTS`]. A line with nearly as many, which takes minutes to draw without
/// ever lifting the pen, is made a little simpler and goes on: it is one thing however long it is. Only
/// one that has a corner everywhere, which no hand can draw, ends there.
pub(super) const MOST_POINTS: usize = MAX_POINTS / 10 * 9;

#[derive(Clone, Debug)]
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
    /// How large a pixel is, in points of the page.
    pixel: f64,
    is_full: bool,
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
            pixel: tolerance,
            is_full: false,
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
        if self.is_full {
            return;
        }
        self.line.push(at);
        if self.line.settled().len() >= MOST_POINTS {
            self.is_full = !self.line.simplify();
            // All of it is another shape.
            self.large.clear();
            self.small.clear();
            (self.in_large, self.in_parts) = (0, 0);
        }
    }

    pub fn line(&self) -> &HandLine {
        &self.line
    }

    pub fn width(&self) -> f64 {
        self.stroke.width
    }

    pub fn update(&mut self) {
        let settled = self.line.settled_curves();
        if settled > self.in_parts {
            let new = self.line.draw_settled(self.in_parts..settled, self.stroke);
            self.small.push(Look::of_part(self.seen(new)));
            self.in_parts = settled;
        }
        if self.small.len() >= SMALL {
            let together = self.line.draw_settled(self.in_large..settled, self.stroke);
            self.large
                .push(Look::in_place_of(self.small.iter(), self.seen(together)));
            self.small.clear();
            self.in_large = settled;
        }
        self.end = Look::of_part(self.seen(self.line.draw_rest(settled, self.stroke)));
        if self.opacity < 1.0 {
            let group = Draw::Group {
                draws: self.parts().flat_map(|look| look.draws.clone()).collect(),
                opacity: self.opacity,
            };
            self.whole = Some(Look::in_place_of(self.parts(), vec![group]));
        }
    }

    /// As it will be seen when it is an object: no line thinner than a pixel.
    fn seen(&self, draws: Vec<Draw>) -> Vec<Draw> {
        widened(&draws, self.pixel).unwrap_or(draws)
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
