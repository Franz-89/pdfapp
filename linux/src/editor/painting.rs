//! Makes the nodes that GTK paints out of a [`Frame`] of the editor.
//!
//! What does not change is made once: the texture of a picture, and the nodes of an object at a zoom. So
//! while something is dragged a frame is a few small nodes around those of before,
//! and GTK, which compares each frame with the last, paints again only what moved.
//!
//! A picture is a texture node, and never one with a filter of its own (`append_scaled_texture`): without a
//! graphics card GTK paints that one at a pixel for each unit of the window and then enlarges it, so on a
//! screen at 200% every page would be blurred.
//!
//! The nodes of an object are in pixels of the screen, and not in points of the page with a scale around
//! them: with a graphics card GTK draws a path in a picture that has a whole number of the units of the path,
//! and stretches it, so the far end of an arrow would be almost a pixel out of place.
//!
//! Without a graphics card GTK goes through the whole path of every node at each frame, also of those out of
//! the part that is painted: a page of letters would take 60 ms at each letter, and at each blink of the caret.
//! There a shape is a drawing of cairo, which skips by itself what is not touched. The pixels are the same.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk::{cairo, gdk, graphene, gsk, prelude::*};
use pdfapp_desk::editor::{Frame, Look, Mark, Over, PageFrame, Picture, Tile, fonts};
use pdfapp_page::{
    Blend, Cap, Color, Draw, Handle, ImageRef, Join, Matrix, PageKey, Paint, Path, Point, Quad,
    Rect, Segment, glyph_to_page,
};

/// How long something is kept after the last frame that had it.
const KEPT: Duration = Duration::from_secs(2);

/// The pixels of an image that was added.
pub type Pictures<'a> = &'a dyn Fn(ImageRef) -> Option<Arc<Picture>>;

/// Makes a line of letters with a font of the system.
pub type Letters<'a> = &'a dyn Fn(&str) -> gtk::pango::Layout;

/// What is needed to paint a page beside what is in its frame.
#[derive(Clone, Copy)]
pub struct With<'a> {
    /// Of the screen, in a unit of the window.
    pub pixels: f64,
    pub pictures: Pictures<'a>,
    pub letters: Letters<'a>,
    pub accent: gdk::RGBA,
}

/// The colors of what is over the pages, and what one pixel of the screen is in units of the window.
pub struct Ink {
    pub accent: gdk::RGBA,
    /// Around the sheets, when the person asks for more contrast.
    pub edge: Option<gdk::RGBA>,
    pub pixel: f64,
    /// Of the text being written, for its caret. `None` in the moments when it is not seen.
    pub caret: Option<gdk::RGBA>,
}

struct Kept<T> {
    thing: T,
    seen: Instant,
}

/// Some things of an object painted one over the other, all in the same way.
#[derive(Clone)]
struct Part {
    node: gsk::RenderNode,
    is_multiplied: bool,
}

/// An object at a zoom: the number of its look, how many pixels a point is across and down, and where in a
/// pixel it starts, in parts of [`PLACES`]. All that is whole is a move, which costs nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Drawn {
    look: u64,
    scale: (u64, u64),
    start: (u8, u8),
}

/// Finer than anybody can see, and few enough for those of before to be found again during a drag.
const PLACES: f64 = 8.0;

#[derive(Default)]
pub struct Painter {
    textures: RefCell<HashMap<u64, Kept<gdk::Texture>>>,
    looks: RefCell<HashMap<Drawn, Kept<Rc<[Part]>>>>,
    /// The pages as they were painted last: the same page is the same node.
    pages: RefCell<HashMap<PageKey, (PageFrame, gsk::RenderNode)>>,
    /// The last look that is painted all together, such as a transparent line that is being drawn.
    together: RefCell<Option<Together>>,
    /// GTK paints without a graphics card.
    is_cairo: Cell<bool>,
}

/// A line that grows is another look at each movement, and nearly all its pieces are those of before: with the
/// same nodes GTK paints only the others.
struct Together {
    look: Arc<Look>,
    to: Matrix,
    /// One for each piece of the only thing in the look. Some have nothing to show.
    nodes: Vec<Option<gsk::RenderNode>>,
}

