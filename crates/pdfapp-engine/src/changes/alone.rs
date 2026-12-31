//! Leaves one piece of a page, with what gives it its looks: what crops it, its opacity, its mask.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use pdfapp_core::PdfError;
use pdfapp_page::{Fonts, PageKey, PieceId, Quad, Rect};
use qpdf::QPdf;

use super::show::{self, ShowChange};
use super::uses::Uses;
use super::{Out, not_there, write};
use crate::content::pieces::{Original, Pieces};
use crate::content::{At, ContentReader, PageContent};
use crate::document;
use crate::edits::{Shared, place};

/// `piece` is its place among those of the page. The page becomes as large as
/// [`pdfapp_page::Piece::drawn_place`], and loses its annotations.
pub fn alone(pdf: &QPdf, page: u32, piece: u32) -> Result<(), PdfError> {
    let pages = document::pages(pdf)?;
    let content = ContentReader::new(pdf)?.page(page)?;
    let pieces = Pieces::of(&content);
    let id = PieceId {
        page: PageKey(page),
        index: piece,
    };
    let place = pieces.seen.find(id).and_then(|piece| piece.drawn_place());
    let original = pieces.originals.get(piece as usize);
    let (Some(place), Some(original)) = (place, original) else {
        return Err(not_there(0));
    };
    let (fonts, files) = (Fonts::new(), BTreeMap::new());
    let mut shared = Shared::new(pdf, &fonts, &files);
    let mut out = Out::new(&mut shared, &content);
    erase_others(&content, &Kept::of(&content, original), &mut out)?;
    let page = &pages[page as usize];
    write::page(pdf, page, &content, out, &mut Uses::default())?;
    shared.finish()?;

    page.remove("/Annots");
    let from_view = place::reverse(content.to_view);
    let corners = Quad::from(place).0;
    let sides = Rect::around(corners.map(|corner| from_view.apply(corner)));
    let sides = sides.unwrap_or_default();
    for key in ["/MediaBox", "/CropBox"] {
        let sides = [sides.left, sides.top, sides.right, sides.bottom];
        let around = pdf.new_array();
        for side in sides {
            around.push(pdf.new_real(side, 4));
        }
        page.set(key, around);
    }
    Ok(())
}

/// What stays.
struct Kept {
    letters: HashSet<u32>,
    /// The operations that draw its images, and the forms that it is in.
    drawings: HashSet<At>,
    runs: BTreeSet<u32>,
}

impl Kept {
    fn of(page: &PageContent, original: &Original) -> Kept {
        let mut kept = Kept {
            letters: HashSet::new(),
            drawings: HashSet::new(),
            runs: BTreeSet::from([0]),
        };
        let mut runs = Vec::new();
        match original {
            Original::Line(line) => {
                kept.letters = line.all_letters().collect();
                let shows = kept
                    .letters
                    .iter()
                    .map(|&letter| &page.letters[letter as usize]);
                runs.extend(shows.map(|letter| page.show(letter).at.run));
            }
            Original::Images(images) => {
                for &image in images {
                    let at = page.images[image as usize].at;
                    kept.drawings.insert(at);
                    runs.push(at.run);
                }
            }
        }
        while let Some(run) = runs.pop() {
            if kept.runs.insert(run)
                && let Some(at) = page.runs[run as usize].drawn_by
            {
                kept.drawings.insert(at);
                runs.push(at.run);
            }
        }
        kept
    }
}

/// The other operations stay, because what follows needs the state that they leave.
fn erase_others(page: &PageContent, kept: &Kept, out: &mut Out) -> Result<(), PdfError> {
    for &run in &kept.runs {
        let stream = page.stream_of(run);
        for (index, &operation) in stream.operations.iter().enumerate() {
            let at = At {
                run,
                operation: index as u32,
            };
            let nothing: &[u8] = match stream.operator(operation) {
                // A path can also be a crop for what follows.
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => b"n",
                b"sh" => b"",
                b"Do" | b"BI" if !kept.drawings.contains(&at) => b"",
                _ => continue,
            };
            out.splice(run, operation.range(), nothing);
        }
    }
    for show in page
        .shows
        .iter()
        .filter(|show| kept.runs.contains(&show.at.run))
    {
        let others = show
            .letters
            .clone()
            .filter(|letter| !kept.letters.contains(letter));
        let change = ShowChange {
            gone: others.collect(),
            ..ShowChange::default()
        };
        if !change.gone.is_empty() {
            show::write(page, show, &change, out)?;
        }
    }
    Ok(())
}
