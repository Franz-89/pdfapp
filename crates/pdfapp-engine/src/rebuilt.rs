//! The page tree of a file whose table of the objects is broken.
//!
//! qpdf makes the table again, and then reads the pages before the file is open: the ones listed
//! twice, and those with many oddities, are left out before [`page_tree`](crate::page_tree) can do
//! anything. So it gets the file with a tree of one empty page, and then the real one is put back.

use pdfapp_core::{ErrorCode, InputFile, PdfError};
use qpdf::{QPdf, QPdfArray, QPdfDictionary, QPdfObject, QPdfObjectLike, QPdfObjectType};

use crate::document::dict;
use crate::open::{parse, qpdf_error};
use crate::page_tree::Id;
use crate::tools::repair::Scan;

/// What qpdf found, in a file whose pages it did not read whole.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub catalog: Id,
    /// The root of the pages.
    pub tree: Id,
}

/// Opens the file with every page that its tree lists.
pub(crate) fn with_its_tree(
    input: &InputFile,
    bytes: &[u8],
    place: Place,
) -> Result<QPdf, PdfError> {
    let lost = || PdfError::new(ErrorCode::DamagedPdf, "the page tree cannot be read whole");
    let scan = Scan::of(bytes);
    let (other, stub) = (scan.tree(), scan.stub());
    let node = |pdf: &QPdf| -> Option<QPdfDictionary> {
        dict(pdf.get_object_by_id(place.tree.0, place.tree.1)?)
    };
    // What comes last wins, and an offset that leads nowhere makes qpdf look for the objects.
    let open = |tree: Id, catalog: &str| {
        let (number, generation) = tree;
        let end = format!(
            "\n{catalog}{number} {generation} obj\n<< /Type /Pages /Kids [{stub} 0 R] /Count 1 >>\n\
             endobj\n{stub} 0 obj\n<< /Type /Page /Parent {number} {generation} R \
             /MediaBox [0 0 612 792] /Resources << >> >>\nendobj\nstartxref\n0\n%%EOF\n"
        );
        let pdf = parse(input, &[bytes, end.as_bytes()].concat())?;
        let page = pdf.get_page(0).filter(|page| page.get_id() == stub);
        Ok::<_, PdfError>((pdf, page.ok_or_else(lost)?))
    };

    // With another catalog the tree stays as it is written.
    let (number, generation) = place.catalog;
    let catalog =
        format!("{number} {generation} obj\n<< /Type /Catalog /Pages {other} 0 R >>\nendobj\n");
    let (aside, _) = open((other, 0), &catalog)?;
    let written = node(&aside).filter(|node| node.has("/Kids"));
    let written = written.ok_or_else(lost)?;

    let (pdf, page) = open(place.tree, "")?;
    // Without pages, qpdf reads the tree again the next time.
    pdf.remove_page(&page).map_err(|error| qpdf_error(&error))?;
    let node = node(&pdf).ok_or_else(lost)?;
    for key in written.keys() {
        if let Some(value) = written.get(&key).and_then(|value| same(&pdf, value)) {
            node.set(&key, value);
        }
    }
    Ok(pdf)
}

/// A value of the same file, open another time.
fn same(pdf: &QPdf, value: QPdfObject) -> Option<QPdfObject> {
    match value.get_type() {
        _ if value.is_indirect() => pdf.get_object_by_id(value.get_id(), value.get_generation()),
        QPdfObjectType::Dictionary => {
            let old = QPdfDictionary::from(value);
            let new = pdf.new_dictionary();
            for key in old.keys() {
                if let Some(value) = old.get(&key).and_then(|value| same(pdf, value)) {
                    new.set(&key, value);
                }
            }
            Some(new.into())
        }
        QPdfObjectType::Array => {
            let new = pdf.new_array();
            for item in QPdfArray::from(value).iter() {
                new.push(same(pdf, item).unwrap_or_else(|| pdf.new_null()));
            }
            Some(new.into())
        }
        _ => pdf.parse_object(&value.to_binary()).ok(),
    }
}
