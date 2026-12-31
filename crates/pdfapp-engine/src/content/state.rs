//! What the operators before a letter say of how it is drawn.

use pdfapp_page::{Matrix, Point, Rect};

use super::At;
use super::resources::Space;
use crate::edits::place;

/// A color as the content says it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    Gray(f32),
    Rgb([f32; 3]),
    Cmyk([f32; 4]),
}

/// What fills or strokes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// `None` for a pattern, and for the color spaces that need a conversion of their own.
    pub color: Option<Color>,
    /// The last operation that set it. `None` for the color that its space starts with.
    pub set: Option<At>,
    /// The operation that chose its color space, which can be the same. `None` for the gray that a page
    /// starts with.
    pub space: Option<(At, Space)>,
}

impl Paint {
    /// Of an operation that chooses the space too.
    pub fn device(at: At, space: Space, color: Option<Color>) -> Paint {
        Paint {
            color,
            set: Some(at),
            space: Some((at, space)),
        }
    }
}

impl Default for Paint {
    fn default() -> Paint {
        Paint {
            color: Some(Color::Gray(0.0)),
            set: None,
            space: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct State {
    /// To the page as it is written.
    pub to_page: Matrix,
    pub text: Matrix,
    pub line: Matrix,
    /// In [`PageContent::fonts`](super::PageContent::fonts).
    pub font: Option<u32>,
    pub size: f64,
    pub letter_space: f64,
    pub word_space: f64,
    /// 1 when the letters are as wide as they were made.
    pub stretch: f64,
    pub leading: f64,
    pub rise: f64,
    /// From 0 to 7, as in `Tr`.
    pub mode: u8,
    pub fill: Paint,
    pub stroke: Paint,
    /// In the units of the content.
    pub line_width: f64,
    pub fill_alpha: f64,
    pub stroke_alpha: f64,
    /// Mixes its color with what is below in a way of its own, such as multiplying them.
    pub is_blended: bool,
    /// A drawing says how much each point is seen.
    pub is_masked: bool,
    /// Nothing outside this box is seen, on the page as it is written. What clips can be smaller.
    pub clip: Option<Rect>,
}

impl Default for State {
    /// As a page starts.
    fn default() -> State {
        State {
            to_page: Matrix::IDENTITY,
            text: Matrix::IDENTITY,
            line: Matrix::IDENTITY,
            font: None,
            size: 0.0,
            letter_space: 0.0,
            word_space: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
            fill: Paint::default(),
            stroke: Paint::default(),
            line_width: 1.0,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            is_blended: false,
            is_masked: false,
            clip: None,
        }
    }
}

impl State {
    /// The letters are filled.
    pub fn fills(&self) -> bool {
        matches!(self.mode, 0 | 2 | 4 | 6)
    }

    /// The letters have an outline.
    pub fn strokes(&self) -> bool {
        matches!(self.mode, 1 | 2 | 5 | 6)
    }

    pub fn transform(&mut self, by: Matrix) {
        self.to_page = place::compose(self.to_page, by);
    }

    pub fn next_line(&mut self, x: f64, y: f64) {
        self.line = self.line.after(1.0, 1.0, Point::new(x, y));
        self.text = self.line;
    }

    /// Nothing outside the box around these points of the content is seen any more.
    pub fn clip_to(&mut self, points: impl IntoIterator<Item = Point>) {
        let points = points.into_iter().map(|point| self.to_page.apply(point));
        // Without a path readers cut nothing.
        let Some(new) = Rect::around(points) else {
            return;
        };
        self.clip = Some(self.clip.map_or(new, |old| {
            let (left, top) = (new.left.max(old.left), new.top.max(old.top));
            let (right, bottom) = (new.right.min(old.right), new.bottom.min(old.bottom));
            Rect::new(left, top, right.max(left), bottom.max(top))
        }));
    }
}
