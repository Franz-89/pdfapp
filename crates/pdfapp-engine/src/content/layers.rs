//! The layers of a document, which readers show or hide.

use std::collections::HashSet;

use qpdf::{QPdf, QPdfDictionary, QPdfObject};

use crate::assemble::object::{Id, id, is_name, name};
use crate::document::{array, dict};

/// Of a group. Each mark can have a group, and each group the same long list.
const MOST_LAYERS: usize = 1000;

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
    pub fn hide(&self, layer: &QPdfObject) -> bool {
        let Some(dictionary) = dict(layer.clone()) else {
            return false;
        };
        if is_name(&dictionary, "/Type", "/OCMD") {
            self.hide_group(&dictionary)
        } else {
            self.hide_one(layer)
        }
    }

    fn hide_one(&self, layer: &QPdfObject) -> bool {
        id(layer).is_some_and(|id| self.others.contains(&id)) != self.are_hidden
    }

    /// A formula of layers, in `/VE`, is not worked out: its content counts as shown.
    fn hide_group(&self, group: &QPdfDictionary) -> bool {
        let Some(layers) = group.get("/OCGs") else {
            return false;
        };
        if group.has("/VE") {
            return false;
        }
        let hidden: Vec<bool> = match array(layers.clone()) {
            Some(all) => {
                let all = all.iter().take(MOST_LAYERS);
                all.map(|layer| self.hide_one(&layer)).collect()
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
