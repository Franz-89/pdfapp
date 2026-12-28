//! The drawings of the app: the symbols, and the sheets of the empty desk.

use std::collections::HashMap;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_LINE_JOIN_ROUND, D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory,
    ID2D1PathGeometry, ID2D1StrokeStyle,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::canvas::Canvas;
use super::{color, rounded};
use crate::ui::icons::{self, Step};
use crate::ui::palette::rgb;
use crate::ui::{Color, Icon, Point, Rect, rect};

/// They do not depend on the graphics card, so they are never lost.
pub struct Shapes {
    papers: Papers,
    icons: HashMap<Icon, ID2D1PathGeometry>,
    /// Lines with round ends.
    pen: ID2D1StrokeStyle,
}

impl Shapes {
    pub fn new(factory: &ID2D1Factory) -> Result<Shapes> {
        let round = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: a call to Direct2D with a valid structure.
        let pen = unsafe { factory.CreateStrokeStyle(&round, None)? };
        Ok(Shapes {
            papers: Papers::new(factory)?,
            icons: HashMap::new(),
            pen,
        })
    }

    fn icon(&mut self, factory: &ID2D1Factory, icon: Icon) -> Result<ID2D1PathGeometry> {
        if let Some(shape) = self.icons.get(&icon) {
            return Ok(shape.clone());
        }
        let shape = drawn(factory, &icon.steps())?;
        self.icons.insert(icon, shape.clone());
        Ok(shape)
    }
}

fn vector(at: Point) -> Vector2 {
    Vector2 { X: at.x, Y: at.y }
}

fn drawn(factory: &ID2D1Factory, steps: &[Step]) -> Result<ID2D1PathGeometry> {
    // SAFETY: calls to Direct2D in the order it asks for.
    unsafe {
        let shape = factory.CreatePathGeometry()?;
        let sink = shape.Open()?;
        let mut is_open = false;
        for step in steps {
            match *step {
                Step::Move(to) => {
                    if is_open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(vector(to), D2D1_FIGURE_BEGIN_FILLED);
                    is_open = true;
                }
                Step::Line(to) => sink.AddLine(vector(to)),
                Step::Curve(a, b, to) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: vector(a),
                    point2: vector(b),
                    point3: vector(to),
                }),
                Step::Arc {
                    radius,
                    is_large,
                    is_clockwise,
                    to,
                } => sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: vector(to),
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: if is_clockwise {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    },
                    arcSize: if is_large {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                }),
                Step::Close => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    is_open = false;
                }
            }
        }
        if is_open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(shape)
    }
}

impl Canvas<'_> {
    /// A symbol in the middle of a place, this large.
    pub(super) fn icon(&mut self, icon: Icon, place: Rect, side: f32, with: Color) -> Result<()> {
        let painter = &mut *self.painter;
        let shape = painter.shapes.icon(&painter.factory, icon)?;
        let unit = side / icons::SIDE;
        // On whole pixels, or its straight lines would be blurred.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let center = place.center();
        let corner = (snap(center.x - side / 2.0), snap(center.y - side / 2.0));
        // The lines of a small symbol are not thinner than those of the texts.
        let width = icons::STROKE.max(1.1 / unit);
        // SAFETY: calls to Direct2D while drawing; the transform is put back.
        unsafe {
            let place = Matrix3x2::scale(unit, unit) * Matrix3x2::translation(corner.0, corner.1);
            self.target.SetTransform(&place);
            self.brush.SetColor(&color(with));
            self.target
                .DrawGeometry(&shape, &self.brush, width, &self.painter.shapes.pen);
            self.target.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }

    /// Three sheets of paper, one over the other, each turned a little.
    pub(super) fn papers(&self, place: Rect, is_open: bool) {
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
            let turned = if is_open { (-17.0, 15.0) } else { (-9.0, 7.0) };
            for (angle, color) in [(turned.0, below[0]), (turned.1, below[1]), (0.0, paper)] {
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
        &self.painter.shapes.papers
    }
}

/// The sheet with its corner folded, in the units of `Canvas::papers`.
pub struct Papers {
    pub sheet: ID2D1PathGeometry,
    pub fold: ID2D1PathGeometry,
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
