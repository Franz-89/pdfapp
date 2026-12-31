//! Changes what is already on the pages of a document: its lines of text and its images.
//!
//! Each page is read once, and all its changes are made on the original: none sees what another one
//! did. What changes a piece writes nothing: it says to [`Out`] which bytes take the place of which
//! others. Then each page is written once, with all its changes.

mod alone;
mod check;
#[cfg(test)]
mod check_tests;
mod follow;
#[cfg(test)]
mod follow_tests;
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
mod reach;
mod show;
mod sight;
#[cfg(test)]
mod sight_tests;
#[cfg(test)]
mod tests;
mod under;
mod uses;
mod way;
#[cfg(test)]
mod whole_tests;
#[cfg(test)]
mod word_tests;
mod write;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use pdfapp_core::{ErrorCode, PdfError};
use pdfapp_page::{Change, EditList, Fonts, PageKey, Piece, Rect, Surprise, To, Warning};
use qpdf::QPdf;

pub use self::alone::alone;
pub use self::out::Out;
use self::uses::Uses;
use crate::assemble::object::Id;
use crate::content::lines::Line;
use crate::content::pieces::{Original, Pieces};
use crate::content::{ContentReader, PageContent};
use crate::document;
use crate::edits::{self, Shared, place};

/// What came of the changes.
#[derive(Default)]
pub struct Applied {
    /// The pages that have them, from 0.
    pub pages: Vec<u32>,
    /// How many images that were deleted or replaced are still in the file.
    pub staying: u32,
    /// How long the contents of the pages are, unpacked.
    pub read: usize,
}

/// Makes the changes. What is added to the same pages is written after, and so is seen over them.
pub fn apply(
    shared: &mut Shared,
    changes: &[Change],
    progress: &mut dyn FnMut(u32),
) -> Result<Applied, PdfError> {
    check(changes)?;
    let mut by_page: BTreeMap<PageKey, Vec<(usize, &Change)>> = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        let of_page = by_page.entry(change.piece.page).or_default();
        of_page.push((index, change));
    }
    if by_page.is_empty() {
        return Ok(Applied::default());
    }
    let pdf = shared.pdf;
    let pages = document::pages(pdf)?;
    let mut reader = ContentReader::new(pdf)?;
    let mut uses = Uses::default();
    // The images that were taken away, those of them that must stay, and the forms that have a copy.
    let mut removed: HashSet<Id> = HashSet::new();
    let mut kept: HashSet<Id> = HashSet::new();
    let mut originals: HashSet<Id> = HashSet::new();
    let mut done = Vec::with_capacity(by_page.len());
    let mut read = 0;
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
        read += content
            .streams
            .iter()
            .map(|one| one.bytes.len())
            .sum::<usize>();
        let pieces = Pieces::of(&content);
        let (mut lines, mut pictures) = (Vec::new(), Vec::new());
        for (index, change) in changes {
            let (piece, original) = found(&pieces, index, change)?;
            match original {
                Original::Line(line) => lines.push((index, &**line, &change.to)),
                Original::Images(images) => pictures.push((&images[..], piece, &change.to)),
            }
        }
        let count = lines.len();
        under::add_copies(&pieces, &mut lines);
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
        let images = std::mem::take(&mut out.removed_images);
        let untold = std::mem::take(&mut out.untold);
        let copied = write::page(pdf, page, &content, out, &mut uses)?;
        picture::forget_tags(pdf, &content, &untold, &copied.runs);
        let moved = line::moved(&lines[..count], &places);
        originals.extend(follow::follow(
            pdf,
            page,
            &content,
            &under::seen(&pieces),
            &moved,
        ));
        if content.is_complete {
            originals.extend(copied.originals);
        } else {
            // What was not read can need them.
            kept.extend(&images);
        }
        removed.extend(images);
        let asked = line::asked(&lines, &places);
        if !asked.is_empty() {
            for font in shared.describe_fonts()? {
                reader.forget_font(font);
            }
            let now = reader.page(key.0)?;
            // An image that a person puts over a line hides it because they want so.
            let has_images = pictures.is_empty();
            check::check(&content, &now, &asked, has_images, shared.fonts)
                .map_err(|(index, why)| not_possible(index, why))?;
        }
        done.push(key.0);
        progress(done.len() as u32);
    }
    if let Some(root) = pdf.get_root() {
        // As for a page: what programs keep of the document as it was.
        root.remove("/PieceInfo");
    }
    // The same picture can be in the file twice, and only one was drawn there.
    let copies = reach::copies(pdf, &removed);
    let can_go = |object: &Id| !kept.contains(copies.get(object).unwrap_or(object));
    let objects = removed.iter().chain(&originals).chain(copies.keys());
    let objects = objects.copied().filter(can_go).collect();
    let needed = reach::let_go(pdf, &objects)?;
    let of_copies = needed.iter().filter_map(|object| copies.get(object));
    let stays: HashSet<&Id> = kept.iter().chain(&needed).chain(of_copies).collect();
    Ok(Applied {
        pages: done,
        staying: removed.iter().filter(|image| stays.contains(image)).count() as u32,
        read,
    })
}

