//! Makes a [`Frame`] of what there is.

use std::sync::Arc;

use pdfapp_core::Layer;
use pdfapp_page::{
    Content, Handle, Object, PageKey, Placement, Point, Quad, Rect, Signature, Size, handles,
    handles_around, move_objects, piece_handles,
};

use super::acting::{Action, UNBORN};
use super::frame::{Frame, Letters, Mark, Over, PageFrame, SheetState};
use super::looks::Placed;
use super::sets::SetId;
use super::tiles::Sheet;
use super::work::changes;
use super::writing::Writing;
use super::{Editor, Tool, fonts};

/// How large the handles are taken, for [`handles`]: in units of the window.
const HANDLE: f64 = 6.0;

/// Where something is painted.
#[derive(Clone, Copy)]
struct Seen {
    /// How large a pixel is there, in points of the page.
    pixel: f64,
    /// Only what is in this part of the window is needed.
    window: Option<Rect>,
}

/// From the edge of what is painted to the middle of the line of [`Over::Outline`], which is one unit
/// wide: one unit is left between them.
const OUTLINE: f64 = 1.5;

impl Editor {
    /// All that is to be painted now. See [`Frame`].
    pub fn frame(&self) -> Frame {
        let pages = self
            .view
            .visible()
            .map(|page| self.page_frame(PageKey(page)));
        Frame {
            screen: self.view.screen(),
            pages: pages.collect(),
            over: self.over(),
        }
    }

    /// The part of a page in sight, in pixels of the page at this zoom.
    pub(super) fn part_in_sight(&self, page: PageKey, margin: f64) -> Rect {
        let place = self.view.place(page);
        let screen = self.view.screen();
        let pixels = screen.pixels;
        Rect::new(
            (-margin - place.left) * pixels,
            (-margin - place.top) * pixels,
            (screen.width + margin - place.left) * pixels,
            (screen.height + margin - place.top) * pixels,
        )
    }

    pub(super) fn sheet(&self, page: PageKey) -> Sheet {
        let scale = self.view.scale() * self.view.screen().pixels;
        Sheet::new(page.0, self.view.pixels_of(page), scale)
    }

    fn page_frame(&self, page: PageKey) -> PageFrame {
        let place = self.view.place(page);
        let sheet = self.sheet(page);
        let part = self.part_in_sight(page, 0.0);
        let tiles = |layer| {
            let set = if changes(layer) {
                self.sets.shown(page.0)
            } else {
                SetId::ORIGINAL
            };
            let drawn = (sheet, layer, set);
            // Only a part that has just come into the window may have to be taken from elsewhere.
            let alike = if changes(layer) && !self.tiles.has_all(drawn, part) {
                self.sets.alike(page.0, set)
            } else {
                Vec::new()
            };
            self.tiles.show(drawn, &alike, part, place).into_iter()
        };
        let mut marks: Vec<Mark> = tiles(Layer::Page).map(Mark::Tile).collect();
        let state = if !marks.is_empty() {
            SheetState::Drawn
        } else if self.tiles.has_failed(page.0) {
            SheetState::Failed
        } else {
            SheetState::Waiting
        };
        let screen = self.view.screen();
        let seen = Seen {
            pixel: 1.0 / (self.view.scale() * screen.pixels),
            window: Some(Rect::new(0.0, 0.0, screen.width, screen.height)),
        };
        self.add_hands(page, &mut marks);
        if let Some(writing) = &self.writing
            && let Some(line) = writing.line()
            && line.page == page
        {
            // Until the text is another one its letters are those of the page.
            let is_painted = !self.is_seen_in_page(line) && self.is_out_of_page(line);
            self.add_writing(writing, is_painted, seen, &mut marks);
        }
        self.add_objects(page, seen, &mut marks);
        marks.extend(tiles(Layer::Multiply).map(Mark::Multiply));
        marks.extend(tiles(Layer::Above).map(Mark::Tile));
        PageFrame {
            page,
            place,
            to_window: self.view.to_window(page),
            sheet: state,
            marks,
        }
    }

