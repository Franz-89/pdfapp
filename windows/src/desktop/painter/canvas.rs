//! One drawing of the window: the order of what is in it, and how lines and texts are made.

use std::collections::HashMap;

use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    IDWriteTextLayout,
};
use windows::core::Result;
use windows_numerics::Vector2;

use super::{Lines, Painter, Scene, color, edges, rounded};
use crate::ui::layout::metrics::Metrics;
use crate::ui::palette::rgb;
use crate::ui::{
    Align, Color, Drawn, Item, Mood, Palette, Picture, Rect, Surface, TextStyle, rect,
};

/// What a control has around it that is round.
pub(super) const RADIUS: f32 = 4.0;
/// The same for what is above the rest, and for the boxes.
const LARGE_RADIUS: f32 = 8.0;

pub struct Canvas<'a> {
    pub(super) painter: &'a mut Painter,
    pub(super) target: ID2D1HwndRenderTarget,
    pub(super) brush: ID2D1SolidColorBrush,
    pub(super) scene: &'a Scene<'a>,
    pub(super) palette: &'a Palette,
    pub(super) scale: f32,
    /// Of the window: nothing is drawn out of it.
    pub(super) part: Rect,
}

impl<'a> Canvas<'a> {
    pub fn new(
        painter: &'a mut Painter,
        target: ID2D1HwndRenderTarget,
        brush: ID2D1SolidColorBrush,
        scene: &'a Scene<'a>,
    ) -> Canvas<'a> {
        Canvas {
            painter,
            target,
            brush,
            scene,
            palette: scene.palette,
            scale: scene.scale,
            part: Rect::default(),
        }
    }

    /// Draws again a part of the window, as if nothing were there.
    pub fn draw_part(&mut self, part: Rect) -> Result<()> {
        self.part = part.outward(self.scale);
        let desk = color(self.palette.desk);
        self.inside(self.part, |canvas| {
            // SAFETY: a call to Direct2D while drawing.
            unsafe { canvas.target.Clear(Some(&desk)) };
            canvas.draw()
        })
    }

    fn draw(&mut self) -> Result<()> {
        let items = self.scene.view.items();
        // A bar is above what scrolls, and under a dialog that is above all of it.
        let mut bars: HashMap<usize, Vec<&Item>> = HashMap::new();
        for item in items.iter().filter(|item| item.scroll_range() > 0.0) {
            bars.entry(item.end).or_default().push(item);
        }
        for (index, item) in items.iter().enumerate() {
            // Some draw a little around their place.
            const AROUND: f32 = 16.0;
            let visible = item.visible();
            let is_near = !visible.inset(-AROUND).intersect(&self.part).is_empty();
            if !visible.is_empty() && is_near {
                self.inside(item.clip, |canvas| canvas.item(item))?;
            }
            for area in bars.remove(&(index + 1)).unwrap_or_default() {
                self.scroll_bar(area);
            }
        }
        self.dragged()
    }

    /// Its bar, and a line where the content goes on beyond an edge.
    fn scroll_bar(&self, area: &Item) {
        let element = area.element();
        if let Some(element) = element.filter(|element| element.as_grid().is_none()) {
            let place = area.rect;
            let down = self.scene.view.scrolled(element.id());
            let line = |y: f32| {
                let line = rect(place.x, y, place.width, 1.0).snapped(self.scale);
                self.fill(line, 0.0, self.palette.separator);
            };
            if down > 0.5 {
                line(place.y);
            }
            if down < area.scroll_range() - 0.5 {
                line(place.bottom() - 1.0);
            }
        }
        if let Some((bar, active)) = self.scene.view.scroll_bar(area) {
            let width = if active { 6.0 } else { 3.0 };
            let thumb = rect(
                bar.thumb.right() - width - 3.0,
                bar.thumb.y,
                width,
                bar.thumb.height,
            );
            self.fill(thumb, width / 2.0, self.palette.scroll_bar);
        }
    }

    fn item(&mut self, item: &Item) -> Result<()> {
        let place = item.rect.snapped(self.scale);
        match &item.drawn {
            Drawn::Surface(surface) => self.surface(*surface, place),
            Drawn::Picture(Picture::Papers { is_open }) => self.papers(place, *is_open),
            Drawn::Picture(Picture::Icon(icon, mood)) => {
                let color = self.mood(*mood);
                self.icon(*icon, place, place.width.min(place.height), color)?;
            }
            Drawn::Picture(Picture::Share(share)) => self.share(*share, place),
            Drawn::Drawing(marks) => {
                self.paper(place);
                self.marks_on_sheet(marks, place)?;
            }
            Drawn::Element(element) => {
                let view = self.scene.view;
                let mut look = view.look(element);
                if element.is_native() && element.is_live() {
                    // A field shows that it has the keyboard also after a click.
                    look.focused = view.focus() == Some(element.id());
                }
                look.focused &= self.scene.is_active || !element.is_live();
                self.element(element, item, place, look)?;
            }
        }
        Ok(())
    }

    pub(super) fn mood(&self, mood: Mood) -> Color {
        match mood {
            Mood::Quiet => self.palette.secondary,
            Mood::Own => self.palette.link,
            Mood::Warning => self.palette.warning,
            Mood::Problem => self.palette.problem,
        }
    }

    fn surface(&mut self, surface: Surface, place: Rect) {
        let palette = *self.palette;
        let fill = palette.surface(surface);
        let edge = if palette.is_high_contrast {
            palette.edge
        } else {
            palette.separator
        };
        match surface {
            Surface::Desk | Surface::Panel | Surface::Separator => self.fill(place, 0.0, fill),
            Surface::Note => {
                self.fill(place, 6.0, fill);
                if palette.is_high_contrast {
                    self.outline(place, 6.0, 1.0, edge);
                }
            }
            Surface::Toast | Surface::Dialog => {
                self.shadow(place, 2.0);
                self.fill(place, LARGE_RADIUS, fill);
                let width = if palette.is_high_contrast { 2.0 } else { 1.0 };
                let edge = if palette.is_dark { palette.edge } else { edge };
                self.outline(place, LARGE_RADIUS, width, edge);
            }
            Surface::Shade => {
                let opacity = if palette.is_dark { 0.5 } else { 0.3 };
                self.with_opacity(opacity, |canvas| canvas.fill(place, 0.0, fill));
            }
            Surface::DropFrame => {
                self.with_opacity(0.07, |canvas| canvas.fill(place, LARGE_RADIUS, fill));
                self.outline(place, LARGE_RADIUS, 2.0, fill);
            }
        }
    }

    /// The new size as a part of the old one.
    fn share(&mut self, share: f32, place: Rect) {
        let radius = place.height / 2.0;
        if self.palette.is_high_contrast {
            self.outline(place, radius, 1.0, self.palette.track);
        } else {
            self.fill(place, radius, self.palette.track);
        }
        let width = (place.width * share).max(place.height);
        let part = rect(place.x, place.y, width, place.height);
        self.fill(part, radius, self.palette.gauge);
    }

    // The tools of the drawing.

    pub(super) fn metrics(&self) -> Metrics {
        self.painter.metrics
    }

    pub(super) fn inside(
        &mut self,
        clip: Rect,
        draw: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let clip = edges(clip.snapped(self.scale));
        // SAFETY: every push has its pop.
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED)
        };
        let drawn = draw(self);
        // SAFETY: as above.
        unsafe { self.target.PopAxisAlignedClip() };
        drawn
    }

    pub(super) fn with_opacity(&self, opacity: f32, draw: impl FnOnce(&Self)) {
        // SAFETY: calls to Direct2D while drawing; the opacity is put back.
        unsafe { self.brush.SetOpacity(opacity) };
        draw(self);
        // SAFETY: as above.
        unsafe { self.brush.SetOpacity(1.0) };
    }

    pub(super) fn fill(&self, place: Rect, radius: f32, with: Color) {
        // SAFETY: calls to Direct2D while drawing.
        unsafe {
            self.brush.SetColor(&color(with));
            if radius > 0.0 {
                self.target
                    .FillRoundedRectangle(&rounded(place, radius), &self.brush);
            } else {
                self.target.FillRectangle(&edges(place), &self.brush);
            }
        }
    }

    /// Over whatever is there: lighter on a dark background, darker on a light one.
    pub(super) fn tint(&self, place: Rect, radius: f32, opacity: f32) {
        let ink = if self.palette.is_dark {
            rgb(0xFFFFFF)
        } else {
            rgb(0x000000)
        };
        self.with_opacity(opacity, |canvas| canvas.fill(place, radius, ink));
    }

    /// A line all inside the rectangle, on whole pixels and never thicker than asked.
    pub(super) fn outline(&self, place: Rect, radius: f32, width: f32, with: Color) {
        let width = (width * self.scale).floor().max(1.0) / self.scale;
        let middle = place.snapped(self.scale).inset(width / 2.0);
        // SAFETY: calls to Direct2D while drawing.
        unsafe {
            self.brush.SetColor(&color(with));
            self.target.DrawRoundedRectangle(
                &rounded(middle, (radius - width / 2.0).max(0.0)),
                &self.brush,
                width,
                None,
            );
        }
    }

    /// A text as it was measured, on as many lines as it needs.
    pub(super) fn text(
        &mut self,
        text: &str,
        style: TextStyle,
        place: Rect,
        align: Align,
        with: Color,
    ) -> Result<()> {
        // Snapping can take a part of a pixel away: without this the last word would fall.
        let place = rect(place.x - 0.5, place.y, place.width + 1.0, place.height);
        let layout = self
            .painter
            .drawn_layout(text, style, place.width, Lines::Any)?;
        let left = if align == Align::Start { 0.5 } else { 0.0 };
        self.layout(&layout, place.x + left, place.y, align, with)
    }

    /// A text on one line, in the middle of the height, that ends with dots when it is long.
    pub(super) fn line(
        &mut self,
        text: &str,
        style: TextStyle,
        place: Rect,
        align: Align,
        with: Color,
    ) -> Result<()> {
        let layout = self
            .painter
            .drawn_layout(text, style, place.width, Lines::One)?;
        let y = place.y + (place.height - self.metrics().line(style)) / 2.0;
        self.layout(&layout, place.x, y, align, with)
    }

    pub(super) fn layout(
        &self,
        layout: &IDWriteTextLayout,
        x: f32,
        y: f32,
        align: Align,
        with: Color,
    ) -> Result<()> {
        let align = match align {
            Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let y = (y * self.scale).round() / self.scale;
        // SAFETY: calls to Direct2D and DirectWrite while drawing.
        unsafe {
            layout.SetTextAlignment(align)?;
            self.brush.SetColor(&color(with));
            self.target.DrawTextLayout(
                Vector2 { X: x, Y: y },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }
}
