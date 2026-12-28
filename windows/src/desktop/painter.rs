//! Draws the elements with Direct2D and DirectWrite, which also say how large a text is.

use std::collections::HashMap;

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1PathGeometry, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::core::{BOOL, HSTRING, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::ui::layout::metrics::{
    BUTTON_PADDING, FIELD_ICON, FIELD_PADDING, MARK, MARK_GAP, PROGRESS_HEIGHT, ROW_PADDING,
};
use crate::ui::palette::{Fill, rgb};
use crate::ui::recent::Recent;
use crate::ui::{
    Align, ButtonKind, Color, Content, Drawn, Element, Icon, Item, Look, Measure, Palette, Picture,
    Rect, Size, TextStyle, Tone, View, point, rect, size,
};

/// What a control has around it that is round.
const RADIUS: f32 = 4.0;

pub struct Fonts {
    /// For most texts, for titles, for the smallest.
    text: HSTRING,
    display: HSTRING,
    small: HSTRING,
    icons: HSTRING,
}

impl Fonts {
    /// The fonts of Windows 11, or those of Windows 10 when they are not there.
    fn find(factory: &IDWriteFactory) -> Result<Fonts> {
        let mut collection = None;
        // SAFETY: a call to DirectWrite with a place for its result.
        unsafe { factory.GetSystemFontCollection(&mut collection, false)? };
        let has = |name: &HSTRING| {
            let (mut index, mut exists) = (0, BOOL(0));
            collection.as_ref().is_some_and(|fonts| {
                // SAFETY: as above.
                unsafe { fonts.FindFamilyName(name, &mut index, &mut exists) }.is_ok()
                    && exists.as_bool()
            })
        };
        let first = |new: &str, old: &str| {
            let new = HSTRING::from(new);
            if has(&new) { new } else { HSTRING::from(old) }
        };
        Ok(Fonts {
            text: first("Segoe UI Variable Text", "Segoe UI"),
            display: first("Segoe UI Variable Display", "Segoe UI"),
            small: first("Segoe UI Variable Small", "Segoe UI"),
            icons: first("Segoe Fluent Icons", "Segoe MDL2 Assets"),
        })
    }

    fn of(&self, style: TextStyle) -> &HSTRING {
        match style {
            TextStyle::Caption => &self.small,
            TextStyle::Body | TextStyle::Strong => &self.text,
            TextStyle::Subtitle => &self.display,
        }
    }

    /// The font of the fields, which GDI draws.
    pub fn field(&self) -> &HSTRING {
        &self.text
    }
}

/// What is lost when the graphics card is changed or restarted.
struct Device {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
}

#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    style: TextStyle,
    /// The bits of the width, because a float cannot be a key.
    room: u32,
    /// Cut with dots instead of going on in another line.
    one_line: bool,
}

impl LayoutKey {
    fn new(text: &str, style: TextStyle, room: f32, one_line: bool) -> LayoutKey {
        LayoutKey {
            text: text.to_owned(),
            style,
            room: room.to_bits(),
            one_line,
        }
    }
}

pub struct Painter {
    factory: ID2D1Factory,
    texts: IDWriteFactory,
    fonts: Fonts,
    formats: HashMap<TextStyle, IDWriteTextFormat>,
    icon_format: IDWriteTextFormat,
    layouts: Recent<LayoutKey, IDWriteTextLayout>,
    sizes: Recent<LayoutKey, Size>,
    papers: Papers,
    device: Option<Device>,
    /// Pretends that the device was lost at the next drawing.
    #[cfg(debug_assertions)]
    pub lose_device: bool,
}

/// What the painter needs to know beside the elements.
pub struct Scene<'a> {
    pub view: &'a View,
    pub palette: &'a Palette,
    /// Physical pixels in a logical one.
    pub scale: f32,
    /// The keyboard is in this window.
    pub is_active: bool,
    /// From 0 to 1, where the bar of unknown progress is.
    pub phase: f32,
}

