//! Looks at a result as a reader does, to find what was added. A page can be broken in ways that no
//! rule here foresees: what is added must never be lost in silence.

use std::path::Path;

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use pdfapp_page::Rect;
use pdfium_render::prelude::{PdfPageObjectCommon, PdfPageObjectType, PdfPageObjectsCommon};

use crate::render::{self, Reading};

/// Something that was added to a page, as a reader finds it.
#[derive(Clone, Debug)]
pub struct Shown {
    pub kind: PdfPageObjectType,
    /// Where it must be. `None` when it has nothing to see, as a line made of spaces.
    pub place: Option<Around>,
}

/// A box in the units of the page, with some room for how a reader measures it.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    pub most: Rect,
    pub least: Rect,
}

impl Around {
    pub fn new(place: Rect, room: f64) -> Around {
        let center = place.center();
        // Something thinner than the room becomes a line, or a point.
        let least = Rect::new(
            (place.left + room).min(center.x),
            (place.top + room).min(center.y),
            (place.right - room).max(center.x),
            (place.bottom - room).max(center.y),
        );
        Around {
            most: place.grown(room),
            least,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    InPlace,
    /// Something of that kind, partly there.
    Near,
    Elsewhere,
}

fn is_inside(inner: Rect, outer: Rect) -> bool {
    outer.and(inner) == outer
}

fn compare(kind: PdfPageObjectType, found: Rect, place: Around) -> Found {
    let Around { most, least } = place;
    // PDFium measures every line as if its joins were pointed: where a round one turns back, its box
    // goes hundreds of points away. It is never smaller than what is painted.
    let is_larger = kind == PdfPageObjectType::Path && is_inside(least, found);
    if is_inside(found, most) || is_larger {
        return Found::InPlace;
    }
    let touches = found.left <= most.right
        && most.left <= found.right
        && found.top <= most.bottom
        && most.top <= found.bottom;
    if touches {
        Found::Near
    } else {
        Found::Elsewhere
    }
}

/// Looks for what was added at the end of each page, and gives the number of pages where some of
/// it is not where it was put: that can be how the reader measures, and is only to be told. It fails
/// when some of it is not there at all, or when all of it is elsewhere: that file would have lost
/// something. `original` has the password of the result too.
pub fn check(
    result: &Path,
    original: &InputFile,
    pages: &[(u32, Vec<Shown>)],
) -> Result<u32, PdfError> {
    if pages.is_empty() {
        return Ok(0);
    }
    let result = InputFile {
        path: result.to_owned(),
        password: original.password.clone(),
    };
    // What PDFium cannot open, it could not open before either.
    let document = match render::load(&result, Reading::AsItIs) {
        Err(error) if error.code != ErrorCode::RendererUnavailable => return Ok(0),
        document => document?,
    };
    let mut uncertain = 0;
    for (index, added) in pages {
        let Ok(page) = document.pages().get(*index as _) else {
            continue;
        };
        let lost = || super::not_editable(*index, "what was added is not found");
        let objects = page.objects();
        let first = objects
            .len()
            .checked_sub(added.len() as _)
            .ok_or_else(lost)?;
        let mut found = Vec::new();
        for (index, added) in (first..objects.len()).zip(added) {
            let object = objects.get(index).map_err(|_| lost())?;
            if object.object_type() != added.kind {
                return Err(lost());
            }
            let Some(place) = added.place else { continue };
            // A reader that cannot measure it has read it all the same.
            found.push(object.bounds().map_or(Found::Near, |found| {
                let sides = [found.left(), found.bottom(), found.right(), found.top()];
                let [left, bottom, right, top] = sides.map(|side| f64::from(side.value));
                compare(added.kind, Rect::new(left, bottom, right, top), place)
            }));
        }
        if !found.is_empty() && found.iter().all(|one| *one == Found::Elsewhere) {
            return Err(lost());
        }
        uncertain += u32::from(found.iter().any(|one| *one != Found::InPlace));
    }
    Ok(uncertain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_far_from_its_place_is_elsewhere() {
        let place = Around::new(Rect::new(100.0, 100.0, 200.0, 120.0), 6.0);
        let path = |found| compare(PdfPageObjectType::Path, found, place);
        assert_eq!(path(Rect::new(95.0, 99.0, 203.0, 125.0)), Found::InPlace);
        // As PDFium says of a line that turns back.
        assert_eq!(path(Rect::new(90.0, -268.0, 203.0, 125.0)), Found::InPlace);
        assert_eq!(path(Rect::new(150.0, 110.0, 250.0, 130.0)), Found::Near);
        assert_eq!(
            path(Rect::new(150.0, 310.0, 250.0, 330.0)),
            Found::Elsewhere
        );
        let image = Rect::new(90.0, -268.0, 203.0, 125.0);
        let found = compare(PdfPageObjectType::Image, image, place);
        assert_eq!(found, Found::Near, "only a line is measured larger");
        // Thinner than the room.
        let dot = Around::new(Rect::new(10.0, 10.0, 11.0, 10.0), 6.0);
        assert_eq!((dot.least.left, dot.least.right), (10.5, 10.5));
    }
}
