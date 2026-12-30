//! The lines of the text of a page, with a box for each character.

use std::ffi::c_int;

use pdfapp_core::{PageText, PdfError, Point, Quad, TextLine};
use pdfium_render::prelude::*;

use crate::sheet::refused;

/// Past these a document is not one that a person edits.
const MAX_CHARS: c_int = 200_000;

/// A gap this many times the height of a line is between two columns, when the row above or
/// below has one in the same place. The height of a box is some 1.2 em.
const COLUMN_GAP: f64 = 1.25;

/// The lines of a loaded page, whose size as displayed is `width` by `height` points.
pub(crate) fn lines(
    bindings: &dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    width: f64,
    height: f64,
) -> Result<PageText, PdfError> {
    // SAFETY: the page is loaded, and the text page is closed below.
    let text = unsafe { bindings.FPDFText_LoadPage(page) };
    if text.is_null() {
        return Err(refused("PDFium does not read the text"));
    }
    let display = Display {
        bindings,
        page,
        width,
        height,
    };
    let mut lines = Vec::new();
    let mut line = Line::default();
    let complete;
    // SAFETY: the text page is open and the indexes are within it.
    unsafe {
        let count = bindings.FPDFText_CountChars(text);
        complete = count <= MAX_CHARS;
        for index in 0..count.min(MAX_CHARS) {
            let code = bindings.FPDFText_GetUnicode(text, index);
            match code {
                0x0a | 0x0d => line.end(&mut lines),
                // PDFium's mark for a hyphen at the end of a line: no line break follows it.
                0x02 => {
                    line.push('-', display.char_quad(text, index));
                    line.end(&mut lines);
                }
                _ => {
                    let c = char::from_u32(code)
                        .filter(|c| !c.is_control() || *c == '\t')
                        .unwrap_or(char::REPLACEMENT_CHARACTER);
                    let quad = display.char_quad(text, index);
                    if line.turns(quad) {
                        line.end(&mut lines);
                    }
                    line.push(c, quad);
                }
            }
        }
        bindings.FPDFText_ClosePage(text);
    }
    line.end(&mut lines);
    Ok(PageText {
        lines: split_columns(lines),
        complete,
    })
}

/// From the coordinates of a page to those of the page as displayed.
struct Display<'a> {
    bindings: &'a dyn PdfiumLibraryBindings,
    page: FPDF_PAGE,
    width: f64,
    height: f64,
}

impl Display<'_> {
    fn point(&self, x: f64, y: f64) -> Point {
        // PDFium answers in whole pixels, so ask for a fine grid: a thousandth of a point, or
        // less fine for a page so large that its pixels would not fit in a number.
        let fine = (f64::from(c_int::MAX) / self.width.max(self.height)).min(1000.0);
        let (mut device_x, mut device_y) = (0, 0);
        // SAFETY: the page is loaded.
        unsafe {
            self.bindings.FPDF_PageToDevice(
                self.page,
                0,
                0,
                (self.width * fine).round() as c_int,
                (self.height * fine).round() as c_int,
                0,
                x,
                y,
                &mut device_x,
                &mut device_y,
            );
        }
        Point {
            x: f64::from(device_x) / fine,
            y: f64::from(device_y) / fine,
        }
    }

    /// The box of a character as displayed. `None` when it has none, like the spaces that
    /// PDFium adds between words, or lies outside what is shown of the page.
    ///
    /// # Safety
    /// The text page is open, belongs to this page, and `index` is within it.
    unsafe fn char_quad(&self, text: FPDF_TEXTPAGE, index: c_int) -> Option<Quad> {
        let mut bounds = FS_RECTF {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        let mut matrix = FS_MATRIX {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        };
        unsafe {
            if self
                .bindings
                .FPDFText_GetLooseCharBox(text, index, &mut bounds)
                == 0
            {
                return None;
            }
            self.bindings.FPDFText_GetMatrix(text, index, &mut matrix);
        }
        let (box_width, box_height) = (
            f64::from(bounds.right - bounds.left).abs(),
            f64::from(bounds.top - bounds.bottom).abs(),
        );
        if box_width <= 0.0 || box_height <= 0.0 {
            return None;
        }
        // Along the text and up from it, in page coordinates.
        let unit = |x: f32, y: f32| {
            let (x, y) = (f64::from(x), f64::from(y));
            let length = x.hypot(y);
            (length > 0.0).then(|| (x / length, y / length, length))
        };
        let along = unit(matrix.a, matrix.b).unwrap_or((1.0, 0.0, 1.0));
        let up = unit(matrix.c, matrix.d).unwrap_or((-along.1, along.0, 1.0));
        let square = |v: f64| v.abs() < 0.001 || v.abs() > 0.999;
        let upright =
            square(along.0) && square(up.0) && (along.0 * up.0 + along.1 * up.1).abs() < 0.001;
        let corners = if upright {
            let (cx, cy) = (
                f64::from(bounds.left + bounds.right) / 2.0,
                f64::from(bounds.top + bounds.bottom) / 2.0,
            );
            let (half_long, half_high) = if along.0.abs() > 0.5 {
                (box_width / 2.0, box_height / 2.0)
            } else {
                (box_height / 2.0, box_width / 2.0)
            };
            [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(a, u)| {
                (
                    cx + along.0 * half_long * a + up.0 * half_high * u,
                    cy + along.1 * half_long * a + up.1 * half_high * u,
                )
            })
        } else {
            // The box of PDFium is upright around the turned character: its height comes from
            // the font, and then its length from the box.
            let (mut x, mut y) = (0.0, 0.0);
            let (mut ascent, mut descent) = (0.0, 0.0);
            unsafe {
                self.bindings
                    .FPDFText_GetCharOrigin(text, index, &mut x, &mut y);
                let size = self.bindings.FPDFText_GetFontSize(text, index) as f32;
                let object = self.bindings.FPDFText_GetTextObject(text, index);
                if !object.is_null() {
                    let font = self.bindings.FPDFTextObj_GetFont(object);
                    self.bindings.FPDFFont_GetAscent(font, size, &mut ascent);
                    self.bindings.FPDFFont_GetDescent(font, size, &mut descent);
                }
                if ascent <= descent {
                    (ascent, descent) = (size * 0.8, size * -0.2);
                }
            }
            let (ascent, descent) = (f64::from(ascent) * up.2, f64::from(descent) * up.2);
            let high = ascent - descent;
            let long = if along.0.abs() >= along.1.abs() {
                (box_width - high * along.1.abs()) / along.0.abs()
            } else {
                (box_height - high * along.0.abs()) / along.1.abs()
            }
            .max(0.0);
            [
                (0.0, ascent),
                (long, ascent),
                (long, descent),
                (0.0, descent),
            ]
            .map(|(a, u)| (x + along.0 * a + up.0 * u, y + along.1 * a + up.1 * u))
        };
        let quad = corners.map(|(x, y)| self.point(x, y));
        let middle = |of: fn(&Point) -> f64| quad.iter().map(of).sum::<f64>() / 4.0;
        let (x, y) = (middle(|p| p.x), middle(|p| p.y));
        (x >= 0.0 && x <= self.width && y >= 0.0 && y <= self.height).then_some(Quad(quad))
    }
}

