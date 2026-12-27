//! The page numbers that readers show, such as i, ii, iii, 1, 2, 3.

use std::collections::{BTreeMap, HashSet};

use qpdf::{QPdf, QPdfDictionary};

use super::object::{id, integer, name, string};
use crate::document::{array, dict};

#[derive(Clone, Debug, PartialEq)]
struct Label {
    /// `/D`, `/R`, `/r`, `/A` or `/a`. Without it, only the prefix is shown.
    style: Option<String>,
    prefix: Option<Vec<u8>>,
    number: i64,
}

/// By the first page they are for.
pub struct Labels(BTreeMap<u32, Label>);

impl Labels {
    pub fn read(root: &QPdfDictionary) -> Option<Labels> {
        let mut labels = BTreeMap::new();
        let mut waiting = vec![root.get("/PageLabels").and_then(dict)?];
        let mut seen = HashSet::new();
        while let Some(node) = waiting.pop() {
            if id(&node).is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            if let Some(entries) = node.get("/Nums").and_then(array) {
                for index in (0..entries.len()).step_by(2) {
                    let page = entries.get(index).and_then(|page| integer(&page));
                    let label = entries.get(index + 1).and_then(dict);
                    if let (Some(page), Some(label)) =
                        (page.and_then(|page| u32::try_from(page).ok()), label)
                    {
                        labels.insert(page, Label::read(&label));
                    }
                }
            }
            if let Some(kids) = node.get("/Kids").and_then(array) {
                waiting.extend(kids.iter().filter_map(dict));
            }
        }
        (!labels.is_empty()).then_some(Labels(labels))
    }

    fn get(&self, page: u32) -> Label {
        match self.0.range(..=page).next_back() {
            Some((first, label)) => Label {
                number: label.number.saturating_add((page - first).into()),
                ..label.clone()
            },
            None => Label::plain(page),
        }
    }
}

impl Label {
    fn read(label: &QPdfDictionary) -> Label {
        Label {
            style: label
                .get("/S")
                .and_then(|style| name(&style))
                .filter(|style| ["/D", "/R", "/r", "/A", "/a"].contains(&style.as_str())),
            prefix: label.get("/P").and_then(|prefix| string(&prefix)),
            number: label
                .get("/St")
                .and_then(|n| integer(&n))
                .unwrap_or(1)
                .max(1),
        }
    }

    fn plain(page: u32) -> Label {
        Label {
            style: Some("/D".into()),
            prefix: None,
            number: i64::from(page) + 1,
        }
    }
}

/// The labels of the result. `pages` gives the original page of each one and the labels of its
/// document. `None` when no document had any: then readers count from 1.
pub fn write<'a>(
    pdf: &QPdf,
    pages: impl Iterator<Item = (u32, Option<&'a Labels>)>,
) -> Option<QPdfDictionary> {
    let mut any = false;
    let mut expected: Option<Label> = None;
    let entries = pdf.new_array();
    for (position, (page, labels)) in (0..).zip(pages) {
        any |= labels.is_some();
        let label = labels.map_or_else(|| Label::plain(page), |labels| labels.get(page));
        if expected.as_ref() != Some(&label) {
            let entry = pdf.new_dictionary();
            if let Some(style) = &label.style {
                entry.set("/S", pdf.new_name(style));
            }
            if let Some(prefix) = &label.prefix {
                entry.set("/P", pdf.new_binary_string(prefix));
            }
            if label.number != 1 {
                entry.set("/St", pdf.new_integer(label.number));
            }
            entries.push(pdf.new_integer(position));
            entries.push(entry);
        }
        expected = Some(Label {
            number: label.number.saturating_add(1),
            ..label
        });
    }
    any.then(|| pdf.new_dictionary_from([("/Nums", entries)]))
}
