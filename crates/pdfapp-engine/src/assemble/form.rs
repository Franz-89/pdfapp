//! Form fields: a tree beside the pages, whose leaves are annotations of the pages.

use std::collections::{BTreeMap, HashMap, HashSet};

use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use super::object::{Id, bring, free_name, id, integer, is_exact, is_name, same, string, text};
use super::source::Pages;
use crate::document::{array, dict};

/// A field, a group of fields, or one of the places where a field is shown.
struct Node {
    dictionary: QPdfDictionary,
    parent: Option<usize>,
    kids: Vec<usize>,
    name: Option<String>,
    signature: bool,
    /// Neither the node nor what is under it is on a page.
    hidden: bool,
    /// Hidden, but it has a place to be shown, which its page does not list.
    forgotten: bool,
    /// The pages where a forgotten one says it is.
    says: Vec<u32>,
}

/// The form of a document.
pub struct Form {
    dictionary: QPdfDictionary,
    nodes: Vec<Node>,
    roots: Vec<usize>,
    by_id: HashMap<Id, usize>,
    /// By page and position in [`Pages::annotations`].
    widgets: HashMap<(u32, usize), usize>,
    by_page: HashMap<u32, Vec<usize>>,
}

impl Form {
    pub fn read(root: &QPdfDictionary, pages: &Pages) -> Option<Form> {
        let dictionary = root.get("/AcroForm").and_then(dict)?;
        let fields = dictionary.get("/Fields").and_then(array);
        let mut form = Form {
            dictionary,
            nodes: Vec::new(),
            roots: Vec::new(),
            by_id: HashMap::new(),
            widgets: HashMap::new(),
            by_page: HashMap::new(),
        };
        for field in fields.iter().flat_map(|fields| fields.iter()) {
            if let Some(field) = dict(field).filter(|field| !is_other_type(field)) {
                form.add_with_parents(field);
            }
        }
        for page in 0..pages.list.len() as u32 {
            for (index, annotation) in pages.annotations(page).into_iter().enumerate() {
                if is_name(&annotation, "/Subtype", "/Widget")
                    && let Some(node) = form.add_with_parents(annotation)
                {
                    form.widgets.insert((page, index), node);
                    form.by_page.entry(page).or_default().push(node);
                }
            }
        }
        form.look_at_parents(pages);
        Some(form)
    }

    fn add(&mut self, dictionary: QPdfDictionary, parent: Option<usize>) -> usize {
        let node = self.nodes.len();
        if let Some(id) = id(&dictionary) {
            self.by_id.insert(id, node);
        }
        match parent {
            Some(parent) => self.nodes[parent].kids.push(node),
            None => self.roots.push(node),
        }
        self.nodes.push(Node {
            parent,
            kids: Vec::new(),
            name: dictionary.get("/T").and_then(|name| text(&name)),
            signature: is_name(&dictionary, "/FT", "/Sig"),
            hidden: true,
            forgotten: false,
            says: Vec::new(),
            dictionary,
        });
        node
    }

    /// Adds a field and what is under it, and returns its node. A damaged tree can contain
    /// itself: each object is added once.
    fn add_tree(&mut self, field: QPdfDictionary, parent: Option<usize>) -> Option<usize> {
        const DEEPEST: usize = 64;
        let mut top = None;
        let mut waiting = vec![(field, parent, 0)];
        while let Some((field, parent, depth)) = waiting.pop() {
            let known = id(&field).is_some_and(|id| self.by_id.contains_key(&id));
            if depth == DEEPEST || known || is_other_type(&field) {
                continue;
            }
            let kids = field.get("/Kids").and_then(array);
            let node = self.add(field, parent);
            top.get_or_insert(node);
            let kids: Vec<_> = kids
                .iter()
                .flat_map(|kids| kids.iter())
                .filter_map(dict)
                .collect();
            // The last one is taken first.
            waiting.extend(
                kids.into_iter()
                    .rev()
                    .map(|kid| (kid, Some(node), depth + 1)),
            );
        }
        top
    }

