//! What crosses the bridge at every frame: only numbers. The pictures and the shapes they stand for
//! are asked for once, by their number.

use pdfapp_desk::editor as ed;
use pdfapp_page as page;

use super::records::{EditorColor, EditorFamily, same};

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorPoint {
    pub x: f64,
    pub y: f64,
}

impl From<page::Point> for EditorPoint {
    fn from(point: page::Point) -> EditorPoint {
        EditorPoint {
            x: point.x,
            y: point.y,
        }
    }
}

impl From<EditorPoint> for page::Point {
    fn from(point: EditorPoint) -> page::Point {
        page::Point::new(point.x, point.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl From<page::Rect> for EditorRect {
    fn from(rect: page::Rect) -> EditorRect {
        EditorRect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

/// `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorMatrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl From<page::Matrix> for EditorMatrix {
    fn from(matrix: page::Matrix) -> EditorMatrix {
        let page::Matrix { a, b, c, d, e, f } = matrix;
        EditorMatrix { a, b, c, d, e, f }
    }
}

/// Four corners, one after the other.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorQuad {
    pub one: EditorPoint,
    pub two: EditorPoint,
    pub three: EditorPoint,
    pub four: EditorPoint,
}

impl From<page::Quad> for EditorQuad {
    fn from(page::Quad([one, two, three, four]): page::Quad) -> EditorQuad {
        EditorQuad {
            one: one.into(),
            two: two.into(),
            three: three.into(),
            four: four.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorLine {
    pub from: EditorPoint,
    pub to: EditorPoint,
}

fn line(from: page::Point, to: page::Point) -> EditorLine {
    EditorLine {
        from: from.into(),
        to: to.into(),
    }
}

/// All that is seen at a moment: see `pdfapp_desk::editor::Frame`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorFrame {
    /// One more than that of the frame asked for before this one.
    pub number: u64,
    /// The places of the window where something is different from the frame before, a little larger than
    /// needed. `None` when everything can be.
    pub changes: Option<Vec<EditorRect>>,
    pub pages: Vec<EditorPage>,
    pub over: Vec<EditorOver>,
    /// 1 for 100%.
    pub zoom: f64,
    /// The zoom follows the window, and the pages stay in the middle: nothing scrolls sideways.
    pub is_fitted: bool,
    /// Of all the pages together, for the bars that scroll.
    pub content_width: f64,
    pub content_height: f64,
    pub scroll: EditorPoint,
    /// The one whose number is shown, from 0.
    pub current_page: u32,
    pub is_dragging: bool,
    /// The objects that are being dragged, by number.
    pub in_hand: Vec<u64>,
    pub is_writing: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorPage {
    pub page: u32,
    pub place: EditorRect,
    pub to_window: EditorMatrix,
    pub sheet: EditorSheet,
    pub marks: Vec<EditorMark>,
}

same! { EditorSheet = ed::SheetState { Waiting, Drawn, Failed } }

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EditorMark {
    /// A part of a picture, stretched over `to`.
    Piece {
        picture: u64,
        from: EditorRect,
        to: EditorRect,
        multiplies: bool,
    },
    Object {
        id: u64,
        look: u64,
        by: EditorPoint,
    },
    SelectedText {
        quads: Vec<EditorQuad>,
    },
    /// Letters that the fonts do not have, for a font of the system.
    Letters {
        text: String,
        size: f64,
        color: EditorColor,
        to_window: EditorMatrix,
        at: EditorPoint,
        width: f64,
    },
    Underline {
        lines: Vec<EditorLine>,
    },
    Caret {
        line: EditorLine,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum EditorOver {
    Outline { quad: EditorQuad },
    Around { place: EditorRect },
    Handle { at: EditorPoint, turns: bool },
    Guide { line: EditorLine },
    Sweep { place: EditorRect },
}

impl From<&ed::Mark> for EditorMark {
    fn from(mark: &ed::Mark) -> EditorMark {
        let piece = |piece: &ed::Piece, multiplies| EditorMark::Piece {
            picture: piece.picture.id,
            from: piece.from.into(),
            to: piece.to.into(),
            multiplies,
        };
        match mark {
            ed::Mark::Piece(one) => piece(one, false),
            ed::Mark::Multiply(one) => piece(one, true),
            ed::Mark::Object { id, look, by } => EditorMark::Object {
                id: id.0,
                look: look.id,
                by: (*by).into(),
            },
            ed::Mark::SelectedText(quads) => EditorMark::SelectedText {
                quads: quads.iter().map(|&quad| quad.into()).collect(),
            },
            ed::Mark::Letters(letters) => EditorMark::Letters {
                text: letters.text.clone(),
                size: letters.size,
                color: letters.color.into(),
                to_window: letters.to_window.into(),
                at: letters.at.into(),
                width: letters.width,
            },
            ed::Mark::Underline(lines) => EditorMark::Underline {
                lines: lines.iter().map(|&(from, to)| line(from, to)).collect(),
            },
            ed::Mark::Caret { from, to } => EditorMark::Caret {
                line: line(*from, *to),
            },
        }
    }
}

impl From<&ed::Over> for EditorOver {
    fn from(over: &ed::Over) -> EditorOver {
        match *over {
            ed::Over::Outline(quad) => EditorOver::Outline { quad: quad.into() },
            ed::Over::Around(place) => EditorOver::Around {
                place: place.into(),
            },
            ed::Over::Handle { handle, at } => EditorOver::Handle {
                at: at.into(),
                turns: handle == page::Handle::Rotate,
            },
            ed::Over::Guide { from, to } => EditorOver::Guide {
                line: line(from, to),
            },
            ed::Over::Sweep(place) => EditorOver::Sweep {
                place: place.into(),
            },
        }
    }
}

pub(super) fn frame(
    editor: &ed::Editor,
    frame: &ed::Frame,
    before: Option<&ed::Frame>,
    number: u64,
) -> EditorFrame {
    let changes = match before.map(|before| frame.changes_from(before)) {
        None | Some(ed::Damage::Everything) => None,
        Some(ed::Damage::Nothing) => Some(Vec::new()),
        Some(ed::Damage::Parts(parts)) => Some(parts.into_iter().map(Into::into).collect()),
    };
    let view = editor.view();
    let content = view.content();
    let pages = frame.pages.iter().map(|page| EditorPage {
        page: page.page.0,
        place: page.place.into(),
        to_window: page.to_window.into(),
        sheet: page.sheet.into(),
        marks: page.marks.iter().map(Into::into).collect(),
    });
    EditorFrame {
        number,
        changes,
        pages: pages.collect(),
        over: frame.over.iter().map(Into::into).collect(),
        zoom: view.zoom(),
        is_fitted: view.fit().is_some(),
        content_width: content.width,
        content_height: content.height,
        scroll: view.scroll().into(),
        current_page: view.current_page().0,
        is_dragging: editor.is_dragging(),
        in_hand: if editor.is_dragging() {
            editor.selected().iter().map(|id| id.0).collect()
        } else {
            Vec::new()
        },
        is_writing: editor.is_writing(),
    }
}

// ----------------------------------------------------------------------------------- the shapes

/// What to draw for an object, in points of its page. It never changes: keep the paths made of it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorLook {
    pub draws: Vec<EditorDraw>,
    /// `None` when nothing is painted.
    pub bounds: Option<EditorRect>,
}

/// A transparent line that is being drawn is one group, longer at each movement. This is what is new in it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorLongerLook {
    /// So many draws, from the first of the group, are those of the look before.
    pub kept: u32,
    /// The others of the group.
    pub draws: Vec<EditorDraw>,
    pub opacity: f32,
    pub bounds: Option<EditorRect>,
}

pub(super) fn longer(look: &ed::Look, before: &ed::Look) -> Option<EditorLongerLook> {
    let ([page::Draw::Group { draws, opacity }], [page::Draw::Group { draws: old, .. }]) =
        (&look.draws[..], &before.draws[..])
    else {
        return None;
    };
    let same = draws.iter().zip(old).take_while(|(new, old)| new == old);
    let kept = same.count();
    Some(EditorLongerLook {
        kept: u32::try_from(kept).ok()?,
        draws: draws[kept..].iter().map(Into::into).collect(),
        opacity: *opacity,
        bounds: look.bounds.map(Into::into),
    })
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EditorDraw {
    Fill {
        path: EditorPath,
        paint: EditorPaint,
    },
    Stroke {
        path: EditorPath,
        paint: EditorPaint,
        width: f64,
        /// The ends of the lines, or else they are cut.
        has_round_ends: bool,
        /// The corners, or else they are sharp, up to 10 times the width.
        has_round_corners: bool,
    },
    /// The outline of each glyph goes to `to_page.apply(glyph.at + p * size)`.
    Glyphs {
        font: EditorFont,
        size: f64,
        glyphs: Vec<EditorGlyph>,
        to_page: EditorMatrix,
        paint: EditorPaint,
    },
    /// The whole image in the square from (0, 0), its top left corner, to (1, 1).
    Image {
        image: u32,
        to_page: EditorMatrix,
        opacity: f32,
    },
    /// Drawn together, and then put on the page with this opacity.
    Group {
        draws: Vec<EditorDraw>,
        opacity: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorPaint {
    pub color: EditorColor,
    pub opacity: f32,
    pub multiplies: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct EditorFont {
    pub family: EditorFamily,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorGlyph {
    pub glyph: u16,
    pub at: EditorPoint,
}

/// One letter for each piece: `m` and `l` with a point, `c` with three, `z` with none. The numbers are
/// x and y of the points, one after the other, 8 bytes each as they are in memory: a line drawn by hand has thousands of
/// them and crosses at every frame, and Swift would read a list of numbers one by one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorPath {
    pub pieces: Vec<u8>,
    pub numbers: Vec<u8>,
}

impl From<&page::Path> for EditorPath {
    fn from(path: &page::Path) -> EditorPath {
        let mut pieces = Vec::with_capacity(path.segments.len());
        let mut numbers = Vec::with_capacity(path.segments.len() * 16);
        for segment in &path.segments {
            let (letter, points): (u8, &[page::Point]) = match segment {
                page::Segment::Move(to) => (b'm', &[*to]),
                page::Segment::Line(to) => (b'l', &[*to]),
                page::Segment::Curve(one, two, to) => (b'c', &[*one, *two, *to]),
                page::Segment::Close => (b'z', &[]),
            };
            pieces.push(letter);
            for point in points {
                numbers.extend(point.x.to_ne_bytes());
                numbers.extend(point.y.to_ne_bytes());
            }
        }
        EditorPath { pieces, numbers }
    }
}

impl From<page::Paint> for EditorPaint {
    fn from(paint: page::Paint) -> EditorPaint {
        EditorPaint {
            color: paint.color.into(),
            opacity: paint.opacity,
            multiplies: paint.blend == page::Blend::Multiply,
        }
    }
}

impl From<&page::Draw> for EditorDraw {
    fn from(draw: &page::Draw) -> EditorDraw {
        match draw {
            page::Draw::Fill { path, paint } => EditorDraw::Fill {
                path: path.into(),
                paint: (*paint).into(),
            },
            page::Draw::Stroke {
                path,
                paint,
                width,
                cap,
                join,
            } => EditorDraw::Stroke {
                path: path.into(),
                paint: (*paint).into(),
                width: *width,
                has_round_ends: *cap == page::Cap::Round,
                has_round_corners: *join == page::Join::Round,
            },
            page::Draw::Glyphs {
                font,
                size,
                glyphs,
                to_page,
                paint,
                ..
            } => {
                let glyphs = glyphs.iter().map(|glyph| EditorGlyph {
                    glyph: glyph.glyph,
                    at: glyph.at.into(),
                });
                EditorDraw::Glyphs {
                    font: EditorFont {
                        family: font.family.into(),
                        bold: font.bold,
                        italic: font.italic,
                    },
                    size: *size,
                    glyphs: glyphs.collect(),
                    to_page: (*to_page).into(),
                    paint: (*paint).into(),
                }
            }
            page::Draw::Image {
                image,
                to_page,
                opacity,
            } => EditorDraw::Image {
                image: image.0,
                to_page: (*to_page).into(),
                opacity: *opacity,
            },
            page::Draw::Group { draws, opacity } => EditorDraw::Group {
                draws: draws.iter().map(Into::into).collect(),
                opacity: *opacity,
            },
        }
    }
}

impl From<&ed::Look> for EditorLook {
    fn from(look: &ed::Look) -> EditorLook {
        EditorLook {
            draws: look.draws.iter().map(Into::into).collect(),
            bounds: look.bounds.map(Into::into),
        }
    }
}

/// The shape of a glyph where the size of the font is 1, with the origin on the baseline and y going
/// down. It is always the same.
#[uniffi::export]
pub fn glyph_outline(font: EditorFont, glyph: u16) -> EditorPath {
    let font = page::FontId {
        family: font.family.into(),
        bold: font.bold,
        italic: font.italic,
    };
    ed::fonts().outline(font, glyph).into()
}
