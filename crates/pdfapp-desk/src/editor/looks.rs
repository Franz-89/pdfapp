//! What each object looks like, computed once and kept while the object stays the same.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pdfapp_page::{
    Content, Draw, Fonts, Object, ObjectId, Placement, Point, Rect, Size, TextLayout, covered,
    draw_laid_out, drawn_bounds,
};

/// What to draw for an object, on its page. It never changes: an app can keep its own form of it,
/// such as the paths of its system, by `id`.
#[derive(Debug)]
pub struct Look {
    /// No other look of this program has it.
    pub id: u64,
    pub draws: Vec<Draw>,
    /// All that is painted is inside. `None` when nothing is.
    pub bounds: Option<Rect>,
    /// Of a line that is being drawn: the parts that it shows, each with a number and its bounds. The same
    /// parts look the same in one look or in many.
    pub(super) parts: Vec<(u64, Rect)>,
}

/// The same one, and not only one that looks the same.
impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        self.id == other.id
    }
}

fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Look {
    pub(crate) fn new(draws: Vec<Draw>, fonts: &Fonts) -> Arc<Look> {
        Arc::new(Look {
            id: next_number(),
            bounds: drawn_bounds(&draws, fonts),
            draws,
            parts: Vec::new(),
        })
    }

    /// Of a new part of a line that is being drawn.
    pub(super) fn of_part(draws: Vec<Draw>) -> Arc<Look> {
        // There are no letters in it.
        let bounds = drawn_bounds(&draws, super::fonts());
        let id = next_number();
        Arc::new(Look {
            id,
            draws,
            bounds,
            parts: bounds.map(|bounds| (id, bounds)).into_iter().collect(),
        })
    }

    /// These draws show the same as all these looks.
    pub(super) fn in_place_of<'a>(
        looks: impl Iterator<Item = &'a Arc<Look>>,
        draws: Vec<Draw>,
    ) -> Arc<Look> {
        let parts: Vec<(u64, Rect)> = looks.flat_map(|look| look.parts.clone()).collect();
        Arc::new(Look {
            id: next_number(),
            draws,
            bounds: parts.iter().map(|(_, bounds)| *bounds).reduce(Rect::and),
            parts,
        })
    }
}

/// A look, and how far from there it is drawn, in points of the page: an object that is only moved
/// keeps its look.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub look: Arc<Look>,
    pub by: Point,
}

struct Known {
    object: Arc<Object>,
    look: Arc<Look>,
    /// Where the object was when the look was made.
    made_at: Point,
    layout: Option<Arc<TextLayout>>,
    is_covered: Option<bool>,
    /// The same with its thin lines as wide as a pixel, for the last sizes of a pixel.
    wide: Vec<(f64, Arc<Look>)>,
}

/// The pages in the window have a size of the pixel, and their small pictures have others.
const MOST_WIDE: usize = 4;

/// The same with no line thinner than this, or `None` when there is none.
///
/// Every program paints a [`Draw::Stroke`] of a saved file at least one pixel wide, and here it would be
/// paler. An outline that is a [`Draw::Fill`] becomes paler in a saved file too, and stays as it is.
pub(super) fn widened(draws: &[Draw], least: f64) -> Option<Vec<Draw>> {
    let is_thin = |draw: &Draw| match draw {
        Draw::Stroke { width, .. } => *width < least,
        Draw::Group { draws, .. } => widened(draws, least).is_some(),
        _ => false,
    };
    if !draws.iter().any(is_thin) {
        return None;
    }
    let mut draws = draws.to_vec();
    for draw in &mut draws {
        match draw {
            Draw::Stroke { width, .. } => *width = width.max(least),
            Draw::Group { draws, .. } => {
                if let Some(wide) = widened(draws, least) {
                    *draws = wide;
                }
            }
            _ => {}
        }
    }
    Some(draws)
}

#[derive(Default)]
pub(crate) struct Looks(RefCell<HashMap<ObjectId, Known>>);

/// All but where they are.
fn is_same_but_moved(one: &Object, other: &Object) -> bool {
    let placed = |object: &Object| Placement {
        center: Point::default(),
        ..object.placement
    };
    placed(one) == placed(other) && one.opacity == other.opacity && one.content == other.content
}

