//! What a document says of an image to who does not see it. It would be about another one, or about
//! nothing.

use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use crate::changes::Out;
use crate::content::{At, Operand, Operands, PageContent};
use crate::document::{array, dict, number};
use crate::edits::own;

const SAID: [&str; 2] = ["/Alt", "/ActualText"];

/// Parts of the accessibility tags looked at for one image.
const MOST_TAGS: usize = 2000;

/// Takes the words away where they are only about these images, which are one picture.
pub fn forget(page: &PageContent, images: &[u32], out: &mut Out) {
    let first = images.first().map(|&index| &page.images[index as usize]);
    let mut mark = first.and_then(|image| image.mark);
    while let Some(index) = mark {
        let around = &page.marks[index as usize];
        if !is_only_about(page, around.at, images) {
            return;
        }
        if let Some(tag) = forget_mark(page, around.at, out) {
            forget_tag(out.shared.pdf, page, around.at.run, tag);
        }
        mark = around.parent;
    }
}

/// Takes them away from the start of a marked content, and gives its number in the tags.
fn forget_mark(page: &PageContent, at: At, out: &mut Out) -> Option<f64> {
    let operation = page.operation(at);
    let operands = Operands::read(page.stream(at).operands(operation));
    let kind = operands.name(1).filter(|kind| *kind != b"OC")?;
    let mut written = b"/".to_vec();
    written.extend(escaped(kind));
    match operands.get(0)? {
        Operand::Dictionary(entries) => {
            let is_said = |pair: &&[Operand]| match &pair[0] {
                Operand::Name(name) => SAID.iter().any(|key| key.as_bytes()[1..] == **name),
                _ => false,
            };
            if entries.chunks(2).any(|pair| is_said(&pair)) {
                written.extend_from_slice(b" << ");
                let kept = entries.chunks(2).filter(|pair| !is_said(pair));
                kept.flatten().for_each(|value| write(value, &mut written));
                written.extend_from_slice(b">> BDC");
                out.splice(at.run, operation.range(), written);
            }
            entries.chunks(2).find_map(|pair| match pair {
                [Operand::Name(name), Operand::Number(tag)] if **name == *b"MCID" => Some(*tag),
                _ => None,
            })
        }
        Operand::Name(name) => {
            let name = format!("/{}", std::str::from_utf8(name).ok()?);
            let known = properties(page, at.run, &name)?;
            if SAID.iter().any(|key| known.has(key)) {
                let copy = own(&known);
                SAID.iter().for_each(|key| copy.remove(key));
                let new = out.add(at.run, "/Properties", copy.as_object());
                written.extend_from_slice(format!(" {new} BDC").as_bytes());
                out.splice(at.run, operation.range(), written);
                out.drop_name(at.run, "/Properties", name);
            }
            known.get("/MCID").and_then(number)
        }
        _ => None,
    }
}

/// What a name stands for. As for the reader, those of the page are for all.
fn properties(page: &PageContent, run: u32, name: &str) -> Option<QPdfDictionary> {
    let find = |run: u32| {
        let all = page.resources_of(run)?.clone();
        dict(all)?.get("/Properties").and_then(dict)?.get(name)
    };
    find(run).or_else(|| find(0)).and_then(dict)
}