    /// What was added to a page, to paint it over the small picture of the page too: in points of
    /// the page. A line can be thinner than a pixel there: with [`Editor::marks_on_at`] it is not.
    pub fn marks_on(&self, page: PageKey) -> Vec<Mark> {
        self.marks_on_at(page, f64::INFINITY)
    }

    /// The same where a point of the page is so many pixels: no line is thinner than one, as in the pages of
    /// the window and in a saved file.
    pub fn marks_on_at(&self, page: PageKey, pixels_in_a_point: f64) -> Vec<Mark> {
        let pixel = if pixels_in_a_point > 0.0 {
            1.0 / pixels_in_a_point
        } else {
            0.0
        };
        let mut marks = Vec::new();
        let seen = Seen {
            pixel,
            window: None,
        };
        self.add_objects(page, seen, &mut marks);
        marks.retain(|mark| matches!(mark, Mark::Object { .. }));
        marks
    }

    fn add_objects(&self, page: PageKey, seen: Seen, marks: &mut Vec<Mark>) {
        let writing = self.writing.as_ref();
        let writing = writing.filter(|writing| writing.object.page == page);
        for object in self.state.on(page) {
            match writing {
                Some(writing) if writing.object.id == object.id => {
                    self.add_writing(writing, true, seen, marks);
                }
                _ => {
                    let Placed { look, by } = self.placed(object, seen.pixel);
                    marks.push(Mark::Object {
                        id: object.id,
                        look,
                        by,
                    });
                }
            }
        }
        if let Some(writing) = writing.filter(|writing| writing.is_new) {
            self.add_writing(writing, true, seen, marks);
        }
        if let Action::Create {
            page: on,
            now: Some(object),
            ..
        } = &self.action
            && *on == page
        {
            let Placed { look, by } = self.looks.seen(object, seen.pixel, fonts());
            marks.push(Mark::Object {
                id: object.id,
                look,
                by,
            });
        }
        if let Action::Draw(drawing) = &self.action
            && drawing.page == page
        {
            marks.extend(drawing.looks().into_iter().map(|look| Mark::Object {
                id: UNBORN,
                look,
                by: Point::default(),
            }));
        }
    }

    /// An object where it is now, also in the middle of a drag.
    fn placed(&self, object: &Arc<Object>, pixel: f64) -> Placed {
        match &self.action {
            Action::Move { by, .. } if self.state.is_selected(object.id) => {
                let placed = self.looks.seen(object, pixel, fonts());
                Placed {
                    by: placed.by + *by,
                    ..placed
                }
            }
            Action::Resize { now, .. } | Action::Turn { now, .. } => {
                let changed = now.iter().find(|other| other.id == object.id);
                self.looks.seen(changed.unwrap_or(object), pixel, fonts())
            }
            _ => self.looks.seen(object, pixel, fonts()),
        }
    }

    pub(super) fn now(&self, object: &Arc<Object>) -> Arc<Object> {
        match &self.action {
            Action::Move { by, .. } if self.state.is_selected(object.id) => {
                let moved = move_objects(std::slice::from_ref(&**object), *by);
                moved.into_iter().next().map_or(object.clone(), Arc::new)
            }
            Action::Resize { now, .. } | Action::Turn { now, .. } => {
                let changed = now.iter().find(|other| other.id == object.id);
                changed.unwrap_or(object).clone()
            }
            _ => object.clone(),
        }
    }

