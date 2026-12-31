//! What an object looks like, as a list of things that every program can draw in the same way.

use std::ops::Range;

use crate::fonts::{FontId, Fonts};
use crate::geometry::{Matrix, Path, Point, Rect, Segment, Size};
use crate::ink::{self, HandLine};
use crate::object::{
    Color, Content, Highlight, ImageRef, Object, Placement, Shape, ShapeKind, Signature, Stroke,
    TextBox,
};
use crate::outline;
use crate::text::{LayoutLine, PlacedGlyph, TextLayout, is_line_end};

/// One thing to draw. They are painted in order, each over the one before. Everything is on the
/// page, in points, with y going down.
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// By the nonzero rule: see [`Path`].
    Fill { path: Path, paint: Paint },
    /// Only for what every program outlines in the same way: the sides of a rectangle, a straight
    /// line, and lines drawn by hand that do not turn tightly for their width. The outline of an
    /// ellipse, an arrow and the other lines drawn by hand are a `Fill`, computed here.
    ///
    /// All the lines of the path are painted at once: where they cross, a transparent paint does
    /// not become darker. A miter join is at most 10 times as long as the line is wide, the usual
    /// limit of a PDF.
    Stroke {
        path: Path,
        paint: Paint,
        width: f64,
        cap: Cap,
        join: Join,
    },
    /// One line of text. A point `p` of [`Fonts::outline`] goes to
    /// `to_page.apply(glyph.at + p * size)`: see [`glyph_to_page`].
    Glyphs {
        font: FontId,
        size: f64,
        glyphs: Vec<PlacedGlyph>,
        /// What the line says, and the glyphs say which part of it they stand for. A character
        /// that cannot be written is still in it, without a glyph. Where a paragraph ends there is
        /// a space.
        text: String,
        to_page: Matrix,
        paint: Paint,
    },
    /// The whole image in the square from (0, 0), its top left corner, to (1, 1). The corners are
    /// those of the upright picture, as a person sees it: see [`ImageRef`].
    Image {
        image: ImageRef,
        to_page: Matrix,
        opacity: f32,
    },
    /// Things drawn together, as if alone and opaque, and then put on the page all at once with
    /// this opacity: what is under one of them does not show through it. In a PDF, a transparency
    /// group. Only objects that need it have one, and there are none inside another.
    Group { draws: Vec<Draw>, opacity: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub color: Color,
    pub opacity: f32,
    pub blend: Blend,
}

