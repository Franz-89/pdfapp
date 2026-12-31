//! The large pages of a document that is being edited: what the window needs to know of them.
//!
//! What is on the pages, and what the pointer and the keys do there, is decided by
//! [`pdfapp_desk::editor`]. The window passes on what the person does, as a [`Hand`], and draws
//! the [`Frame`] it is given. The points of both start at the corner of the board.

use std::collections::BTreeSet;
use std::sync::Arc;

use pdfapp_desk::editor::{Damage, Editor, Frame, Look, Mark, Picture, Pointer, Screen};
use pdfapp_page::{Draw, ImageRef, Point as At};

use super::app::Held;
use super::element::Id;
use super::geometry::{Point, Rect, rect};
use super::palette::Color;

/// The element where the pages are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    /// The thing on a page that the keys are for, when there is one: who listens hears that the
    /// keyboard is there.
    pub current: Option<Id>,
}

/// The pixels of the images that were added.
#[derive(Clone, Debug, Default)]
pub struct Images(Vec<(ImageRef, Arc<Picture>)>);

impl PartialEq for Images {
    fn eq(&self, other: &Images) -> bool {
        let numbers = |images: &Images| -> Vec<(ImageRef, u64)> {
            let images = images.0.iter();
            images
                .map(|(image, picture)| (*image, picture.id))
                .collect()
        };
        numbers(self) == numbers(other)
    }
}

impl Images {
    /// Those that some marks need.
    pub fn of<'a>(editor: &Editor, marks: impl IntoIterator<Item = &'a Mark>) -> Images {
        fn find(draws: &[Draw], found: &mut BTreeSet<ImageRef>) {
            for draw in draws {
                match draw {
                    Draw::Image { image, .. } => {
                        found.insert(*image);
                    }
                    Draw::Group { draws, .. } => find(draws, found),
                    _ => {}
                }
            }
        }
        let mut found = BTreeSet::new();
        for mark in marks {
            if let Mark::Object { look, .. } = mark {
                find(&look.draws, &mut found);
            }
        }
        let images = found.into_iter();
        Images(
            images
                .filter_map(|image| Some((image, editor.picture(image)?)))
                .collect(),
        )
    }

    /// Of a signature, which has at most one, and is not on a page.
    pub fn for_signature(look: &Look, picture: Option<Arc<Picture>>) -> Images {
        let image = look.draws.iter().find_map(|draw| match draw {
            Draw::Image { image, .. } => Some(*image),
            _ => None,
        });
        Images(image.zip(picture).into_iter().collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, image: ImageRef) -> Option<&Arc<Picture>> {
        let found = self.0.iter().find(|(one, _)| *one == image);
        found.map(|(_, picture)| picture)
    }
}

/// What is on a board now.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub frame: Frame,
    pub images: Images,
    /// Of the text being written, and of its caret.
    pub ink: Color,
    /// How large all the pages are together, and how far they are scrolled.
    pub content: (f32, f32),
    pub scroll: (f32, f32),
}

/// What a person does on a board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    Press(Pointer),
    Move(Pointer),
    Release(Pointer),
    /// What was going on is over, and leaves nothing.
    GiveUp,
    /// So far to the right and down, with the wheel or on a touchpad.
    Wheel {
        x: f64,
        y: f64,
        at: At,
        held: Held,
    },
    /// Two fingers: so many times larger, around a point, and so far to the right and down.
    Pinch {
        factor: f64,
        at: At,
        x: f64,
        y: f64,
    },
    /// A finger comes down again, in a moment and in the same place: it can be the start of a press
    /// as any other.
    SecondTap(Pointer),
    /// The bars.
    ScrollTo(f64, f64),
    /// What is dragged is out of the board, and time passes.
    Wait,
    /// The menu was asked for at a point.
    Menu(At),
}

impl Hand {
    /// Only what is on the board changes while it goes on: the rest of the window can wait.
    pub fn is_passing(&self) -> bool {
        !matches!(
            self,
            Hand::Press(_) | Hand::SecondTap(_) | Hand::Release(_) | Hand::GiveUp | Hand::Menu(_)
        )
    }
}

impl Seen {
    /// The place of the window to draw again when `before` was on the board, which is at `place`.
    /// Nothing when it is all the same.
    pub fn changes_from(&self, before: Option<&Seen>, place: Rect) -> Vec<Rect> {
        let Some(before) = before else {
            return vec![place];
        };
        match self.frame.changes_from(&before.frame) {
            // The bars too.
            Damage::Everything => vec![place],
            _ if self.content != before.content || self.scroll != before.scroll => vec![place],
            // One that has just been read.
            _ if self.images != before.images => vec![place],
            Damage::Nothing => Vec::new(),
            Damage::Parts(parts) => {
                let parts = parts.into_iter().map(|part| {
                    let part = from_page(part);
                    let moved = rect(part.x + place.x, part.y + place.y, part.width, part.height);
                    moved.intersect(&place)
                });
                parts.filter(|part| !part.is_empty()).collect()
            }
        }
    }
}

pub fn from_page(place: pdfapp_page::Rect) -> Rect {
    rect(
        place.left as f32,
        place.top as f32,
        (place.right - place.left) as f32,
        (place.bottom - place.top) as f32,
    )
}

/// A point of the window, for the board that is at `place`.
pub fn on_board(at: Point, place: Rect) -> At {
    At::new(f64::from(at.x - place.x), f64::from(at.y - place.y))
}

/// The board as large as this, on a screen with so many pixels in a point.
pub fn screen(place: Rect, scale: f32) -> Screen {
    Screen {
        width: f64::from(place.width),
        height: f64::from(place.height),
        pixels: f64::from(scale),
        // A point is a 72nd of an inch, and here an inch is 96.
        per_point: 96.0 / 72.0,
    }
}
