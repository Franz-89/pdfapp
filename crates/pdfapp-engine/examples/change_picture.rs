//! Prints the pictures of a page, one JSON object each, or writes a copy of the document with one
//! of them changed, to look at how they are found and changed.
//!
//! ```sh
//! cargo run --release -p pdfapp-engine --example change_picture -- <file> <page, from 1>
//! cargo run --release -p pdfapp-engine --example change_picture -- \
//!     <file> <page, from 1> <result> <new image, or -> <index>,<what>[,<number>...] ...
//! ```
//!
//! It says what is foreseen of the changes, too. What: `delete`, `move,<x>,<y>`, `scale,<times>`, `turn,<degrees>`, `replace,<width>,<height>`, the
//! size being that of the new image as it is seen, in pixels.
//!
//! The password of a document is read from `PDF_PASSWORD`.
//!
//! It opens the file in this process: set a limit of time for a stranger's one.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::time::Instant;

use pdfapp_core::{InputFile, Secret};
use pdfapp_engine::changes::foresee;
use pdfapp_engine::content::ContentReader;
use pdfapp_engine::content::pieces::Pieces;
use pdfapp_engine::{edits, open, save};
use pdfapp_page::{Change, EditList, Fonts, ImageRef, PictureChange, Piece, Point, Size, To};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, page, rest @ ..] = &args[..] else {
        return Err(
            "Usage: change_picture <file> <page> [<result> <new image> <change>...]".into(),
        );
    };
    let mut input = InputFile::new(file);
    input.password = std::env::var("PDF_PASSWORD").ok().map(Secret::new);
    let pdf = open::pdf(&input).map_err(|error| error.code.as_str())?;
    let page = page.parse::<u32>()?.saturating_sub(1);
    let start = Instant::now();
    let content = ContentReader::new(&pdf).and_then(|mut reader| reader.page(page));
    let content = content.map_err(|error| error.code.as_str())?;
    let read = start.elapsed();
    let pieces = Pieces::of(&content);
    let [result, new, asked @ ..] = rest else {
        for piece in pieces
            .seen
            .pieces
            .iter()
            .filter(|one| one.picture().is_some())
        {
            let place = piece.placement();
            println!("{}", json!({ "piece": piece, "place": place }));
        }
        eprintln!("read in {read:?}, pieces in {:?}", start.elapsed() - read);
        return Ok(());
    };
    let mut files = BTreeMap::new();
    if new != "-" {
        files.insert(ImageRef(0), std::fs::read(new)?);
    }
    let changes = asked.iter().map(|asked| {
        let (index, what) = asked.split_once(',').ok_or("no index")?;
        let index = index.parse::<u32>()?;
        let mut all = pieces.seen.pieces.iter();
        let piece = all.find(|piece| piece.id.index == index);
        change(piece.ok_or("no such picture")?, what)
    });
    let changes: Vec<Change> = changes.collect::<Result<_, Box<dyn Error>>>()?;
    let warnings = foresee(&pdf, page, &changes).map_err(|error| error.code.as_str())?;
    if !warnings.is_empty() {
        println!(
            "foreseen: {:?}",
            warnings.iter().map(|one| one.what).collect::<Vec<_>>()
        );
    }
    let list = EditList::default().with_changes(changes);
    let start = Instant::now();
    let written = edits::write(&pdf, &list, &Fonts::new(), &files, &mut |_, _| {})
        .map_err(|error| format!("{}: {}", error.code.as_str(), error.detail))?;
    eprintln!("changed in {:?}", start.elapsed());
    if written.staying > 0 {
        println!("images still in the file: {}", written.staying);
    }
    save::save(&pdf, Path::new(result)).map_err(|error| error.code.as_str())?;
    Ok(())
}

fn change(piece: &Piece, what: &str) -> Result<Change, Box<dyn Error>> {
    let (what, numbers) = what.split_once(',').unwrap_or((what, ""));
    let numbers = numbers.split(',').filter(|one| !one.is_empty());
    let numbers: Vec<f64> = numbers.map(str::parse).collect::<Result<_, _>>()?;
    let number = |index: usize| numbers.get(index).copied().ok_or("a number is missing");
    let mut place = piece.placement().ok_or("it has no place")?;
    let mut image = None;
    match what {
        "delete" => return Ok(Change::new(piece, To::Gone)),
        "move" => place.center = place.center + Point::new(number(0)?, number(1)?),
        "scale" => {
            let Size { width, height } = place.size;
            place.size = Size::new(width * number(0)?, height * number(0)?);
        }
        "turn" => place.angle = (place.angle + number(0)?).rem_euclid(360.0),
        "replace" => {
            let size = (number(0)? as u32, number(1)? as u32);
            let new = piece.new_picture(None, ImageRef(0), size);
            let new = new.ok_or("it cannot be")?;
            (place, image) = (new.placement, new.image);
        }
        _ => return Err("it is not known what to do".into()),
    }
    let to = To::Picture(PictureChange {
        placement: place,
        image,
    });
    Ok(Change::new(piece, to))
}