/// How a color meets what is already there. The names are those of PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    Normal,
    /// Never lighter than what is below, so black stays black.
    Multiply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cap {
    Butt,
    Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Join {
    Miter,
    Round,
}

/// From the shape of a glyph, as [`Fonts::outline`] gives it, to the page.
pub fn glyph_to_page(to_page: Matrix, size: f64, glyph: &PlacedGlyph) -> Matrix {
    to_page.after(size, size, glyph.at)
}

pub(crate) fn plain(color: Color) -> Paint {
    Paint {
        color,
        opacity: 1.0,
        blend: Blend::Normal,
    }
}

/// What the object looks like. Nothing for one that [`Object::validate`] refuses.
pub fn draw(object: &Object, fonts: &Fonts) -> Vec<Draw> {
    if object.validate().is_err() || object.opacity == 0.0 {
        return Vec::new();
    }
    let draws = match &object.content {
        Content::Text(text) => {
            let layout = fonts.layout(text, object.placement.size.width);
            write(text, &layout, &object.placement, fonts)
        }
        Content::Image(image) | Content::Signature(Signature::Image(image)) => {
            vec![fill_with_image(&object.placement, *image)]
        }
        _ => marks(object),
    };
    make_transparent(draws, object.opacity)
}

/// An image as large as its box.
pub(crate) fn fill_with_image(place: &Placement, image: ImageRef) -> Draw {
    let Size { width, height } = place.size;
    Draw::Image {
        image,
        to_page: place.to_page().after(width, height, Point::default()),
        opacity: 1.0,
    }
}

/// Like [`draw()`], for a text whose layout is already known: that of its content in the width of its
/// box. Moving or turning a text does not change it.
pub fn draw_laid_out(object: &Object, layout: &TextLayout, fonts: &Fonts) -> Vec<Draw> {
    match &object.content {
        Content::Text(text) if object.validate().is_ok() => {
            draw_text(text, layout, &object.placement, object.opacity, fonts)
        }
        _ => draw(object, fonts),
    }
}

/// A text already laid out, as [`draw()`] draws its object.
pub(crate) fn draw_text(
    text: &TextBox,
    layout: &TextLayout,
    placement: &Placement,
    opacity: f32,
    fonts: &Fonts,
) -> Vec<Draw> {
    if opacity == 0.0 {
        return Vec::new();
    }
    make_transparent(write(text, layout, placement, fonts), opacity)
}

/// One of its lines alone.
pub(crate) fn draw_line(
    text: &TextBox,
    line: &LayoutLine,
    placement: &Placement,
    opacity: f32,
    fonts: &Fonts,
) -> Vec<Draw> {
    if opacity == 0.0 || line.glyphs.is_empty() {
        return Vec::new();
    }
    make_transparent(vec![write_line(text, line, placement, fonts)], opacity)
}

pub(crate) fn make_transparent(mut draws: Vec<Draw>, object_opacity: f32) -> Vec<Draw> {
    if object_opacity < 1.0 {
        // The accents of a text can touch their letters.
        let overlaps = draws.len() > 1 || matches!(draws.first(), Some(Draw::Glyphs { .. }));
        if overlaps {
            return vec![Draw::Group {
                draws,
                opacity: object_opacity,
            }];
        }
        for draw in &mut draws {
            match draw {
                Draw::Fill { paint, .. }
                | Draw::Stroke { paint, .. }
                | Draw::Glyphs { paint, .. } => paint.opacity = object_opacity,
                Draw::Image { opacity, .. } | Draw::Group { opacity, .. } => {
                    *opacity = object_opacity;
                }
            }
        }
    }
    draws
}

/// The lines and filled shapes of an object that has any, opaque.
pub(crate) fn marks(object: &Object) -> Vec<Draw> {
    let placement = &object.placement;
    match &object.content {
        Content::Highlight(highlight) => vec![color_over(highlight, placement)],
        Content::Shape(shape) => shape_marks(shape, placement),
        Content::Ink(ink) => pen(&ink.strokes, ink.color, ink.width, placement),
        Content::Signature(Signature::Drawn(drawn)) => pen(
            &drawn.strokes,
            drawn.color,
            drawn.pen(placement.size),
            placement,
        ),
        Content::Text(_) | Content::Image(_) | Content::Signature(Signature::Image(_)) => {
            Vec::new()
        }
    }
}

fn write(text: &TextBox, layout: &TextLayout, placement: &Placement, fonts: &Fonts) -> Vec<Draw> {
    let lines = layout.lines.iter().filter(|line| !line.glyphs.is_empty());
    lines
        .map(|line| write_line(text, line, placement, fonts))
        .collect()
}

fn write_line(text: &TextBox, line: &LayoutLine, placement: &Placement, fonts: &Fonts) -> Draw {
    let mut glyphs = line.glyphs.clone();
    let start = line.text.start;
    for glyph in &mut glyphs {
        let Range { start: from, end } = glyph.text;
        glyph.text = from - start..end - start;
    }
    let mut says = text.text[line.text.clone()].replace('\t', " ");
    // Between the last word of a paragraph and the first of the next there is no space:
    // without this one, which nobody sees, some readers copy them as one word. Not after a
    // long word that goes on below.
    let ends_here = text.text[line.text.end..]
        .chars()
        .next()
        .is_none_or(is_line_end);
    if let Some(last) = glyphs.last().filter(|_| ends_here && !says.ends_with(' ')) {
        let after = last.at.x + fonts.advance(text.font_id(), last.glyph) * text.size;
        glyphs.push(PlacedGlyph {
            glyph: fonts.space(text.font_id()),
            at: Point::new(after, line.baseline),
            text: says.len()..says.len() + 1,
        });
        says.push(' ');
    }
    Draw::Glyphs {
        font: text.font_id(),
        size: text.size,
        glyphs,
        text: says,
        to_page: placement.to_page(),
        paint: plain(text.color),
    }
}

fn color_over(highlight: &Highlight, placement: &Placement) -> Draw {
    let to_page = placement.to_page();
    // One path for all, so that where two of them meet the color is not darker.
    let mut path = Path::default();
    for quad in &highlight.quads {
        let on_page = quad
            .in_order()
            .0
            .map(|p| to_page.apply(whole(placement, p)));
        path.add_polygon(on_page);
    }
    Draw::Fill {
        path,
        paint: Paint {
            blend: Blend::Multiply,
            ..plain(highlight.color)
        },
    }
}

/// From a part of the box, between 0 and 1, to a point of it.
fn whole(placement: &Placement, part: Point) -> Point {
    Point::new(
        part.x * placement.size.width,
        part.y * placement.size.height,
    )
}

fn shape_marks(shape: &Shape, placement: &Placement) -> Vec<Draw> {
    let to_page = placement.to_page();
    let size = placement.size;
    let middle = size.height / 2.0;
    let path = match shape.kind {
        ShapeKind::Rectangle => Path::polygon(placement.corners().0),
        ShapeKind::Ellipse => {
            let whole = Rect::new(0.0, 0.0, size.width, size.height);
            let fill = shape.fill.map(|color| Draw::Fill {
                path: Path::ellipse(whole).transformed(to_page),
                paint: plain(color),
            });
            let stroke = shape.stroke.map(|stroke| Draw::Fill {
                path: outline::ellipse(size, stroke.width).transformed(to_page),
                paint: plain(stroke.color),
            });
            return fill.into_iter().chain(stroke).collect();
        }
        ShapeKind::Line => Path {
            segments: vec![
                Segment::Move(to_page.apply(Point::new(0.0, middle))),
                Segment::Line(to_page.apply(Point::new(size.width, middle))),
            ],
        },
        ShapeKind::Arrow => {
            let stroke = shape.stroke.map(|stroke| {
                let outline = arrow(size.width, stroke.width);
                Draw::Fill {
                    path: Path::polygon(
                        outline.map(|p| to_page.apply(p + Point::new(0.0, middle))),
                    ),
                    paint: plain(stroke.color),
                }
            });
            return stroke.into_iter().collect();
        }
    };
    let fill = shape.fill.map(|color| Draw::Fill {
        path: path.clone(),
        paint: plain(color),
    });
    let stroke = shape.stroke.map(|stroke| Draw::Stroke {
        path,
        paint: plain(stroke.color),
        width: stroke.width,
        cap: Cap::Butt,
        join: Join::Miter,
    });
    fill.into_iter().chain(stroke).collect()
}

/// How far from its middle an arrow of this width reaches.
pub(crate) fn arrow_half_width(line: f64) -> f64 {
    2.0 + 1.5 * line
}

/// Around an arrow from (0, 0) to (length, 0). In one piece, so that it can be transparent.
fn arrow(length: f64, line: f64) -> [Point; 7] {
    let half = arrow_half_width(line);
    let head = 2.4 * half;
    // A short arrow is a small one.
    let scale = (length / head).min(1.0);
    let (half, head) = (half * scale, head * scale);
    let tail = (line / 2.0).min(half / 2.0);
    let neck = length - head;
    [
        Point::new(0.0, -tail),
        Point::new(neck, -tail),
        Point::new(neck, -half),
        Point::new(length, 0.0),
        Point::new(neck, half),
        Point::new(neck, tail),
        Point::new(0.0, tail),
    ]
}

impl HandLine {
    /// Some of its curves that are settled, by their number, opaque and with round ends: parts that meet
    /// leave no trace of where. They are painted as they will be in the whole line.
    pub fn draw_settled(&self, curves: Range<usize>, stroke: Stroke) -> Vec<Draw> {
        let end = curves.end.min(self.settled_curves());
        let first = curves.start.saturating_sub(1).min(end);
        let points = &self.settled()[first..(end + 2).min(self.settled().len())];
        draw_part(points, curves.start - first..end - first, stroke)
    }

    /// All from this curve to the end of the line. A line of a single point is a dot.
    pub fn draw_rest(&self, from: usize, stroke: Stroke) -> Vec<Draw> {
        let first = from.saturating_sub(1);
        let mut points = self.settled()[first..].to_vec();
        points.extend(self.rest());
        let last = points.len().saturating_sub(1);
        draw_part(&points, from - first..last, stroke)
    }
}

/// The curves with these numbers between some points: each depends also on the points beside it.
fn draw_part(points: &[Point], curves: Range<usize>, stroke: Stroke) -> Vec<Draw> {
    let mut lines = Path::default();
    let mut dots = Path::default();
    if let [dot] = points {
        dots = around_dot(*dot, stroke.width);
    } else if curves.start < curves.end {
        let these = ink::curves(points).skip(curves.start);
        lines.segments.push(Segment::Move(points[curves.start]));
        lines.segments.extend(these.take(curves.len()));
    }
    pen_marks(lines, dots, stroke.color, stroke.width)
}

/// Not every program paints a line without length.
fn around_dot(dot: Point, width: f64) -> Path {
    Path::ellipse(Rect::new(dot.x, dot.y, dot.x, dot.y).grown(width / 2.0))
}

/// The lines drawn by hand of an object, as paths of the page.
pub(crate) fn hand_strokes<'a>(
    strokes: &'a [Vec<Point>],
    placement: &'a Placement,
) -> impl Iterator<Item = Vec<Point>> + 'a {
    let to_page = placement.to_page();
    strokes.iter().map(move |stroke| {
        let on_page = stroke.iter().map(|&p| to_page.apply(whole(placement, p)));
        let mut points: Vec<Point> = on_page.collect();
        points.dedup();
        points
    })
}

