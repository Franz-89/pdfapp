//! What an editor asks to see of a page: rectangles of it at any scale, in layers, and where
//! its lines of text are.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, PdfError};

pub use pdfapp_page::{Point, Quad, Rect};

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

/// The lines of the text of a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageText {
    pub lines: Vec<TextLine>,
    /// Not so for a page with more text than is read: the rest is left out.
    pub complete: bool,
}

/// The form fields and annotations of a page that hide what is added under them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageBoxes {
    /// 0-based.
    pub page: u32,
    /// On the page as it is displayed, in points from its top left corner.
    pub boxes: Vec<Rect>,
}

/// The most pixels of one [`Area`]: a screen of 8K, four bytes each.
pub const MAX_AREA_PIXELS: u64 = 8192 * 4320;

/// The longest side of an [`Area`], and of any picture of a page.
pub const MAX_AREA_SIDE: u32 = 16_384;

impl Area {
    /// Refuses numbers that mean nothing and areas too large to draw, before anything is asked
    /// of a worker: what is not a number cannot even be sent to it.
    pub fn check(&self) -> Result<(), PdfError> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        let sound = self.scale.is_finite()
            && self.scale > 0.0
            && pixels > 0
            && pixels <= MAX_AREA_PIXELS
            && self.width <= MAX_AREA_SIDE
            && self.height <= MAX_AREA_SIDE;
        if sound {
            return Ok(());
        }
        Err(PdfError::new(
            ErrorCode::RenderFailed,
            format!(
                "an area of {} x {} pixels at a scale of {}",
                self.width, self.height, self.scale
            ),
        ))
    }
}