/// Refuses what means nothing, as a text on more lines. The tool that saves has done it already.
fn check(changes: &[Change]) -> Result<(), PdfError> {
    let list = EditList::new(Vec::new()).with_changes(changes.to_vec());
    list.validate()
        .map_err(|error| PdfError::new(ErrorCode::InvalidOption, error.to_string()).arg("edits"))
}

/// What will not come out as a person expects of the changes of a page, from 0. Nothing is written.
pub fn foresee(pdf: &QPdf, page: u32, changes: &[Change]) -> Result<Vec<Warning>, PdfError> {
    check(changes)?;
    let content = ContentReader::new(pdf)?.page(page)?;
    let pieces = Pieces::of(&content);
    let fonts = Fonts::new();
    // Each kind is looked at together, with the places among the changes.
    let (mut lines, mut pictures) = (Vec::new(), Vec::new());
    let (mut of_pictures, mut touched) = (Vec::new(), HashSet::new());
    for (index, change) in changes.iter().enumerate() {
        let (piece, original) = found(&pieces, index, change)?;
        match original {
            Original::Line(line) => lines.push((index, &**line, &change.to)),
            Original::Images(images) => {
                touched.extend(images.iter().copied());
                of_pictures.push(index);
                pictures.push((&images[..], piece, &change.to));
            }
        }
    }
    let page = &document::pages(pdf)?[page as usize];
    let from_view = place::reverse(content.to_view);
    let above = edits::boxes_above(page).into_iter();
    let above: Vec<Rect> = above
        .filter_map(|one| place::around(from_view, one))
        .collect();
    let mut foreseen = vec![Vec::new(); changes.len()];
    let count = lines.len();
    under::add_copies(&pieces, &mut lines);
    let mut places = line::places(&content, &lines, &fonts)?;
    let files = BTreeMap::new();
    let mut shared = Shared::new(pdf, &fonts, &files);
    sight::settle(&shared, page, &content, &lines, &pictures, &mut places)?;
    let of_lines = line::foresee(&content, &lines, &places, &touched, &above, &fonts);
    let moved = line::moved(&lines[..count], &places);
    let notes = follow::left_behind(page, &content, &under::seen(&pieces), &moved);
    let mut uses = Uses::default();
    let mut out = Out::new(&mut shared, &content);
    let moves = lines.iter().zip(&places);
    line::write(
        &content,
        moves.map(|((_, line, _), to)| (*line, to.as_ref())),
        &mut out,
    )?;
    let said = picture::still_said(pdf, &content, &out.untold);
    let of_lines = lines[..count].iter().zip(of_lines);
    for (at, ((index, line, to), mut surprises)) in of_lines.enumerate() {
        if notes.contains(&at) {
            surprises.push(Surprise::NoteStays);
        }
        let is_said = || {
            let mut said = said.iter();
            said.any(|said| picture::shares_words(said, &line.text))
                || under::has_other_copy(&pieces, line)
        };
        if says_less(to) && (is_said() || is_elsewhere(pdf, &content, line, &mut uses)?) {
            surprises.push(Surprise::StaysElsewhere);
        }
        foreseen[*index] = surprises;
    }
    let all = picture::foresee(pdf, &content, &pictures)?;
    for (index, surprises) in of_pictures.into_iter().zip(all) {
        foreseen[index] = surprises;
    }
    let of_each = changes.iter().zip(foreseen);
    let warnings = of_each.flat_map(|(change, surprises)| {
        let piece = change.piece;
        surprises
            .into_iter()
            .map(move |what| Warning { piece, what })
    });
    Ok(warnings.collect())
}

/// Whether what a line said is not wanted any more.
fn says_less(to: &To) -> bool {
    match to {
        To::Gone => true,
        To::Line(change) => change.text.is_some(),
        To::Picture(_) => false,
    }
}

/// Whether a form with a line stays in the file, because something else draws it too.
fn is_elsewhere(
    pdf: &QPdf,
    page: &PageContent,
    line: &Line,
    uses: &mut Uses,
) -> Result<bool, PdfError> {
    let letters = line.all_letters().map(|one| &page.letters[one as usize]);
    let runs: BTreeSet<u32> = letters.map(|one| page.show(one).at.run).collect();
    let mut forms = HashSet::new();
    let mut places = Vec::new();
    for run in runs {
        if write::is_shared(pdf, page, run, uses)? {
            forms.extend(page.stream_of(run).object);
            places.extend(page.runs[run as usize].drawn_by);
        }
    }
    if forms.is_empty() || !page.is_complete {
        return Ok(!forms.is_empty());
    }
    Ok(!picture::staying(pdf, page, &places, forms)?.is_empty())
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

/// It could be written, and would not come out as it must.
fn not_possible(index: usize, why: &str) -> PdfError {
    let number = index + 1;
    PdfError::new(
        ErrorCode::ChangeNotPossible,
        format!("change {number}: {why}"),
    )
    .arg(number)
}
