//! Changes what is already on the pages of a document: its lines of text and its images.
//!
//! Each page is read once, and all its changes are made on the original: none sees what another one
//! did. What changes a piece writes nothing: it says to [`Out`] which bytes take the place of which
//! others. Then each page is written once, with all its changes.

mod alone;
mod ink;
pub mod letters;
mod line;
#[cfg(test)]
mod line_tests;
mod marks;
mod out;
mod picture;
mod show;
#[cfg(test)]
mod tests;
mod uses;
mod write;

use std::collections::BTreeMap;

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Change, Fonts, PageKey, Piece, Warning};
use qpdf::QPdf;

pub use self::alone::alone;
pub use self::out::Out;
use self::uses::Uses;
use crate::content::ContentReader;
use crate::content::pieces::{Original, Pieces};
use crate::document;
use crate::edits::Shared;

/// Makes the changes, and gives the pages that have them, from 0. What is added to the same pages
/// is written after, and so is seen over them.
pub fn apply(
    shared: &mut Shared,
    changes: &[Change],
    progress: &mut dyn FnMut(u32),
) -> Result<Vec<u32>, PdfError> {
    let mut by_page: BTreeMap<PageKey, Vec<(usize, &Change)>> = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        let of_page = by_page.entry(change.piece.page).or_default();
        of_page.push((index, change));
    }
    if by_page.is_empty() {
        return Ok(Vec::new());
    }
    let pdf = shared.pdf;
    let pages = document::pages(pdf)?;
    let mut reader = ContentReader::new(pdf)?;
    let mut uses = Uses::default();
    let mut removed = Vec::new();
    let mut done = Vec::with_capacity(by_page.len());
    for (key, changes) in by_page {
        let Some(page) = pages.get(key.0 as usize) else {
            let (number, first) = (u64::from(key.0) + 1, changes[0].0 + 1);
            let detail = format!("change {first} is on page {number} of {}", pages.len());
            return Err(PdfError::new(ErrorCode::ObjectPageOutOfRange, detail)
                .arg(number)
                .arg(pages.len())
                .arg(first));
        };
        let content = reader.page(key.0)?;
        let pieces = Pieces::of(&content);
        let mut out = Out::new(shared, &content);
        let (mut lines, mut pictures) = (Vec::new(), Vec::new());
        for (index, change) in changes {
            let (piece, original) = found(&pieces, index, change)?;
            match original {
                Original::Line(line) => lines.push((index, &**line, &change.to)),
                Original::Images(images) => pictures.push((&images[..], piece, &change.to)),
            }
        }
        line::change(&content, &lines, &mut out)?;
        picture::change(&content, &pictures, &mut out)?;
        removed.append(&mut out.removed_images);
        write::page(pdf, page, &content, out, &mut uses)?;
        done.push(key.0);
        progress(done.len() as u32);
    }
    picture::after_all(pdf, &removed)?;
    Ok(done)
}

/// What will not come out as a person expects, in the changes of a page.
pub fn foresee(pdf: &QPdf, page: u32, changes: &[Change]) -> Result<Vec<Warning>, PdfError> {
    let content = ContentReader::new(pdf)?.page(page)?;
    let pieces = Pieces::of(&content);
    let fonts = Fonts::new();
    let mut warnings = Vec::new();
    for (index, change) in changes.iter().enumerate() {
        let (piece, original) = found(&pieces, index, change)?;
        let surprises = match original {
            Original::Line(line) => line::foresee(&content, line, &change.to, index, &fonts)?,
            Original::Images(_) => Vec::new(),
        };
        let piece = piece.id;
        warnings.extend(surprises.into_iter().map(|what| Warning { piece, what }));
    }
    Ok(warnings)
}

/// The piece that a change is about, if it is still the one that was changed.
fn found<'a>(
    pieces: &'a Pieces,
    index: usize,
    change: &Change,
) -> Result<(&'a Piece, &'a Original), PdfError> {
    let original = pieces.originals.get(change.piece.index as usize);
    let piece = pieces.seen.find(change.piece).zip(original);
    let Some((piece, original)) = piece.filter(|(piece, _)| change.is_about(piece)) else {
        return Err(not_there(index));
    };
    if !piece.accepts(&change.to) {
        return Err(refused(index, "it cannot be done with this piece"));
    }
    Ok((piece, original))
}

/// The apps do not offer what cannot be done: this is for a list that someone else wrote.
fn refused(index: usize, why: &str) -> PdfError {
    let detail = format!("change {}: {why}", index + 1);
    PdfError::new(ErrorCode::InvalidOption, detail).arg("edits")
}

/// Something else is where the piece of a change was.
pub(crate) fn not_there(index: usize) -> PdfError {
    let detail = format!("change {}: something else is there", index + 1);
    PdfError::new(ErrorCode::FileChanged, detail)
}
