//! What can still be reached in a document, and letting go of what cannot.
//!
//! An object stays in the file as long as something refers to it, and lists of resources refer to
//! many things that nothing draws. But a name can be taken out of a list only when no content says
//! it, and not all the contents say where they look: a form, a letter of a Type 3 font, a pattern,
//! the look of an annotation or a soft mask without a name in its own list look for it in that of the
//! page, or of what is around them. So nothing is taken away unless it is proved that nobody needs
//! it. What cannot be read, or is too much, needs everything.

use std::collections::{HashMap, HashSet};

use pdfapp_core::PdfError;
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream,
    StreamDecodeLevel,
};

use crate::assemble::object::{Id, id, is_exact, is_name};
use crate::assemble::resources::add_names;
use crate::content::budget::Budget;
use crate::content::bytes::{MOST, decoded};
use crate::document::{self, array, dict, number};

/// Values looked at in a document. In a larger one nothing is proved.
const MOST_VALUES: usize = 2_000_000;

/// Fonts and nodes over a page.
const DEEPEST: usize = 64;

/// The texts of a tag that describe what it is about.
pub const WORDS: [&str; 4] = ["/Alt", "/ActualText", "/E", "/T"];

/// The names in a content. `None` when it cannot be read.
type Said = Option<HashSet<String>>;

/// A content, and where it looks for its names first.
struct Content {
    said: Said,
    own: Option<QPdfDictionary>,
}

/// Which list of drawings something is about: two lists can be the same object, or be in one.
type List = Id;

/// Some resources, and the object that has them.
type Held = (QPdfObject, Option<Id>);

/// All the contents of a document.
pub struct Contents {
    /// Those that are not pages: they can look in the lists of others.
    borrowers: Vec<Content>,
    /// By the number of the page, from 0.
    pages: Vec<Content>,
    /// Who looks first in each list.
    users: HashMap<List, Vec<User>>,
    is_whole: bool,
}

#[derive(Clone, Copy)]
enum User {
    Page(usize),
    /// In [`Contents::borrowers`].
    Other(usize),
}

/// What a change is about to do, to find out what would follow.
#[derive(Default)]
pub struct Plan {
    /// What a page, from 0, will say.
    pub page: Option<(usize, HashSet<String>)>,
    /// What will be drawn besides, such as by the copies of its forms.
    pub drawn: Vec<QPdfObject>,
}

/// The values in a dictionary. The `qpdf` crate takes names as text, and some programs write others:
/// what is under them is found by its number, in the dictionary as it is written.
pub fn values(entries: &QPdfDictionary) -> Vec<QPdfObject> {
    let keys = entries.keys();
    let mut values: Vec<QPdfObject> = keys.iter().filter_map(|key| entries.get(key)).collect();
    values.extend(hidden(entries, &keys));
    values
}

/// Every object that a dictionary refers to, if one of its names is not text. What looks like it in
/// a string is among them too.
fn hidden(entries: &QPdfDictionary, keys: &[String]) -> Vec<QPdfObject> {
    if keys.iter().all(|key| is_exact(key)) {
        return Vec::new();
    }
    let written = entries.as_object().to_binary();
    let is_between = |c: char| c.is_ascii_whitespace() || "/[]<>()".contains(c);
    let words: Vec<&str> = written
        .split(is_between)
        .filter(|word| !word.is_empty())
        .collect();
    let pdf = entries.owner();
    let referred = words.windows(3).filter_map(|words| {
        let [number, generation, "R"] = words else {
            return None;
        };
        pdf.get_object_by_id(number.parse().ok()?, generation.parse().ok()?)
    });
    referred.collect()
}

/// Whether a stream says of itself that it is a drawing.
fn is_drawing(entries: &QPdfDictionary) -> bool {
    entries.has("/BBox") || entries.has("/Resources") || is_name(entries, "/Subtype", "/Form")
}

fn said(content: &[QPdfObject], budget: &Budget) -> Said {
    let mut names = HashSet::new();
    let streams = content.iter();
    for content in streams.filter(|one| one.get_type() == QPdfObjectType::Stream) {
        add_names(&decoded(content.clone(), MOST, budget)?, &mut names);
    }
    Some(names)
}

/// The list of drawings of some resources, with what it is known by. `holder` has the resources.
fn drawings(resources: &QPdfObject, holder: Option<Id>) -> Option<(QPdfDictionary, Option<List>)> {
    let list = dict(resources.clone())?.get("/XObject")?;
    let known_by = id(&list).or_else(|| id(resources)).or(holder);
    Some((dict(list)?, known_by))
}