impl Painter {
    pub fn new() -> Result<Painter> {
        // SAFETY: calls to Direct2D and DirectWrite with valid arguments.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let texts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let fonts = Fonts::find(&texts)?;
            let format = |family: &HSTRING, bold: bool, font_size: f32, line: f32| {
                let weight = if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                };
                let format = texts.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_size,
                    w!(""),
                )?;
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.79)?;
                Ok::<_, windows::core::Error>(format)
            };
            let mut formats = HashMap::new();
            for style in TextStyle::ALL {
                let (font_size, line) = (style.font_size(), style.line_height());
                let format = format(fonts.of(style), style.is_bold(), font_size, line)?;
                formats.insert(style, format);
            }
            let icon_format = format(&fonts.icons, false, 16.0, 16.0)?;
            icon_format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 16.0, 16.0)?;
            icon_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            Ok(Painter {
                papers: Papers::new(&factory)?,
                factory,
                texts,
                fonts,
                formats,
                icon_format,
                layouts: Recent::default(),
                sizes: Recent::default(),
                device: None,
                #[cfg(debug_assertions)]
                lose_device: false,
            })
        }
    }

    /// The window is laid out again: the texts that the last times did not need are forgotten.
    pub fn start_round(&mut self) {
        self.sizes.turn();
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    fn text_layout(
        &self,
        text: &str,
        style: TextStyle,
        room: f32,
        one_line: bool,
    ) -> Result<IDWriteTextLayout> {
        const NO_LIMIT: f32 = 100_000.0;
        let room = room.clamp(0.0, NO_LIMIT);
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: calls to DirectWrite with valid arguments.
        unsafe {
            let format = &self.formats[&style];
            let layout = self
                .texts
                .CreateTextLayout(&units, format, room, NO_LIMIT)?;
            if one_line {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let sign = self.texts.CreateEllipsisTrimmingSign(format)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                layout.SetTrimming(&trimming, &sign)?;
            }
            Ok(layout)
        }
    }

    /// The same, for drawing: most texts are drawn again and again.
    fn drawn_layout(
        &mut self,
        text: &str,
        style: TextStyle,
        room: f32,
        one_line: bool,
    ) -> Result<IDWriteTextLayout> {
        /// More than fit in a window.
        const MANY: usize = 1000;
        let key = LayoutKey::new(text, style, room, one_line);
        if let Some(layout) = self.layouts.get(&key) {
            return Ok(layout);
        }
        let layout = self.text_layout(text, style, room, one_line)?;
        if self.layouts.used() >= MANY {
            self.layouts.turn();
        }
        self.layouts.put(key, layout.clone());
        Ok(layout)
    }

    /// Lets go of the graphics card: when the window closes, and when the device is lost.
    pub fn release(&mut self) {
        self.device = None;
    }

    fn device(&mut self, window: HWND, pixels: D2D_SIZE_U, scale: f32) -> Result<()> {
        // SAFETY: calls to Direct2D for a window that exists.
        unsafe {
            if let Some(device) = &self.device {
                if device.target.GetPixelSize() != pixels {
                    device.target.Resize(&pixels)?;
                }
            } else {
                let properties = D2D1_RENDER_TARGET_PROPERTIES::default();
                let of_window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: window,
                    pixelSize: pixels,
                    ..Default::default()
                };
                let target = self
                    .factory
                    .CreateHwndRenderTarget(&properties, &of_window)?;
                let brush = target.CreateSolidColorBrush(&color(rgb(0)), None)?;
                self.device = Some(Device { target, brush });
            }
            if let Some(device) = &self.device {
                device.target.SetDpi(96.0 * scale, 96.0 * scale);
            }
        }
        Ok(())
    }

    /// Draws the window. A lost device is made again at once, one time.
    pub fn paint(&mut self, window: HWND, pixels: Size, scene: &Scene) -> Result<()> {
        let first = self.try_to_paint(window, pixels, scene);
        match first {
            Err(error) if error.code() == D2DERR_RECREATE_TARGET => {
                self.release();
                self.try_to_paint(window, pixels, scene)
            }
            other => other,
        }
        .inspect_err(|_| self.release())
    }

    fn try_to_paint(&mut self, window: HWND, pixels: Size, scene: &Scene) -> Result<()> {
        let pixels = D2D_SIZE_U {
            width: pixels.width as u32,
            height: pixels.height as u32,
        };
        self.device(window, pixels, scene.scale)?;
        let device = self.device.as_ref().expect("just made");
        let (target, brush) = (device.target.clone(), device.brush.clone());
        // SAFETY: calls to Direct2D between BeginDraw and EndDraw, which is always reached.
        unsafe {
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color(scene.palette.desk)));
        }
        let mut canvas = Canvas {
            painter: self,
            target,
            brush,
            palette: scene.palette,
            scale: scene.scale,
        };
        let drawn = canvas.draw(scene);
        // SAFETY: as above.
        let ended = unsafe { canvas.target.EndDraw(None, None) };
        #[cfg(debug_assertions)]
        if std::mem::take(&mut self.lose_device) {
            return Err(D2DERR_RECREATE_TARGET.into());
        }
        // The reason of a lost device is in the end, not in what failed because of it.
        ended.and(drawn)
    }
}

