//! Fonts, images and drawings of a page.
//!
//! Some programs list the images of the whole document in every page, or in every drawing. A
//! single page would then bring all of them along, so only what the page draws is kept.
//!
//! A drawing (a form, a pattern, a soft mask, the letters of some fonts) can have a list of its
//! own. When a name is not in it, programs look elsewhere: some in the lists of the drawings
//! around it, others only in that of the page. Here a name is then kept in all of them.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qpdf::{
    QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream, StreamDecodeLevel,
};

use super::object::{Id, id, indirect, is_exact, is_name, shallow_copy};
use crate::document::{array, dict, inherited};

/// The parts of a list of resources.
const CATEGORIES: [&str; 7] = [
    "/XObject",
    "/Pattern",
    "/Font",
    "/ExtGState",
    "/ColorSpace",
    "/Shading",
    "/Properties",
];
/// How many of them, from the first, can contain drawings.
const WITH_DRAWINGS: usize = 4;
const FONTS: usize = 2;

type Names = Rc<HashSet<String>>;

/// What was found out about the drawings of a document, for its other pages.
#[derive(Default)]
pub struct Known {
    names: RefCell<HashMap<Id, Option<Names>>>,
    /// Drawings with a shorter list, by what they contain: pages that need the same share it.
    copies: RefCell<HashMap<String, QPdfObject>>,
    /// Whether the letters of some font are drawings.
    has_drawn_letters: OnceCell<bool>,
}

/// The resources of a page, as an object that several pages can refer to.
pub fn of(page: &QPdfDictionary) -> Option<QPdfDictionary> {
    let own = page.has("/Resources");
    let resources = inherited(page, "/Resources")?;
    // Written directly in a parent, it would be repeated in every page.
    dict(if own { resources } else { indirect(resources) })
}

/// Gives to `new` the resources of the page `old` without what it does not use. The annotations
/// of `new` are already there.
pub fn trim(old: &QPdfDictionary, new: &QPdfDictionary, all: QPdfDictionary, known: &Known) {
    let mut look = Look {
        pdf: old.owner(),
        known,
        lists: Vec::new(),
        of_drawing: HashMap::new(),
        seen: HashSet::new(),
        left: 20_000,
        built: HashMap::new(),
    };
    // When in doubt, everything stays.
    if look.page(old, &all).is_none() {
        new.set("/Resources", all);
        return;
    }
    let trimmed = look.shorter_list(0);
    new.set("/Resources", trimmed.unwrap_or(all));

    let annotations = new.get("/Annots").and_then(array);
    let annotations = annotations.iter().flat_map(|all| all.iter());
    for annotation in annotations.filter_map(dict) {
        if let Some(looks) = annotation.get("/AP").and_then(dict)
            && let Some(looks) = look.shorter_looks(&looks, 2)
        {
            annotation.set("/AP", looks);
        }
    }
}

/// A list of resources, and what is needed of it.
struct List {
    all: QPdfDictionary,
    categories: [Option<QPdfDictionary>; CATEGORIES.len()],
    needed: HashSet<(usize, String)>,
}

/// Looks at everything a page draws.
struct Look<'a> {
    pdf: QPdf,
    known: &'a Known,
    /// The first one is that of the page.
    lists: Vec<List>,
    of_drawing: HashMap<Id, usize>,
    /// Drawings, each with the lists around it.
    seen: HashSet<(Id, Vec<usize>)>,
    /// A hostile document can repeat itself without end.
    left: u32,
    built: HashMap<Id, Option<QPdfObject>>,
}