/// The streams of a page.
fn contents_of(page: &QPdfDictionary) -> Vec<QPdfObject> {
    page.get("/Contents").map_or_else(Vec::new, |all| {
        array(all.clone()).map_or_else(|| vec![all], |parts| parts.iter().collect())
    })
}

/// The resources of a page, and what has them: the page, or one of the nodes over it.
fn resources_of(page: &QPdfDictionary) -> Option<Held> {
    let mut node = Some(page.as_object().clone());
    for _ in 0..DEEPEST {
        let holder = node?;
        let entries = dict(holder.clone())?;
        if let Some(resources) = entries.get("/Resources") {
            return Some((resources, id(&holder)));
        }
        node = entries.get("/Parent");
    }
    None
}

impl Contents {
    pub fn of(pdf: &QPdf) -> Result<Contents, PdfError> {
        let budget = Budget::default();
        let mut contents = Contents {
            borrowers: Vec::new(),
            pages: Vec::new(),
            users: HashMap::new(),
            is_whole: true,
        };
        let mut pages = HashSet::new();
        for page in document::pages(pdf)? {
            pages.extend(id(&page));
            let own = resources_of(&page);
            let content = contents_of(&page);
            let user = User::Page(contents.pages.len());
            contents.use_list(own.as_ref(), user);
            contents.pages.push(Content {
                said: said(&content, &budget),
                own: own.and_then(|(resources, _)| dict(resources)),
            });
        }
        // A drawing that does not say so is not found by itself.
        let is_silent = |object: &QPdfObject| {
            object.get_type() == QPdfObjectType::Stream
                && !is_drawing(&QPdfStream::from(object.clone()).get_dictionary())
        };
        let mut others: Vec<(Vec<QPdfObject>, Option<Held>)> = Vec::new();
        contents.is_whole = walk(pdf, |object, entries| {
            let own = entries.get("/Resources").map(|own| (own, id(object)));
            if object.get_type() == QPdfObjectType::Stream {
                if is_drawing(entries) {
                    others.push((vec![object.clone()], own));
                }
                return;
            }
            // Forms can keep hidden pages, from which others are made. In an annotation it is a text.
            let is_page = id(object).is_some_and(|id| pages.contains(&id));
            let content = contents_of(entries);
            let is_stream = |one: &QPdfObject| one.get_type() == QPdfObjectType::Stream;
            if !is_page && content.iter().any(is_stream) {
                others.push((content, resources_of(entries)));
            }
            if let Some(letters) = entries.get("/CharProcs").and_then(dict) {
                let all = letters.keys();
                let all = all.iter().filter_map(|key| letters.get(key)).collect();
                others.push((all, own));
            }
            // They should say that they are forms, but programs draw them all the same.
            let looks = entries.get("/AP").and_then(dict);
            for key in ["/N", "/R", "/D"] {
                let look = looks.as_ref().and_then(|looks| looks.get(key));
                let states = look
                    .clone()
                    .filter(|look| look.get_type() != QPdfObjectType::Stream);
                let states = states.and_then(dict);
                let states = states.iter().flat_map(|states| {
                    let all = states.keys();
                    all.iter()
                        .filter_map(|key| states.get(key))
                        .collect::<Vec<_>>()
                });
                let looks = look.into_iter().chain(states);
                others.extend(looks.filter(is_silent).map(|look| (vec![look], None)));
            }
            let mask = entries.get("/G").filter(|_| entries.has("/S"));
            others.extend(mask.filter(is_silent).map(|mask| (vec![mask], None)));
        });
        for (content, own) in others {
            contents.use_list(own.as_ref(), User::Other(contents.borrowers.len()));
            contents.borrowers.push(Content {
                said: said(&content, &budget),
                own: own.and_then(|(resources, _)| dict(resources)),
            });
        }
        Ok(contents)
    }

    fn use_list(&mut self, own: Option<&Held>, user: User) {
        let list = own.and_then(|(resources, holder)| drawings(resources, *holder));
        if let Some((_, Some(list))) = list {
            self.users.entry(list).or_default().push(user);
        }
    }

