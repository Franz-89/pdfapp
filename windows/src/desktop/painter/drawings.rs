//! What is added to a page, in the shapes of Direct2D. They are in points of the page, do not
//! depend on the graphics card, and are made once for each look.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use pdfapp_desk::editor::{Look, fonts};
use pdfapp_page::{
    Cap, Draw, ImageRef, Join, Matrix, Paint, Path, Rect, Segment, drawn_bounds, glyph_to_page,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING, ID2D1SimplifiedGeometrySink,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_MITER_OR_BEVEL, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, ID2D1Factory, ID2D1PathGeometry, ID2D1StrokeStyle,
};
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

use crate::ui::recent::Recent;

pub enum Part {
    Fill {
        shape: ID2D1PathGeometry,
        paint: Paint,
        bounds: Rect,
    },
    Stroke {
        shape: ID2D1PathGeometry,
        paint: Paint,
        width: f32,
        style: ID2D1StrokeStyle,
    },
    Image {
        image: ImageRef,
        to_page: Matrix,
        opacity: f32,
    },
    /// Drawn together, and then as one thing with this opacity.
    Group { parts: Vec<Later>, opacity: f32 },
}

/// A part of a group, whose shape is made when it is drawn. A line that is seen through is one group, and
/// a new one at every movement: only its end is drawn then, and all the rest would be made for nothing.
pub struct Later {
    /// All that it paints is inside.
    pub bounds: Rect,
    look: Arc<Look>,
    /// Where it is in the look: in which of its groups, and inside that.
    at: Vec<usize>,
    made: OnceCell<Part>,
}

impl Later {
    pub fn part(&self, factory: &ID2D1Factory) -> Result<&Part> {
        if self.made.get().is_none() {
            let mut draws = &self.look.draws;
            let (last, groups) = self.at.split_last().expect("it is somewhere");
            for group in groups {
                let Draw::Group { draws: inside, .. } = &draws[*group] else {
                    unreachable!("only groups have something inside");
                };
                draws = inside;
            }
            let made = part(factory, &self.look, &draws[*last], &self.at)?;
            let _ = self.made.set(made);
        }
        Ok(self.made.get().expect("it was just made"))
    }
}

/// Those drawn lately, by the number of their look.
#[derive(Default)]
pub struct Drawings {
    made: Recent<u64, Rc<Vec<Part>>>,
}

impl Drawings {
    pub fn of(&mut self, factory: &ID2D1Factory, look: &Arc<Look>) -> Result<Rc<Vec<Part>>> {
        if let Some(parts) = self.made.get(&look.id) {
            return Ok(parts);
        }
        let draws = look.draws.iter().enumerate();
        let parts = draws.map(|(index, draw)| part(factory, look, draw, &[index]));
        let parts = Rc::new(parts.collect::<Result<Vec<Part>>>()?);
        self.made.put(look.id, parts.clone());
        Ok(parts)
    }

    /// It is in the window, also when it is not drawn this time.
    pub fn keep(&mut self, look: &Look) {
        self.made.get(&look.id);
    }

    /// At the end of a drawing.
    pub fn forget_old(&mut self) {
        self.made.turn();
    }
}

/// What is at this place of the look.
fn part(factory: &ID2D1Factory, look: &Arc<Look>, draw: &Draw, at: &[usize]) -> Result<Part> {
    Ok(match draw {
        Draw::Fill { path, paint } => Part::Fill {
            shape: shape(factory, [(path, Matrix::IDENTITY)])?,
            paint: *paint,
            bounds: bounds(path),
        },
        Draw::Stroke {
            path,
            paint,
            width,
            cap,
            join,
        } => Part::Stroke {
            shape: shape(factory, [(path, Matrix::IDENTITY)])?,
            paint: *paint,
            width: *width as f32,
            style: style(factory, *cap, *join)?,
        },
        // One shape for the whole line: where two letters touch, a transparent text is not darker,
        // as in a PDF.
        Draw::Glyphs {
            font,
            size,
            glyphs,
            to_page,
            paint,
            ..
        } => {
            let outlines = glyphs.iter().map(|glyph| {
                let to_page = glyph_to_page(*to_page, *size, glyph);
                (fonts().outline(*font, glyph.glyph), to_page)
            });
            Part::Fill {
                shape: shape(factory, outlines)?,
                paint: *paint,
                bounds: Rect::default(),
            }
        }
        Draw::Image {
            image,
            to_page,
            opacity,
        } => Part::Image {
            image: *image,
            to_page: *to_page,
            opacity: *opacity,
        },
        Draw::Group { draws, opacity } => Part::Group {
            parts: draws
                .iter()
                .enumerate()
                .filter_map(|(index, draw)| {
                    Some(Later {
                        // Without them nothing is painted.
                        bounds: drawn_bounds(std::slice::from_ref(draw), fonts())?,
                        look: look.clone(),
                        at: at.iter().copied().chain([index]).collect(),
                        made: OnceCell::new(),
                    })
                })
                .collect(),
            opacity: *opacity,
        },
    })
}