fn kept<K: Eq + Hash, T: Clone>(
    things: &RefCell<HashMap<K, Kept<T>>>,
    id: K,
    make: impl FnOnce() -> T,
) -> T {
    let mut things = things.borrow_mut();
    let kept = things.entry(id).or_insert_with(|| Kept {
        thing: make(),
        seen: Instant::now(),
    });
    kept.seen = Instant::now();
    kept.thing.clone()
}

impl Painter {
    pub fn paint(&self, snapshot: &gtk::Snapshot, frame: &Frame, ink: &Ink, with: With<'_>) {
        let mut pages = HashMap::new();
        for page in &frame.pages {
            let before = self.pages.borrow_mut().remove(&page.page);
            let node = match before {
                Some((before, node)) if before == *page => {
                    self.see(page, frame.screen.pixels);
                    node
                }
                _ => self.page(page, with),
            };
            snapshot.append_node(&node);
            for mark in &page.marks {
                if let (Mark::Caret { from, to }, Some(color)) = (mark, &ink.caret) {
                    snapshot.push_clip(&rect(page.place));
                    snapshot.append_stroke(&straight(*from, *to), &gsk::Stroke::new(1.0), color);
                    snapshot.pop();
                }
            }
            if let Some(edge) = &ink.edge {
                let outline = gsk::RoundedRect::from_rect(rect(page.place), 0.0);
                snapshot.append_border(&outline, &[1.0; 4], &[*edge; 4]);
            }
            pages.insert(page.page, (page.clone(), node));
        }
        self.pages.replace(pages);
        for over in &frame.over {
            paint_over(snapshot, over, ink);
        }
        self.forget_old();
    }

    /// What was added to a page, over a picture of it that something else has painted.
    pub fn paint_marks(
        &self,
        snapshot: &gtk::Snapshot,
        below: &gsk::RenderNode,
        marks: &[Mark],
        to_window: Matrix,
        with: With<'_>,
    ) {
        let mut pile = Pile::default();
        pile.put(below.clone());
        for mark in marks {
            self.put(&mut pile, mark, to_window, with);
        }
        snapshot.append_node(pile.into_node());
    }

    /// The same for what is on no page, such as a signature.
    pub fn paint_looks(
        &self,
        snapshot: &gtk::Snapshot,
        below: &gsk::RenderNode,
        looks: &[Arc<Look>],
        to_window: Matrix,
        with: With<'_>,
    ) {
        let mut pile = Pile::default();
        pile.put(below.clone());
        for look in looks {
            self.put_look(&mut pile, look, Point::default(), to_window, with);
        }
        snapshot.append_node(pile.into_node());
    }

    /// How GTK paints the window of the pages.
    pub fn paint_for(&self, renderer: Option<&gsk::Renderer>) {
        let is_cairo = renderer.is_some_and(|renderer| renderer.is::<gsk::CairoRenderer>());
        if self.is_cairo.replace(is_cairo) != is_cairo {
            self.forget_all();
        }
    }

    /// The document has been closed.
    pub fn forget_all(&self) {
        self.textures.take();
        self.looks.take();
        self.pages.take();
        self.together.take();
    }

    fn forget_old(&self) {
        self.textures
            .borrow_mut()
            .retain(|_, kept| kept.seen.elapsed() < KEPT);
        self.looks
            .borrow_mut()
            .retain(|_, kept| kept.seen.elapsed() < KEPT);
    }

    /// They are in this frame too.
    fn see(&self, page: &PageFrame, pixels: f64) {
        let now = Instant::now();
        let (mut textures, mut looks) = (self.textures.borrow_mut(), self.looks.borrow_mut());
        for mark in &page.marks {
            match mark {
                Mark::Tile(tile) | Mark::Multiply(tile) => {
                    if let Some(kept) = textures.get_mut(&tile.picture.id) {
                        kept.seen = now;
                    }
                }
                Mark::Object { look, by, .. } => {
                    let (drawn, ..) = drawn(look, *by, page.to_window, pixels);
                    if let Some(kept) = looks.get_mut(&drawn) {
                        kept.seen = now;
                    }
                }
                _ => {}
            }
        }
    }