    /// Whether a content could look for a name in a list that is not its own. `part` is that of the
    /// resources, such as `/XObject`.
    pub fn may_borrow(&self, part: &str, name: &str) -> bool {
        let may = |content: &Content| {
            let Some(said) = &content.said else {
                return true;
            };
            let has = || {
                let own = content.own.as_ref()?.get(part).and_then(dict)?;
                Some(own.has(name))
            };
            said.contains(name) && has() != Some(true)
        };
        !self.is_whole || self.borrowers.iter().any(may)
    }

    /// Whether a name can leave a list of drawings.
    fn is_idle(&self, list: Option<List>, name: &str, plan: &Plan) -> bool {
        let says = |user: &User| {
            let said = match user {
                User::Other(index) => &self.borrowers[*index].said,
                User::Page(index) => match &plan.page {
                    Some((changed, said)) if changed == index => return said.contains(name),
                    _ => &self.pages[*index].said,
                },
            };
            said.as_ref().is_none_or(|said| said.contains(name))
        };
        let Some(list) = list else { return false };
        let mut users = self.users.get(&list).into_iter().flatten();
        !users.any(says) && !self.may_borrow("/XObject", name)
    }

    /// Which of these objects the document still needs.
    pub fn needed(&self, pdf: &QPdf, objects: &HashSet<Id>, plan: &Plan) -> HashSet<Id> {
        if !self.is_whole {
            return objects.clone();
        }
        let mut idle: HashMap<(List, String), bool> = HashMap::new();
        let mut needed = HashSet::new();
        let mut seen: HashSet<Id> = HashSet::new();
        let mut seen_lists: HashSet<List> = HashSet::new();
        let mut left: Vec<QPdfObject> = plan.drawn.clone();
        left.extend(pdf.get_trailer().map(Into::<QPdfObject>::into));
        let is_one = |object: &QPdfObject| id(object).is_some_and(|id| objects.contains(&id));
        for _ in 0..MOST_VALUES {
            let Some(object) = left.pop() else {
                return needed;
            };
            let own_id = id(&object);
            if own_id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            needed.extend(own_id.filter(|id| objects.contains(id)));
            let entries: QPdfDictionary = match object.get_type() {
                QPdfObjectType::Array => {
                    left.extend(QPdfArray::from(object).iter());
                    continue;
                }
                QPdfObjectType::Stream => QPdfStream::from(object).get_dictionary(),
                QPdfObjectType::Dictionary => object.into(),
                _ => continue,
            };
            let keys = entries.keys();
            left.extend(hidden(&entries, &keys));
            for key in keys {
                let Some(value) = entries.get(&key) else {
                    continue;
                };
                let is_of_tag = key == "/Obj" || (key == "/Stm" && entries.has("/MCID"));
                if is_of_tag && is_one(&value) {
                    continue;
                }
                if key != "/Resources" && key != "/DR" {
                    left.push(value);
                    continue;
                }
                let Some((list, known_by)) = drawings(&value, own_id) else {
                    left.push(value);
                    continue;
                };
                if known_by.is_some_and(|list| !seen_lists.insert(list)) {
                    // Other resources can have the same list.
                    left.extend(dict(value).iter().flat_map(others_than_drawings));
                    continue;
                }
                left.extend(dict(value).iter().flat_map(others_than_drawings));
                let names = list.keys();
                left.extend(hidden(&list, &names));
                for name in names {
                    let Some(drawing) = list.get(&name) else {
                        continue;
                    };
                    let is_idle = is_one(&drawing)
                        && match known_by {
                            None => false,
                            Some(list) => *idle
                                .entry((list, name.clone()))
                                .or_insert_with(|| self.is_idle(known_by, &name, plan)),
                        };
                    if !is_idle {
                        left.push(drawing);
                    }
                }
            }
        }
        objects.clone()
    }
}

fn others_than_drawings(resources: &QPdfDictionary) -> Vec<QPdfObject> {
    let parts = resources.keys();
    let parts = parts.iter().filter(|part| *part != "/XObject");
    parts.filter_map(|part| resources.get(part)).collect()
}