impl Measure for Painter {
    fn text(&mut self, text: &str, style: TextStyle, room: f32) -> Size {
        let key = LayoutKey::new(text, style, room, false);
        if let Some(size) = self.sizes.get(&key) {
            return size;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured = self
            .text_layout(text, style, room, false)
            // SAFETY: a place for the result.
            .and_then(|layout| unsafe { layout.GetMetrics(&mut metrics) });
        if measured.is_err() {
            return size(0.0, style.line_height());
        }
        // Rounded up: a hair less than its width would break the line in two.
        let size = size(metrics.width.ceil(), metrics.height.ceil());
        self.sizes.put(key, size);
        size
    }
}

fn color(color: Color) -> D2D1_COLOR_F {
    let part = |value: u8| f32::from(value) / 255.0;
    D2D1_COLOR_F {
        r: part(color.red),
        g: part(color.green),
        b: part(color.blue),
        a: 1.0,
    }
}

fn edges(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

fn rounded(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: edges(rect),
        radiusX: radius,
        radiusY: radius,
    }
}

/// One drawing of the window.
struct Canvas<'a> {
    painter: &'a mut Painter,
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    palette: &'a Palette,
    scale: f32,
}

impl Canvas<'_> {
    fn draw(&mut self, scene: &Scene) -> Result<()> {
        let view = scene.view;
        for item in view.items() {
            if item.visible().is_empty() {
                continue;
            }
            self.inside(item.clip, |canvas| canvas.item(scene, item))?;
        }
        // Above everything that scrolls.
        for item in view.items() {
            if let Some((bar, active)) = view.scroll_bar(item) {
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
        Ok(())
    }

    fn item(&mut self, scene: &Scene, item: &Item) -> Result<()> {
        let place = item.rect.snapped(self.scale);
        match &item.drawn {
            Drawn::Surface(surface) => {
                self.fill(place, 0.0, self.palette.surface(*surface));
                Ok(())
            }
            Drawn::Picture(Picture::Papers) => {
                self.papers(place);
                Ok(())
            }
            Drawn::Element(element) => {
                let mut look = scene.view.look(element);
                if element.is_native() && element.is_live() {
                    // A field shows that it has the keyboard also after a click.
                    look.focused = scene.view.focus() == Some(element.id());
                }
                look.focused &= scene.is_active || !element.is_live();
                self.element(element, place, look, scene.phase)
            }
        }
    }

    fn inside(&mut self, clip: Rect, draw: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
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

    fn element(&mut self, element: &Element, place: Rect, look: Look, phase: f32) -> Result<()> {
        let palette = *self.palette;
        let is_enabled = element.is_enabled();
        let name = element.name();
        let ink = |normal| if is_enabled { normal } else { palette.disabled };
        match element.content() {
            Content::Text { style, tone, align } => {
                let tone = match tone {
                    Tone::Normal => palette.text,
                    Tone::Secondary => palette.secondary,
                };
                self.text(name, *style, place, *align, ink(tone))?;
            }
            Content::Button(kind) => {
                let text = match kind {
                    ButtonKind::Primary => {
                        self.button(place, palette.accent, false, look, is_enabled)
                    }
                    ButtonKind::Secondary => {
                        self.button(place, palette.control, true, look, is_enabled)
                    }
                    ButtonKind::Link => {
                        if look.hovered && is_enabled {
                            self.fill(place, RADIUS, state(palette.row, look));
                        }
                        ink(palette.link)
                    }
                };
                // Snapping can take a part of a pixel away, which must not cut a text that fits.
                let before = BUTTON_PADDING - 0.5;
                let inner = rect(
                    place.x + before,
                    place.y,
                    (place.width - 2.0 * before).max(0.0),
                    place.height,
                );
                self.line(name, TextStyle::Body, inner, Align::Center, text)?;
            }
            Content::CheckBox { checked } => {
                let mark = rect(place.x, place.y + 6.0, MARK, MARK).snapped(self.scale);
                let sign = self.mark(mark, RADIUS, *checked, look, is_enabled);
                if *checked {
                    self.icon(Icon::Check, mark, 12.0, sign)?;
                }
                self.beside_mark(name, place, ink(palette.text))?;
            }
            Content::Radio { selected } => {
                let mark = rect(place.x, place.y + 6.0, MARK, MARK).snapped(self.scale);
                let sign = self.mark(mark, MARK / 2.0, *selected, look, is_enabled);
                if *selected {
                    let radius = if look.pressed { 4.0 } else { 5.0 };
                    self.fill(mark.inset(MARK / 2.0 - radius), radius, sign);
                }
                self.beside_mark(name, place, ink(palette.text))?;
            }
            Content::Row { detail, selected } => {
                let is_chosen = *selected == Some(true);
                let back = place.inset(1.0);
                let colors = if is_chosen {
                    palette.chosen
                } else {
                    palette.row
                };
                if is_enabled && (is_chosen || look.hovered || look.pressed) {
                    self.fill(back, RADIUS, state(colors, look));
                    if palette.is_high_contrast {
                        self.outline(back, RADIUS, 2.0, palette.accent.normal);
                    } else if is_chosen {
                        let bar = rect(back.x, back.center().y - 8.0, 3.0, 16.0);
                        self.fill(bar, 1.5, palette.accent.normal);
                    }
                }
                let ink = ink(colors.text);
                let inner = rect(
                    place.x + ROW_PADDING,
                    place.y,
                    place.width - 2.0 * ROW_PADDING,
                    place.height,
                );
                match detail {
                    None => self.line(name, TextStyle::Body, inner, Align::Start, ink)?,
                    Some(detail) => {
                        let top = place.y + (place.height - 36.0) / 2.0;
                        let first = rect(inner.x, top, inner.width, 20.0);
                        let second = rect(inner.x, top + 20.0, inner.width, 16.0);
                        let quiet = if is_chosen || !is_enabled {
                            ink
                        } else {
                            palette.secondary
                        };
                        self.line(name, TextStyle::Body, first, Align::Start, ink)?;
                        self.line(detail, TextStyle::Caption, second, Align::Start, quiet)?;
                    }
                }
            }
            Content::Progress { done } => {
                let track = rect(place.x, place.y, place.width, PROGRESS_HEIGHT);
                let radius = PROGRESS_HEIGHT / 2.0;
                if palette.is_high_contrast {
                    self.outline(track, radius, 1.0, palette.track);
                } else {
                    self.fill(track, radius, palette.track);
                }
                let (from, to) = match done {
                    Some(done) => (0.0, *done),
                    // From before the beginning to past the end.
                    None => ((phase * 1.4 - 0.4).max(0.0), (phase * 1.4).min(1.0)),
                };
                if to > from {
                    let bar = rect(
                        track.x + track.width * from,
                        track.y,
                        (track.width * (to - from)).max(PROGRESS_HEIGHT),
                        track.height,
                    );
                    self.fill(bar, radius, palette.accent.normal);
                }
            }
            Content::Edit { icon, .. } => {
                self.field(place, look, is_enabled);
                if let Some(icon) = icon {
                    let spot = rect(place.x + FIELD_PADDING, place.y, 16.0, place.height);
                    self.icon(*icon, spot, 14.0, ink(palette.secondary))?;
                }
            }
            Content::Password { .. } => self.field(place, look, is_enabled),
            Content::Combo { .. }
            | Content::List
            | Content::Choice
            | Content::Group
            | Content::Scroll => {}
        }
        // A field shows it with its own line.
        let is_field = matches!(
            element.content(),
            Content::Edit { .. } | Content::Password { .. }
        );
        if look.focused && !is_field {
            let around = match element.content() {
                Content::Scroll => place.inset(1.0),
                Content::Row { .. } => place.inset(0.0),
                Content::CheckBox { .. } | Content::Radio { .. } => {
                    rect(place.x - 4.0, place.y, place.width + 10.0, place.height)
                }
                _ => place.inset(-2.0),
            };
            self.outline(around, RADIUS + 2.0, 2.0, palette.focus);
        }
        Ok(())
    }

    /// Returns the colour of the text.
    fn button(
        &mut self,
        place: Rect,
        colors: Fill,
        has_edge: bool,
        look: Look,
        is_enabled: bool,
    ) -> Color {
        let palette = *self.palette;
        let (back, text) = if is_enabled {
            (state(colors, look), colors.text)
        } else {
            (palette.disabled_fill, palette.disabled)
        };
        self.fill(place, RADIUS, back);
        if palette.is_high_contrast {
            let edge = match (is_enabled, look.hovered) {
                (false, _) => palette.disabled,
                (true, false) => palette.edge,
                (true, true) => palette.accent.normal,
            };
            self.outline(place, RADIUS, if look.hovered { 2.0 } else { 1.0 }, edge);
        } else if has_edge {
            let edge = if is_enabled {
                palette.edge
            } else {
                palette.separator
            };
            self.outline(place, RADIUS, 1.0, edge);
        }
        text
    }

    /// The square of a check box, or the circle of a radio button. Returns the colour of the
    /// sign inside.
    fn mark(&mut self, place: Rect, radius: f32, on: bool, look: Look, is_enabled: bool) -> Color {
        let palette = *self.palette;
        match (is_enabled, on) {
            (true, true) => {
                self.fill(place, radius, state(palette.accent, look));
                palette.accent.text
            }
            (true, false) => {
                self.fill(place, radius, state(palette.control, look));
                self.outline(place, radius, 1.0, palette.strong_edge);
                palette.text
            }
            (false, true) => {
                self.fill(place, radius, palette.disabled);
                palette.panel
            }
            (false, false) => {
                self.outline(place, radius, 1.0, palette.disabled);
                palette.disabled
            }
        }
    }

    fn beside_mark(&mut self, name: &str, place: Rect, color: Color) -> Result<()> {
        let before = MARK + MARK_GAP;
        let text = rect(
            place.x + before,
            place.y + 6.0,
            place.width - before,
            place.height - 12.0,
        );
        self.text(name, TextStyle::Body, text, Align::Start, color)
    }

    /// The frame around a field of Windows.
    fn field(&mut self, place: Rect, look: Look, is_enabled: bool) {
        let palette = *self.palette;
        let back = if is_enabled {
            palette.field
        } else {
            palette.disabled_fill
        };
        self.fill(place, RADIUS, back);
        if palette.is_high_contrast {
            let (width, edge) = match (is_enabled, look.focused) {
                (false, _) => (1.0, palette.disabled),
                (true, false) => (1.0, palette.edge),
                (true, true) => (2.0, palette.accent.normal),
            };
            self.outline(place, RADIUS, width, edge);
            return;
        }
        self.outline(place, RADIUS, 1.0, palette.edge);
        if !is_enabled {
            return;
        }
        // The line under the text, cut by the round corners of the frame.
        let (height, line) = if look.focused {
            (2.0, palette.link)
        } else {
            (1.0, palette.strong_edge)
        };
        let under = rect(place.x, place.bottom() - height, place.width, height);
        let under = edges(under.snapped(self.scale));
        // SAFETY: calls to Direct2D while drawing; the push has its pop.
        unsafe {
            self.brush.SetColor(&color(line));
            self.target
                .PushAxisAlignedClip(&under, D2D1_ANTIALIAS_MODE_ALIASED);
            self.target
                .FillRoundedRectangle(&rounded(place, RADIUS), &self.brush);
            self.target.PopAxisAlignedClip();
        }
    }

    fn fill(&self, place: Rect, radius: f32, with: Color) {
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

    /// A line all inside the rectangle, on whole pixels and never thicker than asked.
    fn outline(&self, place: Rect, radius: f32, width: f32, with: Color) {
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
    fn text(
        &mut self,
        text: &str,
        style: TextStyle,
        place: Rect,
        align: Align,
        with: Color,
    ) -> Result<()> {
        // Snapping can take a part of a pixel away: without this the last word would fall.
        let place = rect(place.x - 0.5, place.y, place.width + 1.0, place.height);
        let layout = self.painter.drawn_layout(text, style, place.width, false)?;
        let left = if align == Align::Start { 0.5 } else { 0.0 };
        self.layout(&layout, place.x + left, place.y, align, with)
    }

    /// A text on one line, in the middle of the height, that ends with dots when it is long.
    fn line(
        &mut self,
        text: &str,
        style: TextStyle,
        place: Rect,
        align: Align,
        with: Color,
    ) -> Result<()> {
        let layout = self.painter.drawn_layout(text, style, place.width, true)?;
        let y = place.y + (place.height - style.line_height()) / 2.0;
        self.layout(&layout, place.x, y, align, with)
    }

    fn layout(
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

    fn icon(&self, icon: Icon, place: Rect, side: f32, with: Color) -> Result<()> {
        let glyph: Vec<u16> = icon.glyph().to_string().encode_utf16().collect();
        let center = place.center();
        // SAFETY: calls to Direct2D and DirectWrite while drawing.
        unsafe {
            let texts = &self.painter.texts;
            let layout = texts.CreateTextLayout(&glyph, &self.painter.icon_format, side, side)?;
            layout.SetFontSize(
                side,
                windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: glyph.len() as u32,
                },
            )?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, side, side)?;
            self.brush.SetColor(&color(with));
            self.target.DrawTextLayout(
                Vector2 {
                    X: center.x - side / 2.0,
                    Y: center.y - side / 2.0,
                },
                &layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }

    /// Three sheets of paper, one over the other, each turned a little.
    fn papers(&self, place: Rect) {
        let palette = self.palette;
        let gray = |value: u8| Color {
            red: value,
            green: value,
            blue: value,
        };
        let is_dark = palette.is_dark;
        let (paper, below, line) = if is_dark {
            (gray(237), [gray(158), gray(194)], gray(189))
        } else {
            (gray(255), [gray(237), gray(246)], gray(219))
        };
        let (edge, shadow) = if is_dark { (0.25, 0.08) } else { (0.13, 0.025) };
        let accent = if palette.is_high_contrast {
            rgb(0x1F6F5C)
        } else {
            palette.accent.normal
        };

        // The sheets are drawn 74 wide and 100 tall, around the middle.
        let unit = place.height * 0.8 / 100.0;
        let center = place.center();
        let sheet = rect(-37.0, -50.0, 74.0, 100.0);
        // SAFETY: calls to Direct2D while drawing; the transform and the opacity are put back.
        unsafe {
            for (angle, color) in [(-9.0, below[0]), (7.0, below[1]), (0.0, paper)] {
                let turn = Matrix3x2::rotation(angle)
                    * Matrix3x2::scale(unit, unit)
                    * Matrix3x2::translation(center.x, center.y);
                self.target.SetTransform(&turn);
                self.brush.SetOpacity(shadow);
                for grow in 1..=4 {
                    let grow = grow as f32;
                    let around = sheet.inset(-grow);
                    let around = rect(around.x, around.y + 1.5, around.width, around.height);
                    self.fill(around, 5.0 + grow, rgb(0));
                }
                self.brush.SetOpacity(1.0);
                let is_top = angle == 0.0;
                if is_top {
                    self.brush.SetColor(&self::color(color));
                    self.target
                        .FillGeometry(&self.papers_shape().sheet, &self.brush, None);
                    self.brush.SetColor(&self::color(rgb(0)));
                    self.brush.SetOpacity(edge);
                    self.target
                        .DrawGeometry(&self.papers_shape().sheet, &self.brush, 0.6, None);
                } else {
                    self.fill(sheet, 5.0, color);
                    self.brush.SetColor(&self::color(rgb(0)));
                    self.brush.SetOpacity(edge);
                    self.target
                        .DrawRoundedRectangle(&rounded(sheet, 5.0), &self.brush, 0.6, None);
                }
                self.brush.SetOpacity(1.0);
            }
            self.brush.SetColor(&color(below[1]));
            self.target
                .FillGeometry(&self.papers_shape().fold, &self.brush, None);
            self.brush.SetColor(&color(rgb(0)));
            self.brush.SetOpacity(edge);
            self.target
                .DrawGeometry(&self.papers_shape().fold, &self.brush, 0.6, None);
            self.brush.SetOpacity(1.0);
            let left = sheet.x + 74.0 * 0.18;
            self.fill(rect(left - 3.0, -25.0, 28.2, 6.0), 3.0, accent);
            for (y, width) in [(-5.0, 47.4), (8.0, 47.4), (21.0, 31.1)] {
                self.fill(rect(left - 2.0, y - 2.0, width + 4.0, 4.0), 2.0, line);
            }
            self.target.SetTransform(&Matrix3x2::identity());
        }
    }

    fn papers_shape(&self) -> &Papers {
        &self.painter.papers
    }
}

fn state(colors: Fill, look: Look) -> Color {
    if look.pressed {
        colors.pressed
    } else if look.hovered {
        colors.hovered
    } else {
        colors.normal
    }
}

/// The sheet with its corner folded, in the units of [`Canvas::papers`].
struct Papers {
    sheet: ID2D1PathGeometry,
    fold: ID2D1PathGeometry,
}

impl Papers {
    fn new(factory: &ID2D1Factory) -> Result<Papers> {
        const CORNER: f32 = 18.0;
        const RADIUS: f32 = 5.0;
        let at = |x: f32, y: f32| Vector2 { X: x, Y: y };
        let (left, top, right, bottom) = (-37.0, -50.0, 37.0, 50.0);
        let arc = |to: Vector2| D2D1_ARC_SEGMENT {
            point: to,
            size: D2D_SIZE_F {
                width: RADIUS,
                height: RADIUS,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        // SAFETY: calls to Direct2D in the order it asks for.
        unsafe {
            let sheet = factory.CreatePathGeometry()?;
            let sink = sheet.Open()?;
            sink.BeginFigure(at(left + RADIUS, top), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(at(right - CORNER, top));
            sink.AddLine(at(right, top + CORNER));
            sink.AddLine(at(right, bottom - RADIUS));
            sink.AddArc(&arc(at(right - RADIUS, bottom)));
            sink.AddLine(at(left + RADIUS, bottom));
            sink.AddArc(&arc(at(left, bottom - RADIUS)));
            sink.AddLine(at(left, top + RADIUS));
            sink.AddArc(&arc(at(left + RADIUS, top)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            let fold = factory.CreatePathGeometry()?;
            let sink = fold.Open()?;
            sink.BeginFigure(at(right - CORNER, top), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(at(right - CORNER, top + CORNER - 3.0));
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: at(right - CORNER, top + CORNER),
                point2: at(right - CORNER + 3.0, top + CORNER),
            });
            sink.AddLine(at(right, top + CORNER));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(Papers { sheet, fold })
        }
    }
}

/// Where the text of a field goes inside its frame.
pub fn inside_field(place: Rect, has_icon: bool) -> Rect {
    let before = FIELD_PADDING + if has_icon { FIELD_ICON } else { 0.0 };
    let height = TextStyle::Body.line_height();
    let top = point(place.x + before, place.y + (place.height - height) / 2.0);
    rect(
        top.x,
        top.y,
        (place.width - before - FIELD_PADDING).max(0.0),
        height,
    )
}
