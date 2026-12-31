//! The last look at a changed page: what is wrong in what was written, whoever wrote it.

use std::collections::BTreeMap;

use pdfapp_page::{Fonts, LineChange, To};
use pdfapp_testkit::RawPdf;
use qpdf::QPdf;

use super::check::{Wrong, check};
use super::{Out, line};
use crate::content::tests::{HELVETICA, document, read};
use crate::edits::Shared;

/// Asks for `Total 258.00` in place of `Total 250.00`, and looks at a page that has other operators in its
/// place.
fn judged(new: &str) -> Result<(), Wrong> {
    let page = |line: &str| {
        let content = format!("{line} BT 0 g /F1 12 Tf 50 100 Td (Next) Tj ET");
        document(RawPdf::new(), HELVETICA, "", content.as_bytes())
    };
    let old = page("BT /F1 12 Tf 50 200 Td (Total 250.00) Tj ET");
    let (pdf, before, after) = (
        QPdf::read_from_memory(&old).unwrap(),
        read(&old),
        read(&page(new)),
    );
    let lines = before.lines();
    let to = To::Line(LineChange {
        text: Some("Total 258.00".into()),
        ..LineChange::default()
    });
    let (fonts, files) = (Fonts::new(), BTreeMap::new());
    let mut shared = Shared::new(&pdf, &fonts, &files);
    let mut out = Out::new(&mut shared, &before);
    let (asked, _) = line::change(&before, &[(3, &lines[0], &to)], &mut out).unwrap();
    check(&before, &after, &asked, true, &fonts)
}

#[test]
fn what_did_not_come_out_is_found() {
    let line = |text: &str| format!("BT /F1 12 Tf 50 200 Td {text} Tj ET");
    assert_eq!(judged(&line("(Total 258.00)")), Ok(()));
    assert_eq!(
        judged("BT /F1 12 Tf 50 200 Td [(Tot) 0 (al 25) (8.00)] TJ ET"),
        Ok(())
    );
    let missing = "a letter is not where it must be";
    let hidden = "a letter is not seen";
    for (new, why) in [
        // The 8 is not there, is another, is elsewhere, is larger, comes after the others.
        (
            "BT /F1 12 Tf 50 200 Td [(Total 25) -556 (.00)] TJ ET",
            missing,
        ),
        ("BT /F1 12 Tf 50 200 Td (Total 253.00) Tj ET", missing),
        (
            "BT /F1 12 Tf 50 200 Td [(Total 25) -90 (8) 90 (.00)] TJ ET",
            missing,
        ),
        (
            "BT /F1 12 Tf 50 200 Td (Total 25) Tj /F1 13 Tf (8) Tj ET",
            missing,
        ),
        (
            "BT /F1 12 Tf 50 200 Td [(Total 25) -556 (.00) 1946 (8)] TJ ET",
            missing,
        ),
        // Under a panel, out of a crop.
        (
            "BT /F1 12 Tf 50 200 Td (Total 258.00) Tj ET 90 190 40 30 re f",
            hidden,
        ),
        (
            "q 40 190 60 30 re W n BT /F1 12 Tf 50 200 Td (Total 258.00) Tj ET Q",
            hidden,
        ),
        // Twice, and with the old one.
        (
            "BT /F1 12 Tf 50 200 Td (Total 258.00) Tj -30 0 Td (8) Tj ET",
            "there is a letter too many",
        ),
        // The next line moves, or has another color.
        (
            "1 0 0 1 0 1 cm BT /F1 12 Tf 50 199 Td (Total 258.00) Tj ET",
            "another letter changed",
        ),
    ] {
        assert_eq!(judged(new), Err((3, why)), "{new}");
    }
}
