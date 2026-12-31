//! Reading the parts of a document that several tools need.

use pdfapp_core::{PageSize, PdfError};
use qpdf::{
    QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType, QPdfScalar,
    QPdfStream, StreamDecodeLevel,
};

use crate::open::qpdf_error;

/// The pages, in order.
pub fn pages(pdf: &QPdf) -> Result<Vec<QPdfDictionary>, PdfError> {
    pdf.get_pages().map_err(|error| qpdf_error(&error))
}

/// How many pages there are.
pub fn page_count(pdf: &QPdf) -> Result<u32, PdfError> {
    pdf.get_num_pages().map_err(|error| qpdf_error(&error))
}

/// The value as a dictionary, or `None` when it is something else.
pub fn dict(object: QPdfObject) -> Option<QPdfDictionary> {
    (object.get_type() == QPdfObjectType::Dictionary).then(|| object.into())
}

/// The value as an array, or `None` when it is something else.
pub fn array(object: QPdfObject) -> Option<QPdfArray> {
    (object.get_type() == QPdfObjectType::Array).then(|| object.into())
}

/// The value as a number, or `None` when it is something else.
pub fn number(object: QPdfObject) -> Option<f64> {
    matches!(
        object.get_type(),
        QPdfObjectType::Integer | QPdfObjectType::Real
    )
    .then(|| QPdfScalar::from(object).as_f64())
}

/// The nodes that a page can have above. qpdf refuses more, and in a damaged document the parents can
/// be in a circle.
pub(crate) const DEEPEST: usize = 100;

/// An attribute of a page that can also be written in one of its parents: `/Resources`,
/// `/MediaBox`, `/CropBox` and `/Rotate`.
pub fn inherited(page: &QPdfDictionary, key: &str) -> Option<QPdfObject> {
    if let Some(value) = page.get(key) {
        return Some(value);
    }
    let mut node = page.get("/Parent").and_then(dict);
    for _ in 0..DEEPEST {
        let parent = node?;
        if let Some(value) = parent.get(key) {
            return Some(value);
        }
        node = parent.get("/Parent").and_then(dict);
    }
    None
}

/// Clockwise rotation of a page: 0, 90, 180 or 270.
pub fn rotation(page: &QPdfDictionary) -> u16 {
    let degrees = inherited(page, "/Rotate").and_then(number).unwrap_or(0.0) as i64;
    // Readers ignore a rotation that is not a multiple of 90.
    if degrees % 90 == 0 {
        degrees.rem_euclid(360) as u16
    } else {
        0
    }
}

/// Turns a page clockwise, in addition to its own rotation. The change stays in this page
/// even when the rotation comes from a parent.
pub fn rotate(pdf: &QPdf, page: &QPdfDictionary, degrees: u16) {
    let total = (rotation(page) + degrees) % 360;
    page.set("/Rotate", pdf.new_integer(total.into()));
}

/// The part of the page that is shown, as left, bottom, right, top.
pub fn visible_box(page: &QPdfDictionary) -> [f64; 4] {
    const LETTER: [f64; 4] = [0.0, 0.0, 612.0, 792.0];
    let media = rectangle(page, "/MediaBox").unwrap_or(LETTER);
    let Some(crop) = rectangle(page, "/CropBox") else {
        return media;
    };
    let shown = [
        crop[0].max(media[0]),
        crop[1].max(media[1]),
        crop[2].min(media[2]),
        crop[3].min(media[3]),
    ];
    if shown[0] < shown[2] && shown[1] < shown[3] {
        shown
    } else {
        media
    }
}

fn rectangle(page: &QPdfDictionary, key: &str) -> Option<[f64; 4]> {
    let array = array(inherited(page, key)?)?;
    let mut sides = [0.0; 4];
    for (index, side) in sides.iter_mut().enumerate() {
        *side = number(array.get(index)?)?;
    }
    // Any two opposite corners are allowed.
    let [a, b, c, d] = sides;
    let normal = [a.min(c), b.min(d), a.max(c), b.max(d)];
    (normal[0] < normal[2] && normal[1] < normal[3]).then_some(normal)
}

