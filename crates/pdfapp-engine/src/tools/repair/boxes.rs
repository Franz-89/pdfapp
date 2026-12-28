//! Giving a size back to the pages that lost theirs.

use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use super::fonts::{commands, content_of};
use crate::document;

const A4: [f64; 4] = [0.0, 0.0, 595.0, 842.0];
const A4_LANDSCAPE: [f64; 4] = [0.0, 0.0, 842.0, 595.0];

/// The largest page that readers accept.
const FARTHEST: f64 = 14_400.0;

/// Gives a `/MediaBox` to the pages that have none, their own or of a parent: that of the
/// nearest page if what is drawn fits in it, otherwise a sheet large enough for the drawing.
pub(super) fn restore(pdf: &QPdf, pages: &[QPdfObject]) {
    let dictionaries: Vec<QPdfDictionary> = pages
        .iter()
        .map(|page| QPdfDictionary::from(page.clone()))
        .collect();
    let known: Vec<Option<[f64; 4]>> = dictionaries
        .iter()
        .map(|page| {
            document::inherited(page, "/MediaBox")
                .is_some()
                .then(|| document::visible_box(page))
        })
        .collect();
    for (index, page) in dictionaries.iter().enumerate() {
        if document::inherited(page, "/MediaBox").is_some() {
            continue;
        }
        // The one before first, when two are as near.
        let neighbour = (1..pages.len()).find_map(|distance| {
            let before = index.checked_sub(distance).and_then(|i| known[i]);
            before.or_else(|| known.get(index + distance).copied().flatten())
        });
        let drawn = drawn_area(page);
        let holds = |sheet: [f64; 4]| {
            drawn.is_none_or(|[left, bottom, right, top]| {
                left >= sheet[0] - 1.0
                    && bottom >= sheet[1] - 1.0
                    && right <= sheet[2] + 1.0
                    && top <= sheet[3] + 1.0
            })
        };
        let sheet = neighbour
            .into_iter()
            .chain([A4, A4_LANDSCAPE])
            .find(|&sheet| holds(sheet))
            .unwrap_or_else(|| {
                let [left, bottom, right, top] = drawn.unwrap_or(A4);
                [
                    left.min(0.0).floor(),
                    bottom.min(0.0).floor(),
                    right.ceil(),
                    top.ceil(),
                ]
            });
        let [left, bottom, right, top] = sheet;
        if let Ok(value) = pdf.parse_object(&format!("[{left} {bottom} {right} {top}]")) {
            page.set("/MediaBox", value);
        }
    }
}

/// A transformation, as the six numbers of `cm`.
type Matrix = [f64; 6];

