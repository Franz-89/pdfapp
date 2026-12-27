//! Layers that can be shown and hidden ("optional content").

use std::collections::HashSet;

use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject};

use super::object::{Id, bring, id, is_name};
use super::source::Source;
use crate::document::{array, dict};

/// The layers of all the sources. The objects are those that the pages refer to.
pub fn write<'a>(target: &QPdf, sources: impl Iterator<Item = &'a Source>) -> Option<QPdfObject> {
    let mut all: Vec<QPdfDictionary> = sources
        .filter_map(|source| source.root.get("/OCProperties").and_then(dict))
        .collect();
    if all.len() < 2 {
        return all.pop().map(|only| bring(target, only.into()));
    }

    let layers = target.new_array();
    let hidden = target.new_array();
    let lists = ["/Order", "/RBGroups", "/Locked", "/AS"].map(|key| (key, target.new_array()));
    for properties in &all {
        let own = properties.get("/OCGs").and_then(array);
        copy_items(target, own.as_ref(), &layers);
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
                if id(&layer).is_some_and(|id| !visible.contains(&id)) {
                    hidden.push(bring(target, layer));
                }
            }
        } else {
            copy_items(
                target,
                settings.get("/OFF").and_then(array).as_ref(),
                &hidden,
            );
        }
        for (key, list) in &lists {
            copy_items(target, settings.get(key).and_then(array).as_ref(), list);
        }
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

fn copy_items(target: &QPdf, from: Option<&QPdfArray>, to: &QPdfArray) {
    for item in from.iter().flat_map(|from| from.iter()) {
        to.push(bring(target, item));
    }
}
