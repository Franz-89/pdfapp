//! Between the page as it is seen, where the objects are, and the page as it is written. The only
//! place that knows how one becomes the other.

use pdfapp_page::{Matrix, Point, Quad, Rect};
use qpdf::QPdfDictionary;

use crate::assemble::object::is_name;
use crate::document::{self, array, dict, number};

/// From points on the page as it is seen, with y going down from its top left corner, to the units
/// in which the page is written: they go up from any corner, before the rotation.
pub fn to_page(page: &QPdfDictionary) -> Matrix {
    let [left, bottom, right, top] = document::visible_box(page);
    let one = 1.0 / document::user_unit(page);
    let (a, b, c, d, e, f) = match document::rotation(page) {
        90 => (0.0, one, one, 0.0, left, bottom),
        180 => (-one, 0.0, 0.0, one, right, bottom),
        270 => (0.0, -one, -one, 0.0, right, top),
        _ => (one, 0.0, 0.0, -one, left, top),
    };
    Matrix { a, b, c, d, e, f }
}

/// The reverse of a matrix that does not flatten everything on a line.
fn reverse(m: Matrix) -> Matrix {
    let size = m.a * m.d - m.b * m.c;
    Matrix {
        a: m.d / size,
        b: -m.b / size,
        c: -m.c / size,
        d: m.a / size,
        e: (m.c * m.f - m.d * m.e) / size,
        f: (m.b * m.e - m.a * m.f) / size,
    }
}

/// First `inner`, then `outer`.
pub fn compose(outer: Matrix, inner: Matrix) -> Matrix {
    let origin = outer.apply(Point::new(inner.e, inner.f));
    Matrix {
        a: outer.a * inner.a + outer.c * inner.b,
        b: outer.b * inner.a + outer.d * inner.b,
        c: outer.a * inner.c + outer.c * inner.d,
        d: outer.b * inner.c + outer.d * inner.d,
        e: origin.x,
        f: origin.y,
    }
}

/// The boxes of what is drawn over the content of a page, whatever is added to it: its form fields
/// and its annotations. On the page as it is seen.
pub fn boxes_above(page: &QPdfDictionary) -> Vec<Rect> {
    let to_view = reverse(to_page(page));
    let annotations = page.get("/Annots").and_then(array);
    let annotations = annotations.iter().flat_map(|all| all.iter());
    annotations
        .filter_map(dict)
        .filter(is_seen)
        .filter_map(|annotation| {
            let sides = annotation.get("/Rect").and_then(array)?;
            let side = |i| sides.get(i).and_then(number);
            let corners = Quad::from(Rect::new(side(0)?, side(1)?, side(2)?, side(3)?)).0;
            Rect::around(corners.map(|p| to_view.apply(p)))
        })
        .collect()
}

/// Whether readers draw something for an annotation.
fn is_seen(annotation: &QPdfDictionary) -> bool {
    const HIDDEN: i64 = 1 << 1;
    const NO_VIEW: i64 = 1 << 5;
    let flags = annotation.get("/F").and_then(number).unwrap_or(0.0) as i64;
    let is = |kind| is_name(annotation, "/Subtype", kind);
    let has_look = || {
        let looks = annotation.get("/AP").and_then(dict);
        looks.is_some_and(|looks| looks.has("/N"))
    };
    // A field without a look still has the background that readers give to what can be filled in.
    flags & (HIDDEN | NO_VIEW) == 0 && !is("/Popup") && (is("/Widget") || has_look())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_testkit::{Page, PdfBuilder};
    use qpdf::QPdf;

    fn first(page: Page) -> QPdfDictionary {
        let pdf = QPdf::read_from_memory(PdfBuilder::new().page(page).build()).unwrap();
        pdf.get_page(0).unwrap()
    }

    #[test]
    fn every_corner_goes_where_it_is_seen() {
        const CROP: &str = "/CropBox [10 20 110 220]";
        // Where the top left corner of the view and the point one unit right and two below are.
        for (turn, corner, inside) in [
            (0, (10.0, 220.0), (11.0, 218.0)),
            (90, (10.0, 20.0), (12.0, 21.0)),
            (180, (110.0, 20.0), (109.0, 22.0)),
            (270, (110.0, 220.0), (108.0, 219.0)),
        ] {
            for unit in [1.0, 2.0] {
                let entries = format!("{CROP} /UserUnit {unit}");
                let page = first(Page::new("a").size(200, 300).rotate(turn).entry(&entries));
                let to_page = to_page(&page);
                let at = |x: f64, y: f64| {
                    let p = to_page.apply(Point::new(x * unit, y * unit));
                    let back = reverse(to_page).apply(p);
                    assert_eq!((back.x, back.y), (x * unit, y * unit), "{turn}");
                    (p.x, p.y)
                };
                assert_eq!((at(0.0, 0.0), at(1.0, 2.0)), (corner, inside), "{turn}");
            }
        }
    }

    #[test]
    fn only_what_is_drawn_over_the_page_counts() {
        let annotation = |entries| format!("<< /Type /Annot /Rect [50 60 10 20] {entries} >>");
        let shown = |entries| {
            let entry = format!("/Annots [{}]", annotation(entries));
            boxes_above(&first(Page::new("a").size(100, 100).entry(&entry)))
        };
        let there = [Rect::new(10.0, 40.0, 50.0, 80.0)];
        assert_eq!(shown("/Subtype /Widget"), there);
        assert_eq!(shown("/Subtype /Stamp /AP << /N null >>"), []);
        assert_eq!(shown("/Subtype /Stamp /AP << /N << >> >>"), there);
        assert_eq!(shown("/Subtype /Widget /F 2"), []);
        assert_eq!(shown("/Subtype /Widget /F 32"), []);
        assert_eq!(shown("/Subtype /Link"), []);
        assert_eq!(shown("/Subtype /Popup /AP << /N << >> >>"), []);
    }
}