    /// Adds a field or a widget under its parents, and returns its node. Some documents forget
    /// to list one in the form or in its parent, or list one without its parent.
    fn add_with_parents(&mut self, field: QPdfDictionary) -> Option<usize> {
        const DEEPEST: usize = 64;
        let mut missing = vec![field];
        let mut node = None;
        while let Some(last) = missing.last() {
            node = id(last).and_then(|id| self.node(id));
            if node.is_some() {
                missing.pop();
                break;
            }
            // Sometimes the number is wrong and leads to something else.
            let up = last.get("/Parent").and_then(dict);
            match up.filter(|up| !is_other_type(up)) {
                Some(up) if missing.len() < DEEPEST => missing.push(up),
                _ => break,
            }
        }
        for field in missing.into_iter().rev() {
            // Usually the first one brings the others, in the right order.
            node = match id(&field).and_then(|id| self.node(id)) {
                Some(known) => Some(known),
                None => self.add_tree(field, node),
            };
        }
        node
    }

    fn look_at_parents(&mut self, pages: &Pages) {
        // Parents come before their kids.
        for node in 0..self.nodes.len() {
            if let Some(parent) = self.nodes[node].parent {
                self.nodes[node].signature |= self.nodes[parent].signature;
            }
        }
        for node in self.widgets.values().copied().collect::<Vec<_>>() {
            let mut up = Some(node);
            while let Some(node) = up.filter(|&node| self.nodes[node].hidden) {
                self.nodes[node].hidden = false;
                up = self.nodes[node].parent;
            }
        }
        for node in 0..self.nodes.len() {
            let dictionary = &self.nodes[node].dictionary;
            if !self.nodes[node].hidden || !dictionary.has("/Rect") {
                continue;
            }
            let page = dictionary
                .get("/P")
                .and_then(|page| pages.index(id(&page)?));
            let mut up = Some(node);
            while let Some(node) = up.filter(|&node| self.nodes[node].hidden) {
                self.nodes[node].forgotten = true;
                self.nodes[node].says.extend(page);
                up = self.nodes[node].parent;
            }
        }
    }

    pub fn has_xfa(&self) -> bool {
        self.dictionary.has("/XFA")
    }

    pub fn has_widgets(&self) -> bool {
        !self.widgets.is_empty()
    }

    pub fn dictionary(&self, node: usize) -> &QPdfDictionary {
        &self.nodes[node].dictionary
    }

    pub fn parent(&self, node: usize) -> Option<usize> {
        self.nodes[node].parent
    }

    pub fn kids(&self, node: usize) -> &[usize] {
        &self.nodes[node].kids
    }

    pub fn is_signature(&self, node: usize) -> bool {
        self.nodes[node].signature
    }

    pub fn node(&self, id: Id) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub fn widget(&self, page: u32, index: usize) -> Option<usize> {
        self.widgets.get(&(page, index)).copied()
    }

    pub fn widgets_of(&self, page: u32) -> &[usize] {
        self.by_page.get(&page).map_or(&[], Vec::as_slice)
    }

    /// `/Opt` of a radio button or check box has one entry for each place where it is shown:
    /// here for those that are `present`. `None` when it can stay as it is.
    pub fn options_of(&self, node: usize, present: &[bool]) -> Option<QPdfArray> {
        if present.iter().all(|&present| present) {
            return None;
        }
        let dictionary = self.dictionary(node);
        let options = dictionary.get("/Opt").and_then(array)?;
        // In a list or a menu they are the choices.
        let mut kind = Some(node);
        while let Some(up) = kind.filter(|&up| !self.dictionary(up).has("/FT")) {
            kind = self.parent(up);
        }
        if !is_name(self.dictionary(kind?), "/FT", "/Btn") || options.len() != present.len() {
            return None;
        }
        // Many programs call the states "0", "1", "2" and use them as positions in `/Opt`.
        let is_numbered = |kid: &usize| {
            let states = self
                .dictionary(*kid)
                .get("/AP")
                .and_then(dict)
                .and_then(|appearance| appearance.get("/N"))
                .and_then(dict);
            states.is_some_and(|states| {
                let mut names = states.keys().into_iter();
                names.any(|name| name[1..].parse::<u32>().is_ok())
            })
        };
        if self.kids(node).iter().any(is_numbered) {
            return None;
        }
        let kept = options
            .iter()
            .zip(present)
            .filter_map(|(option, &present)| present.then_some(option));
        Some(dictionary.owner().new_array_from(kept))
    }

