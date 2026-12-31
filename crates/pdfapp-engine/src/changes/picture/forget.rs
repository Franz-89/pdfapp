//! Lets the images that were taken away leave the file. One stays as long as something refers to it:
//! some programs list the same images in every page, whether they draw them or not, and the
//! accessibility tags can refer to one directly.

use std::collections::HashSet;

use pdfapp_core::PdfError;
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
};

use crate::assemble::object::{Id, id, is_name};
use crate::assemble::resources::add_names;
use crate::content::bytes::{Budget, MOST, decoded};
use crate::document::{self, array, dict};

/// Values looked at in a document. In a larger one what was taken away stays in the file, unseen.
const MOST_VALUES: usize = 2_000_000;

/// Once for the whole document, with all the pages written. `removed` are the images that are not
/// drawn any more where they were.
pub fn after_all(pdf: &QPdf, removed: &[Id]) -> Result<(), PdfError> {
    let removed: HashSet<Id> = removed.iter().copied().collect();
    if removed.is_empty() {
        return Ok(());
    }
    let mut users = Vec::new();
    for page in document::pages(pdf)? {
        if let Some(resources) = document::inherited(&page, "/Resources").and_then(dict) {
            let contents = match page.get("/Contents") {
                Some(contents) => array(contents.clone())
                    .map_or_else(|| vec![contents], |all| all.iter().collect()),
                None => Vec::new(),
            };
            users.push((resources, contents));
        }
    }
    let mut tags = Vec::new();
    // Forms that have no list draw what is in those of others.
    let mut borrowers = Vec::new();
    let is_whole = look(pdf, |object, entries| {
        let is_stream = object.get_type() == QPdfObjectType::Stream;
        if let Some(resources) = entries.get("/Resources").and_then(dict) {
            let letters = entries.get("/CharProcs").and_then(dict);
            if is_stream {
                users.push((resources, vec![object.clone()]));
            } else if let Some(letters) = letters {
                let all = letters.keys();
                let all = all.iter().filter_map(|key| letters.get(key));
                users.push((resources, all.collect()));
            } else if is_name(entries, "/Type", "/Pages") {
                // It is for the pages below, which are here with what they draw.
                users.push((resources, Vec::new()));
            }
        } else if is_stream && is_name(entries, "/Subtype", "/Form") {
            borrowers.push(object.clone());
        }
        if entries.has("/K") {
            tags.push(entries.as_object().clone());
        }
    });
    if !is_whole {
        return Ok(());
    }

    let budget = Budget::default();
    let borrowed = names_in(&borrowers, &budget);
    let mut listed = Vec::new();
    let mut drawn: HashSet<Id> = HashSet::new();
    for (resources, contents) in users {
        let Some(list) = resources.get("/XObject").and_then(dict) else {
            continue;
        };
        let names = list.keys().into_iter().filter_map(|name| {
            let image = id(&list.get(&name)?).filter(|image| removed.contains(image))?;
            Some((name, image))
        });
        let names: Vec<(String, Id)> = names.collect();
        if names.is_empty() {
            continue;
        }
        let said = names_in(&contents, &budget);
        let is_said = |name: &String| {
            let mut all = [&said, &borrowed].into_iter();
            // What cannot be read could draw anything.
            all.any(|names| names.as_ref().is_none_or(|names| names.contains(name)))
        };
        let drawn_here = names.iter().filter(|(name, _)| is_said(name));
        drawn.extend(drawn_here.map(|(_, image)| *image));
        listed.push((list, names));
    }
    let is_gone = |image: &Id| removed.contains(image) && !drawn.contains(image);
    for (list, names) in listed {
        let gone = names.iter().filter(|(_, image)| is_gone(image));
        gone.for_each(|(name, _)| list.remove(name));
    }
    let refers = |kid: &QPdfObject| {
        let object = dict(kid.clone()).and_then(|entries| entries.get("/Obj"));
        object
            .and_then(|object| id(&object))
            .is_some_and(|id| is_gone(&id))
    };
    for tag in tags.into_iter().filter_map(dict) {
        let Some(kids) = tag.get("/K") else { continue };
        if refers(&kids) {
            tag.remove("/K");
        } else if let Some(all) = array(kids).filter(|all| all.iter().any(|kid| refers(&kid))) {
            let kept = pdf.new_array();
            let others = all.iter().filter(|kid| !refers(kid));
            others.for_each(|kid| kept.push(kid));
            tag.set("/K", &kept);
        }
    }
    Ok(())
}

/// `None` when one of them cannot be read.
fn names_in(contents: &[QPdfObject], budget: &Budget) -> Option<HashSet<String>> {
    let mut names = HashSet::new();
    let streams = contents.iter();
    for content in streams.filter(|one| one.get_type() == QPdfObjectType::Stream) {
        add_names(&decoded(content.clone(), MOST, budget)?, &mut names);
    }
    Some(names)
}

/// Looks once at each dictionary that the document reaches, with the object that has it. `false`
/// when there are too many.
fn look(pdf: &QPdf, mut at: impl FnMut(&QPdfObject, &QPdfDictionary)) -> bool {
    let mut seen: HashSet<Id> = HashSet::new();
    let mut left: Vec<QPdfObject> = pdf.get_trailer().map(Into::into).into_iter().collect();
    for _ in 0..MOST_VALUES {
        let Some(object) = left.pop() else {
            return true;
        };
        if id(&object).is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let entries: QPdfDictionary = match object.get_type() {
            QPdfObjectType::Array => {
                left.extend(QPdfArray::from(object).iter());
                continue;
            }
            QPdfObjectType::Stream => QPdfStream::from(object.clone()).get_dictionary(),
            QPdfObjectType::Dictionary => object.clone().into(),
            _ => continue,
        };
        at(&object, &entries);
        left.extend(entries.keys().iter().filter_map(|key| entries.get(key)));
    }
    false
}
