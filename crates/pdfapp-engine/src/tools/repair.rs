//! Recovers what is possible from a damaged PDF.
//!
//! qpdf already rebuilds a broken cross-reference table and wrong stream lengths while it
//! reads. It gives up when the catalog or the page tree is unusable: then the pages are
//! looked for among all the objects, and put in a new tree.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use flate2::read::ZlibDecoder;

use pdfapp_core::{ErrorCode, Notice, PdfError, Suffix};
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};

use crate::damage::{self, Harm};
use crate::run::{Produced, RunCx, Tool};
use crate::{document, open, save};

/// Object numbers above this are not looked at: a damaged file can claim any number.
const MAX_OBJECT: u32 = 1_000_000;

/// Largest object stream that is recovered by hand.
const MAX_UNPACKED: u64 = 64 << 20;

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

        let last_object = Scan::of(&bytes).last_object;
        let (pdf, pages, harm) = match as_it_is(cx, &bytes)? {
            Some((pdf, pages, failed)) => {
                let harm = damage::examine(cx.input(), &pdf);
                if failed || has_unreadable_streams(&pdf, last_object) {
                    (pdf, pages, Harm::Lost)
                } else {
                    (pdf, pages, harm)
                }
            }
            // What only the old catalog knew, such as bookmarks, is lost.
            None => {
                let (pdf, pages) = salvage(cx, bytes)?;
                (pdf, pages, Harm::Lost)
            }
        };

        cx.notice_changed(&pdf);
        // Recovering pages does not mean that everything was recovered: say so too.
        if harm == Harm::Lost {
            cx.notice(Notice::OriginalDamaged);
        }
        if harm != Harm::None {
            // Pages whose content is gone are kept, but not counted as recovered.
            let recovered = pages_with_content(&pdf, pages);
            if recovered == 0 {
                return Err(nothing());
            }
            cx.notice(Notice::PagesRecovered(recovered));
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

/// The document, its number of pages and whether something is surely missing, when qpdf
/// manages. Only a
/// password problem is final.
fn as_it_is(cx: &RunCx, bytes: &[u8]) -> Result<Option<(QPdf, u32, bool)>, PdfError> {
    let pdf = match open::from_memory(cx.input(), bytes) {
        Ok(pdf) => pdf,
        Err(error) if is_about_password(&error) => return Err(error),
        Err(_) => return Ok(None),
    };
    let missing = lists_missing_pages(&pdf);
    let Ok(pages @ 1..) = pdf.get_num_pages() else {
        return Ok(None);
    };
    // Reads every object, so that the damage in them is noticed too. What it cannot read does
    // not stop the rest from being saved.
    let failed = missing || pdf.check_pdf().is_err();
    Ok(Some((pdf, pages, failed)))
}

/// Whether the page tree lists something that is not there: qpdf drops such a page without a
/// word. Call it before reading the pages, which tidies the tree.
fn lists_missing_pages(pdf: &QPdf) -> bool {
    let mut nodes: Vec<QPdfDictionary> = pdf
        .get_root()
        .and_then(|root| root.get("/Pages"))
        .and_then(document::dict)
        .into_iter()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(node) = nodes.pop() {
        let kids = node.get("/Kids").and_then(document::array);
        for kid in kids.iter().flat_map(QPdfArray::iter) {
            let id = (kid.get_id(), kid.get_generation());
            match document::dict(kid) {
                Some(kid) if id.0 == 0 || seen.insert(id) => nodes.push(kid),
                Some(_) => {}
                None => return true,
            }
        }
        if seen.len() > MAX_OBJECT as usize {
            break;
        }
    }
    false
}

/// qpdf copies compressed streams without decompressing them, so a damaged one goes unnoticed
/// unless it is decoded here.
fn has_unreadable_streams(pdf: &QPdf, last_object: u32) -> bool {
    (1..=last_object)
        .filter_map(|number| pdf.get_object_by_id(number, 0))
        .filter(|object| object.get_type() == QPdfObjectType::Stream)
        .any(|object| {
            QPdfStream::from(object)
                .get_data(StreamDecodeLevel::Generalized)
                .is_err()
        })
}

/// How many pages have something to draw.
fn pages_with_content(pdf: &QPdf, count: u32) -> u32 {
    let has_something = |object: QPdfObject| {
        object.get_type() == QPdfObjectType::Stream
            && QPdfStream::from(object)
                .get_data(StreamDecodeLevel::Generalized)
                // Data that is damaged half way is still drawn up to there.
                .map_or(true, |data| data.iter().any(|b| !b.is_ascii_whitespace()))
    };
    // Not `get_pages`: after salvaging, qpdf counts the pages it added.
    let recovered = (0..count)
        .filter_map(|index| pdf.get_page(index))
        .filter(|page| match page.get("/Contents") {
            Some(contents) if contents.get_type() == QPdfObjectType::Array => {
                QPdfArray::from(contents).iter().any(has_something)
            }
            Some(contents) => has_something(contents),
            None => false,
        })
        .count();
    recovered as u32
}

fn is_about_password(error: &PdfError) -> bool {
    matches!(
        error.code,
        ErrorCode::PasswordRequired | ErrorCode::WrongPassword | ErrorCode::AttachmentsEncrypted
    )
}

fn nothing() -> PdfError {
    PdfError::new(ErrorCode::NothingToRecover, "no page can be read")
}

/// Gives the file a sound catalog with one empty page, so that qpdf reads it, then replaces
/// that page with those found among the objects.
fn salvage(cx: &RunCx, bytes: Vec<u8>) -> Result<(QPdf, u32), PdfError> {
    let scan = Scan::of(&bytes);
    let open = |extra: &[u8]| {
        open::from_memory(cx.input(), &with_stubs(&bytes, extra, &scan)).map_err(|error| {
            if is_about_password(&error) {
                error
            } else {
                nothing()
            }
        })
    };
    let mut pdf = open(&[])?;
    // Appended text is read as encrypted in an encrypted file, so its strings would be
    // garbled: packed objects are recovered from files that are not.
    if !pdf.is_encrypted() {
        let packed = packed_objects(&pdf, &scan, &bytes);
        if !packed.is_empty() {
            pdf = open(&packed)?;
        }
    }
    let stub_page = pdf.get_page(0).ok_or_else(nothing)?;

    let found = find_pages(&pdf, &scan, &[scan.tree(), scan.stub()]);
    if found.is_empty() {
        return Err(nothing());
    }
    let mut count = 0;
    for page in found {
        keep_inherited(&pdf, &page);
        replace_lost_fonts(&pdf, &page);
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

/// The file followed by `extra` objects, a catalog and a page tree with one page.
fn with_stubs(bytes: &[u8], extra: &[u8], scan: &Scan) -> Vec<u8> {
    // The new catalog takes the place of the old one, which the trailer already points to.
    let (catalog, generation) = scan.root.unwrap_or((scan.last_object + 1, 0));
    let (tree, stub) = (scan.tree(), scan.stub());
    let mut end = format!(
        "{catalog} {generation} obj\n<< /Type /Catalog /Pages {tree} 0 R >>\nendobj\n\
         {tree} 0 obj\n<< /Type /Pages /Kids [{stub} 0 R] /Count 1 >>\nendobj\n\
         {stub} 0 obj\n<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] >>\nendobj\n"
    );
    // With a table stored as a stream, the trailer is inside that stream, and lost with it. A
    // new one would hide the encryption of a protected file.
    let lost_with_the_table =
        find(bytes, b"trailer").is_none() && find(bytes, b"/Encrypt").is_none();
    if scan.root.is_none() || lost_with_the_table {
        end.push_str(&format!("trailer\n<< /Root {catalog} 0 R >>\n"));
    }
    // An offset that leads nowhere makes qpdf look for the objects itself.
    end.push_str("startxref\n0\n%%EOF\n");
    [bytes, b"\n", extra, end.as_bytes()].concat()
}

/// The objects packed in object streams, written one by one. When qpdf rebuilds the list of
/// objects it only finds those, and in many files the pages are packed.
fn packed_objects(pdf: &QPdf, scan: &Scan, bytes: &[u8]) -> Vec<u8> {
    let written: BTreeMap<u32, usize> = scan.objects.iter().copied().collect();
    let mut found = BTreeMap::new();
    for &(number, position) in &scan.objects {
        let Some(object) = pdf.get_object_by_id(number, 0) else {
            continue;
        };
        if object.get_type() != QPdfObjectType::Stream {
            continue;
        }
        let stream = QPdfStream::from(object);
        let dictionary = stream.get_dictionary();
        if kind(&dictionary).as_deref() != Some("/ObjStm") {
            continue;
        }
        let entry = |key| {
            let value = dictionary.get(key).and_then(document::number)?;
            (0.0..=f64::from(MAX_OBJECT))
                .contains(&value)
                .then_some(value as usize)
        };
        let (Some(count), Some(first)) = (entry("/N"), entry("/First")) else {
            continue;
        };
        let whole = stream
            .get_data(StreamDecodeLevel::Generalized)
            .ok()
            .filter(|data| !data.is_empty());
        let mut objects = match &whole {
            Some(data) => unpack(data, count, first),
            None => Vec::new(),
        };
        let half;
        if whole.is_none() {
            // Cut by the end of the file: what comes before the cut can still be read.
            half = inflate_what_is_there(&bytes[position..]);
            objects = unpack(&half, count, first);
            // The last one may be cut too.
            objects.pop();
        }
        for (id, text) in objects {
            // One written after this stream replaces the packed one. A later stream does too.
            if written.get(&id).is_none_or(|&later| later < position) {
                found.insert(id, text.to_vec());
            }
        }
    }
    let mut text = Vec::new();
    for (id, object) in found {
        text.extend(format!("{id} 0 obj\n").into_bytes());
        text.extend(object);
        text.extend(b"\nendobj\n");
    }
    text
}

/// The start of a compressed stream that lost its end, from the bytes of the object on.
fn inflate_what_is_there(object: &[u8]) -> Vec<u8> {
    let Some(start) = find(object, b"stream") else {
        return Vec::new();
    };
    let data = object[start + b"stream".len()..].trim_ascii_start();
    let mut decoded = Vec::new();
    // The error at the cut is expected, and what was decoded before it stays. The limit is
    // against a file made to fill the memory.
    let _ = ZlibDecoder::new(data)
        .take(MAX_UNPACKED)
        .read_to_end(&mut decoded);
    decoded
}

/// The numbers and texts of the objects of an object stream: first `count` pairs of number
/// and offset, then, from `first` on, the objects.
fn unpack(data: &[u8], count: usize, first: usize) -> Vec<(u32, &[u8])> {
    let Some(header) = data.get(..first) else {
        return Vec::new();
    };
    let numbers: Vec<usize> = header
        .split(u8::is_ascii_whitespace)
        .filter_map(|word| std::str::from_utf8(word).ok()?.parse().ok())
        .collect();
    let pairs = numbers.as_chunks::<2>().0;
    let pairs = &pairs[..count.min(pairs.len())];
    pairs
        .iter()
        .enumerate()
        .filter_map(|(index, pair)| {
            let start = first.checked_add(pair[1])?;
            let end = match pairs.get(index + 1) {
                Some(next) => first.checked_add(next[1])?,
                None => data.len(),
            };
            let id = u32::try_from(pair[0])
                .ok()
                .filter(|id| (1..=MAX_OBJECT).contains(id))?;
            Some((id, data.get(start..end)?.trim_ascii()))
        })
        .filter(|(_, text)| !text.is_empty())
        .collect()
}

/// What can be read from the bytes without understanding the structure.
struct Scan {
    /// No object has a higher number.
    last_object: u32,
    /// The number and place of the objects written one by one.
    objects: Vec<(u32, usize)>,
    /// Objects written with a generation other than 0.
    generations: Vec<(u32, u32)>,
    /// The catalog named by the last trailer.
    root: Option<(u32, u32)>,
}

impl Scan {
    /// Numbers that no object of the file has, for the new page tree and its page.
    fn tree(&self) -> u32 {
        self.last_object + 2
    }

    fn stub(&self) -> u32 {
        self.last_object + 3
    }

    fn of(bytes: &[u8]) -> Scan {
        let mut scan = Scan {
            last_object: 0,
            objects: Vec::new(),
            generations: Vec::new(),
            root: None,
        };
        // Packed objects may have numbers above all the others: the sum of the sizes of the
        // object streams leaves room for them.
        let mut packed = 0_u32;
        let has_object_streams = find(bytes, b"/ObjStm").is_some();
        for at in 0..bytes.len() {
            let rest = &bytes[at..];
            if rest.starts_with(b" obj") {
                if let Some((number, generation)) = two_numbers_before(&bytes[..at]) {
                    scan.last_object = scan.last_object.max(number);
                    if number <= MAX_OBJECT {
                        scan.objects.push((number, at));
                    }
                    if generation != 0 {
                        scan.generations.push((number, generation));
                    }
                }
            } else if has_object_streams && rest.starts_with(b"/N ") {
                if let Some((count, _)) = number_at(&rest[3..]) {
                    packed = packed.saturating_add(count.min(MAX_OBJECT));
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
        scan.last_object = scan.last_object.saturating_add(packed).min(MAX_OBJECT);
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

/// Without its font a text is not drawn at all: where one was lost, a standard one in its
/// place shows most of the text.
fn replace_lost_fonts(pdf: &QPdf, page: &QPdfObject) {
    let page: QPdfDictionary = page.clone().into();
    let names = font_names(&content_of(&page));
    if names.is_empty() {
        return;
    }
    let dictionary_in = |parent: &QPdfDictionary, key: &str| {
        if parent.get(key).and_then(document::dict).is_none() {
            parent.set(key, pdf.new_dictionary());
        }
        parent.get(key).and_then(document::dict)
    };
    let Some(fonts) =
        dictionary_in(&page, "/Resources").and_then(|resources| dictionary_in(&resources, "/Font"))
    else {
        return;
    };
    for name in names {
        if fonts.get(&name).and_then(document::dict).is_none()
            && let Ok(font) = pdf.parse_object(
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
                 /Encoding /WinAnsiEncoding >>",
            )
        {
            fonts.set(&name, font);
        }
    }
}

/// The decoded content streams of a page, one after the other.
fn content_of(page: &QPdfDictionary) -> Vec<u8> {
    let streams = match page.get("/Contents") {
        Some(contents) if contents.get_type() == QPdfObjectType::Array => {
            QPdfArray::from(contents).iter().collect()
        }
        contents => contents.into_iter().collect::<Vec<_>>(),
    };
    let mut content = Vec::new();
    for stream in streams {
        if stream.get_type() == QPdfObjectType::Stream
            && let Ok(data) = QPdfStream::from(stream).get_data(StreamDecodeLevel::Generalized)
        {
            content.extend_from_slice(&data);
            content.push(b'\n');
        }
    }
    content
}

/// The names of the fonts that the content selects, as in `/F1 12 Tf`.
fn font_names(content: &[u8]) -> BTreeSet<String> {
    let words: Vec<&[u8]> = content
        .split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
        .collect();
    words
        .windows(3)
        .filter(|three| three[2] == b"Tf" && three[0].starts_with(b"/"))
        .filter_map(|three| Some(std::str::from_utf8(three[0]).ok()?.to_owned()))
        .collect()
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