    /// The fields with a place on these pages, with their groups. The first time that a
    /// document is used, also the fields that are on no page: scripts keep values there. `whole`
    /// means that these are all the pages.
    pub fn choose(&self, pages: &BTreeMap<u32, usize>, first: bool, whole: bool) -> Fields {
        let mut present = vec![false; self.nodes.len()];
        let mut mark = |mut node: Option<usize>| {
            while let Some(up) = node.filter(|&up| !present[up]) {
                present[up] = true;
                node = self.nodes[up].parent;
            }
        };
        for &page in pages.keys() {
            for &widget in self.widgets_of(page) {
                mark(Some(widget));
            }
        }
        if first {
            for (index, node) in self.nodes.iter().enumerate() {
                let is_field = node.name.is_some() || node.parent.is_none();
                // What was on a page that is left out must not be found in the result.
                let belongs =
                    whole || !node.forgotten || node.says.iter().any(|p| pages.contains_key(p));
                if node.hidden && is_field && belongs {
                    mark(Some(index));
                }
            }
        }
        let mut fields = Fields {
            present,
            ..Fields::default()
        };
        // Full names begin with that of the topmost node that has one.
        let mut waiting = self.roots.clone();
        while let Some(node) = waiting.pop() {
            if !fields.present[node] {
                continue;
            }
            match &self.nodes[node].name {
                Some(name) => fields.tops.push((node, name.clone())),
                None => waiting.extend(self.kids(node)),
            }
        }
        // In the order of the document.
        fields.tops.sort_unstable_by_key(|&(node, _)| node);
        fields
    }

    /// How many fields have a value under this node, itself included.
    fn count(&self, node: usize, fields: &Fields) -> u32 {
        let named: Vec<_> = self
            .kids(node)
            .iter()
            .filter(|&&kid| fields.has(kid) && self.nodes[kid].name.is_some())
            .collect();
        if named.is_empty() {
            1
        } else {
            named.iter().map(|&&kid| self.count(kid, fields)).sum()
        }
    }
}

/// Fields have no type, and widgets have that of annotations. Some programs write one of their
/// own, so what counts is that nothing else has it.
fn is_other_type(dictionary: &QPdfDictionary) -> bool {
    const OTHERS: [&str; 5] = [
        "/Catalog",
        "/Page",
        "/Pages",
        "/StructElem",
        "/StructTreeRoot",
    ];
    OTHERS.iter().any(|kind| is_name(dictionary, "/Type", kind))
        || (dictionary.has("/Type")
            && !["/T", "/FT", "/Kids", "/Rect"]
                .iter()
                .any(|key| dictionary.has(key)))
}

/// The fields of one form that go in the result.
#[derive(Default)]
pub struct Fields {
    present: Vec<bool>,
    tops: Vec<(usize, String)>,
    renamed: HashMap<usize, String>,
    by_name: HashMap<String, String>,
}

impl Fields {
    /// Changes the names that are already `taken` by other files, and takes the others.
    /// Returns how many fields have a new name.
    pub fn rename(&mut self, form: &Form, taken: &mut HashSet<String>) -> u32 {
        let own: HashSet<&String> = self.tops.iter().map(|(_, name)| name).collect();
        let mut count = 0;
        for (node, name) in &self.tops {
            if !taken.contains(name) {
                continue;
            }
            // The same name twice in one document is the same field.
            let new = match self.by_name.get(name) {
                Some(new) => new.clone(),
                None => free_name(name, |new| {
                    taken.contains(new)
                        || own.contains(&new.to_owned())
                        || self.by_name.values().any(|other| other == new)
                }),
            };
            count += form.count(*node, self);
            self.renamed.insert(*node, new.clone());
            self.by_name.insert(name.clone(), new);
        }
        for (node, name) in &self.tops {
            taken.insert(self.renamed.get(node).unwrap_or(name).clone());
        }
        count
    }

