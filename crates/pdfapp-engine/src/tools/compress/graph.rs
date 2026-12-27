//! All the streams of a document: what is known about their use, and sharing the identical
//! ones.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use pdfapp_core::PdfError;
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};

use crate::document;

pub type Id = (u32, u32);

/// The stream is also used where the size at which it is drawn is not worked out: annotations,
/// patterns, Type 3 fonts, soft masks of a graphics state.
pub const DRAWN_ELSEWHERE: u8 = 1;
/// The stream may be changed in place by another program, so it must not be shared: what a
/// form field looks like, the content of a page, the metadata.
pub const PRIVATE: u8 = 2;
/// The stream is the mask of an image.
pub const MASK: u8 = 4;

/// The streams reachable from the trailer, with their flags. Ordered, so that the result does
/// not change from one run to the next.
pub fn streams(pdf: &QPdf) -> Result<BTreeMap<Id, u8>, PdfError> {
    let mut walk = Walk::default();
    if let Some(trailer) = pdf.get_trailer() {
        walk.push(trailer.into(), 0);
    }
    for page in document::pages(pdf)? {
        match page.get("/Contents") {
            Some(contents) if contents.get_type() == QPdfObjectType::Array => {
                for part in QPdfArray::from(contents).iter() {
                    walk.push(part, PRIVATE);
                }
            }
            Some(contents) => walk.push(contents, PRIVATE),
            None => {}
        }
    }
    walk.run();
    Ok(walk.streams)
}

#[derive(Default)]
struct Walk {
    stack: Vec<(QPdfObject, u8)>,
    seen: HashMap<Id, u8>,
    streams: BTreeMap<Id, u8>,
}

impl Walk {
    fn push(&mut self, object: QPdfObject, flags: u8) {
        self.stack.push((object, flags));
    }

    fn run(&mut self) {
        while let Some((object, mut flags)) = self.stack.pop() {
            if object.is_indirect() {
                let id = (object.get_id(), object.get_generation());
                // An object is visited again only when something new is known about it.
                if let Some(seen) = self.seen.get(&id) {
                    if seen | flags == *seen {
                        continue;
                    }
                    flags |= seen;
                }
                self.seen.insert(id, flags);
                if object.get_type() == QPdfObjectType::Stream {
                    self.streams.insert(id, flags);
                }
            }
            match object.get_type() {
                QPdfObjectType::Dictionary => self.dictionary(&object.into(), flags),
                QPdfObjectType::Array => {
                    for item in QPdfArray::from(object).iter() {
                        self.push(item, flags);
                    }
                }
                QPdfObjectType::Stream => {
                    let dictionary = QPdfStream::from(object).get_dictionary();
                    self.dictionary(&dictionary, flags & !MASK);
                }
                _ => {}
            }
        }
    }

    fn dictionary(&mut self, dictionary: &QPdfDictionary, flags: u8) {
        let kind = name(dictionary.get("/Type"));
        // An annotation points back to its page: what is inherited stops there.
        let flags = match kind.as_str() {
            "/Page" | "/Pages" | "/Annot" => 0,
            _ => flags,
        };
        let subtype = name(dictionary.get("/Subtype"));
        let type3 = if subtype == "/Type3" {
            DRAWN_ELSEWHERE
        } else {
            0
        };
        for key in dictionary.keys() {
            let Some(value) = dictionary.get(&key) else {
                continue;
            };
            let added = match key.as_str() {
                "/AP" => DRAWN_ELSEWHERE | PRIVATE,
                "/Pattern" | "/CharProcs" | "/Thumb" => DRAWN_ELSEWHERE,
                "/Metadata" => PRIVATE,
                "/SMask" | "/Mask" if subtype == "/Image" => MASK,
                // The group of a soft mask in a graphics state.
                "/G" if dictionary.has("/S") => DRAWN_ELSEWHERE,
                _ => 0,
            };
            self.push(value, flags | added | type3);
        }
    }
}

/// The value of a name, or nothing when it is something else.
pub fn name(object: Option<QPdfObject>) -> String {
    object
        .filter(|object| object.get_type() == QPdfObjectType::Name)
        .map(|object| object.as_name())
        .unwrap_or_default()
}