    fn page(&self, page: &PageFrame, with: With<'_>) -> gsk::RenderNode {
        let place = rect(page.place);
        let mut pile = Pile::default();
        pile.put(gsk::ColorNode::new(&gdk::RGBA::WHITE, &place).upcast());
        for mark in &page.marks {
            self.put(&mut pile, mark, page.to_window, with);
        }
        gsk::ClipNode::new(pile.into_node(), &place).upcast()
    }

    fn put_look(
        &self,
        pile: &mut Pile,
        look: &Arc<Look>,
        by: Point,
        to_window: Matrix,
        with: With<'_>,
    ) {
        let With {
            pixels, pictures, ..
        } = with;
        let (drawn, whole, on_pixels) = drawn(look, by, to_window, pixels);
        let parts = kept(&self.looks, drawn, || self.parts(look, on_pixels, pictures));
        let from_pixels = (1.0 / pixels) as f32;
        let to_window = gsk::Transform::new()
            .scale(from_pixels, from_pixels)
            .translate(&point(whole));
        for part in parts.iter() {
            let node = gsk::TransformNode::new(&part.node, Some(&to_window)).upcast();
            match part.is_multiplied {
                true => pile.multiply(node),
                false => pile.put(node),
            }
        }
    }

    fn put(&self, pile: &mut Pile, mark: &Mark, to_window: Matrix, with: With<'_>) {
        let pixels = with.pixels;
        match mark {
            Mark::Tile(tile) => {
                if let Some(node) = self.tile(tile, pixels) {
                    pile.put(node);
                }
            }
            Mark::Multiply(tile) => {
                if let Some(node) = self.tile(tile, pixels) {
                    pile.multiply(node);
                }
            }
            Mark::Object { look, by, .. } => self.put_look(pile, look, *by, to_window, with),
            Mark::SelectedText(quads) => {
                let mut behind = with.accent;
                behind.set_alpha(0.3);
                let shapes: Vec<Path> = quads.iter().map(|quad| Path::polygon(quad.0)).collect();
                let path = path_of(shapes.iter().map(|shape| (shape, Matrix::IDENTITY)));
                pile.put(filled(&path, &behind));
            }
            Mark::Letters(letters) => pile.nodes_of(|snapshot| {
                let line = (with.letters)(&letters.text);
                let mut font = line.context().font_description().unwrap_or_default();
                font.set_absolute_size(letters.size * f64::from(gtk::pango::SCALE));
                line.set_font_description(Some(&font));
                let unit = f64::from(gtk::pango::SCALE);
                let (wide, up) = (
                    f64::from(line.size().0) / unit,
                    f64::from(line.baseline()) / unit,
                );
                let squeeze = (letters.width / wide.max(0.01)).min(1.0);
                snapshot.transform(Some(&transform(letters.to_window)));
                snapshot.translate(&point(letters.at));
                snapshot.scale(squeeze as f32, 1.0);
                snapshot.translate(&graphene::Point::new(0.0, -up as f32));
                snapshot.append_layout(&line, &solid(letters.color));
            }),
            Mark::Underline(lines) => pile.nodes_of(|snapshot| {
                for (from, to) in lines {
                    let line = straight(*from, *to);
                    // The text is on a sheet, which is white in every theme.
                    snapshot.append_stroke(&line, &gsk::Stroke::new(1.0), &gdk::RGBA::BLACK);
                }
            }),
            // It blinks: see `paint`.
            Mark::Caret { .. } => {}
        }
    }

    fn texture(&self, picture: &Arc<Picture>) -> gdk::Texture {
        kept(&self.textures, picture.id, || {
            crate::picture::texture_of(picture.clone())
        })
    }

