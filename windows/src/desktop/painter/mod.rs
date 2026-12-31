//! Draws the elements with Direct2D and DirectWrite, which also say how large a text is.

mod board;
mod canvas;
mod cells;
mod controls;
mod drawings;
mod fault;
mod pages;
mod pictures;
mod shapes;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_WEIGHT_SEMI_LIGHT,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{BOOL, HSTRING, Result, w};
use windows_numerics::Matrix3x2;

use crate::ui::layout::metrics::{FIELD_PADDING, ICON_GAP, Metrics};
use crate::ui::palette::rgb;
use crate::ui::recent::Recent;
use crate::ui::{Color, Measure, Palette, Rect, Size, TextStyle, View, rect, size};
use canvas::Canvas;
use drawings::Drawings;
pub use fault::Fault;
use pictures::{Pictures, Shadow};
use shapes::Shapes;

pub struct Fonts {
    /// For most texts, for titles, for the smallest.
    text: HSTRING,
    display: HSTRING,
    small: HSTRING,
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
        })
    }

    fn of(&self, style: TextStyle) -> &HSTRING {
        match style {
            TextStyle::Caption => &self.small,
            TextStyle::Body | TextStyle::Strong => &self.text,
            TextStyle::Subtitle | TextStyle::Large => &self.display,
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
    pictures: Pictures,
    shadow: Option<Shadow>,
}

#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    style: TextStyle,
    /// The bits of the width, because a float cannot be a key.
    room: u32,
    lines: Lines,
}

/// How many lines a text can take. What does not fit ends with dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Lines {
    Any,
    One,
    Two,
}

impl LayoutKey {
    fn new(text: &str, style: TextStyle, room: f32, lines: Lines) -> LayoutKey {
        LayoutKey {
            text: text.to_owned(),
            style,
            room: room.to_bits(),
            lines,
        }
    }
}

pub struct Painter {
    factory: ID2D1Factory,
    texts: IDWriteFactory,
    fonts: Fonts,
    metrics: Metrics,
    formats: HashMap<TextStyle, IDWriteTextFormat>,
    layouts: Recent<LayoutKey, IDWriteTextLayout>,
    sizes: Recent<LayoutKey, Size>,
    shapes: Shapes,
    drawings: Drawings,
    device: Option<Device>,
    /// Draws the large pages wrong, for a test.
    pub fault: Option<Fault>,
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
    /// How wide the caret of a text is.
    pub caret: f32,
    /// The caret of a text blinks.
    pub is_caret_seen: bool,
}

/// How long the parts of a drawing take.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// Saying what is where. Texts and pictures are prepared meanwhile.
    pub asking: Duration,
    /// Until all of it is on the screen, or on its way there.
    pub drawing: Duration,
}

impl Painter {
    pub fn new(text_scale: f32) -> Result<Painter> {
        // SAFETY: calls to Direct2D and DirectWrite with valid arguments.
        let (factory, texts): (ID2D1Factory, IDWriteFactory) = unsafe {
            (
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            )
        };
        let mut painter = Painter {
            fonts: Fonts::find(&texts)?,
            shapes: Shapes::new(&factory)?,
            drawings: Drawings::default(),
            factory,
            texts,
            metrics: Metrics::default(),
            formats: HashMap::new(),
            layouts: Recent::default(),
            sizes: Recent::default(),
            device: None,
            fault: None,
            #[cfg(debug_assertions)]
            lose_device: false,
        };
        painter.set_text_scale(text_scale)?;
        Ok(painter)
    }

