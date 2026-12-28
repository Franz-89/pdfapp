//! Layers that can be shown and hidden ("optional content").

use std::collections::HashSet;

use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use super::object::{Id, bring, id, is_name, name, string};
use super::source::Source;
use crate::document::{array, dict};

/// The layers of the sources. The objects are those that the pages refer to. `sources` tells
/// which ones have all their pages in the result: of the others, only the layers that the pages
/// use are kept. `before` is an object made when the pages were already copied, and nothing else.
pub fn write<'a>(
    target: &QPdf,
    sources: impl Iterator<Item = (&'a Source, bool)>,
    before: &QPdfObject,
) -> Option<QPdfObject> {
    let mut all: Vec<(QPdfDictionary, bool)> = sources
        .filter_map(|(source, whole)| {
            Some((source.root.get("/OCProperties").and_then(dict)?, whole))
        })
        .collect();
    if let [(_, true)] = all[..] {
        return all.pop().map(|(only, _)| bring(target, only.into()));
    }

    let layers = target.new_array();
    let hidden = target.new_array();
    let lists = ["/Order", "/RBGroups", "/Locked", "/AS"].map(|key| (key, target.new_array()));
    for (properties, whole) in &all {
        let filter = Filter {
            target,
            last: (!whole).then(|| before.get_id()),
        };
        let own = properties.get("/OCGs").and_then(array);
        filter.copy_items(own.as_ref(), &layers);
        let Some(settings) = properties.get("/D").and_then(dict) else {
            continue;
        };
        if is_name(&settings, "/BaseState", "/OFF") {
            // In the result layers are visible unless written otherwise.
            let visible: HashSet<Id> = settings
                .get("/ON")
                .and_then(array)
                .iter()
                .flat_map(|on| on.iter())
                .filter_map(|layer| id(&layer))
                .collect();
            for layer in own.iter().flat_map(|own| own.iter()) {
                if id(&layer).is_some_and(|id| !visible.contains(&id))
                    && let Some(layer) = filter.copy(layer, 1)
                {
                    hidden.push(layer);
                }
            }
        } else {
            filter.copy_items(settings.get("/OFF").and_then(array).as_ref(), &hidden);
        }
        for (key, list) in &lists {
            filter.copy_items(settings.get(key).and_then(array).as_ref(), list);
        }
    }
    if layers.is_empty() {
        return None;
    }

    let settings = target.new_dictionary();
    for (key, list) in lists.into_iter().chain([("/OFF", hidden)]) {
        if !list.is_empty() {
            settings.set(key, list);
        }
    }
    let properties = target.new_dictionary();
    properties.set("/OCGs", layers);
    properties.set("/D", settings);
    Some(properties.into())
}

struct Filter<'a> {
    target: &'a QPdf,
    /// Layers copied after this object are used by no page. `None` to keep them all.
    last: Option<u32>,
}

impl Filter<'_> {
    fn copy_items(&self, from: Option<&QPdfArray>, to: &QPdfArray) {
        const DEEPEST: u32 = 32;
        for item in from.iter().flat_map(|from| from.iter()) {
            if let Some(item) = self.copy(item, DEEPEST) {
                to.push(item);
            }
        }
    }

    /// A layer, a list of layers with or without a title, or a dictionary with a list.
    fn copy(&self, item: QPdfObject, depth: u32) -> Option<QPdfObject> {
        if let Some(title) = string(&item) {
            return Some(self.target.new_binary_string(title));
        }
        let Some(last) = self.last else {
            return Some(bring(self.target, item));
        };
        if depth == 0 {
            return None;
        }
        if let Some(list) = array(item.clone()) {
            let mut layers = 0;
            let kept: Vec<_> = list
                .iter()
                .filter_map(|item| {
                    let is_title = item.get_type() == QPdfObjectType::String;
                    let copy = self.copy(item, depth - 1)?;
                    layers += u32::from(!is_title);
                    Some(copy)
                })
                .collect();
            return (layers > 0).then(|| self.target.new_array_from(kept).into());
        }
        let Some(dictionary) = dict(item.clone()) else {
            return Some(bring(self.target, item));
        };
        let Some(list) = dictionary.get("/OCGs") else {
            // Copying again what the pages already brought gives the same object.
            let copy = bring(self.target, item);
            return (copy.get_id() <= last).then_some(copy);
        };
        let list = self.copy(list, depth - 1)?;
        let new = self.target.new_dictionary();
        for key in ["/Event", "/Category"] {
            match dictionary.get(key) {
                Some(value) if key == "/Event" => {
                    new.set(key, self.target.new_name(&name(&value)?));
                }
                Some(value) => new.set(key, bring(self.target, value)),
                None => {}
            }
        }
        new.set("/OCGs", list);
        Some(new.into())
    }
}