    /// Nothing for one so thin that it has no pixel of its own.
    fn tile(&self, tile: &Tile, pixels: f64) -> Option<gsk::RenderNode> {
        // A stretched one can end in the middle of a pixel, where the next one starts: each would cover a
        // part of it, and the white sheet would show through as a line.
        let on_pixel = |at: f64| (at * pixels).round() / pixels;
        let place = Rect::new(
            on_pixel(tile.to.left),
            on_pixel(tile.to.top),
            on_pixel(tile.to.right),
            on_pixel(tile.to.bottom),
        );
        let (from, to) = (tile.from.size(), place.size());
        if [from.width, from.height, to.width, to.height]
            .iter()
            .any(|side| *side <= 0.0)
        {
            return None;
        }
        let texture = self.texture(&tile.picture);
        let (across, down) = (to.width / from.width, to.height / from.height);
        let (wide, high) = (f64::from(texture.width()), f64::from(texture.height()));
        let whole = Rect::new(
            place.left - tile.from.left * across,
            place.top - tile.from.top * down,
            place.left + (wide - tile.from.left) * across,
            place.top + (high - tile.from.top) * down,
        );
        let node = gsk::TextureNode::new(&texture, &rect(whole)).upcast();
        let is_whole = from.width == wide && from.height == high;
        if is_whole {
            return Some(node);
        }
        Some(gsk::ClipNode::new(&node, &rect(place)).upcast())
    }

    // ------------------------------------------------------------------------------ the objects

    fn parts(&self, look: &Arc<Look>, to: Matrix, pictures: Pictures<'_>) -> Rc<[Part]> {
        if let [Draw::Group { draws, opacity }] = &*look.draws {
            let node = self.together(look, draws, *opacity, to, pictures);
            let part = |node| Part {
                node,
                is_multiplied: false,
            };
            return node.into_iter().map(part).collect();
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut together: Vec<gsk::RenderNode> = Vec::new();
        let mut was_multiplied = false;
        let mut close = |together: &mut Vec<gsk::RenderNode>, is_multiplied| {
            if !together.is_empty() {
                let node = container(std::mem::take(together));
                parts.push(Part {
                    node,
                    is_multiplied,
                });
            }
        };
        for draw in &look.draws {
            let Some(node) = self.draw(draw, to, pictures) else {
                continue;
            };
            let is_multiplied = is_multiplied(draw);
            // Each of those that multiply does it also with the one before.
            if is_multiplied || was_multiplied {
                close(&mut together, was_multiplied);
            }
            was_multiplied = is_multiplied;
            together.push(node);
        }
        close(&mut together, was_multiplied);
        parts.into()
    }

    fn together(
        &self,
        look: &Arc<Look>,
        draws: &[Draw],
        opacity: f32,
        to: Matrix,
        pictures: Pictures<'_>,
    ) -> Option<gsk::RenderNode> {
        let before = self.together.take().filter(|before| before.to == to);
        let (old, nodes) = before.map_or((None, Vec::new()), |before| {
            (Some(before.look), before.nodes)
        });
        let old = match old.as_ref().map(|look| &*look.draws) {
            Some([Draw::Group { draws, .. }]) => &**draws,
            _ => &[],
        };
        let mut of_before = old.iter().zip(nodes);
        let node = |draw: &Draw| match of_before.next() {
            Some((old, node)) if old == draw => node,
            _ => self.draw(draw, to, pictures),
        };
        let nodes: Vec<Option<gsk::RenderNode>> = draws.iter().map(node).collect();
        let all: Vec<gsk::RenderNode> = nodes.iter().flatten().cloned().collect();
        self.together.replace(Some(Together {
            look: look.clone(),
            to,
            nodes,
        }));
        (!all.is_empty()).then(|| gsk::OpacityNode::new(container(all), opacity).upcast())
    }

    fn draw(&self, draw: &Draw, to: Matrix, pictures: Pictures<'_>) -> Option<gsk::RenderNode> {
        let snapshot = gtk::Snapshot::new();
        self.append(&snapshot, draw, to, pictures);
        snapshot.to_node()
    }

    fn fill(&self, snapshot: &gtk::Snapshot, path: &gsk::Path, color: &gdk::RGBA) {
        match path.bounds().filter(|_| self.is_cairo.get()) {
            Some(place) => {
                let context = drawing(snapshot, &place, color);
                path.to_cairo(&context);
                let _ = context.fill();
            }
            None => snapshot.append_fill(path, gsk::FillRule::Winding, color),
        }
    }

    /// `to` goes from points of the page to pixels: it moves and makes larger, and does not turn.
    fn append(&self, snapshot: &gtk::Snapshot, draw: &Draw, to: Matrix, pictures: Pictures<'_>) {
        match draw {
            Draw::Fill { path, paint } => {
                self.fill(snapshot, &path_of([(path, to)]), &color_of(paint));
            }
            Draw::Stroke {
                path,
                paint,
                width,
                cap,
                join,
            } => {
                let stroke = gsk::Stroke::new((width * (to.a * to.d).sqrt()) as f32);
                stroke.set_line_cap(match cap {
                    Cap::Butt => gsk::LineCap::Butt,
                    Cap::Round => gsk::LineCap::Round,
                });
                stroke.set_line_join(match join {
                    Join::Miter => gsk::LineJoin::Miter,
                    Join::Round => gsk::LineJoin::Round,
                });
                // That of a PDF.
                stroke.set_miter_limit(10.0);
                let path = path_of([(path, to)]);
                let color = color_of(paint);
                match path.stroke_bounds(&stroke).filter(|_| self.is_cairo.get()) {
                    Some(place) => {
                        let context = drawing(snapshot, &place, &color);
                        path.to_cairo(&context);
                        stroke.to_cairo(&context);
                        // It can only fail when there is no memory left.
                        let _ = context.stroke();
                    }
                    None => snapshot.append_stroke(&path, &stroke, &color),
                }
            }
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
                    (fonts().outline(*font, glyph.glyph), then(to_page, to))
                });
                self.fill(snapshot, &path_of(outlines), &color_of(paint));
            }
            Draw::Image {
                image,
                to_page,
                opacity,
            } => {
                let Some(picture) = pictures(*image) else {
                    return;
                };
                let texture = self.texture(&picture);
                let (width, height) = (texture.width() as f32, texture.height() as f32);
                let on_page = to_page.after(
                    1.0 / f64::from(width),
                    1.0 / f64::from(height),
                    Point::default(),
                );
                snapshot.push_opacity(f64::from(*opacity));
                snapshot.save();
                snapshot.transform(Some(&transform(then(on_page, to))));
                let whole = graphene::Rect::new(0.0, 0.0, width, height);
                snapshot.append_texture(&texture, &whole);
                snapshot.restore();
                snapshot.pop();
            }
            Draw::Group { draws, opacity } => {
                snapshot.push_opacity(f64::from(*opacity));
                for draw in draws {
                    self.append(snapshot, draw, to, pictures);
                }
                snapshot.pop();
            }
        }
    }
}