/// Whether nothing else is painted from a `BDC` to its `EMC`.
fn is_only_about(page: &PageContent, mark: At, images: &[u32]) -> bool {
    let stream = page.stream(mark);
    let mut open = 0;
    for (index, &operation) in (0..).zip(&stream.operations).skip(mark.operation as usize) {
        match stream.operator(operation) {
            b"BMC" | b"BDC" => open += 1,
            b"EMC" => {
                open -= 1;
                if open == 0 {
                    return true;
                }
            }
            operator if crate::content::Blocks::paints(operator) => {
                let at = At {
                    operation: index,
                    ..mark
                };
                let is_one_of_them = |&image: &u32| {
                    let mut painted = page.images[image as usize].at;
                    while painted.run != at.run {
                        match page.runs[painted.run as usize].drawn_by {
                            Some(up)
                                if page.stream(painted).blocks().is_alone(painted.operation) =>
                            {
                                painted = up;
                            }
                            _ => return false,
                        }
                    }
                    painted == at
                };
                if !images.iter().any(is_one_of_them) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// The part of the accessibility tags that a number in a content stands for, and those around it
/// that are about nothing else.
fn forget_tag(pdf: &QPdf, page: &PageContent, run: u32, id: f64) {
    let tag = || {
        let key = match page.stream_of(run).object {
            Some((number, generation)) => {
                let form = pdf.get_object_by_id(number, generation)?;
                QPdfStream::from(form)
                    .get_dictionary()
                    .get("/StructParents")
            }
            None => {
                let pages = crate::document::pages(pdf).ok()?;
                pages.get(page.index as usize)?.get("/StructParents")
            }
        };
        let root = pdf.get_root()?.get("/StructTreeRoot").and_then(dict)?;
        let tree = root.get("/ParentTree")?;
        let all = in_tree(tree, key.and_then(number)?, &mut 1000)?;
        array(all)?.get(id as usize).and_then(dict)
    };
    let mut left = MOST_TAGS;
    let mut next = tag();
    while let Some(tag) = next.filter(|tag| is_about_one(tag, &mut left)) {
        SAID.iter().for_each(|key| tag.remove(key));
        next = tag.get("/P").and_then(dict).filter(|up| up.has("/S"));
    }
}

/// Whether there is no more than one thing of the page in a tag.
fn is_about_one(tag: &QPdfDictionary, left: &mut usize) -> bool {
    let mut open: Vec<QPdfObject> = tag.get("/K").into_iter().collect();
    let mut found = 0;
    while let Some(one) = open.pop() {
        if *left == 0 {
            return false;
        }
        *left -= 1;
        match one.get_type() {
            QPdfObjectType::Array => open.extend(array(one).iter().flat_map(|all| all.iter())),
            QPdfObjectType::Dictionary => match dict(one) {
                Some(inside) if inside.has("/S") => open.extend(inside.get("/K")),
                _ => found += 1,
            },
            _ => found += 1,
        }
    }
    found <= 1
}

/// A value of a tree of numbers.
fn in_tree(node: QPdfObject, key: f64, left: &mut u32) -> Option<QPdfObject> {
    *left = left.checked_sub(1)?;
    let node = dict(node)?;
    if let Some(pairs) = node.get("/Nums").and_then(array) {
        let place = (0..pairs.len() / 2).find(|&index| {
            pairs
                .get(index * 2)
                .and_then(number)
                .is_some_and(|one| one == key)
        });
        if let Some(index) = place {
            return pairs.get(index * 2 + 1);
        }
    }
    let kids = node.get("/Kids").and_then(array)?;
    kids.iter().find_map(|kid| {
        let limits = dict(kid.clone())?.get("/Limits").and_then(array);
        let limit = |index| limits.as_ref()?.get(index).and_then(number);
        let is_out =
            limit(0).is_some_and(|low| key < low) || limit(1).is_some_and(|high| key > high);
        if is_out {
            None
        } else {
            in_tree(kid, key, left)
        }
    })
}

/// A name without its slash, as it is written.
fn escaped(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    for &byte in name {
        if byte.is_ascii_alphanumeric() || b"-_.+*".contains(&byte) {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
    out
}

fn write(value: &Operand, out: &mut Vec<u8>) {
    match value {
        Operand::Number(number) => out.extend_from_slice(number.to_string().as_bytes()),
        Operand::Name(name) => {
            out.push(b'/');
            out.extend(escaped(name));
        }
        Operand::Text(text) => {
            out.push(b'<');
            for byte in text.iter() {
                out.extend_from_slice(format!("{byte:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Operand::Array(all) => {
            out.extend_from_slice(b"[ ");
            all.iter().for_each(|one| write(one, out));
            out.push(b']');
        }
        Operand::Dictionary(all) => {
            out.extend_from_slice(b"<< ");
            all.iter().for_each(|one| write(one, out));
            out.extend_from_slice(b">>");
        }
        Operand::Other(word) => out.extend_from_slice(word),
    }
    out.push(b' ');
}
