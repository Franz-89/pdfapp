//! Recovers what is possible from a damaged PDF.
//!
//! qpdf already rebuilds a broken cross-reference table and wrong stream lengths while it
//! reads. It gives up when the catalog or the page tree is unusable: then the pages are
//! looked for among all the objects, and put in a new tree.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use crate::run::{Produced, RunCx, Tool};
use crate::{damage, document, open, save};

/// Object numbers above this are not looked at: a damaged file can claim any number.
const MAX_OBJECT: u32 = 1_000_000;

pub struct Repair;

impl Tool for Repair {
    fn run(&self, cx: &mut RunCx) -> Result<Vec<Produced>, PdfError> {
        let mut bytes = Vec::new();
        cx.file(0)?
            .read_to_end(&mut bytes)
            .map_err(|error| PdfError::reading(&error))?;
        // A damaged file may have lost its header, or have it far from the start.
        if find(&bytes, b"%PDF-").is_none() && find(&bytes, b" obj").is_none() {
            return Err(PdfError::new(
                ErrorCode::NotAPdf,
                "no header and no objects",
            ));
        }

        // With nothing after it, qpdf loses the last object of a file that was cut before the
        // cross-reference table.
        if find(&bytes, b"startxref").is_none() {
            bytes.extend_from_slice(b"\n%%EOF\n");
        }

        let (pdf, pages, damaged, incomplete) = match as_it_is(cx, &bytes)? {
            Some((pdf, pages, damaged)) => {
                let incomplete = damage::is_damaged(cx.input(), &pdf);
                (pdf, pages, damaged, incomplete)
            }
            // What only the old catalog knew, such as bookmarks, is lost.
            None => {
                let (pdf, pages) = salvage(cx, bytes)?;
                (pdf, pages, true, true)
            }
        };

        cx.notice_changed(&pdf);
        // Recovering pages does not mean that everything was recovered: say so too.
        if incomplete {
            cx.notice(Notice::OriginalDamaged);
        }
        if damaged {
            cx.notice(Notice::PagesRecovered(pages));
        }
        // qpdf writes the number of objects only when the original had it, and a result
        // without it is reported as damaged.
        if let Some(trailer) = pdf.get_trailer() {
            trailer.set("/Size", pdf.new_integer(1));
        }

        let temp = cx.temp_out("pdf");
        save::save(&pdf, &temp)?;
        Ok(vec![Produced {
            temp,
            suffix: Suffix::Tool,
            ext: "pdf",
        }])
    }
}

/// The document, its number of pages and whether something was wrong, when qpdf manages.
/// Only a password problem is final.
fn as_it_is(cx: &RunCx, bytes: &[u8]) -> Result<Option<(QPdf, u32, bool)>, PdfError> {
    let pdf = match open::from_memory(cx.input(), bytes) {
        Ok(pdf) => pdf,
        Err(error) if is_about_password(&error) => return Err(error),
        Err(_) => return Ok(None),
    };
    let Ok(pages @ 1..) = pdf.get_num_pages() else {
        return Ok(None);
    };
    // Reads every stream, so that the damage in them is noticed too. What it cannot read
    // does not stop the rest from being saved.
    let failed = pdf.check_pdf().is_err();
    let damaged = failed || pdf.more_warnings();
    Ok(Some((pdf, pages, damaged)))
}

fn is_about_password(error: &PdfError) -> bool {
    matches!(
        error.code,
        ErrorCode::PasswordRequired | ErrorCode::WrongPassword
    )
}

fn nothing() -> PdfError {
    PdfError::new(ErrorCode::NothingToRecover, "no page can be read")
}

/// Gives the file a sound catalog with one empty page, so that qpdf reads it, then replaces
/// that page with those found among the objects.
fn salvage(cx: &RunCx, mut bytes: Vec<u8>) -> Result<(QPdf, u32), PdfError> {
    let scan = Scan::of(&bytes);
    let last = scan.last_object;
    // The new catalog takes the place of the old one, which the trailer already points to.
    let (catalog, generation) = scan.root.unwrap_or((last + 1, 0));
    let (tree, stub) = (last + 2, last + 3);
    let mut end = format!(
        "\n{catalog} {generation} obj\n<< /Type /Catalog /Pages {tree} 0 R >>\nendobj\n\
         {tree} 0 obj\n<< /Type /Pages /Kids [{stub} 0 R] /Count 1 >>\nendobj\n\
         {stub} 0 obj\n<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] >>\nendobj\n"
    );
    if scan.root.is_none() {
        end.push_str(&format!("trailer\n<< /Root {catalog} 0 R >>\n"));
    }
    // An offset that leads nowhere makes qpdf look for the objects itself.
    end.push_str("startxref\n0\n%%EOF\n");
    bytes.extend_from_slice(end.as_bytes());

    let pdf = open::from_memory(cx.input(), &bytes).map_err(|error| {
        if is_about_password(&error) {
            error
        } else {
            nothing()
        }
    })?;
    let stub_page = pdf.get_page(0).ok_or_else(nothing)?;

    let found = find_pages(&pdf, &scan, &[tree, stub]);
    if found.is_empty() {
        return Err(nothing());
    }
    let mut count = 0;
    for page in found {
        keep_inherited(&pdf, &page);
        if pdf.add_page(&page, false).is_ok() {
            count += 1;
        }
    }
    if count == 0 {
        return Err(nothing());
    }
    pdf.remove_page(&stub_page)
        .map_err(|error| open::qpdf_error(&error))?;
    Ok((pdf, count))
}