/// How an object is drawn, the whole pixels from the origin of the window to where it is drawn, and how to go
/// from points of the page to there.
fn drawn(look: &Look, by: Point, to_window: Matrix, pixels: f64) -> (Drawn, Point, Matrix) {
    let origin = to_window.apply(by) * pixels;
    let along = |at: f64| {
        let places = (at * PLACES).round();
        let whole = (places / PLACES).floor();
        (whole, (places - whole * PLACES) as u8)
    };
    let ((left, start_x), (top, start_y)) = (along(origin.x), along(origin.y));
    let to = Matrix {
        a: to_window.a * pixels,
        b: 0.0,
        c: 0.0,
        d: to_window.d * pixels,
        e: f64::from(start_x) / PLACES,
        f: f64::from(start_y) / PLACES,
    };
    let drawn = Drawn {
        look: look.id,
        scale: (to.a.to_bits(), to.d.to_bits()),
        start: (start_x, start_y),
    };
    (drawn, Point::new(left, top), to)
}

/// First one, then the other, which does not turn.
fn then(first: Matrix, to: Matrix) -> Matrix {
    let end = to.apply(Point::new(first.e, first.f));
    Matrix {
        a: first.a * to.a,
        b: first.b * to.d,
        c: first.c * to.a,
        d: first.d * to.d,
        e: end.x,
        f: end.y,
    }
}

fn is_multiplied(draw: &Draw) -> bool {
    match draw {
        Draw::Fill { paint, .. } | Draw::Stroke { paint, .. } | Draw::Glyphs { paint, .. } => {
            paint.blend == Blend::Multiply
        }
        Draw::Image { .. } | Draw::Group { .. } => false,
    }
}

// ------------------------------------------------------------------------------ one over the other

