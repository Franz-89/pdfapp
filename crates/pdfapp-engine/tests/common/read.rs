//! Reads back what a result contains around its pages, as short texts that are easy to compare.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use pdfapp_testkit::{check, open};
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfScalar,
};

type Id = (u32, u32);

fn id(object: &impl QPdfObjectLike) -> Id {
    (object.get_id(), object.get_generation())
}

pub fn dict(object: QPdfObject) -> Option<QPdfDictionary> {
    (object.get_type() == QPdfObjectType::Dictionary).then(|| object.into())
}

pub fn list(object: Option<QPdfObject>) -> Vec<QPdfObject> {
    object
        .filter(|object| object.get_type() == QPdfObjectType::Array)
        .map(|array| QPdfArray::from(array).iter().collect())
        .unwrap_or_default()
}

/// Follows keys from the catalog, such as `/AcroForm/DR/Font`.
pub fn entry(pdf: &QPdf, path: &str) -> Option<QPdfObject> {
    let mut object: QPdfObject = pdf.get_root().unwrap().into();
    for key in path.split('/').skip(1) {
        object = dict(object)?.get(&format!("/{key}"))?;
    }
    Some(object)
}

fn is(dictionary: &QPdfDictionary, key: &str, name: &str) -> bool {
    dictionary
        .get(key)
        .is_some_and(|v| v.get_type() == QPdfObjectType::Name && v.as_name() == name)
}

/// Every object in the file.
pub fn objects(pdf: &QPdf) -> Vec<QPdfObject> {
    let size = QPdfScalar::from(pdf.get_trailer().unwrap().get("/Size").unwrap()).as_u32();
    (1..size)
        .filter_map(|number| pdf.get_object_by_id(number, 0))
        .filter(|object| object.get_type() != QPdfObjectType::Null)
        .collect()
}

/// Checks a result: a valid structure, and nothing left of the pages that are not in it.
#[track_caller]
pub fn verify(path: &Path, password: Option<&str>) {
    check(path, password);
    let pdf = open(path, password);
    let pages: HashSet<Id> = pdf.get_pages().unwrap().iter().map(id).collect();
    let mut annotations = HashSet::new();
    for page in pdf.get_pages().unwrap() {
        for annotation in list(page.get("/Annots")).into_iter().filter_map(dict) {
            assert!(annotations.insert(id(&annotation)), "used twice");
            let of = annotation.get("/P").expect("it says its page");
            assert_eq!(id(&of), id(&page), "the page of {annotation}");
        }
    }
    let mut trees = 0;
    for object in objects(&pdf).into_iter().filter_map(dict) {
        if is(&object, "/Type", "/Page") {
            assert!(pages.contains(&id(&object)), "a stray page: {object}");
        }
        trees += u32::from(is(&object, "/Type", "/Pages"));
        assert!(!is(&object, "/Type", "/StructTreeRoot"));
        if object.has("/Rect") {
            assert!(annotations.contains(&id(&object)), "a stray: {object}");
        }
    }
    assert_eq!(trees, 1);
}

/// The number of the page, from 1, that a destination goes to.
#[track_caller]
fn goal(pdf: &QPdf, place: &QPdfObject) -> String {
    let target = match place.get_type() {
        QPdfObjectType::Name => {
            let name = place.as_name();
            let value = entry(pdf, &format!("/Dests{name}")).expect("the name is defined");
            return format!("{name}={}", goal(pdf, &value));
        }
        QPdfObjectType::String => {
            let name = place.as_string();
            let value = names(pdf, "/Dests").remove(&name);
            return format!("{name}={}", goal(pdf, &value.expect("the name is defined")));
        }
        _ => QPdfArray::from(place.clone()).get(0).unwrap(),
    };
    let pages = pdf.get_pages().unwrap();
    let position = pages.iter().position(|page| id(page) == id(&target));
    (position.expect("the page is in the document") + 1).to_string()
}

#[track_caller]
fn action(pdf: &QPdf, holder: &QPdfDictionary) -> String {
    if let Some(place) = holder.get("/Dest") {
        return goal(pdf, &place);
    }
    match holder.get("/A").and_then(dict) {
        Some(action) if is(&action, "/S", "/GoTo") => goal(pdf, &action.get("/D").unwrap()),
        Some(action) if is(&action, "/S", "/URI") => action.get("/URI").unwrap().as_string(),
        Some(action) => action.get("/S").unwrap().as_name(),
        None => "-".into(),
    }
}

/// One of the trees in `/Names`. Checks the order and the limits.
#[track_caller]
pub fn names(pdf: &QPdf, tree: &str) -> BTreeMap<String, QPdfObject> {
    fn walk(node: QPdfDictionary, all: &mut Vec<(Vec<u8>, QPdfObject)>) {
        let before = all.len();
        for pair in list(node.get("/Names")).chunks(2) {
            all.push((pair[0].as_binary_string(), pair[1].clone()));
        }
        for kid in list(node.get("/Kids")) {
            walk(dict(kid).unwrap(), all);
        }
        let limits: Vec<_> = list(node.get("/Limits"))
            .iter()
            .map(|limit| limit.as_binary_string())
            .collect();
        if !limits.is_empty() {
            assert_eq!(
                limits,
                [all[before].0.clone(), all.last().unwrap().0.clone()]
            );
        }
    }
    let mut all = Vec::new();
    if let Some(top) = entry(pdf, &format!("/Names{tree}")).and_then(dict) {
        walk(top, &mut all);
    }
    assert!(all.is_sorted_by(|a, b| a.0 < b.0), "not in order");
    all.into_iter()
        .map(|(key, value)| (String::from_utf8(key).unwrap(), value))
        .collect()
}

