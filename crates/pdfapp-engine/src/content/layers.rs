//! The layers of a document, which readers show or hide.

use std::collections::HashSet;

use qpdf::{QPdf, QPdfDictionary, QPdfObject};

use super::budget::Budget;
use crate::assemble::object::{Id, id, is_name, name};
use crate::document::{array, dict};

/// How the layers are when the document opens.
#[derive(Debug, Default)]
pub struct Layers {
    /// All but `others`.
    are_hidden: bool,
    others: HashSet<Id>,
}

impl Layers {
    pub fn of(pdf: &QPdf) -> Layers {
        let settings = || {
            let root = pdf.get_root()?;
            root.get("/OCProperties")
                .and_then(dict)?
                .get("/D")
                .and_then(dict)
        };
        let Some(settings) = settings() else {
            return Layers::default();
        };
        let are_hidden = is_name(&settings, "/BaseState", "/OFF");
        let others = settings.get(if are_hidden { "/ON" } else { "/OFF" });
        let others = others.and_then(array);
        Layers {
            are_hidden,
            others: others
                .iter()
                .flat_map(|all| all.iter())
                .filter_map(|layer| id(&layer))
                .collect(),
        }
    }

    /// Whether something on this layer, or on this group of them, is not shown.
    pub fn hide(&self, layer: &QPdfObject, budget: &Budget) -> bool {
        let Some(dictionary) = dict(layer.clone()) else {
            return false;
        };
        if is_name(&dictionary, "/Type", "/OCMD") {
            self.hide_group(&dictionary, budget)
        } else {
            self.hide_one(layer)
        }
    }

    fn hide_one(&self, layer: &QPdfObject) -> bool {
        id(layer).is_some_and(|id| self.others.contains(&id)) != self.are_hidden
    }

    /// A formula of layers, in `/VE`, is not worked out: its content counts as shown.
    fn hide_group(&self, group: &QPdfDictionary, budget: &Budget) -> bool {
        let Some(layers) = group.get("/OCGs") else {
            return false;
        };
        if group.has("/VE") {
            return false;
        }
        let hidden: Vec<bool> = match array(layers.clone()) {
            Some(all) => {
                // Many groups can have the same long list.
                if !budget.objects(all.len()) {
                    return false;
                }
                all.iter().map(|layer| self.hide_one(&layer)).collect()
            }
            None => vec![self.hide_one(&layers)],
        };
        if hidden.is_empty() {
            return false;
        }
        let policy = group.get("/P").and_then(|policy| name(&policy));
        match policy.as_deref() {
            Some("/AllOn") => hidden.contains(&true),
            Some("/AnyOff") => !hidden.contains(&true),
            Some("/AllOff") => hidden.contains(&false),
            _ => !hidden.contains(&false),
        }
    }
}