/// The nodes of a page, from below. Multiplying needs all that is under it a second time, so those that
/// multiply are put together, and only the part of the page that they cover is painted twice.
#[derive(Default)]
struct Pile {
    nodes: Vec<gsk::RenderNode>,
    /// All that multiplies and is over `nodes`, as one thing. Multiplying by one and then by another is
    /// the same as by the two multiplied, as long as what is below is opaque, and a page is.
    tint: Option<gsk::RenderNode>,
    /// Where something of `nodes` was multiplied already.
    tinted: Vec<graphene::Rect>,
    /// The first of `nodes` is all that was there, multiplied: it is not to be painted twice.
    is_flat: bool,
}

impl Pile {
    fn put(&mut self, node: gsk::RenderNode) {
        let is_over = |tint: &gsk::RenderNode| meet(&tint.bounds(), &node.bounds());
        if self.tint.as_ref().is_some_and(is_over) {
            self.settle();
        }
        self.nodes.push(node);
    }

    /// The same for what is easier to write in this way.
    fn nodes_of(&mut self, paint: impl FnOnce(&gtk::Snapshot)) {
        let snapshot = gtk::Snapshot::new();
        paint(&snapshot);
        if let Some(node) = snapshot.to_node() {
            self.put(node);
        }
    }

    fn multiply(&mut self, node: gsk::RenderNode) {
        self.tint = Some(match self.tint.take() {
            None => node,
            Some(tint) if meet(&tint.bounds(), &node.bounds()) => {
                gsk::BlendNode::new(&tint, &node, gsk::BlendMode::Multiply).upcast()
            }
            Some(tint) => container(vec![tint, node]),
        });
    }

    fn settle(&mut self) {
        let Some(tint) = self.tint.take() else { return };
        let place = tint.bounds();
        let is_again = self.is_flat || self.tinted.iter().any(|before| meet(before, &place));
        let below = container(match is_again {
            true => std::mem::take(&mut self.nodes),
            // What was tinted elsewhere is out of this part.
            false => self.nodes.clone(),
        });
        let blended = gsk::BlendNode::new(&below, &tint, gsk::BlendMode::Multiply).upcast();
        if is_again {
            self.is_flat = true;
            self.nodes.push(blended);
        } else {
            self.nodes
                .push(gsk::ClipNode::new(&blended, &place).upcast());
            self.tinted.push(place);
        }
    }

    fn into_node(mut self) -> gsk::RenderNode {
        self.settle();
        container(self.nodes)
    }
}

fn meet(one: &graphene::Rect, other: &graphene::Rect) -> bool {
    one.intersection(other)
        .is_some_and(|common| common.width() > 0.0 && common.height() > 0.0)
}

fn container(mut nodes: Vec<gsk::RenderNode>) -> gsk::RenderNode {
    match nodes.len() {
        1 => nodes.remove(0),
        _ => gsk::ContainerNode::new(&nodes).upcast(),
    }
}

// -------------------------------------------------------------------------------- over the pages

/// Half of a white circle, and the line around it.
const HANDLE: f32 = 4.0;
const HANDLE_LINE: f32 = 1.5;

fn paint_over(snapshot: &gtk::Snapshot, over: &Over, ink: &Ink) {
    let line = |path: &gsk::Path, width: f64| {
        snapshot.append_stroke(path, &gsk::Stroke::new(width as f32), &ink.accent);
    };
    match *over {
        Over::Outline(quad) => line(&around(quad), 1.0),
        Over::Around(place) => line(&around(Quad::from(place)), 1.0),
        Over::Handle { handle, at } => {
            let circle = gsk::PathBuilder::new();
            circle.add_circle(&point(at), HANDLE);
            let circle = circle.to_path();
            let inside = match handle {
                Handle::Rotate => ink.accent,
                _ => gdk::RGBA::WHITE,
            };
            snapshot.append_fill(&circle, gsk::FillRule::Winding, &inside);
            line(&circle, f64::from(HANDLE_LINE));
        }
        Over::Guide { from, to } => {
            let path = gsk::PathBuilder::new();
            // In the middle of a pixel, so that it is of one only.
            let half = |at: f64| ((at / ink.pixel).floor() + 0.5) * ink.pixel;
            let on_pixels = |at: Point| Point::new(half(at.x), half(at.y));
            let (from, to) = (point(on_pixels(from)), point(on_pixels(to)));
            path.move_to(from.x(), from.y());
            path.line_to(to.x(), to.y());
            line(&path.to_path(), ink.pixel);
        }
        Over::Sweep(place) => {
            let mut inside = ink.accent;
            inside.set_alpha(0.15);
            snapshot.append_color(&inside, &rect(place));
            line(&around(Quad::from(place)), 1.0);
        }
    }
}