    pub fn has(&self, node: usize) -> bool {
        self.present[node]
    }

    pub fn nodes(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.present.len()).filter(|&node| self.present[node])
    }

    pub fn is_empty(&self) -> bool {
        !self.present.contains(&true)
    }

    /// Whether the full name of a field changes.
    pub fn is_renamed(&self, form: &Form, node: usize) -> bool {
        let mut up = Some(node);
        while let Some(node) = up {
            if self.renamed.contains_key(&node) {
                return true;
            }
            up = form.parent(node);
        }
        false
    }

    /// Whether a script contains the old name of a renamed field, as a whole word.
    pub fn is_mentioned(&self, script: &str) -> bool {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        self.by_name
            .keys()
            .filter(|name| !name.is_empty())
            .any(|name| {
                script.match_indices(name.as_str()).any(|(start, _)| {
                    !script[..start].ends_with(is_word)
                        && !script[start + name.len()..].starts_with(is_word)
                })
            })
    }

    pub fn new_name(&self, node: usize) -> Option<&str> {
        self.renamed.get(&node).map(String::as_str)
    }

    /// The new full name of a field such as `address.street`, if it changes.
    pub fn rename_path(&self, path: &str) -> Option<String> {
        let (top, rest) = path.split_at(path.find('.').unwrap_or(path.len()));
        self.by_name.get(top).map(|new| format!("{new}{rest}"))
    }
}

/// What the fields of one source need to look the same in the common form.
#[derive(Default)]
pub struct Adapted {
    /// Old and new names of fonts, with their slash.
    pub fonts: HashMap<String, String>,
    /// The defaults of the source, when they are not those of the result.
    appearance: Option<Vec<u8>>,
    alignment: Option<i64>,
    /// The whole `/DR`, when it has names that cannot be copied one by one.
    resources: Option<QPdfObject>,
}

impl Adapted {
    /// Writes in a topmost field what it took from the form.
    pub fn complete(&self, field: &QPdfDictionary) {
        let pdf = field.owner();
        if let Some(appearance) = &self.appearance
            && !field.has("/DA")
        {
            field.set("/DA", pdf.new_binary_string(appearance));
        }
        if let Some(alignment) = self.alignment
            && !field.has("/Q")
        {
            field.set("/Q", pdf.new_integer(alignment));
        }
        if let Some(resources) = &self.resources
            && !field.has("/DR")
        {
            field.set("/DR", resources);
        }
    }
}

/// The part of a form that is not its fields, put together from many.
#[derive(Default)]
pub struct Common {
    forms: u32,
    /// The `/DR` of the first form: with only one, it is copied as it is.
    first: Option<QPdfObject>,
    /// `/DR`: category, name, resource.
    resources: BTreeMap<String, BTreeMap<String, QPdfObject>>,
    appearance: Option<Vec<u8>>,
    alignment: i64,
    draw_again: bool,
}

impl Common {
    pub fn add(&mut self, form: &Form) -> Adapted {
        // Deep enough for a font without a file, which is what almost all forms use.
        const DEPTH: u32 = 6;
        let mut adapted = Adapted::default();
        let form = &form.dictionary;
        let categories = form.get("/DR").and_then(dict);
        if self.forms == 0 {
            self.first = form.get("/DR");
        }
        for category in categories.iter().flat_map(|all| all.keys()) {
            let Some(own) = categories
                .as_ref()
                .and_then(|all| all.get(&category))
                .and_then(dict)
            else {
                continue;
            };
            let common = self.resources.entry(category.clone()).or_default();
            let names = own.keys();
            if !names.iter().all(|name| is_exact(name)) {
                // Fields used to have their own list, and some programs still look at it.
                adapted.resources = form.get("/DR");
            }
            for name in &names {
                let Some(resource) = own.get(name) else {
                    continue;
                };
                match common.get(name) {
                    None => {
                        common.insert(name.clone(), resource);
                    }
                    Some(other) if category == "/Font" && !same(other, &resource, DEPTH) => {
                        let new = free_name(name, |new| {
                            common.contains_key(new) || names.iter().any(|name| name == new)
                        });
                        common.insert(new.clone(), resource);
                        adapted.fonts.insert(name.clone(), new);
                    }
                    Some(_) => {}
                }
            }
        }

        let appearance = form
            .get("/DA")
            .and_then(|text| string(&text))
            .map(|text| rename_fonts(&text, &adapted.fonts));
        let alignment = form.get("/Q").and_then(|q| integer(&q)).unwrap_or(0);
        if self.forms == 0 {
            self.appearance = appearance;
            self.alignment = alignment;
        } else {
            adapted.appearance = appearance.filter(|own| self.appearance.as_ref() != Some(own));
            adapted.alignment = Some(alignment).filter(|&own| self.alignment != own);
        }
        self.draw_again |= form
            .get("/NeedAppearances")
            .is_some_and(|value| value.get_type() == QPdfObjectType::Boolean && value.as_bool());
        self.forms += 1;
        adapted
    }

