use pdfapp_core::ErrorCode;
use pdfapp_page::{PieceId, Surprise};

use super::super::foresee;
use super::*;
use crate::content::pieces::Original;

#[test]
fn a_list_for_another_document_is_refused() {
    let pdf = open(&document(&[b"q 40 0 0 20 30 30 cm /I Do Q"], ""));
    let good = change(&pictures(&pdf, 0)[0], Do::Delete);
    let piece = PieceId {
        index: 7,
        ..good.piece
    };
    let error = write(&pdf, vec![Change { piece, ..good }]).unwrap_err();
    assert_eq!(error.code, ErrorCode::FileChanged);
}

#[test]
fn what_will_not_come_out_is_foreseen() {
    let foreseen = |pages: &[&[u8]], index: usize, what: Do| {
        let pdf = open(&document(pages, ""));
        let page = ContentReader::new(&pdf).unwrap().page(0).unwrap();
        let pieces = Pieces::of(&page);
        let mut all = pieces.seen.pieces.iter();
        let piece = all.nth(index).unwrap();
        let Original::Images(images) = &pieces.originals[piece.id.index as usize] else {
            panic!("it is a line")
        };
        foresee(&pdf, &page, images, piece, &change(piece, what).to)
    };
    let picture = b"q 40 0 0 20 30 30 cm /I Do Q".as_slice();
    assert!(foreseen(&[picture], 0, Do::Move(50.0, -50.0)).is_empty());
    let off = foreseen(&[picture], 0, Do::Move(-50.0, 0.0));
    assert_eq!(off, [Surprise::OffPage]);
    // It comes out of a crop, but not from the middle of a text.
    let crop = b"q 20 20 60 60 re W n 0 0 9 9 re f 40 0 0 20 30 30 cm /I Do Q";
    assert!(foreseen(&[crop], 0, Do::Move(50.0, -50.0)).is_empty());
    let in_text = b"q 20 20 60 60 re W n 0 0 9 9 re f 40 0 0 20 30 30 cm BT /I Do ET Q";
    let cut = foreseen(&[in_text], 0, Do::Move(50.0, -50.0));
    assert_eq!(cut, [Surprise::Cut]);

    let twice = b"q 40 0 0 20 30 30 cm /I Do Q /M Do q 40 0 0 20 90 30 cm /I Do Q".as_slice();
    let others: [(&[&[u8]], bool); 6] = [
        (&[picture], false),
        (&[picture, b"0 0 9 9 re f"], false),
        (&[twice], true),
        (&[picture, picture], true),
        (&[picture, b"/N Do"], true),
        (&[picture, b"/B Do"], true),
    ];
    for (pages, stays) in others {
        for what in [Do::Delete, Do::Replace] {
            let expected = if stays {
                vec![Surprise::StaysElsewhere]
            } else {
                vec![]
            };
            assert_eq!(foreseen(pages, 0, what), expected, "{} pages", pages.len());
        }
        assert!(foreseen(pages, 0, Do::Move(9.0, 9.0)).is_empty());
    }
}

/// Contents damaged at random: a change is made or refused, and what it leaves can be read.
#[test]
fn a_damaged_content_never_stops_the_program() {
    let whole = b"q 20 20 60 60 re W n q 40 0 0 40 30 30 cm /I Do Q 40 40 60 5 re f Q \
                  /OC /On BDC q 1 0 0 1 9 9 cm /N Do Q EMC BT /T 9 Tf 7 Tr (a) Tj ET \
                  q 9 0 0 9 9 9 cm BI /W 2 /H 1 /BPC 8 /CS /RGB ID EI Q q EI Q /F Do";
    let mut seed = 7u32;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % below
    };
    let mut made = 0;
    for _ in 0..500 {
        let mut bytes = whole.to_vec();
        for _ in 0..=random(4) {
            let (at, from) = (random(bytes.len()), random(bytes.len()));
            match random(3) {
                0 => bytes[at] = bytes[from],
                1 => {
                    let end = (at + random(12)).min(bytes.len());
                    bytes.drain(at..end);
                }
                _ => bytes.insert(at, b"Qq W/<>()[ ]%09-."[random(17)]),
            }
        }
        let shown = String::from_utf8_lossy(&bytes).into_owned();
        let pdf = open(&document(&[&bytes], ""));
        let what = [
            Do::Move(70.0, -70.0),
            Do::Replace,
            Do::Delete,
            Do::Turn(20.0),
        ][random(4)];
        let before = pictures(&pdf, 0);
        let changes = before.iter().map(|piece| (piece, change(piece, what)));
        let changes = changes.filter(|(piece, change)| piece.accepts(&change.to));
        let changes: Vec<Change> = changes.map(|(_, change)| change).collect();
        let count = changes.len();
        if let Err(error) = write(&pdf, changes) {
            assert_eq!(error.code, ErrorCode::PageNotEditable, "{what:?} {shown}");
            continue;
        }
        made += count;
        let after = pictures(&open(&to_memory(&pdf).unwrap()), 0).len();
        // Some can be out of the page now, but none is there twice.
        let most = if matches!(what, Do::Delete) {
            0
        } else {
            before.len()
        };
        assert!(after <= most, "{what:?} {shown}");
    }
    assert!(made > 700, "{made}");
}
