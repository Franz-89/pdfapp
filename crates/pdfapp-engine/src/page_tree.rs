//! Puts the tree of the pages in order before qpdf reads it, so that no page is lost.
//!
//! Every page has one place in the tree, but some programs repeat a page, or a whole node, by
//! listing the same object again. Readers show it every time. qpdf makes a copy of the page only
//! if the table of the objects was good. When it had to look for them by itself it leaves the page
//! out: see [`rebuilt`](crate::rebuilt). It always refuses a node that is listed twice. It also
//! writes a wrong `/Count` back as it was, and readers believe that number.

use std::collections::{HashMap, HashSet};

use pdfapp_core::{ErrorCode, PdfError};
use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use crate::document::{DEEPEST, array, dict, number};

/// The values that all the copies of a document may have. Nodes that list each other twice can ask
/// for more than any memory holds.
const MOST_COPIED: usize = 1_000_000;

/// What a copy costs in addition, as values.
const COPY: usize = 10;

/// What a page can leave to its parents.
pub(crate) const INHERITED: [&str; 4] = ["/Resources", "/MediaBox", "/CropBox", "/Rotate"];

/// What was found in the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// `None` without a tree: qpdf tells what is wrong.
    pub pages: Option<u32>,
    /// It lists something that is not there.
    pub missing: bool,
    /// The file did not say it like this: another program may count or number the pages of the file
    /// differently.
    pub changed: bool,
}

/// Call it before anything that reads the pages.
pub(crate) fn settle(pdf: &QPdf) -> Result<Found, PdfError> {
    let Some((root, is_first)) = root(pdf) else {
        return Ok(Found::default());
    };
    let mut walk = Walk {
        pdf,
        seen: HashSet::new(),
        above: Vec::new(),
        budget: Budget::default(),
        inherited: Inherited::default(),
        pages: Vec::new(),
        found: Found {
            changed: !is_first,
            ..Found::default()
        },
    };
    walk.found.pages = Some(walk.node(&root)?);
    // Only a table that was made again leaves warnings before qpdf reads the pages.
    if pdf.more_warnings() {
        for (number, generation) in walk.pages {
            if let Some(page) = pdf.get_object_by_id(number, generation).and_then(dict) {
                tidy(pdf, &page);
            }
        }
    }
    Ok(walk.found)
}

/// The root of the pages, and whether the catalog leads there. In some files it leads to the first
/// page, or to another node: it is corrected, as qpdf does later.
fn root(pdf: &QPdf) -> Option<(QPdfDictionary, bool)> {
    let catalog = pdf.get_root()?;
    let first = catalog.get("/Pages").and_then(dict)?;
    let mut node = catalog.get("/Pages").and_then(dict)?;
    let mut seen = HashSet::new();
    while let Some(parent) = node.get("/Parent").and_then(dict)
        && parent.has("/Kids")
        && seen.insert(id(&node))
    {
        node = parent;
    }
    if !node.has("/Kids") {
        return None;
    }
    let is_first = id(&node) == id(&first) && !node.has("/Parent");
    if !is_first {
        node.remove("/Parent");
        catalog.set("/Pages", &node);
    }
    Some((node, is_first))
}

/// Number and generation.
pub(crate) type Id = (u32, u32);

fn id(object: &impl QPdfObjectLike) -> Id {
    (object.get_id(), object.get_generation())
}

fn refused(detail: &str) -> PdfError {
    PdfError::new(ErrorCode::DamagedPdf, detail)
}

/// What the pages and the nodes that are repeated may take, wherever they are.
#[derive(Default)]
pub(crate) struct Budget {
    spent: usize,
    /// How many values an object has.
    known: HashMap<Id, usize>,
}

impl Budget {
    /// For one more copy. False when it is too much.
    pub fn copy(&mut self, original: &QPdfObject) -> bool {
        let id = id(original);
        let known = self.known.get(&id).filter(|_| original.is_indirect());
        let values = known.copied().unwrap_or_else(|| values(original));
        self.known.insert(id, values);
        self.spent = self.spent.saturating_add(COPY + values);
        !self.is_over()
    }

    pub fn is_over(&self) -> bool {
        self.spent > MOST_COPIED
    }
}