/// The line being read.
#[derive(Default)]
struct Line {
    chars: Vec<(char, Option<Quad>)>,
    /// Which way the last character with a box goes.
    way: Option<(f64, f64)>,
}

impl Line {
    /// Whether a character goes another way than the line.
    fn turns(&self, quad: Option<Quad>) -> bool {
        match (self.way, quad.and_then(|quad| way(&quad))) {
            (Some(old), Some(new)) => old.0 * new.0 + old.1 * new.1 < 0.99,
            _ => false,
        }
    }

    fn push(&mut self, c: char, quad: Option<Quad>) {
        self.way = quad.and_then(|quad| way(&quad)).or(self.way);
        self.chars.push((c, quad));
    }

    /// Adds what was read as a line, without spaces at its ends, and starts again.
    fn end(&mut self, lines: &mut Vec<TextLine>) {
        let chars = std::mem::take(self).chars;
        let shows = |(c, quad): &(char, Option<Quad>)| !c.is_whitespace() && quad.is_some();
        let (Some(first), Some(last)) =
            (chars.iter().position(shows), chars.iter().rposition(shows))
        else {
            return;
        };
        let chars = &chars[first..=last];
        // What has no box takes the gap between its neighbours.
        let mut quads = Vec::with_capacity(chars.len());
        for (index, &(_, quad)) in chars.iter().enumerate() {
            let quad = quad.unwrap_or_else(|| {
                let Quad(before): Quad = quads[index - 1];
                let after = chars[index..].iter().find_map(|&(_, quad)| quad);
                gap(Quad(before), after.expect("the last character has a box"))
            });
            quads.push(quad);
        }
        let text: String = chars.iter().map(|&(c, _)| c).collect();
        lines.push(TextLine {
            quad: around(&quads),
            text,
            chars: quads,
        });
    }
}

/// The direction in which a box is read.
fn way(quad: &Quad) -> Option<(f64, f64)> {
    let [start, end, ..] = quad.0;
    let (x, y) = (end.x - start.x, end.y - start.y);
    let length = x.hypot(y);
    (length > 0.0).then(|| (x / length, y / length))
}

/// The smallest box, turned like the first of these, that holds them all.
fn around(quads: &[Quad]) -> Quad {
    let (x, y) = quads.iter().find_map(way).unwrap_or((1.0, 0.0));
    // Down is at a right angle clockwise, as y grows downwards.
    let (down_x, down_y) = (-y, x);
    let mut reach = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
    for point in quads.iter().flat_map(|quad| quad.0) {
        let (a, d) = (
            point.x * x + point.y * y,
            point.x * down_x + point.y * down_y,
        );
        reach = [
            reach[0].min(a),
            reach[1].max(a),
            reach[2].min(d),
            reach[3].max(d),
        ];
    }
    let [left, right, top, bottom] = reach;
    Quad(
        [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(a, d)| Point {
            x: a * x + d * down_x,
            y: a * y + d * down_y,
        }),
    )
}

