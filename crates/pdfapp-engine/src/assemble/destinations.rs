//! Places in a document that links and bookmarks go to, written directly or by name.

use std::collections::{BTreeMap, HashSet};

use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use super::object::{Id, id, integer, name, new_indirect, string};
use super::source::Pages;
use crate::document::{array, dict, number};

/// A page and how to show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Destination {
    pub page: u32,
    /// What follows the page in the array, such as `/XYZ 0 800 null`.
    view: String,
}

impl Destination {
    /// The array for this destination, in the document of `page`.
    pub fn to_array(&self, page: &QPdfDictionary) -> QPdfObject {
        let pdf = page.owner();
        let mut array: QPdfArray = pdf
            .parse_object(&format!("[null {}]", self.view))
            .expect("it is made only of numbers and known names")
            .into();
        array.set(0, page);
        array.into()
    }
}

/// Names come from two places, and the same name can be in both.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Name {
    /// A string, from the tree `/Names /Dests`.
    String(Vec<u8>),
    /// A name with its slash, from the dictionary `/Dests` of the oldest documents.
    Old(String),
}

impl Name {
    fn of(object: &QPdfObject) -> Option<Name> {
        string(object)
            .map(Name::String)
            .or_else(|| name(object).map(Name::Old))
    }

    /// The same text in the other place: some documents mix them up.
    fn other(&self) -> Option<Name> {
        match self {
            Name::String(bytes) => {
                let text = std::str::from_utf8(bytes).ok()?;
                Some(Name::Old(format!("/{text}")))
            }
            Name::Old(name) => Some(Name::String(name.as_bytes()[1..].to_vec())),
        }
    }

    pub fn renamed(&self, is_taken: impl Fn(&Name) -> bool) -> Name {
        (2u32..)
            .map(|n| match self {
                Name::String(bytes) => {
                    Name::String([bytes.as_slice(), format!("_{n}").as_bytes()].concat())
                }
                Name::Old(name) => Name::Old(format!("{name}_{n}")),
            })
            .find(|name| !is_taken(name))
            .expect("there are more numbers than names")
    }

    pub fn to_object(&self, pdf: &QPdf) -> QPdfObject {
        match self {
            Name::String(bytes) => pdf.new_binary_string(bytes),
            Name::Old(name) => pdf.new_name(name),
        }
    }

    /// qpdf gives names as text. One that is not would not be found again if written.
    pub fn is_exact(&self) -> bool {
        !matches!(self, Name::Old(name) if name.contains(char::REPLACEMENT_CHARACTER))
    }
}

/// The destinations that have a name.
#[derive(Default)]
pub struct Destinations(pub BTreeMap<Name, Destination>);

impl Destinations {
    pub fn read(root: &QPdfDictionary, pages: &Pages) -> Destinations {
        let mut all = BTreeMap::new();
        if let Some(old) = root.get("/Dests").and_then(dict) {
            for key in old.keys() {
                if let Some(place) = old.get(&key).and_then(|v| explicit(v, pages)) {
                    all.insert(Name::Old(key), place);
                }
            }
        }
        for (key, value) in read_name_tree(root, "/Dests") {
            if let Some(place) = explicit(value, pages) {
                all.insert(Name::String(key), place);
            }
        }
        Destinations(all)
    }

    /// Where a `/Dest` or a `/D` goes, and the name it uses. `None` when it goes nowhere.
    pub fn resolve(
        &self,
        value: &QPdfObject,
        pages: &Pages,
    ) -> Option<(Option<Name>, Destination)> {
        let Some(name) = Name::of(value) else {
            return Some((None, explicit(value.clone(), pages)?));
        };
        if let Some(found) = self.0.get(&name) {
            return Some((Some(name), found.clone()));
        }
        // Written in one way and defined in the other: from now on it is explicit.
        self.0
            .get(&name.other()?)
            .map(|found| (None, found.clone()))
    }
}

/// An array, or a dictionary with the array in `/D`.
fn explicit(value: QPdfObject, pages: &Pages) -> Option<Destination> {
    let value = match value.get_type() {
        QPdfObjectType::Dictionary => QPdfDictionary::from(value).get("/D")?,
        _ => value,
    };
    let array = array(value)?;
    let page = array.get(0)?;
    let page = match integer(&page) {
        // Only correct for other files, but readers accept it.
        Some(index) => u32::try_from(index)
            .ok()
            .filter(|&index| (index as usize) < pages.list.len())?,
        None => pages.index(id(&page)?)?,
    };
    Some(Destination {
        page,
        view: view(&array),
    })
}

fn view(array: &QPdfArray) -> String {
    const KINDS: [&str; 8] = [
        "/XYZ", "/Fit", "/FitH", "/FitV", "/FitR", "/FitB", "/FitBH", "/FitBV",
    ];
    let kind = array.get(1).and_then(|kind| name(&kind));
    let Some(kind) = kind.filter(|kind| KINDS.contains(&kind.as_str())) else {
        return "/XYZ null null null".into();
    };
    // No kind has more than four numbers.
    let numbers =
        array.iter().skip(2).take(4).map(|value| {
            number(value).map_or_else(|| " null".into(), |number| format!(" {number}"))
        });
    [kind].into_iter().chain(numbers).collect()
}

/// The entries of one of the trees in `/Names`, in order.
pub fn read_name_tree(root: &QPdfDictionary, tree: &str) -> Vec<(Vec<u8>, QPdfObject)> {
    let mut entries = Vec::new();
    let top = root
        .get("/Names")
        .and_then(dict)
        .and_then(|names| names.get(tree))
        .and_then(dict);
    let mut waiting: Vec<QPdfDictionary> = top.into_iter().collect();
    let mut seen: HashSet<Id> = HashSet::new();
    while let Some(node) = waiting.pop() {
        // A damaged tree can contain itself.
        if id(&node).is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        if let Some(names) = node.get("/Names").and_then(array) {
            for index in (0..names.len()).step_by(2) {
                if let (Some(key), Some(value)) = (
                    names.get(index).and_then(|key| string(&key)),
                    names.get(index + 1),
                ) {
                    entries.push((key, value));
                }
            }
        }
        if let Some(kids) = node.get("/Kids").and_then(array) {
            let kids: Vec<_> = kids.iter().filter_map(dict).collect();
            waiting.extend(kids.into_iter().rev());
        }
    }
    entries
}

/// Writes a tree for `/Names`. `None` when there is nothing to write.
pub fn write_name_tree(
    pdf: &QPdf,
    entries: &BTreeMap<Vec<u8>, QPdfObject>,
) -> Option<QPdfDictionary> {
    const LEAF: usize = 64;
    if entries.is_empty() {
        return None;
    }
    let entries: Vec<_> = entries.iter().collect();
    let leaves: Vec<QPdfDictionary> = entries
        .chunks(LEAF)
        .map(|chunk| {
            let node = new_indirect(pdf);
            let names = pdf.new_array();
            for (key, value) in chunk {
                names.push(pdf.new_binary_string(key));
                names.push(value);
            }
            node.set("/Names", names);
            node
        })
        .collect();
    if leaves.len() == 1 {
        return leaves.into_iter().next();
    }
    let kids = pdf.new_array();
    for (leaf, chunk) in leaves.iter().zip(entries.chunks(LEAF)) {
        // Every node but the first says where it begins and ends.
        let limits = [chunk[0].0, chunk[chunk.len() - 1].0].map(|key| pdf.new_binary_string(key));
        leaf.set("/Limits", pdf.new_array_from(limits));
        kids.push(leaf);
    }
    let top = new_indirect(pdf);
    top.set("/Kids", kids);
    Some(top)
}