/// How many values are written directly inside this one. More than can be copied are not counted.
fn values(object: &QPdfObject) -> usize {
    let mut left = vec![object.clone()];
    let mut count = 0;
    while let Some(value) = left.pop() {
        let inside = |value: &QPdfObject| !value.is_indirect();
        match value.get_type() {
            QPdfObjectType::Dictionary => {
                let value = QPdfDictionary::from(value);
                let keys = value.keys();
                count += keys.len();
                left.extend(keys.iter().filter_map(|key| value.get(key)).filter(inside));
            }
            QPdfObjectType::Array => {
                let value = QPdfArray::from(value);
                count += value.len();
                left.extend(value.iter().filter(inside));
            }
            _ => {}
        }
        if count > MOST_COPIED {
            break;
        }
    }
    count
}

/// What the pages take from the nodes above, by [`INHERITED`]. Every node is read once, however
/// deep the tree is.
#[derive(Default)]
pub(crate) struct Inherited(HashMap<Id, [Option<QPdfObject>; INHERITED.len()]>);

impl Inherited {
    /// With what the page, or the node, says by itself.
    pub fn of(&mut self, page: &QPdfDictionary) -> [Option<QPdfObject>; INHERITED.len()] {
        let mut above = Vec::new();
        let mut seen = HashSet::from([id(page)]);
        let mut values = [const { None }; INHERITED.len()];
        let mut next = page.get("/Parent").and_then(dict);
        while let Some(node) = next {
            if let Some(known) = self.0.get(&id(&node)).filter(|_| node.is_indirect()) {
                values = known.clone();
                break;
            }
            // In a damaged document the parents can be in a circle.
            if !seen.insert(id(&node)) {
                break;
            }
            next = node.get("/Parent").and_then(dict);
            above.push(node);
        }
        let say = |node: &QPdfDictionary, values: &mut [Option<QPdfObject>]| {
            for (value, key) in values.iter_mut().zip(INHERITED) {
                if let Some(own) = node.get(key) {
                    *value = Some(own);
                }
            }
        };
        for node in above.into_iter().rev() {
            say(&node, &mut values);
            self.0.insert(id(&node), values.clone());
        }
        say(page, &mut values);
        values
    }
}

struct Walk<'a> {
    pdf: &'a QPdf,
    /// Nodes, their lists and pages.
    seen: HashSet<Id>,
    /// The nodes from the root to the one being read.
    above: Vec<Id>,
    budget: Budget,
    inherited: Inherited,
    pages: Vec<Id>,
    found: Found,
}