/// Every step gives `None` when it cannot be sure of what is used.
impl Look<'_> {
    fn page(&mut self, page: &QPdfDictionary, resources: &QPdfDictionary) -> Option<()> {
        let list = self.add_list(resources.as_object().clone())?;
        let mut names = HashSet::new();
        if page.has("/Contents") {
            add_names(&page.get_page_content_data().ok()?, &mut names);
        }
        self.use_names(&names, Some(list), &[list])?;
        let annotations = page.get("/Annots").and_then(array);
        for annotation in annotations.iter().flat_map(|all| all.iter()) {
            let looks = dict(annotation).and_then(|annotation| annotation.get("/AP"));
            if let Some(looks) = looks.and_then(dict) {
                self.drawings_in(&looks, 2, None, &[list])?;
            }
        }
        Some(())
    }

    fn add_list(&mut self, list: QPdfObject) -> Option<usize> {
        let all = dict(list)?;
        if !all.keys().iter().all(|key| is_exact(key)) {
            return None;
        }
        let categories = CATEGORIES.map(|category| all.get(category).and_then(dict));
        for (category, names) in categories.iter().enumerate().take(WITH_DRAWINGS) {
            let is_clear = names
                .as_ref()
                .is_none_or(|names| names.keys().iter().all(|name| is_exact(name)));
            // Something here cannot be reached by its name. It could be a drawing, with needs of
            // its own. For fonts it is very unlikely, and such names are common.
            if !is_clear && (category != FONTS || self.has_drawn_letters()) {
                return None;
            }
        }
        self.lists.push(List {
            all,
            categories,
            needed: HashSet::new(),
        });
        Some(self.lists.len() - 1)
    }

    fn has_drawn_letters(&self) -> bool {
        *self.known.has_drawn_letters.get_or_init(|| {
            // The file can say that it has any number of objects. A new one takes the number after
            // the last that is really there. That can be large too, when numbers are skipped.
            const MANY: u32 = 1_000_000;
            let end = self.pdf.new_null().into_indirect().get_id();
            if end > MANY {
                return true;
            }
            (1..end)
                .filter_map(|number| self.pdf.get_object_by_id(number, 0))
                .filter_map(dict)
                .any(|object| is_name(&object, "/Subtype", "/Type3"))
        })
    }

    /// Marks the names as needed where a program may find them, and looks at what they draw.
    /// `own` is the list that surely applies, `around` are all of them, from the page inwards.
    fn use_names(
        &mut self,
        names: &HashSet<String>,
        own: Option<usize>,
        around: &[usize],
    ) -> Option<()> {
        for name in names {
            for category in 0..CATEGORIES.len() {
                let find = |list: usize| {
                    let names = self.lists[list].categories[category].as_ref()?;
                    Some((list, names.get(name)?))
                };
                let found: Vec<(usize, QPdfObject)> = match own.and_then(find) {
                    Some(found) => vec![found],
                    None => around.iter().filter_map(|&list| find(list)).collect(),
                };
                for (list, value) in found {
                    self.lists[list].needed.insert((category, name.clone()));
                    if category < WITH_DRAWINGS {
                        self.resource(value, around)?;
                    }
                }
            }
        }
        Some(())
    }

    /// Looks at a resource that may draw something.
    fn resource(&mut self, value: QPdfObject, around: &[usize]) -> Option<()> {
        match value.get_type() {
            QPdfObjectType::Stream => self.drawing(value, None, around),
            QPdfObjectType::Dictionary => {
                let value = QPdfDictionary::from(value);
                if is_name(&value, "/Subtype", "/Type3") {
                    return self.letters(&value, around);
                }
                if let Some(mask) = mask_of(&value) {
                    self.drawing(mask, None, around)?;
                }
                // A graphics state can also choose a font.
                let font = value.get("/Font").and_then(array);
                match font.and_then(|font| font.get(0)).and_then(dict) {
                    Some(font) if is_name(&font, "/Subtype", "/Type3") => {
                        self.letters(&font, around)
                    }
                    _ => Some(()),
                }
            }
            _ => Some(()),
        }
    }

    /// `own` is the list of the font, for a letter.
    fn drawing(&mut self, drawing: QPdfObject, own: Option<usize>, around: &[usize]) -> Option<()> {
        let id = id(&drawing)?;
        let stream = QPdfStream::from(drawing);
        let entries = stream.get_dictionary();
        if is_name(&entries, "/Subtype", "/Image") {
            return Some(());
        }
        if !self.enter(id, around)? {
            return Some(());
        }
        let names = self.names_in(id, &stream)?;
        let (own, around) = match entries.get("/Resources") {
            Some(list) => {
                let (list, around) = self.with_list(Some(id), list, around)?;
                (Some(list), around)
            }
            None => (own, around.to_vec()),
        };
        self.use_names(&names, own, &around)
    }

    /// A font whose letters are drawings.
    fn letters(&mut self, font: &QPdfDictionary, around: &[usize]) -> Option<()> {
        let id = id(font);
        if let Some(id) = id
            && !self.enter(id, around)?
        {
            return Some(());
        }
        let (own, around) = match font.get("/Resources") {
            Some(list) => {
                let (list, around) = self.with_list(id, list, around)?;
                (Some(list), around)
            }
            None => (None, around.to_vec()),
        };
        match font.get("/CharProcs").and_then(dict) {
            Some(letters) => self.drawings_in(&letters, 1, own, &around),
            None => Some(()),
        }
    }

    /// The drawings of a dictionary, and of the dictionaries in it.
    fn drawings_in(
        &mut self,
        all: &QPdfDictionary,
        depth: u32,
        own: Option<usize>,
        around: &[usize],
    ) -> Option<()> {
        for key in all.keys() {
            if !is_exact(&key) {
                return None;
            }
            let Some(value) = all.get(&key) else { continue };
            match value.get_type() {
                QPdfObjectType::Stream => self.drawing(value, own, around)?,
                QPdfObjectType::Dictionary if depth > 1 => {
                    self.drawings_in(&value.into(), depth - 1, own, around)?;
                }
                _ => {}
            }
        }
        Some(())
    }

    /// Whether to look at a drawing: once is enough with the same lists around it.
    fn enter(&mut self, id: Id, around: &[usize]) -> Option<bool> {
        self.left = self.left.checked_sub(1)?;
        Some(self.seen.insert((id, around.to_vec())))
    }

    /// The list of a drawing, and the lists around what it draws.
    fn with_list(
        &mut self,
        id: Option<Id>,
        list: QPdfObject,
        around: &[usize],
    ) -> Option<(usize, Vec<usize>)> {
        const DEEPEST: usize = 24;
        let known = id.and_then(|id| self.of_drawing.get(&id).copied());
        let list = match known {
            Some(known) => known,
            None => {
                let new = self.add_list(list)?;
                if let Some(id) = id {
                    self.of_drawing.insert(id, new);
                }
                new
            }
        };
        let mut around = around.to_vec();
        // A drawing can be inside itself.
        if !around.contains(&list) {
            around.push(list);
        }
        (around.len() <= DEEPEST).then_some((list, around))
    }

    fn names_in(&self, id: Id, drawing: &QPdfStream) -> Option<Names> {
        if let Some(names) = self.known.names.borrow().get(&id) {
            return names.clone();
        }
        let content = drawing.get_data(StreamDecodeLevel::Generalized).ok();
        let names = content.map(|content| {
            let mut names = HashSet::new();
            add_names(&content, &mut names);
            Rc::new(names)
        });
        self.known.names.borrow_mut().insert(id, names.clone());
        names
    }

    /// A list with only what is needed. `None` when that is all of it.
    fn shorter_list(&mut self, list: usize) -> Option<QPdfDictionary> {
        let new = shallow_copy(&self.lists[list].all);
        let mut changed = false;
        for (category, key) in CATEGORIES.iter().enumerate() {
            let Some(names) = &self.lists[list].categories[category] else {
                continue;
            };
            let all = names.keys();
            // Names that cannot be copied one by one are copied with their whole list.
            if !all.iter().all(|name| is_exact(name)) {
                continue;
            }
            let values: Vec<_> = all
                .into_iter()
                .filter_map(|name| Some((names.get(&name)?, name)))
                .collect();
            let kept = self.pdf.new_dictionary();
            let mut is_shorter = false;
            for (value, name) in values {
                let needed = (category, name);
                // Color spaces such as `/DefaultRGB` apply without being named.
                if !self.lists[list].needed.contains(&needed) && !needed.1.starts_with("/Default") {
                    is_shorter = true;
                    continue;
                }
                match self.shorter_resource(&value) {
                    Some(value) if category < WITH_DRAWINGS => {
                        is_shorter = true;
                        kept.set(&needed.1, value);
                    }
                    _ => kept.set(&needed.1, value),
                }
            }
            if is_shorter {
                changed = true;
                new.set(key, kept);
            }
        }
        changed.then_some(new)
    }

    /// A copy of a resource whose drawings have shorter lists. `None` when it stays as it is.
    fn shorter_resource(&mut self, value: &QPdfObject) -> Option<QPdfObject> {
        if value.get_type() == QPdfObjectType::Stream {
            return self.shorter_drawing(value);
        }
        let value = dict(value.clone())?;
        if is_name(&value, "/Subtype", "/Type3") {
            return self.shorter_drawing(value.as_object());
        }
        let mask = self.shorter_drawing(&mask_of(&value)?)?;
        let old = value.get("/SMask").and_then(dict)?;
        if !old
            .keys()
            .iter()
            .chain(&value.keys())
            .all(|key| is_exact(key))
        {
            return None;
        }
        let (new, new_mask) = (shallow_copy(&value), shallow_copy(&old));
        new_mask.set("/G", mask);
        new.set("/SMask", new_mask);
        self.shared_copy(new.to_binary(), || Some(new.into()))
    }

    fn shorter_drawing(&mut self, drawing: &QPdfObject) -> Option<QPdfObject> {
        let id = id(drawing)?;
        if let Some(built) = self.built.get(&id) {
            return built.clone();
        }
        // Inside itself, a drawing stays as it is.
        self.built.insert(id, None);
        let list = *self.of_drawing.get(&id)?;
        let list = self.shorter_list(list)?;
        let what = format!("{id:?} {}", list.to_binary());
        let new = self.shared_copy(what, || with_resources(drawing, list));
        self.built.insert(id, new.clone());
        new
    }

    /// The object made earlier with the same description, or a new one.
    fn shared_copy(
        &self,
        what: String,
        make: impl FnOnce() -> Option<QPdfObject>,
    ) -> Option<QPdfObject> {
        if let Some(copy) = self.known.copies.borrow().get(&what) {
            return Some(copy.clone());
        }
        let copy = indirect(make()?);
        self.known.copies.borrow_mut().insert(what, copy.clone());
        Some(copy)
    }

    /// The appearances of an annotation, or those of one state of it.
    fn shorter_looks(&mut self, looks: &QPdfDictionary, depth: u32) -> Option<QPdfDictionary> {
        let keys = looks.keys();
        if !keys.iter().all(|key| is_exact(key)) {
            return None;
        }
        let mut changes = Vec::new();
        for key in keys {
            let Some(value) = looks.get(&key) else {
                continue;
            };
            let new = match value.get_type() {
                QPdfObjectType::Stream => self.shorter_drawing(&value),
                QPdfObjectType::Dictionary if depth > 1 => self
                    .shorter_looks(&value.into(), depth - 1)
                    .map(QPdfObject::from),
                _ => None,
            };
            changes.extend(new.map(|new| (key, new)));
        }
        if changes.is_empty() {
            return None;
        }
        let new = shallow_copy(looks);
        for (key, value) in changes {
            new.set(&key, value);
        }
        Some(new)
    }
}