/// Texts are laid out again only when this is different.
fn has_same_lines(one: &Object, other: &Object) -> bool {
    one.placement.size.width == other.placement.size.width && one.content == other.content
}

impl Looks {
    /// As it is seen where a pixel is this large, in points of the page.
    pub fn seen(&self, object: &Arc<Object>, pixel: f64, fonts: &Fonts) -> Placed {
        let placed = self.of(object, fonts);
        let mut known = self.0.borrow_mut();
        let Some(known) = known.get_mut(&object.id) else {
            return placed;
        };
        if let Some((_, look)) = known.wide.iter().find(|(size, _)| *size == pixel) {
            let look = look.clone();
            return Placed { look, ..placed };
        }
        let Some(draws) = widened(&placed.look.draws, pixel) else {
            return placed;
        };
        let look = Look::new(draws, fonts);
        if known.wide.len() == MOST_WIDE {
            known.wide.remove(0);
        }
        known.wide.push((pixel, look.clone()));
        Placed { look, ..placed }
    }

    pub fn of(&self, object: &Arc<Object>, fonts: &Fonts) -> Placed {
        let mut known = self.0.borrow_mut();
        let old = known.get_mut(&object.id);
        if let Some(old) = old {
            let is_same = Arc::ptr_eq(&old.object, object);
            if is_same || is_same_but_moved(&old.object, object) {
                if !is_same {
                    old.object = object.clone();
                    old.is_covered = None;
                }
                return Placed {
                    look: old.look.clone(),
                    by: object.placement.center - old.made_at,
                };
            }
        }
        let layout =
            match &object.content {
                Content::Text(text) => {
                    let old = known.get(&object.id);
                    let same = old.filter(|old| has_same_lines(&old.object, object));
                    let known = same.and_then(|old| old.layout.clone());
                    Some(known.unwrap_or_else(|| {
                        Arc::new(fonts.layout(text, object.placement.size.width))
                    }))
                }
                _ => None,
            };
        let draws = match &layout {
            Some(layout) => draw_laid_out(object, layout, fonts),
            None => pdfapp_page::draw(object, fonts),
        };
        let look = Look::new(draws, fonts);
        known.insert(
            object.id,
            Known {
                object: object.clone(),
                look: look.clone(),
                made_at: object.placement.center,
                layout,
                is_covered: None,
                wide: Vec::new(),
            },
        );
        Placed {
            look,
            by: Point::default(),
        }
    }

    /// Whether something that a PDF draws over its pages hides a part of it.
    pub fn is_covered(&self, object: &Arc<Object>, above: &[Rect], fonts: &Fonts) -> bool {
        if above.is_empty() {
            return false;
        }
        let Placed { look, by } = self.of(object, fonts);
        let mut known = self.0.borrow_mut();
        let Some(known) = known.get_mut(&object.id) else {
            return false;
        };
        *known.is_covered.get_or_insert_with(|| {
            // The exact answer lays out the text: most objects are far from every field.
            let near: Vec<Rect> = match look.bounds.map(|bounds| bounds.moved(by)) {
                Some(bounds) => above
                    .iter()
                    .filter(|other| {
                        other.left <= bounds.right
                            && bounds.left <= other.right
                            && other.top <= bounds.bottom
                            && bounds.top <= other.bottom
                    })
                    .copied()
                    .collect(),
                None => Vec::new(),
            };
            let one = std::slice::from_ref(&**object);
            !near.is_empty() && !covered(one, object.page, &near, fonts).is_empty()
        })
    }

    /// The fields and annotations are known only now.
    pub fn forget_covered(&self) {
        for known in self.0.borrow_mut().values_mut() {
            known.is_covered = None;
        }
    }

    pub fn keep_only(&self, is_there: impl Fn(ObjectId) -> bool) {
        self.0.borrow_mut().retain(|id, _| is_there(*id));
    }
}

/// How large a picture is on a page at first: as large as it says of itself, and never more than a
/// part of the page.
pub(crate) fn fitting(natural: Size, page: Size) -> Size {
    const PART: f64 = 0.6;
    let scale = (page.width * PART / natural.width)
        .min(page.height * PART / natural.height)
        .min(1.0);
    Size::new(natural.width * scale, natural.height * scale)
}
