//! Connects the annotations of the chosen pages to each other, to their fields and to the new
//! pages.
//!
//! Everything is prepared in the source document, as new objects next to the old ones, which
//! stay as they are. Copying the new pages then brings along only what they need: a forgotten
//! reference to an old page, field or annotation would bring much of the document with it.

use std::collections::{HashMap, HashSet};

use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};

use super::Plan;
use super::form::{self, Form};
use super::object::{Id, id, is_exact, is_name, name, new_indirect, shallow_copy, string, text};
use super::source::Source;
use crate::document::{array, dict};

/// What becomes of a value.
#[derive(Clone)]
enum Rewired {
    Same,
    New(QPdfObject),
    /// It was about something that is not in the result.
    Gone,
}

/// The new annotations and fields of one instance. See [`Plan`].
pub struct Wiring<'a> {
    plan: &'a Plan<'a>,
    instance: usize,
    source: &'a Source,
    annotations: HashMap<Id, QPdfObject>,
    /// By position in the form of the source.
    fields: HashMap<usize, QPdfObject>,
    done: HashMap<Id, Rewired>,
    depth: u32,
    /// Links to pages that are not in the result.
    pub lost: u32,
    /// The fields that are no longer calculated.
    pub not_calculated: HashSet<usize>,
}

/// Why a link cannot be connected.
pub enum Missing {
    /// Its page is not in the result.
    Page,
    /// It went nowhere in the original, too.
    Nowhere,
}

/// Entries that never refer to other annotations, pages or fields: not looking into them saves
/// most of the time.
const PLAIN: &[&str] = &[
    "/AP",
    "/AS",
    "/BE",
    "/BS",
    "/Border",
    "/C",
    "/Contents",
    "/DS",
    "/DV",
    "/F",
    "/FT",
    "/Ff",
    "/IC",
    "/InkList",
    "/L",
    "/M",
    "/MK",
    "/NM",
    "/OC",
    "/Opt",
    "/QuadPoints",
    "/RC",
    "/Rect",
    "/Subtype",
    "/TU",
    "/Type",
    "/Vertices",
];

