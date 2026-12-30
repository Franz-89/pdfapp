//! What an editor asks to see of a page: rectangles of it at any scale, in two layers, and where
//! its lines of text are.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The pictures of a page, from the bottom. What a person adds is drawn between the first and
/// the others, as it will be in the saved file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Layer {
    /// The content of the page, on white.
    Page,
    /// What the annotations tint, such as highlights: on white, to be drawn with the multiply
    /// blend mode.
    Multiply,
    /// What annotations and form fields cover, on a transparent background.
    Above,
}

/// What an editor needs to know of a page before it asks for the layers over its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLayers {
    /// [`Layer::Multiply`] changes something. When not, it is white and need not be asked for.
    pub multiply: bool,
    /// [`Layer::Above`] shows something. When not, it is empty and need not be asked for.
    pub above: bool,
    /// The layers put together are the page. When not, an annotation mixes with what is under
    /// it in a way they cannot say, such as darken or screen, and they only come near.
    pub exact: bool,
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
