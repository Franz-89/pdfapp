//! Measures of the controls of Windows 11.

use crate::ui::element::TextStyle;

pub const BUTTON_PADDING: f32 = 12.0;
/// The square of a check box and the circle of a radio button.
pub const MARK: f32 = 20.0;
pub const MARK_GAP: f32 = 8.0;
pub const ROW_PADDING: f32 = 12.0;
pub const PROGRESS_HEIGHT: f32 = 4.0;
/// Where the pointer finds a scroll bar.
pub const SCROLL_BAR: f32 = 12.0;
/// How wide a slider is, usually.
pub const SLIDER: f32 = 130.0;
/// The part of a slider that moves.
pub const THUMB: f32 = 20.0;
/// A colour that can be chosen.
pub const SWATCH: f32 = 28.0;
/// The scissors of a cut between two pages.
pub const CUT: f32 = 20.0;
/// Nothing to click is smaller than this, in any direction.
pub const LEAST_TARGET: f32 = 24.0;
pub const FIELD_PADDING: f32 = 10.0;
pub const ICON_GAP: f32 = 8.0;
pub const ROW_ICON_GAP: f32 = 12.0;
/// Between a sheet and the words under it.
pub const UNDER_SHEET: f32 = 8.0;

/// What depends on how large the person wants the texts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub text_scale: f32,
}

impl Default for Metrics {
    fn default() -> Metrics {
        Metrics { text_scale: 1.0 }
    }
}

impl Metrics {
    pub fn font_size(&self, style: TextStyle) -> f32 {
        style.font_size() * self.scale_of(style)
    }

    pub fn line(&self, style: TextStyle) -> f32 {
        (style.line_height() * self.scale_of(style)).round()
    }

    /// What is large already grows less, as in Windows.
    fn scale_of(&self, style: TextStyle) -> f32 {
        match style {
            TextStyle::Large => 1.0 + (self.text_scale - 1.0) * 0.3,
            TextStyle::Subtitle => 1.0 + (self.text_scale - 1.0) * 0.7,
            _ => self.text_scale,
        }
    }

    /// A button or a field.
    pub fn control(&self) -> f32 {
        self.line(TextStyle::Body) + 12.0
    }

    pub fn row(&self) -> f32 {
        self.line(TextStyle::Body) + 16.0
    }

    // The symbols grow with the texts beside them.

    /// In a button or in a field.
    pub fn small_icon(&self) -> f32 {
        (16.0 * self.text_scale).round()
    }

    /// In a row.
    pub fn icon(&self) -> f32 {
        (20.0 * self.text_scale).round()
    }

    /// The arrow of a button that opens a menu.
    pub fn arrow(&self) -> f32 {
        (12.0 * self.text_scale).round()
    }

    /// The words under a sheet: a title of two lines, and two more.
    pub fn caption(&self) -> f32 {
        UNDER_SHEET + 2.0 * self.line(TextStyle::Body) + 2.0 * self.line(TextStyle::Caption)
    }

    /// The number of a page, with a line under it or without.
    pub fn page_caption(&self, has_detail: bool) -> f32 {
        let detail = if has_detail {
            self.line(TextStyle::Caption) + 2.0
        } else {
            0.0
        };
        UNDER_SHEET + self.line(TextStyle::Strong) + detail
    }
}
