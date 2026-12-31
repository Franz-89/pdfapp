//! How many times the objects of a document are referred to: what is used once can be changed
//! where it is, the rest must be copied.

use std::collections::HashMap;

use pdfapp_core::PdfError;
use qpdf::{QPdf, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfStream};

use super::reach::{Contents, values};
use crate::assemble::object::{Id, id};
use crate::document::{array, dict};

/// Values looked at in a document, some tenths of a second. In a larger one everything counts as
/// used more than once: a copy too many is only some bytes.
const MOST_VALUES: usize = 200_000;

/// Found the first time that it is asked, for the document as it is then.
#[derive(Default)]
pub struct Uses {
    counts: Option<Option<HashMap<Id, u32>>>,
    contents: Option<Contents>,
    is_everywhere: bool,
}

impl Uses {
    /// As if everything were used elsewhere too, so that only copies change.
    pub fn everywhere() -> Uses {
        Uses {
            counts: Some(None),
            contents: None,
            is_everywhere: true,
        }
    }

    /// Whether nothing else in the document refers to an object. One that is written where it is
    /// used has no number, and is used once.
    pub fn is_only(&mut self, pdf: &QPdf, object: &QPdfObject) -> bool {
        let Some(id) = id(object) else { return true };
        let counts = self.counts.get_or_insert_with(|| count(pdf)).as_ref();
        counts.is_some_and(|counts| counts.get(&id) == Some(&1))
    }

    /// Whether something could look for a name in a list of resources that is not its own. Changing
    /// a document only takes such names away: it stays true for as long as it was.
    pub fn may_borrow(&mut self, pdf: &QPdf, part: &str, name: &str) -> Result<bool, PdfError> {
        if self.is_everywhere {
            return Ok(true);
        }
        let contents = match &mut self.contents {
            Some(known) => known,
            none => none.insert(Contents::of(pdf)?),
        };
        Ok(contents.may_borrow(part, name))
    }
}

/// `None` when there are too many.
fn count(pdf: &QPdf) -> Option<HashMap<Id, u32>> {
    let mut counts: HashMap<Id, u32> = HashMap::new();
    let mut left: Vec<QPdfObject> = vec![pdf.get_trailer()?.as_object().clone()];
    let mut looked_at = 0;
    while let Some(object) = left.pop() {
        looked_at += 1;
        if looked_at > MOST_VALUES {
            return None;
        }
        if let Some(id) = id(&object) {
            let count = counts.entry(id).or_default();
            *count += 1;
            if *count > 1 {
                continue;
            }
        }
        match object.get_type() {
            QPdfObjectType::Dictionary => left.extend(dict(object).iter().flat_map(drawn)),
            QPdfObjectType::Stream => {
                left.extend(drawn(&QPdfStream::from(object).get_dictionary()));
            }
            QPdfObjectType::Array => left.extend(array(object).iter().flat_map(|all| all.iter())),
            _ => {}
        }
    }
    Some(counts)
}

/// All but the form that an accessibility tag speaks of: that is not one more drawing of it.
fn drawn(dictionary: &QPdfDictionary) -> Vec<QPdfObject> {
    let form = dictionary.get("/Stm").filter(|_| dictionary.has("/MCID"));
    let form = form.and_then(|form| id(&form));
    let mut all = values(dictionary);
    all.retain(|one| form.is_none() || id(one) != form);
    all
}