const SAME: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `first`, then `then`.
fn joined(first: Matrix, then: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [g, h, i, j, k, l] = then;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

/// Left, bottom, right and top of what is painted, roughly: enough to choose a sheet.
/// `None` when nothing is.
fn drawn_area(page: &QPdfDictionary) -> Option<[f64; 4]> {
    let (content, _) = content_of(page);
    let objects = document::inherited(page, "/Resources")
        .and_then(document::dict)
        .and_then(|resources| resources.get("/XObject"))
        .and_then(document::dict);

    let mut area: Option<[f64; 4]> = None;
    let mut cover = |matrix: Matrix, x: f64, y: f64| {
        let [a, b, c, d, e, f] = matrix;
        let x_on_page = (a * x + c * y + e).clamp(-FARTHEST, FARTHEST);
        let y_on_page = (b * x + d * y + f).clamp(-FARTHEST, FARTHEST);
        let [left, bottom, right, top] =
            area.unwrap_or([x_on_page, y_on_page, x_on_page, y_on_page]);
        area = Some([
            left.min(x_on_page),
            bottom.min(y_on_page),
            right.max(x_on_page),
            top.max(y_on_page),
        ]);
    };

    let mut matrix = SAME;
    let mut saved = Vec::new();
    // The points of the path being built: a path that only cuts is not seen.
    let mut path: Vec<(f64, f64)> = Vec::new();
    let (mut text, mut line, mut size) = (SAME, SAME, 0.0);
    for command in commands(&content).0 {
        let numbers: Vec<f64> = command
            .operands
            .iter()
            .filter_map(|range| {
                let word = std::str::from_utf8(&content[range.clone()]).ok()?;
                word.parse().ok().filter(|number: &f64| number.is_finite())
            })
            .collect();
        match (&content[command.operator.clone()], numbers[..].as_ref()) {
            (b"q", _) => saved.push(matrix),
            (b"Q", _) => matrix = saved.pop().unwrap_or(matrix),
            (b"cm", &[a, b, c, d, e, f]) => matrix = joined([a, b, c, d, e, f], matrix),
            (b"m" | b"l" | b"c" | b"v" | b"y", points) => {
                path.extend(points.as_chunks::<2>().0.iter().map(|&[x, y]| (x, y)));
            }
            (b"re", &[x, y, width, height]) => {
                path.extend([(x, y), (x + width, y + height)]);
            }
            (b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*", _) => {
                for (x, y) in path.drain(..) {
                    cover(matrix, x, y);
                }
            }
            (b"n", _) => path.clear(),
            (b"BT", _) => (text, line) = (SAME, SAME),
            (b"Tf", &[points]) => size = points,
            (b"Tm", &[a, b, c, d, e, f]) => {
                line = [a, b, c, d, e, f];
                text = line;
            }
            (b"Td" | b"TD", &[x, y]) => {
                line = joined([1.0, 0.0, 0.0, 1.0, x, y], line);
                text = line;
            }
            // Where a text starts, and its height: its width is not known without the font.
            (b"Tj" | b"TJ" | b"'" | b"\"", _) => {
                let placed = joined(text, matrix);
                cover(placed, 0.0, 0.0);
                cover(placed, size, size);
            }
            (b"Do", _) => {
                let object = command
                    .operands
                    .last()
                    .and_then(|range| std::str::from_utf8(&content[range.clone()]).ok())
                    .and_then(|name| objects.as_ref()?.get(name));
                let Some(object) = object else { continue };
                let [left, bottom, right, top] = placed_box(object);
                for (x, y) in [(left, bottom), (left, top), (right, bottom), (right, top)] {
                    cover(matrix, x, y);
                }
            }
            _ => {}
        }
    }
    area
}

/// Where an XObject draws: a form in its box, moved by its matrix; an image in a square of
/// side one.
fn placed_box(object: QPdfObject) -> [f64; 4] {
    const SQUARE: [f64; 4] = [0.0, 0.0, 1.0, 1.0];
    if object.get_type() != QPdfObjectType::Stream {
        return SQUARE;
    }
    let dictionary = QPdfStream::from(object).get_dictionary();
    let numbers = |key: &str| {
        let array = dictionary.get(key).and_then(document::array)?;
        array
            .iter()
            .map(document::number)
            .collect::<Option<Vec<f64>>>()
    };
    let Some(&[x0, y0, x1, y1]) = numbers("/BBox").as_deref() else {
        return SQUARE;
    };
    let [a, b, c, d, e, f] = numbers("/Matrix")
        .and_then(|matrix| matrix.try_into().ok())
        .unwrap_or(SAME);
    let (xs, ys): (Vec<f64>, Vec<f64>) = [(x0, y0), (x0, y1), (x1, y0), (x1, y1)]
        .iter()
        .map(|&(x, y)| (a * x + c * y + e, b * x + d * y + f))
        .unzip();
    let low = |values: &[f64]| values.iter().copied().fold(f64::MAX, f64::min);
    let high = |values: &[f64]| values.iter().copied().fold(f64::MIN, f64::max);
    [low(&xs), low(&ys), high(&xs), high(&ys)]
}