/// The box of what fills the space between two characters, in a line that may go either way:
/// PDFium gives some text from right to left.
fn gap(before: Quad, after: Quad) -> Quad {
    let Some((x, y)) = way(&before) else {
        return Quad([before.0[1], before.0[1], before.0[2], before.0[2]]);
    };
    let along = |point: Point| point.x * x + point.y * y;
    let ([a0, a1, a2, a3], [b0, b1, b2, b3]) = (before.0, after.0);
    if along(b0) >= along(a1) {
        Quad([a1, b0, b3, a2])
    } else if along(b1) <= along(a0) {
        Quad([b1, a0, a3, b2])
    } else {
        // They overlap: nothing is left between them.
        Quad([a1, a1, a2, a2])
    }
}

/// Where a line is, measured along it and across it.
struct Reach {
    way: (f64, f64),
    /// The middle of the line, across.
    across: f64,
    high: f64,
    /// The wide gaps between its words, along.
    gaps: Vec<(f64, f64)>,
}

impl Reach {
    fn span(way: (f64, f64), quad: &Quad) -> (f64, f64) {
        quad.0
            .iter()
            .map(|point| point.x * way.0 + point.y * way.1)
            .fold((f64::MAX, f64::MIN), |(from, to), at| {
                (from.min(at), to.max(at))
            })
    }

    fn of(line: &TextLine) -> Option<Reach> {
        let way = way(&line.quad)?;
        let [top, _, _, bottom] = line.quad.0;
        let high = (bottom.x - top.x).hypot(bottom.y - top.y);
        let across = Reach::span((-way.1, way.0), &line.quad);
        let mut spans: Vec<(f64, f64)> = line
            .text
            .chars()
            .zip(&line.chars)
            .filter(|(c, _)| !c.is_whitespace())
            .map(|(_, quad)| Reach::span(way, quad))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps = Vec::new();
        let mut end = f64::MAX;
        for (from, to) in spans {
            if from - end > COLUMN_GAP * high {
                gaps.push((end, from));
            }
            end = if end == f64::MAX { to } else { end.max(to) };
        }
        Some(Reach {
            way,
            across: f64::midpoint(across.0, across.1),
            high,
            gaps,
        })
    }
}

/// Columns written row by row come as one line across them. They are parted where the line above
/// or below has a gap in the same place.
fn split_columns(lines: Vec<TextLine>) -> Vec<TextLine> {
    let reaches: Vec<Option<Reach>> = lines.iter().map(Reach::of).collect();
    let mut gapped: Vec<&Reach> = reaches
        .iter()
        .flatten()
        .filter(|reach| !reach.gaps.is_empty())
        .collect();
    gapped.sort_by(|a, b| a.across.total_cmp(&b.across));
    let shared = |line: &Reach, (from, to): (f64, f64)| {
        let start = gapped.partition_point(|other| other.across < line.across - 2.5 * line.high);
        gapped[start..]
            .iter()
            .take_while(|other| other.across <= line.across + 2.5 * line.high)
            // Not itself, nor what is written twice in the same place.
            .filter(|other| (other.across - line.across).abs() > 0.5 * line.high)
            .filter(|other| other.way.0 * line.way.0 + other.way.1 * line.way.1 > 0.99)
            .any(|other| other.gaps.iter().any(|&(a, b)| a < to && from < b))
    };
    let mut parted = Vec::with_capacity(lines.len());
    for (line, reach) in lines.into_iter().zip(&reaches) {
        let cuts: Vec<f64> = reach.as_ref().map_or_else(Vec::new, |reach| {
            let shared = reach.gaps.iter().filter(|&&gap| shared(reach, gap));
            shared.map(|&(from, to)| f64::midpoint(from, to)).collect()
        });
        match reach {
            Some(reach) if !cuts.is_empty() => part(&line, reach.way, &cuts, &mut parted),
            _ => parted.push(line),
        }
    }
    parted
}

/// Parts a line where its characters pass one of these places along it.
fn part(line: &TextLine, way: (f64, f64), cuts: &[f64], lines: &mut Vec<TextLine>) {
    let column = |quad: &Quad| {
        let (from, to) = Reach::span(way, quad);
        let middle = f64::midpoint(from, to);
        cuts.iter().filter(|&&cut| cut < middle).count()
    };
    let mut piece = Line::default();
    let mut current = None;
    for (c, quad) in line.text.chars().zip(&line.chars) {
        // Spaces belong to no column: the ends of each piece are trimmed anyway.
        if !c.is_whitespace() {
            let next = column(quad);
            if current.is_some_and(|current| current != next) {
                piece.end(lines);
            }
            current = Some(next);
        }
        piece.push(c, Some(*quad));
    }
    piece.end(lines);
}
