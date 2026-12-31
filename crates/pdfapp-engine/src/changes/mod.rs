//! Changes what is already on the pages of a document: its lines of text and its images.
//!
//! Each page is read once, and all its changes are made on the original: none sees what another one
//! did. What changes a piece writes nothing: it says to [`Out`] which bytes take the place of which
//! others. Then each page is written once, with all its changes.

mod check;
#[cfg(test)]
mod check_tests;
mod hid;
mod ink;
#[cfg(test)]
mod ink_tests;
pub mod letters;
mod line;
#[cfg(test)]
mod line_tests;
mod marks;
mod near;
mod out;
mod picture;
mod show;
mod sight;
#[cfg(test)]
mod sight_tests;
#[cfg(test)]
mod tests;
mod uses;
mod way;
#[cfg(test)]
mod whole_tests;
mod write;

use std::collections::{BTreeMap, HashSet};

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Change, EditList, Fonts, PageKey, Piece, Rect, Warning};
use qpdf::QPdf;

pub use self::out::Out;
use self::uses::Uses;
use crate::content::ContentReader;
use crate::content::pieces::{Original, Pieces};
use crate::document;
use crate::edits::{self, Shared, place};

/// Makes the changes, and gives the pages that have them, from 0. What is added to the same pages
/// is written after, and so is seen over them.
pub fn apply(
    shared: &mut Shared,
    changes: &[Change],
    progress: &mut dyn FnMut(u32),
) -> Result<Vec<u32>, PdfError> {
    check(changes)?;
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
        let (mut lines, mut pictures) = (Vec::new(), Vec::new());
        for (index, change) in changes {
            let (piece, original) = found(&pieces, index, change)?;
            match original {
                Original::Line(line) => lines.push((index, &**line, &change.to)),
                Original::Images(images) => pictures.push((&images[..], piece, &change.to)),
            }
        }
        let mut places = line::places(&content, &lines, shared.fonts)?;
        sight::settle(shared, page, &content, &lines, &pictures, &mut places)?;
        let mut out = Out::new(shared, &content);
        let moves = lines.iter().zip(&places);
        line::write(
            &content,
            moves.map(|((_, line, _), to)| (*line, to.as_ref())),
            &mut out,
        )?;
        picture::change(&content, &pictures, &mut out)?;
        let asked = line::asked(&lines, &places);
        removed.append(&mut out.removed_images);
        write::page(pdf, page, &content, out, &mut uses)?;
        if !asked.is_empty() {
            for font in shared.describe_fonts()? {
                reader.forget_font(font);
            }
            let now = reader.page(key.0)?;
            check::check(&content, &now, &asked, shared.fonts)
                .map_err(|(index, why)| not_possible(index, why))?;
        }
        done.push(key.0);
        progress(done.len() as u32);
    }
    picture::after_all(pdf, &removed)?;
    Ok(done)
}

/// Refuses what means nothing, as a text on more lines. The tool that saves has done it already.
fn check(changes: &[Change]) -> Result<(), PdfError> {
    let list = EditList::new(Vec::new()).with_changes(changes.to_vec());
    list.validate()
        .map_err(|error| PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits"))
}

/// What will not come out as a person expects, in the changes of a page.
pub fn foresee(pdf: &QPdf, page: u32, changes: &[Change]) -> Result<Vec<Warning>, PdfError> {
    check(changes)?;
    let content = ContentReader::new(pdf)?.page(page)?;
    let pieces = Pieces::of(&content);
    let fonts = Fonts::new();
    let (mut lines, mut images) = (Vec::new(), HashSet::new());
    let mut warnings = Vec::new();
    for (index, change) in changes.iter().enumerate() {
        let (_, original) = found(&pieces, index, change)?;
        match original {
            Original::Line(line) => lines.push((index, &**line, &change.to)),
            Original::Images(all) => images.extend(all.iter().copied()),
        }
    }
    let page = &document::pages(pdf)?[page as usize];
    let from_view = place::reverse(content.to_view);
    let above = edits::boxes_above(page).into_iter();
    let above: Vec<Rect> = above
        .filter_map(|one| place::around(from_view, one))
        .collect();
    let mut places = line::places(&content, &lines, &fonts)?;
    let files = BTreeMap::new();
    let shared = Shared::new(pdf, &fonts, &files);
    sight::settle(&shared, page, &content, &lines, &[], &mut places)?;
    let foreseen = line::foresee(&content, &lines, &places, &images, &above, &fonts);
    for ((index, ..), surprises) in lines.iter().zip(foreseen) {
        let piece = changes[*index].piece;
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
        let detail = format!("change {}: something else is there", index + 1);
        return Err(PdfError::new(ErrorCode::FileChanged, detail));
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

/// It could be written, and would not come out as it must.
fn not_possible(index: usize, why: &str) -> PdfError {
    let number = index + 1;
    PdfError::new(
        ErrorCode::ChangeNotPossible,
        format!("change {number}: {why}"),
    )
    .arg(number)
}