    /// The person wants larger texts, or smaller.
    pub fn set_text_scale(&mut self, text_scale: f32) -> Result<()> {
        self.metrics = Metrics { text_scale };
        self.layouts = Recent::default();
        self.sizes = Recent::default();
        for style in TextStyle::ALL {
            let weight = match style {
                TextStyle::Large => DWRITE_FONT_WEIGHT_SEMI_LIGHT,
                _ if style.is_bold() => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                _ => DWRITE_FONT_WEIGHT_NORMAL,
            };
            let line = self.metrics.line(style);
            // SAFETY: calls to DirectWrite with valid arguments.
            let format = unsafe {
                let format = self.texts.CreateTextFormat(
                    self.fonts.of(style),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    self.metrics.font_size(style),
                    w!(""),
                )?;
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.79)?;
                format
            };
            self.formats.insert(style, format);
        }
        Ok(())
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
        lines: Lines,
    ) -> Result<IDWriteTextLayout> {
        const NO_LIMIT: f32 = 100_000.0;
        let room = room.clamp(0.0, NO_LIMIT);
        let height = match lines {
            // A little less than a third line needs.
            Lines::Two => self.metrics.line(style) * 2.5,
            _ => NO_LIMIT,
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: calls to DirectWrite with valid arguments.
        unsafe {
            let format = &self.formats[&style];
            let layout = self.texts.CreateTextLayout(&units, format, room, height)?;
            if lines == Lines::One {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            if lines != Lines::Any {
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
        lines: Lines,
    ) -> Result<IDWriteTextLayout> {
        /// More than fit in a window.
        const MANY: usize = 1000;
        let key = LayoutKey::new(text, style, room, lines);
        if let Some(layout) = self.layouts.get(&key) {
            return Ok(layout);
        }
        let layout = self.text_layout(text, style, room, lines)?;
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

    /// Returns whether nothing is drawn on it yet.
    fn device(&mut self, window: HWND, pixels: D2D_SIZE_U, scale: f32) -> Result<bool> {
        let mut is_new = self.device.is_none();
        // SAFETY: calls to Direct2D for a window that exists.
        unsafe {
            if let Some(device) = &self.device {
                if device.target.GetPixelSize() != pixels {
                    device.target.Resize(&pixels)?;
                    is_new = true;
                }
            } else {
                let properties = D2D1_RENDER_TARGET_PROPERTIES::default();
                let of_window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: window,
                    pixelSize: pixels,
                    // To draw only what changes.
                    presentOptions: D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS,
                };
                let target = self
                    .factory
                    .CreateHwndRenderTarget(&properties, &of_window)?;
                let brush = target.CreateSolidColorBrush(&color(rgb(0)), None)?;
                self.device = Some(Device {
                    target,
                    brush,
                    pictures: Pictures::default(),
                    shadow: None,
                });
            }
            if let Some(device) = &self.device {
                device.target.SetDpi(96.0 * scale, 96.0 * scale);
            }
        }
        Ok(is_new)
    }

    /// Draws some parts of the window, or all of it when there are none, and says how long it took. A lost device is made again at once, one time.
    pub fn paint(
        &mut self,
        window: HWND,
        pixels: Size,
        scene: &Scene,
        parts: &[Rect],
    ) -> Result<Times> {
        let first = self.try_to_paint(window, pixels, scene, parts);
        match first {
            Err(error) if error.code() == D2DERR_RECREATE_TARGET => {
                self.release();
                self.try_to_paint(window, pixels, scene, parts)
            }
            other => other,
        }
        .inspect_err(|_| self.release())
    }

    fn try_to_paint(
        &mut self,
        window: HWND,
        pixels: Size,
        scene: &Scene,
        parts: &[Rect],
    ) -> Result<Times> {
        let start = Instant::now();
        let whole = rect(
            0.0,
            0.0,
            pixels.width / scene.scale,
            pixels.height / scene.scale,
        );
        let pixels = D2D_SIZE_U {
            width: pixels.width as u32,
            height: pixels.height as u32,
        };
        let is_new = self.device(window, pixels, scene.scale)?;
        let parts = if is_new || parts.is_empty() {
            &[whole]
        } else {
            parts
        };
        let device = self.device.as_ref().expect("just made");
        let (target, brush) = (device.target.clone(), device.brush.clone());
        // SAFETY: calls to Direct2D between BeginDraw and EndDraw, which is always reached.
        unsafe {
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
        }
        let mut canvas = Canvas::new(self, target, brush, scene);
        canvas.keep_board();
        let is_short = canvas.painter.fault == Some(Fault::Short);
        let drawn = parts.iter().try_for_each(|part| {
            let mut part = *part;
            // All of the window is always right: it is what a part is compared with.
            if is_short && part.width < whole.width - 1.0 {
                part = rect(
                    part.x + fault::SIDE,
                    part.y,
                    part.width - 2.0 * fault::SIDE,
                    part.height,
                );
                if part.width <= 0.0 {
                    return Ok(());
                }
            }
            canvas.draw_part(part)
        });
        let asked = Instant::now();
        // SAFETY: as above.
        let ended = unsafe { canvas.target.EndDraw(None, None) };
        if let Some(device) = &mut self.device {
            device.pictures.forget_old(scene.view.seen().is_some());
        }
        self.drawings.forget_old();
        #[cfg(debug_assertions)]
        if std::mem::take(&mut self.lose_device) {
            return Err(D2DERR_RECREATE_TARGET.into());
        }
        // The reason of a lost device is in the end, not in what failed because of it.
        ended.and(drawn)?;
        Ok(Times {
            asking: asked - start,
            drawing: asked.elapsed(),
        })
    }
}

impl Measure for Painter {
    fn text(&mut self, text: &str, style: TextStyle, room: f32) -> Size {
        let key = LayoutKey::new(text, style, room, Lines::Any);
        if let Some(size) = self.sizes.get(&key) {
            return size;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured = self
            .text_layout(text, style, room, Lines::Any)
            // SAFETY: a place for the result.
            .and_then(|layout| unsafe { layout.GetMetrics(&mut metrics) });
        if measured.is_err() {
            return size(0.0, self.metrics.line(style));
        }
        // Rounded up: a hair less than its width would break the line in two.
        let size = size(metrics.width.ceil(), metrics.height.ceil());
        self.sizes.put(key, size);
        size
    }

    fn metrics(&self) -> Metrics {
        self.metrics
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

/// Where the text of a field goes inside its frame.
pub fn inside_field(place: Rect, has_icon: bool, metrics: &Metrics) -> Rect {
    let before = FIELD_PADDING
        + if has_icon {
            metrics.small_icon() + ICON_GAP
        } else {
            0.0
        };
    let height = metrics.line(TextStyle::Body);
    rect(
        place.x + before,
        place.y + (place.height - height) / 2.0,
        (place.width - before - FIELD_PADDING).max(0.0),
        height,
    )
}
