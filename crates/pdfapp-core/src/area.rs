//! What an editor asks to see of a page: rectangles of it at any scale, in two layers, and where
//! its lines of text are.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The two pictures of a page. What a person adds is drawn between them, as it will be in the
/// saved file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Layer {
    /// The content of the page, on white. An annotation that only looks right when it is mixed
    /// with what is under it, such as most highlights, is here too, with the annotations that it
    /// covers.
    Page,
    /// The other annotations and the form fields, on a transparent background.
    Above,
}

/// A rectangle of a page as it is displayed (rotated and cropped), in pixels at `scale`,
/// counted from the top left of the page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// 0-based.
    pub page: u32,
    /// Pixels per point. The page is `round(width * scale)` pixels wide, and the same high.
    pub scale: f64,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub layer: Layer,
}

/// In points on the page as displayed, from its top left, y downwards.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// The corners of a box around text, which may be turned: top left, top right, bottom right,
/// bottom left as the text is read.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quad(pub [Point; 4]);

/// One line of the text of a page.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLine {
    pub quad: Quad,
    pub text: String,
    /// One for each `char` of `text`, in the same order.
    pub chars: Vec<Quad>,
}

/// Without the text: what a document says must not reach a log.
impl fmt::Debug for TextLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TextLine({} characters, {:?})",
            self.chars.len(),
            self.quad
        )
    }
}

/// The most pixels of one [`Area`]: a screen of 8K, four bytes each.
pub const MAX_AREA_PIXELS: u64 = 8192 * 4320;