    fn add_writing(&self, writing: &Writing, has_letters: bool, seen: Seen, marks: &mut Vec<Mark>) {
        let typing = &writing.typing;
        let object = &writing.object;
        let quads = |range| {
            let rects = typing.rects(range, fonts()).into_iter();
            rects.map(|rect| self.box_to_window(object, rect))
        };
        let selection = typing.selection();
        if !selection.is_empty() && typing.marked().is_none() {
            marks.push(Mark::SelectedText(quads(selection.clone()).collect()));
        }
        // Of a long text only the lines in the window.
        let page_to_window = self.view.to_window(object.page);
        let is_seen = |line: &Placed| {
            let (Some(window), Some(bounds)) = (seen.window, line.look.bounds) else {
                return true;
            };
            let corners = Quad::from(bounds.moved(line.by)).0;
            let place = Rect::around(corners.map(|corner| page_to_window.apply(corner)));
            place.is_none_or(|place| {
                place.left <= window.right
                    && window.left <= place.right
                    && place.top <= window.bottom
                    && window.top <= place.bottom
            })
        };
        let lines = if has_letters {
            writing.lines()
        } else {
            Vec::new()
        };
        let lines = lines.into_iter().filter(is_seen);
        marks.extend(lines.map(|Placed { look, by }| Mark::Object {
            id: object.id,
            look,
            by,
        }));
        let text = typing.text_box();
        let to_page = object.placement.to_page();
        let to_window = self.view.to_window(object.page);
        // First to the page, then to the window, which only makes larger and moves.
        let to_window = pdfapp_page::Matrix {
            a: to_window.a * to_page.a,
            b: to_window.d * to_page.b,
            c: to_window.a * to_page.c,
            d: to_window.d * to_page.d,
            e: to_window.a * to_page.e + to_window.e,
            f: to_window.d * to_page.f + to_window.f,
        };
        for stand_in in typing.stand_ins(fonts()) {
            marks.push(Mark::Letters(Letters {
                text: typing.text()[stand_in.text.clone()].to_owned(),
                size: text.size,
                color: text.color,
                to_window,
                at: stand_in.at,
                width: stand_in.width,
            }));
        }
        // A row of dots under the letters that another font lends.
        let dots = typing.substituted(fonts()).into_iter().flat_map(quads);
        let dots: Vec<_> = dots
            .flat_map(|Quad([_, _, right, left])| dotted(left, right))
            .collect();
        if has_letters && !dots.is_empty() {
            marks.push(Mark::Underline(dots));
        }
        if let Some(marked) = typing.marked() {
            let lines = quads(marked).map(|Quad([_, _, right, left])| (left, right));
            marks.push(Mark::Underline(lines.collect()));
        }
        if selection.is_empty() || typing.marked().is_some() {
            let caret = typing.caret(fonts());
            let place = Rect::new(caret.x, caret.top, caret.x, caret.bottom);
            let Quad([from, _, to, _]) = self.box_to_window(object, place);
            marks.push(Mark::Caret { from, to });
        }
    }

    // ------------------------------------------------------------------------- over the pages

    fn over(&self) -> Vec<Over> {
        let mut over = Vec::new();
        if let Some(writing) = &self.writing {
            over.push(Over::Outline(self.outline(&writing.object)));
        } else {
            self.add_selection(&mut over);
        }
        match &self.action {
            Action::Move { guides, .. } | Action::Resize { guides, .. } => {
                let to_window = self.view.to_window(self.state.page);
                over.extend(guides.iter().map(|guide| Over::Guide {
                    from: to_window.apply(guide.from),
                    to: to_window.apply(guide.to),
                }));
            }
            Action::Piece(held) => {
                let to_window = self.view.to_window(held.piece.page);
                over.extend(held.guides.iter().map(|guide| Over::Guide {
                    from: to_window.apply(guide.from),
                    to: to_window.apply(guide.to),
                }));
            }
            Action::Sweep { page, from, to, .. } => over.extend(self.swept(*page, *from, *to)),
            Action::Create {
                page,
                from,
                to,
                is_drag: true,
                ..
            } if self.tool == Tool::Text => over.extend(self.swept(*page, *from, *to)),
            _ => {}
        }
        over
    }

    fn swept(&self, page: PageKey, from: Point, to: Point) -> Option<Over> {
        let to_window = self.view.to_window(page);
        Rect::around([to_window.apply(from), to_window.apply(to)]).map(Over::Sweep)
    }