impl<'a> Wiring<'a> {
    pub fn connect(plan: &'a Plan<'a>, instance: usize) -> Wiring<'a> {
        let source = &plan.sources[plan.instances[instance].source];
        let mut wiring = Wiring {
            plan,
            instance,
            source,
            annotations: HashMap::new(),
            fields: HashMap::new(),
            done: HashMap::new(),
            depth: 0,
            lost: 0,
            not_calculated: HashSet::new(),
        };
        wiring.connect_annotations();
        wiring
    }

    /// The new object of a field, if it is in this instance.
    pub fn field(&self, node: usize) -> Option<&QPdfObject> {
        self.fields.get(&node)
    }

    fn pdf(&self) -> &'a QPdf {
        &self.source.pdf
    }

    fn connect_annotations(&mut self) {
        let form = self.source.form.as_ref();
        // First every object, then what is in them, because they refer to each other.
        let mut kept = Vec::new();
        for (&page, &position) in &self.plan.instances[self.instance].pages {
            let annotations = self.source.pages.annotations(page);
            for (index, old) in annotations.into_iter().enumerate() {
                if let Err(missing) = self.check_link(&old) {
                    self.count(missing);
                    continue;
                }
                let new = new_indirect(self.pdf());
                let node = form.and_then(|form| form.widget(page, index));
                if let Some(id) = id(&old) {
                    self.annotations.insert(id, new.as_object().clone());
                }
                if let Some(node) = node {
                    self.fields.insert(node, new.as_object().clone());
                }
                kept.push((position, old, new, node));
            }
        }
        if let Some(form) = form {
            self.connect_fields(form);
        }

        let mut lists: HashMap<usize, QPdfArray> = HashMap::new();
        for (position, old, new, node) in kept {
            self.fill(&old, &new, node);
            let page = &self.plan.new_pages[position];
            new.set("/P", page);
            lists
                .entry(position)
                .or_insert_with(|| self.pdf().new_array())
                .push(&new);
        }
        for (position, list) in lists {
            self.plan.new_pages[position].set("/Annots", list);
        }
    }

    fn connect_fields(&mut self, form: &Form) {
        let chosen = &self.plan.fields[self.instance];
        for node in chosen.nodes() {
            if !self.fields.contains_key(&node) {
                let new = new_indirect(self.pdf());
                self.fields.insert(node, new.as_object().clone());
                self.fill(form.dictionary(node), &new, Some(node));
            }
        }
        for node in chosen.nodes() {
            let new = QPdfDictionary::from(self.fields[&node].clone());
            if let Some(parent) = form.parent(node) {
                new.set("/Parent", &self.fields[&parent]);
            } else {
                self.plan.adapted[self.plan.instances[self.instance].source].complete(&new);
            }
            let kids = form.kids(node);
            let present: Vec<bool> = kids.iter().map(|&kid| chosen.has(kid)).collect();
            if present.contains(&true) {
                let kids = kids.iter().filter_map(|kid| self.fields.get(kid).cloned());
                new.set("/Kids", self.pdf().new_array_from(kids));
            }
            if let Some(options) = form.options_of(node, &present) {
                new.set("/Opt", options);
            }
        }
    }

    /// Copies the entries of an annotation, of a field, or of an object that is both.
    fn fill(&mut self, old: &QPdfDictionary, new: &QPdfDictionary, node: Option<usize>) {
        let form = self.source.form.as_ref();
        let signature = node.is_some_and(|node| form.is_some_and(|form| form.is_signature(node)));
        for key in old.keys() {
            let Some(value) = old.get(&key) else { continue };
            let value = match key.as_str() {
                // Numbers in the tree of the accessibility tags, which is not in the result.
                "/P" | "/StructParent" => None,
                "/Kids" | "/Parent" if node.is_some() => None,
                // What was signed is another file.
                "/V" if signature => None,
                "/T" => {
                    let renamed =
                        node.and_then(|node| self.plan.fields[self.instance].new_name(node));
                    Some(renamed.map_or(value, |name| self.pdf().new_utf8_string(name)))
                }
                "/DA" => Some(self.appearance(value)),
                "/Dest" => self.destination_or_count(&value),
                "/AA" => {
                    let value = node.map_or(Some(value.clone()), |node| {
                        self.without_wrong_calculation(node, value)
                    });
                    value.and_then(|value| self.rewire_or_drop(value))
                }
                key if PLAIN.contains(&key) => Some(value),
                _ => self.rewire_or_drop(value),
            };
            if let Some(value) = value {
                new.set(&key, value);
            }
        }
    }

    fn appearance(&self, value: QPdfObject) -> QPdfObject {
        let fonts = &self.plan.adapted[self.plan.instances[self.instance].source].fonts;
        match string(&value) {
            Some(text) if !fonts.is_empty() => self
                .pdf()
                .new_binary_string(form::rename_fonts(&text, fonts)),
            _ => value,
        }
    }

    /// The events of a field, without its calculation if that would use the fields of another
    /// file: scripts find the fields by name.
    fn without_wrong_calculation(&mut self, node: usize, events: QPdfObject) -> Option<QPdfObject> {
        let (Some(form), Some(all)) = (&self.source.form, dict(events.clone())) else {
            return Some(events);
        };
        let Some(calculation) = all.get("/C") else {
            return Some(events);
        };
        let fields = &self.plan.fields[self.instance];
        if !fields.is_renamed(form, node) && !fields.is_mentioned(&script(calculation)) {
            return Some(events);
        }
        self.not_calculated.insert(node);
        let rest = shallow_copy(&all);
        rest.remove("/C");
        (!rest.keys().is_empty()).then(|| rest.into())
    }

    /// Finds the links that would do nothing. Those that do also something else are fine.
    fn check_link(&self, annotation: &QPdfDictionary) -> Result<(), Missing> {
        if !is_name(annotation, "/Subtype", "/Link") {
            return Ok(());
        }
        if let Some(place) = annotation.get("/Dest") {
            return self.destination(&place).map(drop);
        }
        match annotation.get("/A").and_then(dict) {
            Some(action) if is_name(&action, "/S", "/GoTo") && !action.has("/Next") => {
                let place = action.get("/D").ok_or(Missing::Nowhere)?;
                self.destination(&place).map(drop)
            }
            _ => Ok(()),
        }
    }

    /// The new value of a `/Dest` or `/D`.
    pub fn destination(&self, value: &QPdfObject) -> Result<QPdfObject, Missing> {
        let source = self.plan.instances[self.instance].source;
        let (name, place) = self
            .source
            .destinations
            .resolve(value, &self.source.pages)
            .ok_or(Missing::Nowhere)?;
        let position = self
            .plan
            .locate(self.instance, place.page)
            .ok_or(Missing::Page)?;
        // A name goes to the first copy of the page.
        if let Some(name) = name
            && name.is_exact()
            && self.plan.first(source, place.page) == Some(position)
        {
            return Ok(match self.plan.renamed[source].get(&name) {
                Some(new) => new.to_object(self.pdf()),
                None => value.clone(),
            });
        }
        Ok(place.to_array(&self.plan.new_pages[position]))
    }

    fn destination_or_count(&mut self, value: &QPdfObject) -> Option<QPdfObject> {
        match self.destination(value) {
            Ok(place) => Some(place),
            Err(missing) => {
                self.count(missing);
                None
            }
        }
    }

    fn count(&mut self, missing: Missing) {
        self.lost += u32::from(matches!(missing, Missing::Page));
    }

    /// An action, or whatever else can refer to parts of the document.
    pub fn rewire_or_drop(&mut self, value: QPdfObject) -> Option<QPdfObject> {
        match self.rewire(&value) {
            Rewired::Same => Some(value),
            Rewired::New(new) => Some(new),
            Rewired::Gone => None,
        }
    }

    fn rewire(&mut self, value: &QPdfObject) -> Rewired {
        const DEEPEST: u32 = 32;
        let kind = value.get_type();
        if kind != QPdfObjectType::Dictionary && kind != QPdfObjectType::Array {
            return Rewired::Same;
        }
        if self.depth == DEEPEST {
            return Rewired::Gone;
        }
        let id = id(value);
        if let Some(id) = id {
            if let Some(page) = self.source.pages.index(id) {
                return match self.plan.locate(self.instance, page) {
                    Some(position) => {
                        Rewired::New(self.plan.new_pages[position].as_object().clone())
                    }
                    None => Rewired::Gone,
                };
            }
            if let Some(new) = self.annotations.get(&id) {
                return Rewired::New(new.clone());
            }
            if let Some(node) = self.source.form.as_ref().and_then(|form| form.node(id)) {
                return self
                    .fields
                    .get(&node)
                    .map_or(Rewired::Gone, |new| Rewired::New(new.clone()));
            }
            if let Some(done) = self.done.get(&id) {
                return done.clone();
            }
            // In a circle, the way back is cut.
            self.done.insert(id, Rewired::Gone);
        }
        self.depth += 1;
        let result = match dict(value.clone()) {
            Some(value) => self.rewire_dictionary(&value),
            None => self.rewire_array(&value.clone().into()),
        };
        self.depth -= 1;
        if let Some(id) = id {
            self.done.insert(id, result.clone());
        }
        result
    }

    fn rewire_array(&mut self, value: &QPdfArray) -> Rewired {
        let mut changed = false;
        let mut items = Vec::new();
        for item in value.iter() {
            match self.rewire(&item) {
                Rewired::Same => items.push(item),
                Rewired::New(new) => {
                    changed = true;
                    items.push(new);
                }
                Rewired::Gone => changed = true,
            }
        }
        if !changed {
            Rewired::Same
        } else if items.is_empty() {
            Rewired::Gone
        } else {
            Rewired::New(self.pdf().new_array_from(items).into())
        }
    }

    fn rewire_dictionary(&mut self, value: &QPdfDictionary) -> Rewired {
        let kind = value.get("/Type").and_then(|kind| name(&kind));
        match kind.as_deref() {
            Some("/Pages" | "/Page" | "/Catalog" | "/StructTreeRoot" | "/StructElem" | "/Bead") => {
                return Rewired::Gone;
            }
            // Layers and attached files know nothing of pages.
            Some("/OCG" | "/OCMD" | "/Filespec" | "/Font") => return Rewired::Same,
            _ => {}
        }
        if value.has("/Subtype") && value.has("/Rect") {
            // An annotation of a page that is not in the result, or of none.
            return Rewired::Gone;
        }
        let action = value.get("/S").and_then(|action| name(&action));
        let names_in = match action.as_deref() {
            Some("/GoTo") => return self.rewire_go_to(value),
            Some("/Thread") => return Rewired::Gone,
            Some("/ResetForm" | "/SubmitForm") => "/Fields",
            Some("/Hide") => "/T",
            _ => "",
        };

        let keys = value.keys();
        if !keys.iter().all(|key| is_exact(key)) {
            // It could not be copied without losing something.
            return Rewired::Same;
        }
        let mut changes = Vec::new();
        for key in keys {
            let Some(entry) = value.get(&key) else {
                continue;
            };
            let entry = if key == names_in {
                self.rename_fields(&entry)
            } else {
                self.rewire(&entry)
            };
            match entry {
                Rewired::Same => {}
                Rewired::New(new) => changes.push((key, Some(new))),
                Rewired::Gone => changes.push((key, None)),
            }
        }
        if changes.is_empty() {
            return Rewired::Same;
        }
        let new = shallow_copy(value);
        for (key, change) in changes {
            match change {
                Some(change) => new.set(&key, change),
                None => new.remove(&key),
            }
        }
        Rewired::New(new.into())
    }

    fn rewire_go_to(&mut self, action: &QPdfDictionary) -> Rewired {
        let next = action
            .get("/Next")
            .and_then(|next| self.rewire_or_drop(next));
        let place = action
            .get("/D")
            .and_then(|place| self.destination_or_count(&place));
        let Some(place) = place else {
            // What came after it still happens.
            return match next {
                Some(next) if next.get_type() == QPdfObjectType::Dictionary => Rewired::New(next),
                _ => Rewired::Gone,
            };
        };
        let new = shallow_copy(action);
        new.set("/D", place);
        // The same place as an accessibility tag.
        new.remove("/SD");
        new.remove("/Next");
        if let Some(next) = next {
            new.set("/Next", next);
        }
        Rewired::New(new.into())
    }

    /// The fields of an action, which can also be written as names.
    fn rename_fields(&mut self, value: &QPdfObject) -> Rewired {
        if let Some(name) = text(value) {
            return match self.plan.fields[self.instance].rename_path(&name) {
                Some(new) => Rewired::New(self.pdf().new_utf8_string(&new)),
                None => Rewired::Same,
            };
        }
        let Some(list) = array(value.clone()) else {
            return self.rewire(value);
        };
        let items: Vec<_> = list
            .iter()
            .filter_map(|item| match self.rename_fields(&item) {
                Rewired::Same => Some(item),
                Rewired::New(new) => Some(new),
                Rewired::Gone => None,
            })
            .collect();
        // Even when empty: without the list, "reset" would mean every field.
        Rewired::New(self.pdf().new_array_from(items).into())
    }
}

/// The text of a JavaScript action. Empty when it cannot be read.
fn script(action: QPdfObject) -> String {
    let Some(script) = dict(action).and_then(|action| action.get("/JS")) else {
        return String::new();
    };
    if script.get_type() == QPdfObjectType::Stream {
        let data = QPdfStream::from(script).get_data(StreamDecodeLevel::Generalized);
        data.map_or_else(
            |_| String::new(),
            |data| String::from_utf8_lossy(&data).into_owned(),
        )
    } else {
        text(&script).unwrap_or_default()
    }
}