fn pen(strokes: &[Vec<Point>], color: Color, width: f64, placement: &Placement) -> Vec<Draw> {
    let mut lines = Path::default();
    let mut dots = Path::default();
    for points in hand_strokes(strokes, placement) {
        match points[..] {
            [] => {}
            [dot] => dots.segments.extend(around_dot(dot, width).segments),
            [first, ..] => {
                lines.segments.push(Segment::Move(first));
                lines.segments.extend(ink::curves(&points));
            }
        }
    }
    pen_marks(lines, dots, color, width)
}

fn pen_marks(lines: Path, dots: Path, color: Color, width: f64) -> Vec<Draw> {
    if let Some(mut painted) = outline::pen(&lines, width) {
        painted.segments.extend(dots.segments);
        return vec![Draw::Fill {
            path: painted,
            paint: plain(color),
        }];
    }
    let mut draws = Vec::new();
    if !lines.is_empty() {
        draws.push(Draw::Stroke {
            path: lines,
            paint: plain(color),
            width,
            cap: Cap::Round,
            join: Join::Round,
        });
    }
    if !dots.is_empty() {
        draws.push(Draw::Fill {
            path: dots,
            paint: plain(color),
        });
    }
    draws
}

/// A box of the page with everything that these draw inside. It can be a little larger than needed.
pub fn drawn_bounds(draws: &[Draw], fonts: &Fonts) -> Option<Rect> {
    draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Fill { path, .. } => path.bounds(),
            Draw::Stroke {
                path, width, join, ..
            } => {
                // The corners of our shapes are square: the longest join is that of a square.
                let reach = match join {
                    Join::Miter => std::f64::consts::FRAC_1_SQRT_2 * width,
                    Join::Round => width / 2.0,
                };
                Some(path.bounds()?.grown(reach))
            }
            Draw::Glyphs {
                font,
                size,
                glyphs,
                to_page,
                ..
            } => glyphs
                .iter()
                .filter_map(|glyph| {
                    let shape = fonts.outline(*font, glyph.glyph).bounds()?;
                    let to_page = glyph_to_page(*to_page, *size, glyph);
                    Path::polygon(crate::Quad::from(shape).0)
                        .transformed(to_page)
                        .bounds()
                })
                .reduce(Rect::and),
            Draw::Image { to_page, .. } => {
                let whole = crate::Quad::from(Rect::new(0.0, 0.0, 1.0, 1.0));
                Rect::around(whole.0.map(|p| to_page.apply(p)))
            }
            Draw::Group { draws, .. } => drawn_bounds(draws, fonts),
        })
        .reduce(Rect::and)
}