/// The drawing that a graphics state uses as a soft mask.
fn mask_of(state: &QPdfDictionary) -> Option<QPdfObject> {
    let mask = state.get("/SMask").and_then(dict)?.get("/G")?;
    (mask.get_type() == QPdfObjectType::Stream).then_some(mask)
}

/// A copy of a drawing, or of a font whose letters are drawings, with another list. `None` when
/// it cannot be copied without losing something.
fn with_resources(drawing: &QPdfObject, resources: QPdfDictionary) -> Option<QPdfObject> {
    let pdf = drawing.owner();
    if drawing.get_type() != QPdfObjectType::Stream {
        let font = dict(drawing.clone())?;
        if !font.keys().iter().all(|key| is_exact(key)) {
            return None;
        }
        let new = shallow_copy(&font);
        new.set("/Resources", resources);
        return Some(new.into());
    }
    let stream = QPdfStream::from(drawing.clone());
    let entries = stream.get_dictionary();
    let keys = entries.keys();
    // The content of a stream can also be in another file.
    if entries.has("/F") || !keys.iter().all(|key| is_exact(key)) {
        return None;
    }
    // As it is, still compressed.
    let data = stream.get_data(StreamDecodeLevel::None).ok()?;
    let or_null = |key| entries.get(key).unwrap_or_else(|| pdf.new_null());
    let new = pdf.new_stream(b"");
    new.replace_data(&data, or_null("/Filter"), or_null("/DecodeParms"));
    let new_entries = new.get_dictionary();
    for key in keys {
        if !["/Length", "/Filter", "/DecodeParms", "/Resources"].contains(&key.as_str())
            && let Some(value) = entries.get(&key)
        {
            new_entries.set(&key, value);
        }
    }
    new_entries.set("/Resources", resources);
    Some(new.into())
}

/// Finds more names than there are, because it also looks inside texts and inline images.
/// That is harmless, and much faster than understanding the content.
pub fn add_names(content: &[u8], names: &mut HashSet<String>) {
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
        // Found by chance among the bytes of an image. No list can be asked for such a name.
        if !name.contains(&0) {
            names.insert(String::from_utf8_lossy(&name).into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_in_a_content() {
        let mut names = HashSet::new();
        add_names(b"q /Im1 Do/F#31 12 Tf[/a]TJ /B#00C /Last", &mut names);
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort();
        assert_eq!(names, ["/F1", "/Im1", "/Last", "/a"]);
    }
}