/// The links of each page: where they go.
#[track_caller]
pub fn links(path: &Path) -> Vec<Vec<String>> {
    let pdf = open(path, None);
    let pages = pdf.get_pages().unwrap();
    pages
        .iter()
        .map(|page| {
            list(page.get("/Annots"))
                .into_iter()
                .filter_map(dict)
                .filter(|annotation| is(annotation, "/Subtype", "/Link"))
                .map(|link| action(&pdf, &link))
                .collect()
        })
        .collect()
}

/// The bookmarks as lines such as `  Chapter > 3`, indented by their depth. Checks that they
/// are connected in every direction, and the number of open lines.
#[track_caller]
pub fn bookmarks(path: &Path, password: Option<&str>) -> Vec<String> {
    fn walk(pdf: &QPdf, parent: &QPdfDictionary, depth: usize, all: &mut Vec<String>) -> i64 {
        let mut lines = 0;
        let mut before: Option<QPdfDictionary> = None;
        let mut next = parent.get("/First").and_then(dict);
        while let Some(item) = next {
            assert_eq!(id(&item.get("/Parent").unwrap()), id(parent));
            assert_eq!(
                item.get("/Prev").map(|prev| id(&prev)),
                before.as_ref().map(id)
            );
            let title = item.get("/Title").unwrap().as_string();
            all.push(format!(
                "{}{title} > {}",
                "  ".repeat(depth),
                action(pdf, &item)
            ));
            let inside = walk(pdf, &item, depth + 1, all);
            let count = item
                .get("/Count")
                .map_or(0, |count| QPdfScalar::from(count).as_i64());
            assert_eq!(count.abs(), inside, "{title}");
            lines += 1 + count.max(0);
            next = item.get("/Next").and_then(dict);
            before = Some(item);
        }
        assert_eq!(
            parent.get("/Last").map(|last| id(&last)),
            before.as_ref().map(id)
        );
        lines
    }
    let pdf = open(path, password);
    let mut all = Vec::new();
    if let Some(top) = entry(&pdf, "/Outlines").and_then(dict) {
        let lines = walk(&pdf, &top, 0, &mut all);
        assert_eq!(QPdfScalar::from(top.get("/Count").unwrap()).as_i64(), lines);
        assert!(!all.is_empty());
    }
    all
}

/// The form: the full name of each field, and the pages, from 1, where it is shown. Checks
/// that every widget on a page is in the form.
#[track_caller]
pub fn fields(path: &Path) -> BTreeMap<String, Vec<usize>> {
    let pdf = open(path, None);
    let mut shown = BTreeMap::new();
    for (page, position) in pdf.get_pages().unwrap().iter().zip(1..) {
        for annotation in list(page.get("/Annots")).into_iter().filter_map(dict) {
            if is(&annotation, "/Subtype", "/Widget") {
                shown.insert(id(&annotation), position);
            }
        }
    }
    let mut all: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut waiting: Vec<_> = list(entry(&pdf, "/AcroForm/Fields"))
        .into_iter()
        .map(|field| (field, None::<Id>, String::new()))
        .collect();
    while let Some((field, parent, path)) = waiting.pop() {
        let field = dict(field).unwrap();
        assert_eq!(field.get("/Parent").map(|up| id(&up)), parent);
        let own = field.get("/T").map(|name| name.as_string());
        let path = match own {
            Some(own) if path.is_empty() => own,
            Some(own) => format!("{path}.{own}"),
            None => path,
        };
        let page = shown.remove(&id(&field));
        let kids = list(field.get("/Kids"));
        if kids.is_empty() {
            all.entry(path.clone()).or_default().extend(page);
        }
        for kid in kids {
            waiting.push((kid, Some(id(&field)), path.clone()));
        }
    }
    assert!(shown.is_empty(), "widgets that are not in the form");
    for pages in all.values_mut() {
        pages.sort_unstable();
    }
    all
}

/// The field with this full name.
#[track_caller]
pub fn field(pdf: &QPdf, path: &str) -> QPdfDictionary {
    let mut found: Option<QPdfDictionary> = None;
    for part in path.split('.') {
        let kids = match &found {
            None => list(entry(pdf, "/AcroForm/Fields")),
            Some(up) => list(up.get("/Kids")),
        };
        found = kids
            .into_iter()
            .filter_map(dict)
            .find(|kid| kid.get("/T").is_some_and(|name| name.as_string() == part));
        assert!(found.is_some(), "no field {path}");
    }
    found.unwrap()
}