/// Makes every reference to a copy of a stream point to one of them. The writer then leaves
/// out the others.
pub fn share_identical_streams(pdf: &QPdf) -> Result<(), PdfError> {
    // Two images are equal only after their equal masks have become one, and so on.
    for _ in 0..4 {
        let copies = find_copies(pdf, &streams(pdf)?);
        if copies.is_empty() {
            break;
        }
        redirect(pdf, &copies);
    }
    Ok(())
}

/// For each stream that is the same as an earlier one, the id of that one.
fn find_copies(pdf: &QPdf, streams: &BTreeMap<Id, u8>) -> HashMap<Id, Id> {
    let mut known: HashMap<(String, usize, u64), Vec<Id>> = HashMap::new();
    let mut copies = HashMap::new();
    for (&id, &flags) in streams {
        if flags & PRIVATE != 0 {
            continue;
        }
        let Some((dictionary, data)) = read(pdf, id) else {
            continue;
        };
        let mut hasher = DefaultHasher::new();
        data.as_ref().hash(&mut hasher);
        let same = known
            .entry((dictionary, data.len(), hasher.finish()))
            .or_default();
        // A hash is not a proof: compare the bytes.
        let original = same.iter().find(|&&other| {
            read(pdf, other).is_some_and(|(_, bytes)| bytes.as_ref() == data.as_ref())
        });
        match original {
            Some(&original) => {
                copies.insert(id, original);
            }
            None => same.push(id),
        }
    }
    copies
}

/// The dictionary of a stream as text, without its length, and its bytes as they are.
fn read(pdf: &QPdf, id: Id) -> Option<(String, qpdf::QPdfStreamData)> {
    let stream = stream(pdf, id)?;
    let dictionary = stream.get_dictionary();
    let mut text = String::new();
    for key in dictionary.keys() {
        if key != "/Length"
            && let Some(value) = dictionary.get(&key)
        {
            let value = if value.is_indirect() {
                format!("{} {} R", value.get_id(), value.get_generation())
            } else {
                value.to_binary()
            };
            text.push_str(&format!("{key} {value}\n"));
        }
    }
    let data = stream.get_data(StreamDecodeLevel::None).ok()?;
    Some((text, data))
}

pub fn stream(pdf: &QPdf, (id, generation): Id) -> Option<QPdfStream> {
    pdf.get_object_by_id(id, generation)
        .filter(|object| object.get_type() == QPdfObjectType::Stream)
        .map(QPdfStream::from)
}

/// Rewrites the references to the copies, everywhere.
fn redirect(pdf: &QPdf, copies: &HashMap<Id, Id>) {
    let mut stack: Vec<QPdfObject> = pdf.get_trailer().map(Into::into).into_iter().collect();
    let mut seen = std::collections::HashSet::new();
    let replacement = |value: &QPdfObject| {
        let &(id, generation) = value
            .is_indirect()
            .then(|| copies.get(&(value.get_id(), value.get_generation())))
            .flatten()?;
        pdf.get_object_by_id(id, generation)
    };
    while let Some(object) = stack.pop() {
        if object.is_indirect() && !seen.insert((object.get_id(), object.get_generation())) {
            continue;
        }
        let dictionary: QPdfDictionary = match object.get_type() {
            QPdfObjectType::Dictionary => object.into(),
            QPdfObjectType::Stream => QPdfStream::from(object).get_dictionary(),
            QPdfObjectType::Array => {
                let mut array = QPdfArray::from(object);
                for index in 0..array.len() {
                    let Some(mut item) = array.get(index) else {
                        continue;
                    };
                    if let Some(original) = replacement(&item) {
                        array.set(index, &original);
                        item = original;
                    }
                    stack.push(item);
                }
                continue;
            }
            _ => continue,
        };
        for key in dictionary.keys() {
            let Some(mut value) = dictionary.get(&key) else {
                continue;
            };
            if let Some(original) = replacement(&value) {
                dictionary.set(&key, &original);
                value = original;
            }
            stack.push(value);
        }
    }
}
