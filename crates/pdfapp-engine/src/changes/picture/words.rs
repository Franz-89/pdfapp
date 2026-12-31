//! What a document says of an image to who does not see it. It would be about another one, or about
//! nothing.

use std::collections::HashSet;

use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use crate::changes::out::{Out, Untold};
use crate::changes::{marks, reach};
use crate::content::{At, Blocks, Operand, Operands, PageContent};
use crate::document::{array, dict, number, pages};

/// Parts of the accessibility tags looked at for one image.
const MOST_TAGS: usize = 2000;

/// Takes the words away where they are only about these images, which are one picture. Those in the
/// accessibility tags wait: see [`forget_tags`].
pub fn forget(page: &PageContent, images: &[u32], out: &mut Out) {
    let Some(&first) = images.first() else { return };
    // What was not read could be in the same marks.
    if !page.is_complete {
        return;
    }
    // Where each is painted, and the forms that paint nothing else.
    let mut places: HashSet<At> = HashSet::new();
    for &index in images {
        let mut at = page.images[index as usize].at;
        while places.insert(at)
            && page.stream(at).blocks().is_alone(at.operation)
            && let Some(up) = page.runs[at.run as usize].drawn_by
        {
            at = up;
        }
    }
    let mut mark = page.images[first as usize].mark;
    while let Some(index) = mark {
        let around = &page.marks[index as usize];
        let at = around.at;
        if !is_only_about(page, at, &places) {
            return;
        }
        marks::forget_text(page, index, out);
        let operands = Operands::read(page.stream(at).operands(page.operation(at)));
        let number = match operands.get(0) {
            Some(Operand::Dictionary(entries)) => entries.chunks(2).find_map(|pair| match pair {
                [Operand::Name(name), Operand::Number(tag)] if **name == *b"MCID" => Some(*tag),
                _ => None,
            }),
            Some(Operand::Name(name)) => {
                let entries = page.find(at.run, "/Properties", name).and_then(dict);
                entries.and_then(|all| all.get("/MCID")).and_then(number)
            }
            _ => None,
        };
        out.untold
            .extend(number.map(|mark| Untold { run: at.run, mark }));
        mark = around.parent;
    }
}

/// Whether nothing else is painted from a `BDC` to its `EMC`.
fn is_only_about(page: &PageContent, mark: At, places: &HashSet<At>) -> bool {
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
            operator if Blocks::paints(operator) => {
                let at = At {
                    operation: index,
                    ..mark
                };
                if !places.contains(&at) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// Takes the words away from the accessibility tags, once the page is written. The tags are about
/// the original forms: where a copy was changed, something else still draws what they describe.
pub fn forget_tags(pdf: &QPdf, page: &PageContent, untold: &[Untold], copied: &HashSet<u32>) {
    for one in untold.iter().filter(|one| !copied.contains(&one.run)) {
        forget_tag(pdf, page, one);
    }
}

/// The tag that a number in a content stands for, and those around it that are about nothing else.
fn forget_tag(pdf: &QPdf, page: &PageContent, untold: &Untold) {
    let tag = || {
        let form = page.stream_of(untold.run).object;
        let pages = pages(pdf).ok()?;
        let key = match form {
            Some((number, generation)) => {
                let form = pdf.get_object_by_id(number, generation)?;
                QPdfStream::from(form)
                    .get_dictionary()
                    .get("/StructParents")
            }
            None => pages.get(page.index as usize)?.get("/StructParents"),
        };
        let key = key.and_then(number)?;
        // Two pages with one number share their tags.
        let is_other = |index: usize| form.is_some() || index != page.index as usize;
        let mut others = pages
            .iter()
            .enumerate()
            .filter(|(index, _)| is_other(*index));
        let has_it =
            |page: &QPdfDictionary| page.get("/StructParents").and_then(number) == Some(key);
        if others.any(|(_, page)| has_it(page)) {
            return None;
        }
        let root = pdf.get_root()?.get("/StructTreeRoot").and_then(dict)?;
        let all = in_tree(root.get("/ParentTree")?, key, &mut 1000)?;
        array(all)?.get(untold.mark as usize).and_then(dict)
    };
    let mut left = MOST_TAGS;
    let mut next = tag();
    while let Some(tag) = next.filter(|tag| is_about_one(tag, &mut left)) {
        reach::WORDS.iter().for_each(|words| tag.remove(words));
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