/// How many points one unit of the page is. No more than Acrobat allows, which is already a page of
/// hundreds of kilometers.
pub fn user_unit(page: &QPdfDictionary) -> f64 {
    usable_unit(page.get("/UserUnit").and_then(number))
}

/// A `/UserUnit` as it is written, or what it is without a sensible one.
pub(crate) fn usable_unit(written: Option<f64>) -> f64 {
    written
        .filter(|&unit| unit > 0.0)
        .unwrap_or(1.0)
        .min(75_000.0)
}

/// The size as displayed: after the rotation and with `/UserUnit`.
pub fn displayed_size(page: &QPdfDictionary) -> PageSize {
    let [left, bottom, right, top] = visible_box(page);
    let unit = user_unit(page);
    let side = |units: f64| (units * unit).min(f32::MAX.into()) as f32;
    let (width, height) = (side(right - left), side(top - bottom));
    if rotation(page).is_multiple_of(180) {
        PageSize { width, height }
    } else {
        PageSize {
            width: height,
            height: width,
        }
    }
}

/// What the document promises and a change may break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Traits {
    pub signed: bool,
    pub pdfa: bool,
    pub tagged: bool,
}

pub fn traits(pdf: &QPdf) -> Traits {
    let Some(root) = pdf.get_root() else {
        return Traits {
            signed: false,
            pdfa: false,
            tagged: false,
        };
    };
    Traits {
        signed: is_signed(&root),
        pdfa: is_pdfa(&root),
        tagged: root.get("/StructTreeRoot").and_then(dict).is_some(),
    }
}

fn is_signed(root: &QPdfDictionary) -> bool {
    let Some(form) = root.get("/AcroForm").and_then(dict) else {
        return false;
    };
    let flags = form.get("/SigFlags").and_then(number).unwrap_or(0.0) as i64;
    if flags & 1 != 0 {
        return true;
    }
    // Some programs forget the flag.
    let mut left = 10_000;
    form.get("/Fields")
        .and_then(array)
        .is_some_and(|fields| has_signature(&fields, 16, &mut left))
}

/// `depth` and `left` stop a damaged document whose fields contain themselves.
fn has_signature(fields: &QPdfArray, depth: u32, left: &mut u32) -> bool {
    fields.iter().filter_map(dict).any(|field| {
        if *left == 0 || depth == 0 {
            return false;
        }
        *left -= 1;
        let is_signature = field.get("/FT").is_some_and(|kind| {
            kind.get_type() == QPdfObjectType::Name && kind.as_name() == "/Sig"
        });
        // An empty signature field has no value.
        (is_signature && field.get("/V").is_some())
            || field
                .get("/Kids")
                .and_then(array)
                .is_some_and(|kids| has_signature(&kids, depth - 1, left))
    })
}

fn is_pdfa(root: &QPdfDictionary) -> bool {
    let Some(metadata) = root.get("/Metadata") else {
        return false;
    };
    if metadata.get_type() != QPdfObjectType::Stream {
        return false;
    }
    QPdfStream::from(metadata)
        .get_data(StreamDecodeLevel::Generalized)
        .is_ok_and(|xmp| xmp.windows(11).any(|bytes| bytes == b"pdfaid:part"))
}

/// Whether something is forbidden to whoever has only the user password.
pub fn is_restricted(pdf: &QPdf) -> bool {
    forbidden(pdf) != 0
}

/// What is forbidden to whoever has only the user password, as the bits of `/P`.
pub fn forbidden(pdf: &QPdf) -> i64 {
    let Some(encrypt) = pdf
        .get_trailer()
        .and_then(|trailer| trailer.get("/Encrypt"))
        .and_then(dict)
    else {
        return 0;
    };
    let entry = |key| encrypt.get(key).and_then(number).map(|value| value as i64);
    // Printing, changing, copying and commenting; since revision 3 also filling in forms,
    // assembling and printing well.
    const OLD: i64 = 0b11_1100;
    const NEW: i64 = OLD | 1 << 8 | 1 << 10 | 1 << 11;
    let all = if entry("/R").unwrap_or(0) < 3 {
        OLD
    } else {
        NEW
    };
    entry("/P").map_or(0, |allowed| all & !allowed)
}
