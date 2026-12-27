//! Fonts and images of a page.
//!
//! Some programs write one list of resources for the whole document. A single page would then
//! bring along every image of the original, so only what the page draws is kept.

use std::collections::{HashMap, HashSet};

use qpdf::{
    QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use super::object::{Id, id, indirect, is_name};
use crate::document::{dict, inherited};

/// The resources of a page, as an object that several pages can refer to.
pub fn of(page: &QPdfDictionary) -> Option<QPdfDictionary> {
    let own = page.has("/Resources");
    let resources = inherited(page, "/Resources")?;
    // Written directly in a parent, it would be repeated in every page.
    dict(if own { resources } else { indirect(resources) })
}

/// The lists used by more than one page.
pub fn shared(pages: &[QPdfDictionary]) -> HashSet<Id> {
    let mut uses: HashMap<Id, u32> = HashMap::new();
    for resources in pages.iter().filter_map(of) {
        let lists = ["/XObject", "/Font"].map(|category| resources.get(category));
        let ids = lists.iter().flatten().filter_map(id);
        for id in id(&resources).into_iter().chain(ids) {
            *uses.entry(id).or_default() += 1;
        }
    }
    uses.retain(|_, count| *count > 1);
    uses.into_keys().collect()
}

/// The resources without what this page does not use, when they are shared with other pages.
pub fn trimmed(
    page: &QPdfDictionary,
    resources: QPdfDictionary,
    shared: &HashSet<Id>,
) -> QPdfDictionary {
    let is_shared = |object: &QPdfObject| id(object).is_some_and(|id| shared.contains(&id));
    let any_shared = is_shared(resources.as_object())
        || ["/XObject", "/Font"]
            .iter()
            .any(|category| resources.get(category).is_some_and(|list| is_shared(&list)));
    if !any_shared {
        return resources;
    }
    // When in doubt, everything stays.
    let Some(used) = names_in_page(page, &resources) else {
        return resources;
    };
    let pdf = resources.owner();
    let new = pdf.new_dictionary();
    for category in resources.keys() {
        let Some(value) = resources.get(&category) else {
            continue;
        };
        let Some(list) = dict(value.clone()) else {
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
                    QPdfObjectType::Stream => {
                        let stream = QPdfStream::from(resource);
                        let entries = stream.get_dictionary();
                        if !is_name(&entries, "/Subtype", "/Image") && !entries.has("/Resources") {
                            let data = stream.get_data(StreamDecodeLevel::Generalized).ok()?;
                            add_names(&data, &mut names);
                        }
                    }
                    QPdfObjectType::Dictionary => {
                        let font = QPdfDictionary::from(resource);
                        // Letters that are drawings.
                        if is_name(&font, "/Subtype", "/Type3") && !font.has("/Resources") {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            looked_at.insert(name);
        }
    }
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
