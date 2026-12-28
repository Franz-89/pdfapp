//! The documents with which the apps measure themselves.

use std::path::Path;

use crate::{Page, PdfBuilder};

/// How many documents there are in the folder `many`.
pub const MANY: u32 = 300;

/// Pages of text, one in five with a grey photo. The first one has it.
pub fn book(pages: u32) -> Vec<u8> {
    const LINE: &str = "The report of the year shows that each office must keep a copy, and send it \
                        before the end of the month.";
    let mut pdf = PdfBuilder::new();
    // Not flat, as a photo is not: the sums give the same one every time.
    let photo: Vec<u8> = (0..400u32 * 600)
        .map(|at| {
            let (x, y) = (at % 600, at / 600);
            (x * y / 97 + (x ^ y) % 23) as u8
        })
        .collect();
    let photo = pdf.stream(
        "/Type /XObject /Subtype /Image /Width 600 /Height 400 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        &photo,
    );
    (0..pages)
        .fold(pdf, |pdf, page| {
            let has_photo = page % 5 == 0;
            let mut content = "BT /F1 10 Tf 14 TL 56 800 Td\n".to_owned();
            for _ in 0..if has_photo { 30 } else { 50 } {
                content += &format!("T* ({LINE}) Tj\n");
            }
            content += "ET";
            let mut one = Page::new((page + 1).to_string()).draw(&content);
            if has_photo {
                one = one
                    .entry(&format!("/Resources << /XObject << /I {photo} 0 R >> >>"))
                    .draw("q 480 0 0 320 56 40 cm /I Do Q");
            }
            pdf.page(one)
        })
        .build()
}

/// Leaves in a folder what the apps look for when they measure the first page and the memory:
/// `first.pdf`, with 100 pages, and [`MANY`] short documents in `many`.
///
/// # Panics
///
/// When the folder cannot be written.
pub fn to_measure(folder: &Path) {
    let many = folder.join("many");
    std::fs::create_dir_all(&many).expect("the folder can be made");
    std::fs::write(folder.join("first.pdf"), book(100)).expect("the file can be written");
    let short = book(2);
    for number in 1..=MANY {
        let path = many.join(format!("{number:03}.pdf"));
        std::fs::write(path, &short).expect("the file can be written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documents_are_sound() {
        let folder = tempfile::tempdir().unwrap();
        to_measure(folder.path());
        let labels = crate::labels(&folder.path().join("first.pdf"), None);
        assert_eq!((labels.len(), labels[99].as_str()), (100, "100"));
        assert_eq!(
            std::fs::read_dir(folder.path().join("many"))
                .unwrap()
                .count(),
            300
        );
    }
}