impl Walk<'_> {
    /// Returns how many pages are under the node.
    fn node(&mut self, node: &QPdfDictionary) -> Result<u32, PdfError> {
        let own = id(node);
        if self.above.contains(&own) {
            return Err(refused("a node of the page tree contains itself"));
        }
        if self.above.len() == DEEPEST {
            return Err(refused("the page tree is too deep"));
        }
        self.above.push(own);

        let mut kids = self.kids(node)?;
        let mut pages = 0;
        for index in 0..kids.len() {
            let Some(kid) = kids.get(index).and_then(dict) else {
                self.found.missing = true;
                continue;
            };
            let kid = self.at_its_place(kid, node, &mut kids, index)?;
            pages += if kid.has("/Kids") {
                self.node(&kid)?
            } else {
                self.pages.push(id(&kid));
                1
            };
        }
        self.above.pop();

        if node.get("/Count").and_then(number) != Some(pages.into()) {
            node.set("/Count", self.pdf.new_integer(pages.into()));
            self.found.changed = true;
        }
        Ok(pages)
    }

    /// The list of a node, which no other node has.
    fn kids(&mut self, node: &QPdfDictionary) -> Result<QPdfArray, PdfError> {
        let value = node.get("/Kids");
        let own = self.pdf.new_array();
        match value.clone().and_then(array) {
            Some(kids) if !kids.is_indirect() || self.seen.insert(id(&kids)) => {
                return Ok(kids);
            }
            Some(kids) => {
                self.pay(kids.as_ref())?;
                kids.iter().for_each(|kid| own.push(kid));
            }
            // One page without the brackets.
            None => value.iter().for_each(|kid| own.push(kid)),
        }
        node.set("/Kids", &own);
        self.found.changed = true;
        Ok(own)
    }

    /// For one more copy.
    fn pay(&mut self, original: &QPdfObject) -> Result<(), PdfError> {
        if self.budget.copy(original) {
            Ok(())
        } else {
            Err(refused("the page tree repeats too many pages"))
        }
    }

    /// The kid itself the first time it is listed, then a copy, which takes its place.
    fn at_its_place(
        &mut self,
        kid: QPdfDictionary,
        node: &QPdfDictionary,
        kids: &mut QPdfArray,
        index: usize,
    ) -> Result<QPdfDictionary, PdfError> {
        if !kid.is_indirect() {
            let kid = QPdfObject::from(kid).into_indirect();
            kids.set(index, &kid);
            self.seen.insert(id(&kid));
            return Ok(kid.into());
        }
        // One that contains itself is not copied: it is refused.
        if self.seen.insert(id(&kid)) || self.above.contains(&id(&kid)) {
            return Ok(kid);
        }
        self.pay(kid.as_ref())?;
        let copy = QPdfObject::from(copy_of(self.pdf, &kid)).into_indirect();
        kids.set(index, &copy);
        let copy = QPdfDictionary::from(copy);
        if kid.has("/Kids") {
            copy.set("/Parent", node);
        } else if kid
            .get("/Parent")
            .is_none_or(|parent| id(&parent) != id(node))
        {
            self.move_to(&kid, &copy, node)?;
        }
        self.found.changed = true;
        Ok(copy)
    }

    /// Gives a copy of a page to another node. Readers take what a page does not say from its
    /// parent, not from who lists it, so the copy says it by itself.
    fn move_to(
        &mut self,
        page: &QPdfDictionary,
        copy: &QPdfDictionary,
        node: &QPdfDictionary,
    ) -> Result<(), PdfError> {
        copy.set("/Parent", node);
        let of_node = self.inherited.of(node);
        for (index, value) in self.inherited.of(page).into_iter().enumerate() {
            let key = INHERITED[index];
            if copy.has(key) {
                continue;
            }
            match value {
                Some(value) => {
                    if !value.is_indirect() {
                        self.pay(&value)?;
                    }
                    copy.set(key, own(self.pdf, value));
                }
                None if of_node[index].is_none() => {}
                None if key == "/Rotate" => copy.set(key, self.pdf.new_integer(0)),
                None if key == "/CropBox" => {
                    if let Some(sheet) = copy.get("/MediaBox") {
                        copy.set(key, own(self.pdf, sheet));
                    }
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// The dictionary with everything written directly inside it. What it refers to is shared.
fn copy_of(pdf: &QPdf, original: &QPdfDictionary) -> QPdfDictionary {
    let copy = pdf.new_dictionary();
    for key in original.keys() {
        if let Some(value) = original.get(&key) {
            copy.set(&key, own(pdf, value));
        }
    }
    copy
}

fn own(pdf: &QPdf, value: QPdfObject) -> QPdfObject {
    match value.get_type() {
        _ if value.is_indirect() => value,
        QPdfObjectType::Dictionary => copy_of(pdf, &value.into()).into(),
        QPdfObjectType::Array => {
            let copy = pdf.new_array();
            for item in QPdfArray::from(value).iter() {
                copy.push(own(pdf, item));
            }
            copy.into()
        }
        _ => value,
    }
}

/// When qpdf had to look for the objects by itself, it leaves out a page with three oddities. It
/// corrects all of them otherwise: here it is done before it counts.
fn tidy(pdf: &QPdf, page: &QPdfDictionary) {
    let is_page =
        |kind: QPdfObject| kind.get_type() == QPdfObjectType::Name && kind.as_name() == "/Page";
    if !page.get("/Type").is_some_and(is_page) {
        page.set("/Type", pdf.new_name("/Page"));
    }
    let Some(annotations) = page.get("/Annots") else {
        return;
    };
    let Some(annotations) = array(annotations) else {
        page.remove("/Annots");
        return;
    };
    let mut seen = HashSet::new();
    let once = pdf.new_array();
    for annotation in annotations.iter() {
        if !annotation.is_indirect() || seen.insert(id(&annotation)) {
            once.push(annotation);
        }
    }
    if once.len() < annotations.len() {
        page.set("/Annots", once);
    }
}