/// The images with the same bytes as some others, which are the same picture to who looks at them, each
/// with the one that it is like.
pub fn copies(pdf: &QPdf, images: &HashSet<Id>) -> HashMap<Id, Id> {
    let shape = |entries: &QPdfDictionary| {
        let numbers = ["/Width", "/Height", "/Length"].map(|key| entries.get(key).and_then(number));
        numbers.map(|number| number.map(f64::to_bits))
    };
    let bytes = |stream: &QPdfObject| {
        let stream = QPdfStream::from(stream.clone());
        stream.get_data(StreamDecodeLevel::None).ok()
    };
    let mut known: HashMap<_, Vec<(Id, QPdfObject)>> = HashMap::new();
    for &image in images {
        let object = pdf.get_object_by_id(image.0, image.1);
        if let Some(object) = object.filter(|one| one.get_type() == QPdfObjectType::Stream) {
            let entries = QPdfStream::from(object.clone()).get_dictionary();
            known
                .entry(shape(&entries))
                .or_default()
                .push((image, object));
        }
    }
    let mut copies = HashMap::new();
    if known.is_empty() {
        return copies;
    }
    walk(pdf, |object, entries| {
        let Some(id) = id(object).filter(|id| !images.contains(id)) else {
            return;
        };
        if !is_name(entries, "/Subtype", "/Image") {
            return;
        }
        let Some(like) = known.get(&shape(entries)) else {
            return;
        };
        if let Some(own) = bytes(object) {
            let is_same = |(_, other): &&(Id, QPdfObject)| {
                bytes(other).is_some_and(|other| other.as_ref() == own.as_ref())
            };
            copies.extend(like.iter().find(is_same).map(|(image, _)| (id, *image)));
        }
    });
    copies
}

/// Lets the document do without some objects, where nothing needs them, and gives those that stay.
/// One that stays is left as it was, with everything that refers to it.
pub fn let_go(pdf: &QPdf, objects: &HashSet<Id>) -> Result<HashSet<Id>, PdfError> {
    if objects.is_empty() {
        return Ok(HashSet::new());
    }
    let needed = Contents::of(pdf)?.needed(pdf, objects, &Plan::default());
    let is_gone = |object: &QPdfObject| {
        id(object).is_some_and(|id| objects.contains(&id) && !needed.contains(&id))
    };
    if needed.len() == objects.len() {
        return Ok(needed);
    }
    let mut lists = Vec::new();
    let mut tags = Vec::new();
    walk(pdf, |_, entries| {
        for key in ["/Resources", "/DR"] {
            let resources = entries.get(key).and_then(dict);
            lists.extend(resources.and_then(|all| dict(all.get("/XObject")?)));
        }
        if entries.has("/K") {
            tags.push(entries.as_object().clone());
        }
    });
    for list in lists {
        for name in list.keys() {
            if list.get(&name).is_some_and(|drawing| is_gone(&drawing)) {
                list.remove(&name);
            }
        }
    }
    let is_about_it = |kid: &QPdfObject| {
        let entries = dict(kid.clone());
        let object =
            entries.and_then(|entries| entries.get("/Obj").or_else(|| entries.get("/Stm")));
        object.is_some_and(|object| is_gone(&object))
    };
    for tag in tags.into_iter().filter_map(dict) {
        let Some(kids) = tag.get("/K") else { continue };
        let all = array(kids.clone());
        let all: Vec<QPdfObject> = all.map_or_else(|| vec![kids], |all| all.iter().collect());
        let kept: Vec<&QPdfObject> = all.iter().filter(|kid| !is_about_it(kid)).collect();
        if kept.len() == all.len() {
            continue;
        }
        if kept.is_empty() {
            tag.remove("/K");
            // Nothing is left that they could describe.
            WORDS.iter().for_each(|words| tag.remove(words));
        } else {
            let left = pdf.new_array();
            kept.into_iter().for_each(|kid| left.push(kid));
            tag.set("/K", &left);
        }
    }
    Ok(needed)
}

/// Looks once at each dictionary that the document reaches, with the object that has it. `false`
/// when there are too many.
fn walk(pdf: &QPdf, mut at: impl FnMut(&QPdfObject, &QPdfDictionary)) -> bool {
    let mut seen: HashSet<Id> = HashSet::new();
    let mut left: Vec<QPdfObject> = pdf.get_trailer().map(Into::into).into_iter().collect();
    for _ in 0..MOST_VALUES {
        let Some(object) = left.pop() else {
            return true;
        };
        if id(&object).is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let entries: QPdfDictionary = match object.get_type() {
            QPdfObjectType::Array => {
                left.extend(QPdfArray::from(object).iter());
                continue;
            }
            QPdfObjectType::Stream => QPdfStream::from(object.clone()).get_dictionary(),
            QPdfObjectType::Dictionary => object.clone().into(),
            _ => continue,
        };
        at(&object, &entries);
        left.extend(values(&entries));
    }
    false
}