    /// The form of the result. `fields` and `order` are already in `target`.
    pub fn write(
        &self,
        target: &QPdf,
        fields: Vec<QPdfObject>,
        order: Vec<QPdfObject>,
    ) -> QPdfDictionary {
        let form = super::object::new_indirect(target);
        form.set("/Fields", target.new_array_from(fields));
        if !order.is_empty() {
            form.set("/CO", target.new_array_from(order));
        }
        if self.forms == 1 {
            if let Some(resources) = &self.first {
                form.set("/DR", bring(target, resources.clone()));
            }
        } else if !self.resources.is_empty() {
            let categories = target.new_dictionary();
            for (category, resources) in &self.resources {
                let all = target.new_dictionary();
                for (name, resource) in resources {
                    all.set(name, bring(target, resource.clone()));
                }
                categories.set(category, all);
            }
            form.set("/DR", categories);
        }
        if let Some(appearance) = &self.appearance {
            form.set("/DA", target.new_binary_string(appearance));
        }
        if self.alignment != 0 {
            form.set("/Q", target.new_integer(self.alignment));
        }
        if self.draw_again {
            form.set("/NeedAppearances", target.new_bool(true));
        }
        form
    }
}

impl Form {
    /// The topmost fields, and the order in which to calculate, as positions.
    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    pub fn calculation_order(&self) -> Vec<usize> {
        let order = self.dictionary.get("/CO").and_then(array);
        order
            .iter()
            .flat_map(|order| order.iter())
            .filter_map(|field| self.node(id(&field)?))
            .collect()
    }
}

/// Changes the names of the fonts in a `/DA`, such as `/Helv 12 Tf 0 g`.
pub fn rename_fonts(appearance: &[u8], fonts: &HashMap<String, String>) -> Vec<u8> {
    let is_end = |byte: &u8| byte.is_ascii_whitespace() || b"/[]<>(){}%".contains(byte);
    let mut out = Vec::with_capacity(appearance.len());
    let mut rest = appearance;
    while let Some(slash) = rest.iter().position(|&byte| byte == b'/') {
        out.extend(&rest[..slash]);
        rest = &rest[slash..];
        let end = rest[1..]
            .iter()
            .position(is_end)
            .map_or(rest.len(), |end| end + 1);
        let name = &rest[..end];
        match std::str::from_utf8(name).ok().and_then(|n| fonts.get(n)) {
            Some(new) => out.extend(new.as_bytes()),
            None => out.extend(name),
        }
        rest = &rest[end..];
    }
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_font_names_change() {
        let fonts = HashMap::from([("/Helv".to_owned(), "/Helv_2".to_owned())]);
        let rename = |text: &str| String::from_utf8(rename_fonts(text.as_bytes(), &fonts)).unwrap();
        assert_eq!(rename("/Helv 12 Tf 0 g"), "/Helv_2 12 Tf 0 g");
        assert_eq!(rename("0 g /HelvBold 0 Tf"), "0 g /HelvBold 0 Tf");
        assert_eq!(rename("0 g/Helv"), "0 g/Helv_2");
        assert_eq!(rename(""), "");
        assert_eq!(rename("/"), "/");
    }
}
