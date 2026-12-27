//! Fonts and images of a page.
//!
//! Some programs list the images of the whole document in every page. A single page would then
//! bring all of them along, so only what the page draws is kept.

use std::collections::HashSet;

use qpdf::{
    QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use super::object::{indirect, is_exact, is_name};
use crate::document::{array, dict, inherited};

/// The resources of a page, as an object that several pages can refer to.
pub fn of(page: &QPdfDictionary) -> Option<QPdfDictionary> {
    let own = page.has("/Resources");
    let resources = inherited(page, "/Resources")?;
    // Written directly in a parent, it would be repeated in every page.
    dict(if own { resources } else { indirect(resources) })
}

/// The resources without what this page does not use.
pub fn trimmed(page: &QPdfDictionary, resources: QPdfDictionary) -> QPdfDictionary {
    // When in doubt, everything stays.
    let Some(used) = names_in_page(page, &resources) else {
        return resources;
    };
    let categories = resources.keys();
    if !categories.iter().all(|category| is_exact(category)) {
        return resources;
    }
    let pdf = resources.owner();
    let new = pdf.new_dictionary();
    for category in categories {
        let Some(value) = resources.get(&category) else {
            continue;
        };
        let list = dict(value.clone());
        // Names that cannot be copied one by one are copied with their whole list.
        let list = list.filter(|list| list.keys().iter().all(|name| is_exact(name)));
        let Some(list) = list else {
            new.set(&category, value);
            continue;
        };
        let kept = pdf.new_dictionary();
        for name in list.keys() {
            // Color spaces such as `/DefaultRGB` apply without being named.
            if (used.contains(&name) || name.starts_with("/Default"))
                && let Some(resource) = list.get(&name)
            {
                kept.set(&name, resource);
            }
        }
        new.set(&category, kept);
    }
    new
}

/// Every name in the content of the page, and in the drawings that use the resources of the
/// page because they have none. `None` when it cannot be known.
fn names_in_page(page: &QPdfDictionary, resources: &QPdfDictionary) -> Option<HashSet<String>> {
    let mut names = HashSet::new();
    if page.has("/Contents") {
        add_names(&page.get_page_content_data().ok()?, &mut names);
    }
    for annotation in page
        .get("/Annots")
        .and_then(array)
        .iter()
        .flat_map(|a| a.iter())
    {
        let looks = dict(annotation).and_then(|annotation| annotation.get("/AP"));
        if let Some(looks) = looks.and_then(dict) {
            add_drawings(&looks, 2, &mut names)?;
        }
    }
    let mut looked_at = HashSet::new();
    loop {
        let new: Vec<String> = names.difference(&looked_at).cloned().collect();
        if new.is_empty() {
            return Some(names);
        }
        for name in new {
            for category in ["/XObject", "/Pattern", "/Font"] {
                let resource = resources
                    .get(category)
                    .and_then(dict)
                    .and_then(|list| list.get(&name));
                let Some(resource) = resource else { continue };
                match resource.get_type() {
                    QPdfObjectType::Stream => add_drawing(resource, &mut names)?,
                    QPdfObjectType::Dictionary => {
                        let font = QPdfDictionary::from(resource);
                        // Letters that are drawings.
                        if is_name(&font, "/Subtype", "/Type3")
                            && !font.has("/Resources")
                            && let Some(letters) = font.get("/CharProcs").and_then(dict)
                        {
                            add_drawings(&letters, 1, &mut names)?;
                        }
                    }
                    _ => {}
                }
            }
            looked_at.insert(name);
        }
    }
}

/// The names in all the drawings of a dictionary, and in the dictionaries in it.
fn add_drawings(all: &QPdfDictionary, depth: u32, names: &mut HashSet<String>) -> Option<()> {
    for key in all.keys() {
        if !is_exact(&key) {
            return None;
        }
        let Some(value) = all.get(&key) else { continue };
        match value.get_type() {
            QPdfObjectType::Stream => add_drawing(value, names)?,
            QPdfObjectType::Dictionary if depth > 1 => {
                add_drawings(&value.into(), depth - 1, names)?;
            }
            _ => {}
        }
    }
    Some(())
}

/// The names in a drawing without its own resources.
fn add_drawing(drawing: QPdfObject, names: &mut HashSet<String>) -> Option<()> {
    let stream = QPdfStream::from(drawing);
    let entries = stream.get_dictionary();
    if !is_name(&entries, "/Subtype", "/Image") && !entries.has("/Resources") {
        add_names(
            &stream.get_data(StreamDecodeLevel::Generalized).ok()?,
            names,
        );
    }
    Some(())
}

/// Finds more names than there are, because it also looks inside texts and inline images.
/// That is harmless, and much faster than understanding the content.
fn add_names(content: &[u8], names: &mut HashSet<String>) {
    let is_end =
        |byte: u8| byte.is_ascii_whitespace() || byte == 0 || b"/[]<>(){}%".contains(&byte);
    let mut rest = content;
    while let Some(slash) = rest.iter().position(|&byte| byte == b'/') {
        rest = &rest[slash + 1..];
        let end = rest.iter().position(|&byte| is_end(byte));
        let raw = &rest[..end.unwrap_or(rest.len())];
        let mut name = vec![b'/'];
        let mut index = 0;
        while index < raw.len() {
            let hex = (raw[index] == b'#')
                .then(|| raw.get(index + 1..index + 3))
                .flatten()
                .and_then(|digits| std::str::from_utf8(digits).ok())
                .and_then(|digits| u8::from_str_radix(digits, 16).ok());
            name.push(hex.unwrap_or(raw[index]));
            index += if hex.is_some() { 3 } else { 1 };
        }
        names.insert(String::from_utf8_lossy(&name).into_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_in_a_content() {
        let mut names = HashSet::new();
        add_names(b"q /Im1 Do/F#31 12 Tf[/a]TJ /Last", &mut names);
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort();
        assert_eq!(names, ["/F1", "/Im1", "/Last", "/a"]);
    }
}