fn bounds(path: &Path) -> Rect {
    let points = path.segments.iter().flat_map(|segment| match *segment {
        Segment::Move(to) | Segment::Line(to) => vec![to],
        Segment::Curve(a, b, to) => vec![a, b, to],
        Segment::Close => Vec::new(),
    });
    Rect::around(points).unwrap_or_default()
}

fn style(factory: &ID2D1Factory, cap: Cap, join: Join) -> Result<ID2D1StrokeStyle> {
    let cap = match cap {
        Cap::Butt => D2D1_CAP_STYLE_FLAT,
        Cap::Round => D2D1_CAP_STYLE_ROUND,
    };
    let properties = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: cap,
        endCap: cap,
        dashCap: cap,
        lineJoin: match join {
            Join::Miter => D2D1_LINE_JOIN_MITER_OR_BEVEL,
            Join::Round => D2D1_LINE_JOIN_ROUND,
        },
        miterLimit: 10.0,
        ..Default::default()
    };
    // SAFETY: a call to Direct2D with a valid structure.
    unsafe { factory.CreateStrokeStyle(&properties, None) }
}

/// Some paths as one shape, each moved by its matrix. It covers what any of them goes around.
pub fn shape<'a>(
    factory: &ID2D1Factory,
    paths: impl IntoIterator<Item = (&'a Path, Matrix)>,
) -> Result<ID2D1PathGeometry> {
    // SAFETY: calls to Direct2D in the order it asks for.
    unsafe {
        let shape = factory.CreatePathGeometry()?;
        let sink = shape.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        for (path, matrix) in paths {
            add(&sink.cast()?, path, matrix);
        }
        sink.Close()?;
        Ok(shape)
    }
}

/// # Safety
/// The sink is open, and between two figures.
unsafe fn add(sink: &ID2D1SimplifiedGeometrySink, path: &Path, matrix: Matrix) {
    let at = |point| {
        let point = matrix.apply(point);
        Vector2 {
            X: point.x as f32,
            Y: point.y as f32,
        }
    };
    // Where the last figure started.
    let mut start = None;
    let mut is_open = false;
    // SAFETY: every figure that begins ends.
    unsafe {
        let end = |is_open: &mut bool, how: D2D1_FIGURE_END| {
            if std::mem::take(is_open) {
                sink.EndFigure(how);
            }
        };
        for segment in &path.segments {
            if let Segment::Move(to) = segment {
                end(&mut is_open, D2D1_FIGURE_END_OPEN);
                start = Some(at(*to));
                continue;
            }
            if let Segment::Close = segment {
                end(&mut is_open, D2D1_FIGURE_END_CLOSED);
                continue;
            }
            // After a figure is closed another goes on from where it started.
            if !is_open {
                let Some(start) = start else { continue };
                sink.BeginFigure(start, D2D1_FIGURE_BEGIN_FILLED);
                is_open = true;
            }
            match segment {
                Segment::Line(to) => sink.AddLines(&[at(*to)]),
                Segment::Curve(a, b, to) => sink.AddBeziers(&[D2D1_BEZIER_SEGMENT {
                    point1: at(*a),
                    point2: at(*b),
                    point3: at(*to),
                }]),
                Segment::Move(_) | Segment::Close => {}
            }
        }
        end(&mut is_open, D2D1_FIGURE_END_OPEN);
    }
}