/// What can be read from the bytes without understanding the structure.
struct Scan {
    /// The highest object number mentioned.
    last_object: u32,
    /// Objects written with a generation other than 0.
    generations: Vec<(u32, u32)>,
    /// The catalog named by the last trailer.
    root: Option<(u32, u32)>,
}

impl Scan {
    fn of(bytes: &[u8]) -> Scan {
        let mut scan = Scan {
            last_object: 0,
            generations: Vec::new(),
            root: None,
        };
        for at in 0..bytes.len() {
            let rest = &bytes[at..];
            if rest.starts_with(b" obj") {
                if let Some((number, generation)) = two_numbers_before(&bytes[..at]) {
                    scan.last_object = scan.last_object.max(number);
                    if generation != 0 {
                        scan.generations.push((number, generation));
                    }
                }
            } else if rest.starts_with(b"/Size ") {
                // Objects packed inside streams are only counted here.
                if let Some((size, _)) = number_at(&rest[6..]) {
                    scan.last_object = scan.last_object.max(size);
                }
            } else if rest.starts_with(b"/Root ")
                && let Some((number, length)) = number_at(&rest[6..])
                && let Some((generation, _)) = number_at(&rest[6 + length..])
                && (1..=MAX_OBJECT).contains(&number)
            {
                scan.root = Some((number, generation));
                scan.last_object = scan.last_object.max(number);
            }
        }
        scan.last_object = scan.last_object.min(MAX_OBJECT);
        scan
    }
}

/// The number at the start, after spaces, and how many bytes it takes.
fn number_at(bytes: &[u8]) -> Option<(u32, usize)> {
    let spaces = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let digits = bytes[spaces..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let text = std::str::from_utf8(&bytes[spaces..spaces + digits]).ok()?;
    Some((text.parse().ok()?, spaces + digits))
}

/// The `12 0` of `12 0 obj`.
fn two_numbers_before(bytes: &[u8]) -> Option<(u32, u32)> {
    // Longer than two numbers can be.
    let tail = &bytes[bytes.len().saturating_sub(24)..];
    let mut words = tail
        .rsplit(|b| !b.is_ascii_digit())
        .map(|word| std::str::from_utf8(word).ok()?.parse().ok());
    let generation = words.next()??;
    let number = words.next()??;
    Some((number, generation))
}

fn kind(dictionary: &QPdfDictionary) -> Option<String> {
    let value = dictionary.get("/Type")?;
    (value.get_type() == QPdfObjectType::Name).then(|| value.as_name())
}

/// The pages, in the order of what is left of the page tree. When the tree leads nowhere,
/// they are in the order of their numbers.
fn find_pages(pdf: &QPdf, scan: &Scan, ignored: &[u32]) -> Vec<QPdfObject> {
    let ids = (1..=scan.last_object)
        .map(|number| (number, 0))
        .chain(scan.generations.iter().copied());
    let mut pages = BTreeMap::new();
    let mut trees = Vec::new();
    for (number, generation) in ids {
        if ignored.contains(&number) {
            continue;
        }
        let Some(object) = pdf.get_object_by_id(number, generation) else {
            continue;
        };
        if object.get_type() != QPdfObjectType::Dictionary {
            continue;
        }
        let dictionary: QPdfDictionary = object.clone().into();
        match kind(&dictionary).as_deref() {
            Some("/Page") => {
                pages.insert((number, generation), object);
            }
            Some("/Pages") => trees.push(object),
            _ => {}
        }
    }

    let has_parent = |object: &QPdfObject| {
        QPdfDictionary::from(object.clone())
            .get("/Parent")
            .and_then(document::dict)
            .is_some_and(|parent| kind(&parent).as_deref() == Some("/Pages"))
    };
    let mut ordered = Vec::new();
    let mut seen = BTreeSet::new();
    for tree in trees.iter().filter(|tree| !has_parent(tree)) {
        walk(tree, &pages, &mut seen, &mut ordered);
    }
    // A page whose parent is gone lost its place in the tree. One whose parent is there but
    // does not list it was deleted, and must not come back, unless nothing else is left.
    let nothing_listed = ordered.is_empty();
    for (id, page) in &pages {
        if !seen.contains(id) && (nothing_listed || !has_parent(page)) {
            ordered.push(page.clone());
        }
    }
    ordered
}

/// Adds the pages under a node of the tree. `seen` stops a tree that contains itself.
fn walk(
    root: &QPdfObject,
    pages: &BTreeMap<(u32, u32), QPdfObject>,
    seen: &mut BTreeSet<(u32, u32)>,
    ordered: &mut Vec<QPdfObject>,
) {
    let mut left = vec![root.clone()];
    while let Some(node) = left.pop() {
        let id = (node.get_id(), node.get_generation());
        if !seen.insert(id) {
            continue;
        }
        if let Some(page) = pages.get(&id) {
            ordered.push(page.clone());
        } else if let Some(kids) = document::dict(node)
            .and_then(|node| node.get("/Kids"))
            .and_then(document::array)
        {
            let kids: Vec<_> = kids.iter().collect();
            left.extend(kids.into_iter().rev());
        }
    }
}

/// Copies into the page what it took from its parents, before it gets new ones.
fn keep_inherited(pdf: &QPdf, page: &QPdfObject) {
    let page: QPdfDictionary = page.clone().into();
    for key in ["/Resources", "/MediaBox", "/CropBox", "/Rotate"] {
        if page.get(key).is_none()
            && let Some(value) = document::inherited(&page, key)
        {
            page.set(key, value);
        }
    }
    if page.get("/MediaBox").is_none()
        && let Ok(a4) = pdf.parse_object("[0 0 595 842]")
    {
        page.set("/MediaBox", a4);
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes
        .windows(wanted.len())
        .position(|window| window == wanted)
}
