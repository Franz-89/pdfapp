//! Small helpers on qpdf objects.

use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfScalar,
};

use crate::document::{dict, number};

/// Number and generation: the identity of an object that others can refer to.
pub type Id = (u32, u32);

/// `None` for an object written directly inside another one.
pub fn id(object: &impl QPdfObjectLike) -> Option<Id> {
    let number = object.get_id();
    (number != 0).then(|| (number, object.get_generation()))
}

/// The value as a name, with its slash, or `None` when it is something else.
pub fn name(object: &QPdfObject) -> Option<String> {
    (object.get_type() == QPdfObjectType::Name).then(|| object.as_name())
}

pub fn is_name(dict: &QPdfDictionary, key: &str, value: &str) -> bool {
    dict.get(key).and_then(|v| name(&v)).as_deref() == Some(value)
}

/// The bytes of a string, or `None` when it is something else.
pub fn string(object: &QPdfObject) -> Option<Vec<u8>> {
    (object.get_type() == QPdfObjectType::String).then(|| object.as_binary_string())
}

/// The text of a string, or `None` when it is something else.
pub fn text(object: &QPdfObject) -> Option<String> {
    (object.get_type() == QPdfObjectType::String).then(|| object.as_string())
}

/// A new, empty dictionary that others can refer to.
pub fn new_indirect(pdf: &QPdf) -> QPdfDictionary {
    pdf.new_dictionary().into_indirect().into()
}

/// The same object, with a number if it had none.
pub fn indirect(object: QPdfObject) -> QPdfObject {
    if object.is_indirect() {
        object
    } else {
        object.into_indirect()
    }
}

/// The object in another document. What it refers to comes along, except pages: those are
/// connected when they are copied themselves, and become `null` when they never are. Copying
/// twice gives the same object.
pub fn bring(target: &QPdf, object: QPdfObject) -> QPdfObject {
    target.copy_from_foreign(indirect(object))
}

/// Whether a key can be used to read and write its entry. The `qpdf` crate takes names as text,
/// but some programs write them in other encodings, such as those of Chinese fonts. The entries
/// that the format defines are always plain ASCII: only names chosen by a program can be so.
pub fn is_exact(key: &str) -> bool {
    !key.contains(char::REPLACEMENT_CHARACTER)
}

/// A dictionary with the same entries. They must be exact: see [`is_exact`].
pub fn shallow_copy(original: &QPdfDictionary) -> QPdfDictionary {
    let copy = original.owner().new_dictionary();
    for key in original.keys() {
        if let Some(value) = original.get(&key) {
            copy.set(&key, value);
        }
    }
    copy
}

/// The first of `name_2`, `name_3`... that is free.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    (2u32..)
        .map(|n| format!("{name}_{n}"))
        .find(|candidate| !taken(candidate))
        .expect("there are more numbers than names")
}

/// Whether two objects, possibly of different documents, are surely the same. `false` when it
/// would take too long to know, as for streams.
pub fn same(a: &QPdfObject, b: &QPdfObject, depth: u32) -> bool {
    let kind = a.get_type();
    if kind != b.get_type() || depth == 0 {
        return false;
    }
    match kind {
        QPdfObjectType::Dictionary => {
            let (Some(a), Some(b)) = (dict(a.clone()), dict(b.clone())) else {
                return false;
            };
            let keys = a.keys();
            keys == b.keys()
                && keys.iter().all(|key| is_exact(key))
                && keys.iter().all(|key| match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => same(&a, &b, depth - 1),
                    (None, None) => true,
                    _ => false,
                })
        }
        QPdfObjectType::Array => {
            let (a, b) = (QPdfArray::from(a.clone()), QPdfArray::from(b.clone()));
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(&a, &b, depth - 1))
        }
        QPdfObjectType::Name => a.as_name() == b.as_name(),
        QPdfObjectType::String => a.as_binary_string() == b.as_binary_string(),
        QPdfObjectType::Boolean => a.as_bool() == b.as_bool(),
        QPdfObjectType::Null => true,
        QPdfObjectType::Integer | QPdfObjectType::Real => number(a.clone()) == number(b.clone()),
        _ => false,
    }
}

/// A whole number, or `None` when it is something else.
pub fn integer(object: &QPdfObject) -> Option<i64> {
    (object.get_type() == QPdfObjectType::Integer)
        .then(|| QPdfScalar::from(object.clone()).as_i64())
}