    /// A little out of all that is painted of the object, or it would hide a thin border and would be
    /// hidden by a thick one.
    fn outline(&self, object: &Object) -> Quad {
        let to_window = self.view.to_window(object.page);
        let out = out_of_box(object) + OUTLINE / self.view.scale();
        let placement = grown(&object.placement, out);
        Quad(placement.corners().0.map(|corner| to_window.apply(corner)))
    }

    fn add_selection(&self, over: &mut Vec<Over>) {
        if let Some(spot) = self.selected_spot() {
            let to_window = self.view.to_window(spot.id.page);
            let out = OUTLINE / self.view.scale();
            let around = grown(&spot.placement, out).corners();
            over.push(Over::Outline(Quad(around.0.map(|p| to_window.apply(p)))));
            // While it is dragged the handles are in the way.
            if matches!(self.action, Action::None | Action::Press { .. }) {
                let shown = piece_handles(&spot, HANDLE / self.view.scale()).into_iter();
                over.extend(shown.map(|(handle, at)| Over::Handle {
                    handle,
                    at: to_window.apply(at),
                }));
            }
        }
        if self.state.selected.is_empty() {
            return;
        }
        let chosen: Vec<Arc<Object>> = self.state.chosen();
        let chosen: Vec<Arc<Object>> = chosen.iter().map(|object| self.now(object)).collect();
        // The box of a line has no height: around it there would only be another line over it. Its
        // ends have handles, and among many there is the box around them all.
        let boxed = chosen.iter().filter(|object| !is_line(object));
        over.extend(boxed.map(|object| Over::Outline(self.outline(object))));
        // While something is dragged the handles are in the way.
        if !matches!(self.action, Action::None | Action::Press { .. }) {
            return;
        }
        let reach = HANDLE / self.view.scale();
        let to_window = self.view.to_window(self.state.page);
        let shown: Vec<(Handle, Point)> = match &chosen[..] {
            [object] => handles(object, reach),
            many => {
                let Some(bounds) = pdfapp_page::bounds_of(many.iter().map(|object| &**object))
                else {
                    return;
                };
                let corners = many.iter().flat_map(|object| self.outline(object).0);
                over.extend(Rect::around(corners).map(Over::Around));
                handles_around(bounds, reach)
            }
        };
        over.extend(shown.into_iter().map(|(handle, at)| Over::Handle {
            handle,
            at: to_window.apply(at),
        }));
    }
}

/// A line in short pieces, in units of the window.
fn dotted(from: Point, to: Point) -> Vec<(Point, Point)> {
    const DOT: f64 = 2.0;
    const MOST: f64 = 1000.0;
    let along = to - from;
    let count = (along.length() / (2.0 * DOT)).ceil().clamp(1.0, MOST);
    let step = along * (1.0 / count);
    let dots = (0..count as u32).map(|i| {
        let start = from + step * f64::from(i);
        (start, start + step * 0.5)
    });
    dots.collect()
}

/// Larger by so much on every side.
fn grown(placement: &Placement, by: f64) -> Placement {
    let Size { width, height } = placement.size;
    Placement {
        size: Size::new(width + 2.0 * by, height + 2.0 * by),
        ..*placement
    }
}

/// How far from its box an object paints, in points: a line has half of its width out of it.
fn out_of_box(object: &Object) -> f64 {
    let width = match &object.content {
        Content::Shape(shape) => shape.stroke.map_or(0.0, |stroke| stroke.width),
        Content::Ink(ink) => ink.width,
        Content::Signature(Signature::Drawn(drawn)) => drawn.pen(object.placement.size),
        Content::Text(_)
        | Content::Image(_)
        | Content::Highlight(_)
        | Content::Signature(Signature::Image(_)) => 0.0,
    };
    width / 2.0
}

fn is_line(object: &Object) -> bool {
    matches!(&object.content, Content::Shape(shape) if shape.kind.is_line())
}