/// Where what is held would go if it were let go.
pub fn paint_target(snapshot: &gtk::Snapshot, place: Rect, accent: &gdk::RGBA) {
    let place = rect(place);
    let mut inside = *accent;
    inside.set_alpha(0.3);
    snapshot.append_color(&inside, &place);
    let outline = gsk::RoundedRect::from_rect(place, 0.0);
    snapshot.append_border(&outline, &[3.0; 4], &[*accent; 4]);
}

fn around(quad: Quad) -> gsk::Path {
    path_of([(&Path::polygon(quad.0), Matrix::IDENTITY)])
}

// ----------------------------------------------------------------------------- from ours to theirs

pub fn rect(place: Rect) -> graphene::Rect {
    let size = place.size();
    graphene::Rect::new(
        place.left as f32,
        place.top as f32,
        size.width as f32,
        size.height as f32,
    )
}

fn point(at: Point) -> graphene::Point {
    graphene::Point::new(at.x as f32, at.y as f32)
}

/// As simple as it can be: GTK takes shortcuts with what only moves and makes larger.
fn transform(by: Matrix) -> gsk::Transform {
    let transform = gsk::Transform::new().translate(&point(Point::new(by.e, by.f)));
    if by.b == 0.0 && by.c == 0.0 {
        return transform.scale(by.a as f32, by.d as f32);
    }
    transform.matrix_2d(by.a as f32, by.b as f32, by.c as f32, by.d as f32, 0.0, 0.0)
}

fn filled(path: &gsk::Path, color: &gdk::RGBA) -> gsk::RenderNode {
    let inside = path.bounds().unwrap_or_else(graphene::Rect::zero);
    let color = gsk::ColorNode::new(color, &inside);
    gsk::FillNode::new(&color, path, gsk::FillRule::Winding).upcast()
}

/// Where to draw something with cairo, on whole pixels: what is out of them is cut.
fn drawing(snapshot: &gtk::Snapshot, place: &graphene::Rect, color: &gdk::RGBA) -> cairo::Context {
    let place = place.inset_r(-1.0, -1.0).round_extents();
    let context = snapshot.append_cairo(&place);
    let part = |of: f32| f64::from(of);
    context.set_source_rgba(
        part(color.red()),
        part(color.green()),
        part(color.blue()),
        part(color.alpha()),
    );
    context
}

fn straight(from: Point, to: Point) -> gsk::Path {
    let path = gsk::PathBuilder::new();
    path.move_to(from.x as f32, from.y as f32);
    path.line_to(to.x as f32, to.y as f32);
    path.to_path()
}

pub fn solid(Color(red, green, blue): Color) -> gdk::RGBA {
    let part = |of: u8| f32::from(of) / 255.0;
    gdk::RGBA::new(part(red), part(green), part(blue), 1.0)
}

fn color_of(paint: &Paint) -> gdk::RGBA {
    let Color(red, green, blue) = paint.color;
    let part = |of: u8| f32::from(of) / 255.0;
    gdk::RGBA::new(part(red), part(green), part(blue), paint.opacity)
}

fn path_of<'a>(paths: impl IntoIterator<Item = (&'a Path, Matrix)>) -> gsk::Path {
    let builder = gsk::PathBuilder::new();
    for (path, by) in paths {
        let to = |at: Point| point(by.apply(at));
        for segment in &path.segments {
            match *segment {
                Segment::Move(at) => builder.move_to(to(at).x(), to(at).y()),
                Segment::Line(at) => builder.line_to(to(at).x(), to(at).y()),
                Segment::Curve(first, second, end) => {
                    let (first, second, end) = (to(first), to(second), to(end));
                    builder.cubic_to(
                        first.x(),
                        first.y(),
                        second.x(),
                        second.y(),
                        end.x(),
                        end.y(),
                    );
                }
                Segment::Close => builder.close(),
            }
        }
    }
    builder.to_path()
}
