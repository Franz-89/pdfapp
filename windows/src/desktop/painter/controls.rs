//! How each kind of element looks.

use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED;
use windows::core::Result;

use super::canvas::{Canvas, RADIUS};
use super::{color, edges, inside_field, rounded};
use crate::ui::layout::metrics::{
    FIELD_PADDING, MARK, MARK_GAP, PROGRESS_HEIGHT, ROW_ICON_GAP, ROW_PADDING, THUMB,
};
use crate::ui::layout::{beside_text, side_padding};
use crate::ui::palette::{Fill, rgb};
use crate::ui::view::slider_track;
use crate::ui::{
    Align, Button, ButtonKind, Color, Content, Element, Icon, Item, Look, Rect, Slider, TextStyle,
    Tone, rect,
};

pub(super) fn state(colors: Fill, look: Look) -> Color {
    if look.pressed {
        colors.pressed
    } else if look.hovered {
        colors.hovered
    } else {
        colors.normal
    }
}

impl Canvas<'_> {
    pub(super) fn element(
        &mut self,
        element: &Element,
        item: &Item,
        place: Rect,
        look: Look,
    ) -> Result<()> {
        let palette = *self.palette;
        let is_enabled = element.is_enabled();
        let name = element.name();
        let ink = |normal| if is_enabled { normal } else { palette.disabled };
        match element.content() {
            Content::Text {
                style,
                tone,
                align,
                is_one_line,
                ..
            } => {
                let tone = match tone {
                    Tone::Normal => palette.text,
                    Tone::Secondary => palette.secondary,
                    Tone::Problem => palette.problem,
                    Tone::OnPaper => rgb(0x1B1B1B),
                };
                if *is_one_line {
                    // Snapping can take a part of a pixel away: a text that fits stays whole.
                    let place = rect(place.x, place.y, place.width + 1.0, place.height);
                    self.line(element.written(), *style, place, *align, ink(tone))?;
                } else {
                    self.text(element.written(), *style, place, *align, ink(tone))?;
                }
            }
            Content::Button(button) if button.kind == ButtonKind::Badge => {
                if self.scene.view.is_badge_seen(item) {
                    self.badge(button, place, look)?;
                }
            }
            Content::Button(button) if button.kind == ButtonKind::Cut => {
                let is_made = button.is_on == Some(true);
                if is_made || !element.is_live() || self.scene.view.is_cut_seen(item) {
                    self.cut(is_made, place, look)?;
                }
            }
            Content::Swatch { color, selected } => self.swatch(*color, *selected, place, look),
            Content::Board(_) => self.board(place)?,
            Content::Pad { marks } => {
                self.paper(place);
                match marks {
                    Some(marks) => self.marks_on_sheet(marks, place)?,
                    None => {
                        self.line(name, TextStyle::Body, place, Align::Center, rgb(0x5D5D5D))?
                    }
                }
                // Where one writes.
                let y = place.y + place.height * 0.78;
                let base = rect(place.x + 24.0, y, place.width - 48.0, 1.0);
                self.fill(base.snapped(self.scale), 0.0, rgb(0xC4C4C4));
            }
            Content::Slider(slider) => self.slider(slider, item.rect, look, is_enabled),
            Content::Button(button) => {
                self.button(button, element.written(), place, look, is_enabled)?;
            }
            Content::CheckBox { checked } => {
                let mark = self.mark_place(place);
                let sign = self.mark(mark, RADIUS, *checked, look, is_enabled);
                if *checked {
                    self.icon(Icon::Check, mark, 15.0, sign)?;
                }
                self.beside_mark(name, place, ink(palette.text))?;
            }
            Content::Radio { selected } => {
                let mark = self.mark_place(place);
                let sign = self.mark(mark, MARK / 2.0, *selected, look, is_enabled);
                if *selected {
                    let radius = if look.pressed { 4.0 } else { 5.0 };
                    self.fill(mark.inset(MARK / 2.0 - radius), radius, sign);
                }
                self.beside_mark(name, place, ink(palette.text))?;
            }
            Content::Row {
                detail,
                selected,
                icon,
            } => {
                let is_chosen = *selected == Some(true);
                let row = (detail.as_deref(), *icon, is_chosen);
                self.row(name, row, place, look, is_enabled)?;
            }
            Content::Progress { done } => self.progress(*done, place),
            Content::Edit {
                icon, text, hint, ..
            } => {
                self.field(place, look, is_enabled);
                if let Some(icon) = icon {
                    let side = self.metrics().small_icon();
                    let left = rect(place.x + FIELD_PADDING, place.y, side, place.height);
                    self.icon(*icon, left, side, ink(palette.secondary))?;
                }
                if item.is_covered {
                    let (words, color) = if text.is_empty() {
                        (hint, palette.secondary)
                    } else {
                        (text, palette.text)
                    };
                    let inside = inside_field(place, icon.is_some(), &self.metrics());
                    self.line(words, TextStyle::Body, inside, Align::Start, ink(color))?;
                }
            }
            Content::Password { text, .. } => {
                self.field(place, look, is_enabled);
                if item.is_covered {
                    let dots = "●".repeat(text.reveal().chars().count().min(64));
                    let inside = inside_field(place, false, &self.metrics());
                    self.line(
                        &dots,
                        TextStyle::Body,
                        inside,
                        Align::Start,
                        ink(palette.text),
                    )?;
                }
            }
            Content::Combo { choices, selected } if item.is_covered => {
                self.field(place, look, is_enabled);
                let chosen = selected.and_then(|index| choices.get(index));
                let inside = inside_field(place, false, &self.metrics());
                let chosen = chosen.map_or("", String::as_str);
                self.line(
                    chosen,
                    TextStyle::Body,
                    inside,
                    Align::Start,
                    ink(palette.text),
                )?;
            }
            Content::Cell(cell) => self.cell(element, cell, item.rect, look)?,
            Content::Page(page) => self.page_cell(element, page, item.rect, look)?,
            // Windows draws all of a drop-down list. The others only contain.
            Content::Combo { .. }
            | Content::List
            | Content::Choice
            | Content::Group
            | Content::Scroll
            | Content::Dialog
            | Content::Leaf
            | Content::Object { .. }
            | Content::Grid(_) => {}
        }
        // Something in a grid does it by itself, around what it shows.
        let is_cell = element.as_sheet().is_some();
        // The signs around what is selected on a board say it better.
        let is_said = element
            .as_board()
            .is_some_and(|board| board.current.is_some());
        if look.focused && !element.is_native() && !is_cell && !is_said {
            let around = match element.content() {
                // They touch the edges of the panel, and those above and below.
                Content::Row { .. } | Content::Scroll | Content::Board(_) => place.inset(1.0),
                Content::Swatch { .. } => place.inset(-1.0),
                Content::Button(button) if button.kind == ButtonKind::Badge => place.inset(-2.0),
                _ => place.inset(-3.0),
            };
            self.outline(around, RADIUS + 2.0, 2.0, palette.focus);
        }
        Ok(())
    }

    fn button(
        &mut self,
        button: &Button,
        name: &str,
        place: Rect,
        look: Look,
        is_enabled: bool,
    ) -> Result<()> {
        let palette = *self.palette;
        let ink = match button.kind {
            ButtonKind::Primary => self.button_back(place, palette.accent, false, look, is_enabled),
            ButtonKind::Secondary => {
                self.button_back(place, palette.control, true, look, is_enabled)
            }
            ButtonKind::Quiet | ButtonKind::Link | ButtonKind::Badge | ButtonKind::Cut => {
                let is_on = button.is_on == Some(true);
                let is_chosen = is_on && (button.toggles || button.has_menu);
                if is_chosen && is_enabled && !palette.is_high_contrast {
                    self.fill(place, RADIUS, state(palette.chosen, look));
                } else if is_enabled && palette.is_high_contrast {
                    if look.hovered || is_on {
                        self.outline(place, RADIUS, 1.0, palette.accent.normal);
                    }
                } else if is_enabled {
                    let opacity = match (look.pressed, look.hovered || is_on) {
                        (true, _) => 0.04,
                        (false, true) => 0.06,
                        (false, false) => 0.0,
                    };
                    self.tint(place, RADIUS, opacity);
                }
                match button.kind {
                    _ if !is_enabled => palette.disabled,
                    ButtonKind::Link => palette.link,
                    _ => palette.text,
                }
            }
        };
        if !button.is_named {
            return match button.icon {
                Some(icon) => {
                    let side = (place.height * 0.5).min(18.0 * self.metrics().text_scale);
                    self.icon(icon, place, side, ink)
                }
                None => Ok(()),
            };
        }
        let metrics = self.metrics();
        let (padding, small, arrow) = (side_padding(button), metrics.small_icon(), metrics.arrow());
        let (before, after) = beside_text(button, &metrics);
        if let Some(icon) = button.icon {
            let at = rect(place.x + padding, place.y, small, place.height);
            self.icon(icon, at, small, ink)?;
        }
        if let Some(sample) = button.sample {
            let y = place.center().y - small / 2.0;
            let at = rect(place.x + padding, y, small, small).snapped(self.scale);
            self.fill(at, 3.0, sample);
            self.outline(at, 3.0, 1.0, palette.strong_edge);
        }
        if button.has_menu {
            let at = rect(
                place.right() - padding - arrow,
                place.y,
                arrow,
                place.height,
            );
            self.icon(Icon::Down, at, arrow, ink)?;
        }
        let words = rect(
            // Snapping can take a part of a pixel away, which must not cut a text that fits.
            place.x + before - 0.5,
            place.y,
            (place.width - before - after + 1.0).max(0.0),
            place.height,
        );
        let has_sign = button.icon.is_some() || button.sample.is_some();
        let align = if has_sign || button.has_menu {
            Align::Start
        } else {
            Align::Center
        };
        self.line(name, TextStyle::Body, words, align, ink)
    }

    /// It is seen on any page: with its own background and edge.
    fn badge(&mut self, button: &Button, place: Rect, look: Look) -> Result<()> {
        let palette = *self.palette;
        let radius = place.width / 2.0;
        self.shadow(place, 1.0);
        let is_used = look.hovered || look.pressed;
        let colors = if is_used {
            palette.accent
        } else {
            palette.control
        };
        self.fill(place, radius, state(colors, look));
        self.outline(place, radius, 1.0, palette.strong_edge);
        match button.icon {
            Some(icon) => self.icon(icon, place, 13.0, colors.text),
            None => Ok(()),
        }
    }

    /// Returns the colour of the text.
    fn button_back(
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

    fn row(
        &mut self,
        name: &str,
        (detail, icon, is_chosen): (Option<&str>, Option<Icon>, bool),
        place: Rect,
        look: Look,
        is_enabled: bool,
    ) -> Result<()> {
        let palette = *self.palette;
        let colors = if is_chosen {
            palette.chosen
        } else {
            palette.row
        };
        let around = place.inset(1.0);
        if is_chosen || (is_enabled && (look.hovered || look.pressed)) {
            self.fill(around, RADIUS, state(colors, look));
            if palette.is_high_contrast && !is_chosen {
                self.outline(around, RADIUS, 2.0, palette.accent.normal);
            }
        }
        if is_chosen && !palette.is_high_contrast {
            // The colour of the row alone is too faint for some eyes.
            let bar = rect(around.x, around.center().y - 8.0, 3.0, 16.0);
            self.fill(bar, 1.5, palette.link);
        }
        let ink = if is_enabled {
            colors.text
        } else {
            palette.disabled
        };
        let mut before = ROW_PADDING;
        if let Some(icon) = icon {
            let side = self.metrics().icon();
            let at = rect(place.x + ROW_PADDING, place.y, side, place.height);
            let color = match is_enabled {
                true if !palette.is_high_contrast => palette.link,
                _ => ink,
            };
            self.icon(icon, at, side, color)?;
            before += side + ROW_ICON_GAP;
        }
        let inner = rect(
            place.x + before,
            place.y,
            (place.width - before - ROW_PADDING).max(0.0),
            place.height,
        );
        let Some(detail) = detail else {
            return self.line(name, TextStyle::Body, inner, Align::Start, ink);
        };
        let metrics = self.metrics();
        let (body, caption) = (
            metrics.line(TextStyle::Body),
            metrics.line(TextStyle::Caption),
        );
        let top = place.y + (place.height - body - caption) / 2.0;
        let first = rect(inner.x, top, inner.width, body);
        let second = rect(inner.x, top + body, inner.width, caption);
        let quiet = if is_chosen || !is_enabled {
            ink
        } else {
            palette.secondary
        };
        self.line(name, TextStyle::Body, first, Align::Start, ink)?;
        self.line(detail, TextStyle::Caption, second, Align::Start, quiet)
    }

    fn progress(&mut self, done: Option<f32>, place: Rect) {
        let palette = *self.palette;
        let phase = self.scene.phase;
        let track = rect(place.x, place.y, place.width, PROGRESS_HEIGHT);
        let radius = PROGRESS_HEIGHT / 2.0;
        if palette.is_high_contrast {
            self.outline(track, radius, 1.0, palette.track);
        } else {
            self.fill(track, radius, palette.track);
        }
        let (from, to) = match done {
            Some(done) => (0.0, done),
            // From before the beginning to past the end.
            None => ((phase * 1.4 - 0.4).max(0.0), (phase * 1.4).min(1.0)),
        };
        if to > from {
            let bar = rect(
                track.x + track.width * from,
                track.y,
                (track.width * (to - from)).max(PROGRESS_HEIGHT),
                PROGRESS_HEIGHT,
            );
            self.fill(bar, radius, palette.gauge);
        }
    }

    fn slider(&mut self, slider: &Slider, place: Rect, look: Look, is_enabled: bool) {
        const TRACK: f32 = 4.0;
        let palette = *self.palette;
        let (start, length) = slider_track(place);
        let middle = place.center().y;
        let at = start + length * slider.share();
        let (done, gauge, ring) = if is_enabled {
            (
                state(palette.accent, look),
                palette.gauge,
                palette.strong_edge,
            )
        } else {
            (palette.disabled, palette.disabled, palette.disabled)
        };
        let part = |from: f32, to: f32| rect(from, middle - TRACK / 2.0, to - from, TRACK);
        if palette.is_high_contrast {
            // The colours of a theme can be too near for one to be seen on the other: what is left
            // is a thin line.
            let rest = rect(at, middle - 0.5, start + length - at, 1.0);
            self.fill(rest, 0.0, palette.track);
        } else {
            self.fill(part(start, start + length), TRACK / 2.0, palette.track);
        }
        self.fill(part(start, at), TRACK / 2.0, gauge);
        let thumb = |side: f32| rect(at - side / 2.0, middle - side / 2.0, side, side);
        self.fill(thumb(THUMB), THUMB / 2.0, palette.control.normal);
        self.outline(thumb(THUMB), THUMB / 2.0, 1.0, ring);
        let inside = match (look.pressed, look.hovered) {
            (true, _) => 9.0,
            (false, true) => 14.0,
            (false, false) => 12.0,
        };
        self.fill(thumb(inside), inside / 2.0, done);
    }

    /// White in every theme, as a page.
    pub(super) fn paper(&mut self, place: Rect) {
        self.fill(place, RADIUS, rgb(0xFFFFFF));
        self.outline(place, RADIUS, 1.0, self.palette.strong_edge);
    }

    /// A colour, and a ring around the one in use. None at all is a sheet with a line across.
    fn swatch(&mut self, color: Option<Color>, is_chosen: bool, place: Rect, look: Look) {
        let palette = *self.palette;
        let around = place.inset(1.0);
        if is_chosen {
            let ring = if palette.is_high_contrast {
                palette.accent.normal
            } else {
                palette.link
            };
            self.outline(around, RADIUS + 2.0, 2.0, ring);
        } else if look.hovered || look.pressed {
            self.outline(around, RADIUS + 2.0, 1.0, palette.strong_edge);
        }
        let inside = place.inset(5.0).snapped(self.scale);
        self.fill(inside, RADIUS - 1.0, color.unwrap_or(rgb(0xFFFFFF)));
        self.outline(inside, RADIUS - 1.0, 1.0, palette.strong_edge);
        if color.is_none() {
            let line = inside.inset(2.0);
            self.stroke_between(
                (line.x, line.bottom()),
                (line.right(), line.y),
                rgb(0xD62B2B),
            );
        }
    }

    /// Beside the first line of the text.
    fn mark_place(&self, place: Rect) -> Rect {
        let top = place.y + (self.metrics().control() - MARK) / 2.0;
        rect(place.x, top, MARK, MARK).snapped(self.scale)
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
        let metrics = self.metrics();
        let above = (metrics.control() - metrics.line(TextStyle::Body)) / 2.0;
        let text = rect(
            place.x + before,
            place.y + above,
            place.width - before,
            place.height - 2.0 * above,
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
}
